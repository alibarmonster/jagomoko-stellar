// A gzipped SQL dump of the index (every entity table, the cursor, chain_metadata and _meta), so a
// fresh clone shows data even after the RPC's ~7 days of event retention have passed: the worker
// loads it into an empty database, then resumes from the snapshot's cursor.
//
// One statement per line, `insert into "T" select * from jsonb_populate_recordset(null::"T", $…$[rows]$…$);`
// with the rows as Postgres' own to_jsonb text inside a dollar quote (no escape processing at all).
// That keeps numeric digits, jsonb values, NULLs and any text exact.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { parseSchema } from "./schema.js";
import { quote } from "./store/ddl.js";
import type { SqlDb, SqlQuery } from "./store/pg.js";

export const DEFAULT_SNAPSHOT_PATH = fileURLToPath(new URL("../snapshot/snapshot.sql.gz", import.meta.url));

const ROWS_PER_STATEMENT = 500;

/** Table → primary key column, in load order. */
function tables(sdl: string): [string, string][] {
  return [...parseSchema(sdl).entities.map((e): [string, string] => [e.name, "id"]), ["_cursor", "id"], ["chain_metadata", "chain_id"], ["_meta", "key"]];
}

/** Writes the snapshot (from one consistent read) and resolves with the number of rows in it. */
export async function exportSnapshot(db: SqlDb, sdl: string, path: string = DEFAULT_SNAPSHOT_PATH): Promise<{ rows: number }> {
  let rows = 0;
  const lines = [`-- jagomoko indexer-stellar snapshot, ${new Date().toISOString()}`, `-- one statement per line; loaded by loadSnapshotIfEmpty`];
  await db.transaction(async (q) => {
    await q.query(`set transaction isolation level repeatable read`);
    for (const [table, key] of tables(sdl)) {
      const res = await q.query(`select to_jsonb(t)::text as j from ${quote(table)} t order by ${quote(key)}`);
      const json = res.rows.map((r) => String(r.j));
      rows += json.length;
      for (let i = 0; i < json.length; i += ROWS_PER_STATEMENT) {
        const body = `[${json.slice(i, i + ROWS_PER_STATEMENT).join(",")}]`;
        lines.push(`insert into ${quote(table)} select * from jsonb_populate_recordset(null::${quote(table)}, ${dollarQuote(body)}::jsonb);`);
      }
    }
  });
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, gzipSync(`${lines.join("\n")}\n`, { level: 9 }));
  return { rows };
}

/**
 * Loads the snapshot if the file exists and nothing has been indexed yet (every entity table and
 * the cursor empty), all in one transaction. Resolves true when it loaded.
 */
export async function loadSnapshotIfEmpty(db: SqlDb, sdl: string, path: string = DEFAULT_SNAPSHOT_PATH): Promise<boolean> {
  if (!existsSync(path)) return false;
  const indexed = [...parseSchema(sdl).entities.map((e) => e.name), "_cursor"];
  for (const table of indexed) if (await hasRows(db, table)) return false;

  const statements = gunzipSync(readFileSync(path))
    .toString("utf8")
    .split("\n")
    .filter((line) => line.trim() !== "" && !line.startsWith("--"));
  await db.transaction(async (q) => {
    // written by the worker before the load (chain head), replaced by the snapshot's
    await q.query(`delete from chain_metadata`);
    await q.query(`delete from _meta`);
    for (const stmt of statements) await q.query(stmt);
  });
  return true;
}

async function hasRows(db: SqlQuery, table: string): Promise<boolean> {
  const { rows } = await db.query(`select exists (select 1 from ${quote(table)}) as x`);
  return rows[0]?.x === true;
}

/** A dollar-quoted literal whose tag does not occur in the text. */
function dollarQuote(text: string): string {
  let n = 0;
  while (text.includes(`$s${n}$`)) n++;
  return `$s${n}$${text}$s${n}$`;
}
