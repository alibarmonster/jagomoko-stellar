import { readFileSync } from "node:fs";
import { describe, it } from "vitest";
import { trackAll } from "../src/hasura.js";
import { parseSchema } from "../src/schema.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");
const model = parseSchema(SDL);

type Op = { type: string; args: { source: string; table: { schema: string; name: string }; name?: string; using?: unknown } };
type Call = { url: string; headers: Record<string, string>; body: { type: string; args: unknown } };

/** A fake metadata endpoint: answers export_metadata with `metadata`, records every request. */
function fakeHasura(metadata: unknown, fail?: { status: number; text: string }) {
  const calls: Call[] = [];
  const fetch = (async (url: string, init: RequestInit) => {
    const body = JSON.parse(String(init.body));
    calls.push({ url, headers: init.headers as Record<string, string>, body });
    if (fail) return new Response(fail.text, { status: fail.status });
    return Response.json(body.type === "export_metadata" ? metadata : { message: "success" });
  }) as typeof globalThis.fetch;
  return { calls, fetch };
}

const EMPTY = { version: 3, sources: [{ name: "default", kind: "postgres", tables: [] }] };
const opts = (fetch: typeof globalThis.fetch) => ({ url: "http://hasura:8080/", adminSecret: "testing", fetch });

describe("trackAll", () => {
  it("tracks_tables_and_envio_named_relationships", async (t) => {
    const { calls, fetch } = fakeHasura(EMPTY);
    await trackAll(SDL, opts(fetch));

    t.expect(calls).toHaveLength(2);
    for (const c of calls) {
      t.expect(c.url).toBe("http://hasura:8080/v1/metadata");
      t.expect(c.headers).toMatchObject({ "content-type": "application/json", "x-hasura-admin-secret": "testing" });
    }
    t.expect(calls[0]!.body).toEqual({ type: "export_metadata", args: {} });
    t.expect(calls[1]!.body.type).toBe("bulk");
    const ops = calls[1]!.body.args as Op[];

    const tracked = ops.filter((o) => o.type === "pg_track_table").map((o) => o.args.table.name);
    t.expect(tracked).toEqual(model.entities.map((e) => e.name));
    t.expect(ops.find((o) => o.type === "pg_track_table")).toEqual({
      type: "pg_track_table",
      args: { source: "default", table: { schema: "public", name: "Protocol" } },
    });

    const rel = (type: string, table: string, name: string) => ops.find((o) => o.type === type && o.args.table.name === table && o.args.name === name);
    t.expect(rel("pg_create_object_relationship", "Quest", "creator")).toEqual({
      type: "pg_create_object_relationship",
      args: {
        source: "default",
        table: { schema: "public", name: "Quest" },
        name: "creator",
        using: { manual_configuration: { remote_table: { schema: "public", name: "Creator" }, column_mapping: { creator_id: "id" } } },
      },
    });
    t.expect(rel("pg_create_object_relationship", "Creator", "jago")?.args.using).toEqual({
      manual_configuration: { remote_table: { schema: "public", name: "Member" }, column_mapping: { jago_id: "id" } },
    });
    t.expect(rel("pg_create_object_relationship", "Clip", "authorPlayer")?.args.using).toEqual({
      manual_configuration: { remote_table: { schema: "public", name: "Player" }, column_mapping: { authorPlayer_id: "id" } },
    });
    t.expect(rel("pg_create_array_relationship", "Creator", "members")).toEqual({
      type: "pg_create_array_relationship",
      args: {
        source: "default",
        table: { schema: "public", name: "Creator" },
        name: "members",
        using: { manual_configuration: { remote_table: { schema: "public", name: "Member" }, column_mapping: { id: "creator_id" } } },
      },
    });
    t.expect(rel("pg_create_array_relationship", "Player", "backings")?.args.using).toEqual({
      manual_configuration: { remote_table: { schema: "public", name: "Backing" }, column_mapping: { id: "backer_id" } },
    });

    const relations = model.entities.flatMap((e) => e.columns.filter((c) => c.kind === "relation"));
    const derived = model.entities.flatMap((e) => e.derived);
    t.expect(ops.filter((o) => o.type === "pg_create_object_relationship")).toHaveLength(relations.length);
    t.expect(ops.filter((o) => o.type === "pg_create_array_relationship")).toHaveLength(derived.length);
    // tables are tracked before any relationship points at them
    const lastTrack = ops.map((o) => o.type).lastIndexOf("pg_track_table");
    t.expect(ops.slice(0, lastTrack + 1).every((o) => o.type === "pg_track_table")).toBe(true);
  });

  it("rerun_sends_nothing_when_everything_is_tracked", async (t) => {
    const first = fakeHasura(EMPTY);
    await trackAll(SDL, opts(first.fetch));
    const ops = first.calls[1]!.body.args as Op[];

    // what Hasura would export after the first run
    const tables = model.entities.map((e) => {
      const mine = (type: string) => ops.filter((o) => o.type === type && o.args.table.name === e.name).map((o) => ({ name: o.args.name, using: o.args.using }));
      return {
        table: { schema: "public", name: e.name },
        object_relationships: mine("pg_create_object_relationship"),
        array_relationships: mine("pg_create_array_relationship"),
      };
    });
    const again = fakeHasura({ version: 3, sources: [{ name: "default", kind: "postgres", tables }] });
    t.expect(await trackAll(SDL, opts(again.fetch))).toEqual({ tables: [], relationships: [] });
    t.expect(again.calls.map((c) => c.body.type)).toEqual(["export_metadata"]);
  });

  it("only_adds_what_is_missing", async (t) => {
    const tables = model.entities.map((e) => ({ table: { schema: "public", name: e.name } }));
    tables.push({ table: { schema: "public", name: "SomethingElse" } });
    const { calls, fetch } = fakeHasura({
      version: 3,
      sources: [{ name: "default", kind: "postgres", tables: tables.map((x) => (x.table.name === "Creator" ? { ...x, object_relationships: [{ name: "jago" }] } : x)) }],
    });
    const added = await trackAll(SDL, opts(fetch));

    const ops = calls[1]!.body.args as Op[];
    t.expect(ops.some((o) => o.type === "pg_track_table")).toBe(false);
    t.expect(ops.some((o) => o.args.table.name === "Creator" && o.args.name === "jago")).toBe(false);
    t.expect(added.tables).toEqual([]);
    t.expect(added.relationships).toContain("Creator.members");
    t.expect(added.relationships).toContain("Quest.creator");
    t.expect(added.relationships).not.toContain("Creator.jago");
  });

  it("tracks_extra_tables_like_chain_metadata", async (t) => {
    const { calls, fetch } = fakeHasura(EMPTY);
    const added = await trackAll(SDL, { ...opts(fetch), extraTables: ["chain_metadata"] });
    const ops = calls[1]!.body.args as Op[];
    t.expect(ops.filter((o) => o.type === "pg_track_table").map((o) => o.args.table.name)).toEqual([...model.entities.map((e) => e.name), "chain_metadata"]);
    t.expect(added.tables).toContain("chain_metadata");

    const again = fakeHasura({ version: 3, sources: [{ name: "default", kind: "postgres", tables: [{ table: { schema: "public", name: "chain_metadata" } }] }] });
    const second = await trackAll(SDL, { ...opts(again.fetch), extraTables: ["chain_metadata"] });
    t.expect(second.tables).not.toContain("chain_metadata");
  });

  it("fails_loudly_on_a_metadata_error", async (t) => {
    const { fetch } = fakeHasura(EMPTY, { status: 401, text: `{"error":"invalid x-hasura-admin-secret"}` });
    await t.expect(trackAll(SDL, opts(fetch))).rejects.toThrow(/Hasura metadata export_metadata failed \(401\).*invalid x-hasura-admin-secret/);
  });
});
