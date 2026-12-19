// CREATE statements for every entity in schema.graphql, laid out the way Envio laid out its tables
// (same table and column names, quoted to keep camelCase), so Hasura exposes the same API.
// Every statement is idempotent: running them again on an existing database changes nothing.
import { parseSchema, type EntityModel } from "../schema.js";

export const quote = (ident: string) => `"${ident.replaceAll('"', '""')}"`;

export function ddlFromSchema(sdl: string): string[] {
  return parseSchema(sdl).entities.flatMap(entityDdl);
}

function entityDdl(e: EntityModel): string[] {
  const cols = e.columns.map((c) => `  ${quote(c.name)} ${c.name === "id" ? "text primary key" : c.nullable ? c.pgType : `${c.pgType} not null`}`);
  const table = `create table if not exists ${quote(e.name)} (\n${cols.join(",\n")}\n)`;
  const single = e.columns.filter((c) => c.indexed).map((c) => index(e.name, [{ column: c.name, desc: false }]));
  return [table, ...single, ...e.compositeIndexes.map((parts) => index(e.name, parts))];
}

function index(table: string, parts: readonly { column: string; desc: boolean }[]): string {
  const name = [table, ...parts.map((p) => p.column)].join("_");
  const cols = parts.map((p) => (p.desc ? `${quote(p.column)} desc` : quote(p.column))).join(", ");
  return `create index if not exists ${quote(name)} on ${quote(table)} (${cols})`;
}
