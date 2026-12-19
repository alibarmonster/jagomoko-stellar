// Entity storage in Postgres, in the tables ddlFromSchema creates. Production passes a `pg` Pool
// through poolDb(); tests pass an in-process PGlite instance, which already fits SqlDb.
import type pg from "pg";
import { parseSchema, type Column, type EntityModel } from "../schema.js";
import { ddlFromSchema, quote } from "./ddl.js";
import { BufferedTx, type Backend, type Cursor, type Row, type Store, type Tx, type Write } from "./tx.js";
import { RowChecker } from "./validate.js";

export type { Cursor, Row, Store, Tx } from "./tx.js";

export interface SqlQuery {
  query(sql: string, params?: unknown[]): Promise<{ rows: Record<string, unknown>[] }>;
}

export interface SqlDb extends SqlQuery {
  /** Runs `fn` inside BEGIN/COMMIT, rolling back if it throws. */
  transaction<T>(fn: (q: SqlQuery) => Promise<T>): Promise<T>;
}

export function poolDb(pool: pg.Pool): SqlDb {
  return {
    query: (sql, params) => pool.query(sql, params),
    async transaction(fn) {
      const client = await pool.connect();
      try {
        await client.query("begin");
        const out = await fn({ query: (sql, params) => client.query(sql, params) });
        await client.query("commit");
        return out;
      } catch (err) {
        await client.query("rollback").catch(() => undefined);
        throw err;
      } finally {
        client.release();
      }
    },
  };
}

/** One row (id 1): the last committed position in the RPC event stream. */
export const CURSOR_DDL = `create table if not exists _cursor (id int primary key, ledger int not null, paging_token text not null)`;

/**
 * `chain_metadata`: Envio's table of the same name, with the columns the web reads (one row,
 * chain_id 0). latest_processed_block is the last fully indexed ledger and is written with the
 * cursor; block_height is the RPC's latest ledger. `_meta`: worker state such as `gap`.
 */
export const META_DDL: readonly string[] = [
  `create table if not exists chain_metadata (chain_id integer primary key, start_block integer, block_height integer, latest_processed_block integer)`,
  `create table if not exists _meta (key text primary key, value jsonb not null)`,
];

const SET_META = `insert into _meta (key, value) values ($1, $2::jsonb) on conflict (key) do update set value = excluded.value`;

/** The worker's own tables, besides the entities. */
export const WORKER_TABLES: readonly string[] = ["_cursor", "chain_metadata", "_meta"];

type Table = { model: EntityModel; select: string; upsert: string; remove: string };

export class PgStore implements Store {
  private readonly tables = new Map<string, Table>();
  private readonly checker: RowChecker;

  constructor(
    private readonly db: SqlDb,
    private readonly sdl: string,
  ) {
    for (const model of parseSchema(sdl).entities) this.tables.set(model.name, table(model));
    this.checker = new RowChecker(sdl);
  }

  /** Creates any missing tables and indexes (safe to run on every start). */
  async migrate(): Promise<void> {
    for (const stmt of [...ddlFromSchema(this.sdl), CURSOR_DDL, ...META_DDL]) await this.db.query(stmt);
  }

  async begin(): Promise<Tx> {
    const backend: Backend = {
      load: (entity, id) => this.load(entity, id),
      // NOT NULL is left to Postgres, at commit
      check: (entity, row) => this.checker.checkFields(entity, row),
      apply: (writes, cursor, meta) => this.apply(writes, cursor, meta),
    };
    return new BufferedTx(backend);
  }

  /** Records where indexing started and the RPC's latest ledger in chain_metadata. */
  async setChainHead(head: { startBlock: number; blockHeight: number }): Promise<void> {
    await this.db.query(
      `insert into chain_metadata (chain_id, start_block, block_height) values (0, $1, $2)
       on conflict (chain_id) do update set start_block = excluded.start_block, block_height = excluded.block_height`,
      [head.startBlock, head.blockHeight],
    );
  }

  async getMeta(key: string): Promise<unknown> {
    const { rows } = await this.db.query(`select value::text as value from _meta where key = $1`, [key]);
    const r = rows[0];
    return r ? JSON.parse(String(r.value)) : undefined;
  }

  async setMeta(key: string, value: unknown): Promise<void> {
    await this.db.query(SET_META, [key, JSON.stringify(value)]);
  }

  async cursor(): Promise<Cursor | undefined> {
    const { rows } = await this.db.query(`select ledger, paging_token from _cursor where id = 1`);
    const r = rows[0];
    return r ? { ledger: Number(r.ledger), pagingToken: String(r.paging_token) } : undefined;
  }

  private table(entity: string): Table {
    const t = this.tables.get(entity);
    if (!t) throw new Error(`Unknown entity ${entity}`);
    return t;
  }

  private async load(entity: string, id: string): Promise<Row | undefined> {
    const t = this.table(entity);
    const { rows } = await this.db.query(t.select, [id]);
    const r = rows[0];
    if (!r) return undefined;
    const out: Record<string, unknown> = {};
    for (const c of t.model.columns) out[c.name] = decode(c, r[c.name]);
    return out as Row;
  }

  private async apply(writes: readonly Write[], cursor: Cursor | undefined, meta: ReadonlyMap<string, unknown>): Promise<void> {
    if (writes.length === 0 && !cursor && meta.size === 0) return;
    await this.db.transaction(async (q) => {
      for (const w of writes) {
        const t = this.table(w.entity);
        if (w.row === undefined) await q.query(t.remove, [w.id]);
        else await q.query(t.upsert, t.model.columns.map((c) => encode(c, w.row![c.name])));
      }
      if (cursor) {
        await q.query(
          `insert into _cursor (id, ledger, paging_token) values (1, $1, $2)
           on conflict (id) do update set ledger = excluded.ledger, paging_token = excluded.paging_token`,
          [cursor.ledger, cursor.pagingToken],
        );
        await q.query(
          `insert into chain_metadata (chain_id, latest_processed_block) values (0, $1)
           on conflict (chain_id) do update set latest_processed_block = excluded.latest_processed_block`,
          [cursor.ledger],
        );
      }
      for (const [key, value] of meta) await q.query(SET_META, [key, JSON.stringify(value)]);
    });
  }
}

function table(model: EntityModel): Table {
  const name = quote(model.name);
  const cols = model.columns.map((c) => quote(c.name));
  const updates = cols.filter((c) => c !== `"id"`).map((c) => `${c} = excluded.${c}`);
  return {
    model,
    select: `select * from ${name} where "id" = $1`,
    upsert:
      `insert into ${name} (${cols.join(", ")}) values (${cols.map((_, i) => `$${i + 1}`).join(", ")}) ` +
      (updates.length ? `on conflict ("id") do update set ${updates.join(", ")}` : `on conflict ("id") do nothing`),
    remove: `delete from ${name} where "id" = $1`,
  };
}

function encode(c: Column, v: unknown): unknown {
  if (v === undefined || v === null) return null;
  if (c.pgType === "jsonb") return JSON.stringify(v);
  if (typeof v === "bigint") return v.toString();
  return v;
}

function decode(c: Column, v: unknown): unknown {
  if (v === null || v === undefined) return undefined;
  switch (c.pgType) {
    case "numeric":
      return BigInt(String(v));
    case "integer":
      return Number(v);
    case "jsonb":
      return typeof v === "string" ? JSON.parse(v) : v;
    default:
      return v;
  }
}
