import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PGlite } from "@electric-sql/pglite";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import type { Creator, JuryCase } from "envio";
import { ENTITY_NAMES } from "../src/generated/entities.js";
import { exportSnapshot, loadSnapshotIfEmpty } from "../src/snapshot.js";
import { PgStore, WORKER_TABLES } from "../src/store/pg.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");
const TABLES = [...ENTITY_NAMES, ...WORKER_TABLES];

const TRICKY = `it's a "test"\nline two\\with backslash\ttab, 'quotes'; -- not a comment\r\nemoji 🗡️ and ünïcode, a $s0$ dollar tag $$`;

const creator = (id: string, patch: Partial<Creator> = {}): Creator => ({
  id,
  owner: "GOWNER",
  handle: TRICKY,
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
  treasuryYieldRealized: -123_456_789_012_345_678_901_234_567_890n,
  treasuryTargetBps: 0,
  communityBalance: 0n,
  creatorBalanceXlm: 0n,
  treasuryBalanceXlm: 0n,
  communityBalanceXlm: 0n,
  totalReceived: 2n ** 127n - 1n,
  tipCount: 3,
  createdAt: 1_700_000_000n,
  memberCount: 0,
  jago_id: undefined,
  jagoXp: 0n,
  ...patch,
});

const juryCase: JuryCase = {
  id: "1",
  marketType: "Quest",
  marketId: "4",
  creator_id: "1",
  jurors: ["GA", `G"B'\n`, "GC"],
  deadline: 99n,
  yesVotes: 1,
  noVotes: 0,
  resolved: true,
  verdict: "Yes",
  openedAt: 5n,
};

let dir: string;
let source: PGlite;
let sourceStore: PgStore;

/** A fresh, migrated database. */
async function freshDb() {
  const db = new PGlite();
  const store = new PgStore(db, SDL);
  await store.migrate();
  return { db, store };
}

/** Every table's rows as JSON text, for an exact comparison. */
async function dump(db: PGlite) {
  const out: Record<string, string[]> = {};
  for (const t of TABLES) {
    const { rows } = await db.query<{ j: string }>(`select to_jsonb(t)::text as j from "${t}" t order by 1`);
    out[t] = rows.map((r) => r.j);
  }
  return out;
}

beforeAll(async () => {
  dir = mkdtempSync(join(tmpdir(), "snapshot-test-"));
  ({ db: source, store: sourceStore } = await freshDb());
  const tx = await sourceStore.begin();
  tx.set("Creator", creator("1", { pendingCreatorBps: 7000, jago_id: "1-G" }));
  tx.set("Creator", creator("2", { handle: "plain" }));
  tx.set("JuryCase", juryCase);
  tx.setCursor({ ledger: 6_318_600, pagingToken: "0027138164237647871-4294967295" });
  await tx.commit();
  await sourceStore.setChainHead({ startBlock: 6_318_512, blockHeight: 6_400_000 });
  await sourceStore.setMeta("gap", { from: 10, to: 99 });
});

afterAll(async () => {
  await source.close();
  rmSync(dir, { recursive: true, force: true });
});

describe("snapshot", () => {
  it("export_then_load_roundtrip", async () => {
    const path = join(dir, "nested", "snapshot.sql.gz");
    const out = await exportSnapshot(source, SDL, path);
    expect(out.rows).toBe(3 + 3); // 3 entities + cursor, chain_metadata, gap
    expect([...readFileSync(path).subarray(0, 2)]).toEqual([0x1f, 0x8b]); // gzip

    const target = await freshDb();
    expect(await loadSnapshotIfEmpty(target.db, SDL, path)).toBe(true);
    expect(await dump(target.db)).toEqual(await dump(source));

    // and the store reads the same values back (numeric → bigint, NULL → undefined, jsonb list)
    const tx = await target.store.begin();
    expect(await tx.get("Creator", "1")).toEqual(creator("1", { pendingCreatorBps: 7000, jago_id: "1-G" }));
    expect(await tx.get("JuryCase", "1")).toEqual(juryCase);
    await tx.rollback();
    expect(await target.store.cursor()).toEqual({ ledger: 6_318_600, pagingToken: "0027138164237647871-4294967295" });
    expect(await target.store.getMeta("gap")).toEqual({ from: 10, to: 99 });
    await target.db.close();
  });

  it("load_only_when_empty", async () => {
    const path = join(dir, "snapshot.sql.gz");
    await exportSnapshot(source, SDL, path);

    // a missing file is not an error: there is just nothing to load
    const empty = await freshDb();
    expect(await loadSnapshotIfEmpty(empty.db, SDL, join(dir, "missing.sql.gz"))).toBe(false);

    // an entity row means the worker has indexed before: keep its data
    const used = await freshDb();
    const tx = await used.store.begin();
    tx.set("Creator", creator("9", { handle: "mine" }));
    await tx.commit();
    expect(await loadSnapshotIfEmpty(used.db, SDL, path)).toBe(false);
    expect((await used.db.query(`select id from "Creator"`)).rows).toEqual([{ id: "9" }]);

    // so does a cursor alone (it indexed a stretch without events)
    const cursorOnly = await freshDb();
    const ctx = await cursorOnly.store.begin();
    ctx.setCursor({ ledger: 5, pagingToken: "x" });
    await ctx.commit();
    expect(await loadSnapshotIfEmpty(cursorOnly.db, SDL, path)).toBe(false);
    expect(await cursorOnly.store.cursor()).toEqual({ ledger: 5, pagingToken: "x" });

    // an empty database loads it, replacing chain head rows written before the load
    await empty.store.setChainHead({ startBlock: 1, blockHeight: 2 });
    expect(await loadSnapshotIfEmpty(empty.db, SDL, path)).toBe(true);
    expect(await dump(empty.db)).toEqual(await dump(source));
    // loading twice is a no-op
    expect(await loadSnapshotIfEmpty(empty.db, SDL, path)).toBe(false);
    for (const p of [empty, used, cursorOnly]) await p.db.close();
  });

  it("a_failed_load_writes_nothing", async () => {
    const path = join(dir, "snapshot.sql.gz");
    await exportSnapshot(source, SDL, path);
    const target = await freshDb();
    await target.db.exec(`alter table "JuryCase" add constraint no_cases check (false)`);
    await expect(loadSnapshotIfEmpty(target.db, SDL, path)).rejects.toThrow();
    expect((await target.db.query(`select count(*)::int as n from "Creator"`)).rows).toEqual([{ n: 0 }]);
    expect(await target.store.cursor()).toBeUndefined();
    await target.db.close();
  });
});
