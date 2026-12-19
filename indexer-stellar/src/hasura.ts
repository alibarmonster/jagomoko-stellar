// Exposes the entity tables through Hasura the way Envio's Hasura did: every table tracked under
// its own name, an object relationship `foo` for each `foo_id` column, and an array relationship
// for each @derivedFrom field, named as in schema.graphql. Safe to re-run: it reads the current
// metadata first and only adds what is missing.
import { parseSchema } from "./schema.js";

export type HasuraOptions = {
  /** e.g. http://localhost:8080 */
  readonly url: string;
  readonly adminSecret: string;
  /** Hasura source holding the tables (default "default") */
  readonly source?: string;
  /** plain tables to track as well, without relationships (e.g. the worker's chain_metadata) */
  readonly extraTables?: readonly string[];
  readonly fetch?: typeof globalThis.fetch;
};

type TableRef = { schema: string; name: string };
type Op = { type: string; args: Record<string, unknown> & { table: TableRef } };
type ExportedTable = { table: TableRef; object_relationships?: { name: string }[]; array_relationships?: { name: string }[] };
type Metadata = { sources?: { name: string; tables?: ExportedTable[] }[] };

const SCHEMA = "public";

/** Tracks what is missing; resolves with the tables and `Table.relationship`s it added. */
export async function trackAll(sdl: string, opts: HasuraOptions): Promise<{ tables: string[]; relationships: string[] }> {
  const source = opts.source ?? "default";
  const call = metadataClient(opts);
  const metadata = (await call({ type: "export_metadata", args: {} })) as Metadata;
  const existing = new Map((metadata.sources?.find((s) => s.name === source)?.tables ?? []).filter((t) => t.table.schema === SCHEMA).map((t) => [t.table.name, t]));

  const table = (name: string): TableRef => ({ schema: SCHEMA, name });
  const relationship = (kind: "object" | "array", on: string, name: string, remote: string, mapping: Record<string, string>): Op => ({
    type: `pg_create_${kind}_relationship`,
    args: { source, table: table(on), name, using: { manual_configuration: { remote_table: table(remote), column_mapping: mapping } } },
  });
  const has = (on: string, kind: "object" | "array", name: string) =>
    (existing.get(on)?.[`${kind}_relationships`] ?? []).some((r) => r.name === name);

  const tracks: Op[] = [];
  const relationships: Op[] = [];
  for (const e of parseSchema(sdl).entities) {
    if (!existing.has(e.name)) tracks.push({ type: "pg_track_table", args: { source, table: table(e.name) } });
    for (const c of e.columns) {
      if (c.kind === "relation" && !has(e.name, "object", c.field)) relationships.push(relationship("object", e.name, c.field, c.type, { [c.name]: "id" }));
    }
    for (const d of e.derived) {
      if (!has(e.name, "array", d.name)) relationships.push(relationship("array", e.name, d.name, d.entity, { id: `${d.field}_id` }));
    }
  }

  for (const name of opts.extraTables ?? []) {
    if (!existing.has(name)) tracks.push({ type: "pg_track_table", args: { source, table: table(name) } });
  }

  const ops = [...tracks, ...relationships];
  if (ops.length > 0) await call({ type: "bulk", args: ops });
  return {
    tables: tracks.map((o) => o.args.table.name),
    relationships: relationships.map((o) => `${o.args.table.name}.${String(o.args.name)}`),
  };
}

function metadataClient(opts: HasuraOptions) {
  const doFetch = opts.fetch ?? globalThis.fetch;
  const endpoint = `${opts.url.replace(/\/+$/, "")}/v1/metadata`;
  return async (body: { type: string; args: unknown }): Promise<unknown> => {
    const res = await doFetch(endpoint, {
      method: "POST",
      headers: { "content-type": "application/json", "x-hasura-admin-secret": opts.adminSecret },
      body: JSON.stringify(body),
    });
    const text = await res.text();
    if (!res.ok) throw new Error(`Hasura metadata ${body.type} failed (${res.status}): ${text}`);
    return JSON.parse(text);
  };
}
