// bun run snapshot:export [path]: dumps the database at DATABASE_URL to a gzipped SQL snapshot
// (default snapshot/snapshot.sql.gz), which the worker loads into an empty database on start.
import { readFileSync } from "node:fs";
import pg from "pg";
import { DEFAULT_SNAPSHOT_PATH, exportSnapshot } from "../src/snapshot.js";
import { poolDb } from "../src/store/pg.js";

const url = process.env.DATABASE_URL;
if (!url) throw new Error("DATABASE_URL is not set");
const path = process.argv[2] ?? DEFAULT_SNAPSHOT_PATH;
const sdl = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");
const pool = new pg.Pool({ connectionString: url });
try {
  const { rows } = await exportSnapshot(poolDb(pool), sdl, path);
  console.log(`wrote ${rows} rows to ${path}`);
} finally {
  await pool.end();
}
