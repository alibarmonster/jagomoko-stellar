import { readFileSync } from "node:fs";
import { PGlite } from "@electric-sql/pglite";
import { afterAll, beforeAll, beforeEach, describe, it } from "vitest";
import { makeContext, type Creator, type JuryCase } from "envio";
import { ENTITY_NAMES } from "../src/generated/entities.js";
import { MemoryStore } from "../src/store/memory.js";
import { PgStore } from "../src/store/pg.js";
import type { Store } from "../src/store/tx.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");

const creator = (id: string, patch: Partial<Creator> = {}): Creator => ({
  id,
  owner: "GOWNER",
  handle: "neon",
  handleKey: "neon",
  handleSanitized: false,
  creatorBps: 8000,
  treasuryBps: 1500,
  communityBps: 500,
  pendingCreatorBps: undefined,
  pendingTreasuryBps: undefined,
  pendingCommunityBps: undefined,
  pendingEffectiveAt: undefined,
  creatorBalance: 0n,
  treasuryBalance: 0n,
  treasuryShares: 0n,
  treasuryInvestedCost: 0n,
  treasuryYieldRealized: -5n,
  treasuryTargetBps: 0,
  communityBalance: 0n,
  creatorBalanceXlm: 0n,
  treasuryBalanceXlm: 0n,
  communityBalanceXlm: 0n,
  totalReceived: 123_456_789_012_345_678_901_234_567_890n, // beyond 2^64: numeric keeps it exact
  tipCount: 0,
  createdAt: 1_700_000_000n,
  memberCount: 0,
  jago_id: undefined,
  jagoXp: 0n,
  ...patch,
});

let pg: PGlite;
let store: PgStore;

// one in-process Postgres for the file (starting one takes about a second), emptied before each test
beforeAll(async () => {
  pg = new PGlite();
  store = new PgStore(pg, SDL);
  await store.migrate();
});

beforeEach(async () => {
  await pg.exec(`truncate ${ENTITY_NAMES.map((n) => `"${n}"`).join(", ")}, _cursor, _meta`);
});

afterAll(async () => {
  await pg.close();
});

describe("PgStore", () => {
  it("set_then_get_within_tx", async (t) => {
    const tx = await store.begin();
    const row = creator("1");
    tx.set("Creator", row);
    t.expect(await tx.get("Creator", "1")).toEqual(row);

    // buffered: nothing reaches Postgres before commit
    const other = await store.begin();
    t.expect(await other.get("Creator", "1")).toBeUndefined();
    await other.rollback();

    await tx.commit();
    const after = await store.begin();
    const read = await after.get("Creator", "1");
    t.expect(read).toEqual(row);
    t.expect(typeof read?.totalReceived).toBe("bigint");
    t.expect(typeof read?.creatorBps).toBe("number");
    t.expect(read?.jago_id).toBeUndefined();
  });

  it("rollback_discards", async (t) => {
    const tx = await store.begin();
    tx.set("Creator", creator("1"));
    tx.setCursor({ ledger: 10, pagingToken: "10-1" });
    await tx.rollback();
    await t.expect(tx.get("Creator", "1")).rejects.toThrow(/finished/);

    const next = await store.begin();
    t.expect(await next.get("Creator", "1")).toBeUndefined();
    t.expect(await store.cursor()).toBeUndefined();
  });

  it("getOrThrow_missing_throws", async (t) => {
    const tx = await store.begin();
    const context = makeContext(tx);
    await t.expect(context.Creator.getOrThrow("404")).rejects.toThrow("Entity 'Creator' with ID '404' is expected to exist.");
    await t.expect(context.Creator.getOrThrow("404", "no such creator")).rejects.toThrow("no such creator");
    context.Creator.set(creator("1"));
    t.expect((await context.Creator.getOrThrow("1")).handle).toBe("neon");
  });

  it("updates_and_deletes_apply_on_commit", async (t) => {
    const first = await store.begin();
    first.set("Creator", creator("1"));
    first.set("Creator", creator("2"));
    await first.commit();

    const second = await store.begin();
    const c1 = await second.get("Creator", "1");
    second.set("Creator", { ...c1!, tipCount: 3, pendingEffectiveAt: 99n });
    second.delete("Creator", "2");
    t.expect(await second.get("Creator", "2")).toBeUndefined();
    await second.commit();

    const third = await store.begin();
    t.expect(await third.get("Creator", "1")).toMatchObject({ tipCount: 3, pendingEffectiveAt: 99n });
    t.expect(await third.get("Creator", "2")).toBeUndefined();
  });

  it("lists_roundtrip_as_jsonb", async (t) => {
    const row: JuryCase = {
      id: "7",
      marketType: "Quest",
      marketId: "1",
      creator_id: "1",
      jurors: ["GA", "GB", "GC"],
      deadline: 1n,
      yesVotes: 0,
      noVotes: 0,
      resolved: false,
      verdict: "None",
      openedAt: 1n,
    };
    const tx = await store.begin();
    tx.set("JuryCase", row);
    await tx.commit();
    t.expect(await (await store.begin()).get("JuryCase", "7")).toEqual(row);
  });

  it("cursor_commits_with_the_writes", async (t) => {
    const tx = await store.begin();
    tx.set("Creator", creator("1"));
    tx.setCursor({ ledger: 42, pagingToken: "0000042-0001" });
    await tx.commit();
    t.expect(await store.cursor()).toEqual({ ledger: 42, pagingToken: "0000042-0001" });

    const next = await store.begin();
    next.setCursor({ ledger: 43, pagingToken: "0000043-0001" });
    await next.commit();
    t.expect(await store.cursor()).toEqual({ ledger: 43, pagingToken: "0000043-0001" });
  });

  it("a_failed_commit_writes_nothing", async (t) => {
    const tx = await store.begin();
    tx.set("Protocol", { id: "global", creators: 1, players: 0, totalVolume: 0n, totalTreasury: 0n, quests: 0, battles: 0 });
    tx.set("Creator", { ...creator("1"), handle: undefined as unknown as string }); // NOT NULL violation
    tx.setCursor({ ledger: 5, pagingToken: "5" });
    await t.expect(tx.commit()).rejects.toThrow(/null/);

    const next = await store.begin();
    t.expect(await next.get("Protocol", "global")).toBeUndefined();
    t.expect(await store.cursor()).toBeUndefined();
  });

  it("unknown_fields_are_rejected", async (t) => {
    const tx = await store.begin();
    t.expect(() => tx.set("Creator", { ...creator("1"), nickname: "x" } as Creator)).toThrow("Creator has no field nickname");
    t.expect(() => tx.set("Nope", { id: "1" })).toThrow("Unknown entity Nope");
  });

  it("migrate_is_idempotent", async (t) => {
    const tx = await store.begin();
    tx.set("Creator", creator("1"));
    await tx.commit();
    await store.migrate();
    t.expect(await (await store.begin()).get("Creator", "1")).toBeDefined();
  });
});

// the poller's per-event savepoints (src/rpc/poller.ts), the same on both stores
describe.each([
  ["PgStore", () => store as Store],
  ["MemoryStore", () => new MemoryStore() as Store],
])("savepoints on %s", (_name, make) => {
  it("rollbackTo_drops_only_the_writes_after_the_savepoint", async (t) => {
    const s = make();
    const tx = await s.begin();
    tx.set("Creator", creator("1"));
    tx.setMeta("skipped", { count: 0, events: [] });
    const mark = tx.savepoint();
    tx.set("Creator", creator("1", { tipCount: 9 }));
    tx.set("Creator", creator("2"));
    tx.delete("Creator", "1");
    tx.setCursor({ ledger: 7, pagingToken: "7-1" });
    tx.setMeta("skipped", { count: 1, events: [] });
    tx.rollbackTo(mark);
    t.expect(await tx.get("Creator", "1")).toEqual(creator("1"));
    t.expect(await tx.get("Creator", "2")).toBeUndefined();
    // the batch carries on after the rollback
    tx.set("Creator", creator("3"));
    await tx.commit();

    const after = await s.begin();
    t.expect(await after.get("Creator", "1")).toEqual(creator("1"));
    t.expect(await after.get("Creator", "2")).toBeUndefined();
    t.expect(await after.get("Creator", "3")).toEqual(creator("3"));
    if (s instanceof PgStore) {
      t.expect(await s.cursor()).toBeUndefined();
      t.expect(await s.getMeta("skipped")).toEqual({ count: 0, events: [] });
    } else {
      t.expect((s as MemoryStore).getMeta("skipped")).toEqual({ count: 0, events: [] });
    }
  });

  it("meta_set_in_a_rolled_back_tx_is_not_saved", async (t) => {
    const s = make();
    const tx = await s.begin();
    tx.setMeta("skipped", { count: 1, events: [] });
    await tx.rollback();
    const meta = s instanceof PgStore ? await s.getMeta("skipped") : (s as MemoryStore).getMeta("skipped");
    t.expect(meta).toBeUndefined();
  });
});
