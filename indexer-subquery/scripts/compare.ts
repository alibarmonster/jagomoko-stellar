// bun scripts/compare.ts <indexer-stellar DATABASE_URL> <SubQuery DATABASE_URL> [schema]
// Compares every entity row of the two indexers (same handlers, two runtimes). Both must have indexed
// the same ledgers. SubQuery keeps history: only the current version of each row (open block range)
// is compared. Exit code 1 on any difference.
import pg from "pg";
import { MODEL } from "../src/generated/model.ts";

const [stellarUrl, subqlUrl, schema = "app"] = process.argv.slice(2);
if (!stellarUrl || !subqlUrl) {
  console.error("usage: bun scripts/compare.ts <indexer-stellar DATABASE_URL> <SubQuery DATABASE_URL> [schema]");
  process.exit(2);
}

const snake = (s: string) =>
  s
    .replace(/([a-z0-9])([A-Z])/g, "$1_$2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1_$2")
    .toLowerCase();

const norm = (v: unknown): string => {
  if (v === null || v === undefined) return "null";
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
};

const a = new pg.Client({ connectionString: stellarUrl });
const b = new pg.Client({ connectionString: subqlUrl });
await a.connect();
await b.connect();

const tables = (
  await b.query<{ table_name: string }>("select table_name from information_schema.tables where table_schema = $1", [schema])
).rows.map((r) => r.table_name);
/** SubQuery's table: the snake_case plural of the entity name (pluralisation varies, so try the forms). */
const tableFor = (entity: string) => {
  const base = snake(entity).replace(/_/g, "");
  const forms = [base, `${base}s`, `${base}es`, base.replace(/y$/, "ies")];
  return tables.find((t) => forms.includes(t.replace(/_/g, "")));
};

let differences = 0;
let rows = 0;
for (const [entity, columns] of Object.entries(MODEL)) {
  const table = tableFor(entity);
  if (!table) {
    console.log(`✗ ${entity}: no SubQuery table`);
    differences++;
    continue;
  }
  const left = new Map((await a.query(`select * from "${entity}"`)).rows.map((r) => [r.id as string, r]));
  const hasRange = (
    await b.query("select 1 from information_schema.columns where table_schema = $1 and table_name = $2 and column_name = '_block_range'", [schema, table])
  ).rowCount;
  const right = new Map(
    (await b.query(`select * from "${schema}"."${table}"${hasRange ? " where upper_inf(_block_range)" : ""}`)).rows.map((r) => [r.id as string, r]),
  );
  const mismatches: string[] = [];
  for (const id of new Set([...left.keys(), ...right.keys()])) {
    const l = left.get(id);
    const r = right.get(id);
    if (!l || !r) {
      mismatches.push(`${id}: only in ${l ? "indexer-stellar" : "SubQuery"}`);
      continue;
    }
    for (const [column, c] of Object.entries(columns)) {
      const subqlColumn = c.kind === "relation" ? `${snake(c.field)}_id` : snake(column);
      if (norm(l[column]) !== norm(r[subqlColumn])) mismatches.push(`${id}.${column}: ${norm(l[column])} ≠ ${norm(r[subqlColumn])}`);
    }
  }
  rows += left.size;
  if (mismatches.length) {
    differences += mismatches.length;
    console.log(`✗ ${entity} (${table}): ${mismatches.length} differences\n    ${mismatches.slice(0, 10).join("\n    ")}`);
  } else {
    console.log(`✓ ${entity} (${table}): ${left.size} rows`);
  }
}
await a.end();
await b.end();
console.log(differences ? `\n${differences} differences` : `\nidentical: ${rows} rows across ${Object.keys(MODEL).length} entities`);
process.exit(differences ? 1 : 0);
