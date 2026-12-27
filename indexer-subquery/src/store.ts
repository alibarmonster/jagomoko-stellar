// The Backend behind indexer-stellar's BufferedTx, on SubQuery's global `store`. Handlers keep the
// Envio row shape; this file translates it:
// - a relation is `creator_id` in Envio and `creatorId` in SubQuery;
// - SubQuery hands back null (and numeric strings, depending on the driver) where the handlers
//   expect undefined and bigint/number, so loaded rows are normalised by the column types;
// - writes send null, never undefined, for an empty optional field: an omitted field would keep its
//   old value in the upsert instead of clearing it.
import type { Backend, Cursor, Row, Write } from "../../indexer-stellar/src/store/tx.js";
import { MODEL } from "./generated/model.js";
import type { ColumnModel } from "./model-types.js";

/** The part of SubQuery's sandbox `store` global that we use. */
export type SubqlStore = {
  get(entity: string, id: string): Promise<Record<string, unknown> | undefined | null>;
  set(entity: string, id: string, data: Record<string, unknown>): Promise<void>;
  remove(entity: string, id: string): Promise<void>;
};

const subqlKey = (column: string, c: ColumnModel) => (c.kind === "relation" ? `${c.field}Id` : column);

function columnsOf(entity: string): Readonly<Record<string, ColumnModel>> {
  const columns = MODEL[entity];
  if (!columns) throw new Error(`Unknown entity ${entity}`);
  return columns;
}

function fromStored(c: ColumnModel, v: unknown): unknown {
  if (v === null || v === undefined) return undefined;
  if (c.kind === "list") return Array.isArray(v) ? [...v] : v;
  switch (c.type) {
    case "BigInt":
      return typeof v === "bigint" ? v : BigInt(v as string | number);
    case "Int":
      return typeof v === "number" ? v : Number(v);
    case "Boolean":
      return typeof v === "boolean" ? v : v === "true" || v === 1;
    default:
      return typeof v === "string" ? v : String(v);
  }
}

/** A SubQuery entity (or plain record) as an Envio row. */
export function toRow(entity: string, stored: Record<string, unknown>): Row {
  const row: Record<string, unknown> = {};
  for (const [column, c] of Object.entries(columnsOf(entity))) row[column] = fromStored(c, stored[subqlKey(column, c)]);
  return row as Row;
}

/** An Envio row as SubQuery entity data. Throws on a field the schema does not have. */
export function toStored(entity: string, row: Row): Record<string, unknown> {
  const columns = columnsOf(entity);
  for (const key of Object.keys(row)) {
    if (!(key in columns)) throw new Error(`${entity} has no field ${key}`);
  }
  const out: Record<string, unknown> = {};
  for (const [column, c] of Object.entries(columns)) {
    const v = row[column];
    if (v === undefined || v === null) {
      if (!c.nullable) throw new Error(`${entity}.${column} is required`);
      out[subqlKey(column, c)] = null;
    } else {
      out[subqlKey(column, c)] = v;
    }
  }
  return out;
}

export class SubqlBackend implements Backend {
  constructor(private readonly store: SubqlStore) {}

  async load(entity: string, id: string): Promise<Row | undefined> {
    const stored = await this.store.get(entity, id);
    return stored ? toRow(entity, stored) : undefined;
  }

  check(entity: string, row: Row): void {
    toStored(entity, row);
  }

  /** SubQuery wraps each block in one database transaction, so these writes land with the block. */
  async apply(writes: readonly Write[], _cursor: Cursor | undefined, _meta: ReadonlyMap<string, unknown>): Promise<void> {
    for (const w of writes) {
      if (w.row === undefined) await this.store.remove(w.entity, w.id);
      else await this.store.set(w.entity, w.id, toStored(w.entity, w.row));
    }
  }
}
