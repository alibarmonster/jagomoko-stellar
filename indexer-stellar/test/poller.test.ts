import { readFileSync } from "node:fs";
import { PGlite } from "@electric-sql/pglite";
import type { rpc } from "@stellar/stellar-sdk";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { IndexedEvent, Protocol } from "envio";
import { chainConfig, indexedContracts, loadDeployment } from "../src/deployment.js";
import { ENTITY_NAMES } from "../src/generated/entities.js";
import { logIndexOf } from "../src/rpc/decode.js";
import { buildFilters, runOnce, SKIPPED_CAP, type Dispatch, type RunOptions, type Skipped } from "../src/rpc/poller.js";
import { PgStore } from "../src/store/pg.js";
import type { Tx } from "../src/store/tx.js";
import { ALICE, addr, CONTRACT_IDS, CONTRACTS, deposited, map, rawEvent, str, sym, u32, u64 } from "./support/events.js";

const SDL = readFileSync(new URL("../schema.graphql", import.meta.url), "utf8");

/** stellar-rpc's cursor for "everything up to and including ledger L" (protocol.MaxCursor at L). */
const endOf = (ledger: number) => `${((BigInt(ledger) << 32n) | 0xffff_ffffn).toString().padStart(19, "0")}-4294967295`;

/**
 * getEvents as stellar-rpc does it: start from startLedger or after the cursor, scan at most
 * `scanLimit` ledgers (never past the latest), return up to `limit` events; the cursor is the last
 * event's id when the page is full, else the end of the scanned window. A start before the oldest
 * retained ledger is an error.
 */
class FakeRpc {
  events: rpc.Api.EventResponse[] = [];
  latestLedger = 1_000;
  oldestLedger = 1;
  scanLimit = 10_000;
  /** hand each page out in reverse order, to check the worker sorts by id itself */
  reversePages = false;
  /** runs before each getEvents, to move retention under the worker's feet */
  beforeGetEvents?: () => void;
  readonly calls: rpc.Api.GetEventsRequest[] = [];
  healthCalls = 0;

  async getHealth() {
    this.healthCalls++;
    return { status: "healthy" as const, latestLedger: this.latestLedger, oldestLedger: this.oldestLedger, ledgerRetentionWindow: 120_960 };
  }

  async getEvents(req: rpc.Api.GetEventsRequest) {
    this.calls.push(req);
    this.beforeGetEvents?.();
    const start = req.cursor !== undefined ? Number(BigInt(req.cursor.split("-")[0]!) >> 32n) : req.startLedger;
    if (start < this.oldestLedger || start > this.latestLedger) {
      throw new Error(`startLedger must be between the oldest ledger: ${this.oldestLedger} and the latest ledger: ${this.latestLedger} for this rpc instance.`);
    }
    const end = Math.min(start + this.scanLimit, this.latestLedger + 1);
    const ids = new Set(req.filters.flatMap((f) => f.contractIds ?? []));
    const limit = req.limit ?? 100;
    const page = this.events
      .filter((e) => e.ledger >= start && e.ledger < end && (req.cursor === undefined || e.id > req.cursor) && ids.has(e.contractId!.contractId()))
      .sort((a, b) => (a.id < b.id ? -1 : 1))
      .slice(0, limit);
    const cursor = page.length === limit ? page.at(-1)!.id : endOf(end - 1);
    return {
      events: this.reversePages ? [...page].reverse() : page,
      cursor,
      latestLedger: this.latestLedger,
      oldestLedger: this.oldestLedger,
      latestLedgerCloseTime: "",
      oldestLedgerCloseTime: "",
    };
  }
}

const protocol = (quests: number): Protocol => ({ id: "global", creators: 0, players: 0, totalVolume: 0n, totalTreasury: 0n, quests, battles: 0 });

/** A dispatcher that records every event and bumps Protocol.quests, so writes can be checked. */
function recorder(failOn?: (e: IndexedEvent) => boolean) {
  const seen: IndexedEvent[] = [];
  const dispatch: Dispatch = async (tx: Tx, event) => {
    seen.push(event);
    const p = (await tx.get("Protocol", "global")) as Protocol | undefined;
    tx.set("Protocol", protocol((p?.quests ?? 0) + 1));
    if (failOn?.(event)) throw new Error(`handler failed on ${event.block.number}`);
    return true;
  };
  return { seen, dispatch };
}

let pg: PGlite;
let store: PgStore;
let fake: FakeRpc;
const log = { info: vi.fn(), warn: vi.fn() };

beforeAll(async () => {
  pg = new PGlite();
  store = new PgStore(pg, SDL);
  await store.migrate();
});

beforeEach(async () => {
  await pg.exec(`truncate ${ENTITY_NAMES.map((n) => `"${n}"`).join(", ")}, _cursor, chain_metadata, _meta`);
  fake = new FakeRpc();
  log.info.mockReset();
  log.warn.mockReset();
});

afterAll(async () => {
  await pg.close();
});

const opts = (patch: Partial<RunOptions> = {}): RunOptions => ({
  rpc: fake,
  store,
  contracts: CONTRACTS,
  startLedger: 100,
  log,
  dispatch: recorder().dispatch,
  ...patch,
});

const quests = async () => Number((await pg.query<{ quests: number }>(`select quests from "Protocol" where id = 'global'`)).rows[0]?.quests ?? 0);
const chainMetadata = async () => (await pg.query<Record<string, number>>(`select chain_id, start_block, block_height, latest_processed_block from chain_metadata`)).rows;

describe("runOnce", () => {
  it("processes_in_id_order", async () => {
    fake.events = [
      deposited(300, { tx: 2, index: 1 }),
      deposited(200, { tx: 9 }),
      deposited(300, { tx: 2, index: 0 }),
      deposited(300, { tx: 1, index: 5 }),
      deposited(150),
    ];
    fake.reversePages = true;
    const r = recorder();
    const out = await runOnce(opts({ dispatch: r.dispatch }));
    expect(out.processed).toBe(5);
    const byId = [...fake.events].sort((a, b) => (a.id < b.id ? -1 : 1));
    expect(r.seen.map((e) => `${e.block.number}-${e.logIndex}`)).toEqual(byId.map((e) => `${e.ledger}-${logIndexOf(e.id)}`));
    expect(r.seen.map((e) => e.block.number)).toEqual([150, 200, 300, 300, 300]);
    expect(r.seen[0]).toMatchObject({ contract: "SplitVault", event: "Deposited", srcAddress: CONTRACT_IDS.SplitVault, chainId: 0 });
  });

  it("cursor_committed_with_page", async () => {
    fake.events = [deposited(150), deposited(160), deposited(170)];
    const first = await runOnce(opts({ limit: 2, maxPages: 1 }));
    // one full page: the cursor is the last event, and only ledgers before it are complete
    expect(first).toEqual({ processed: 2, cursor: fake.events[1]!.id });
    expect(await store.cursor()).toEqual({ ledger: 159, pagingToken: fake.events[1]!.id });
    expect(await quests()).toBe(2);
    expect(fake.calls[0]).toMatchObject({ startLedger: 100, limit: 2 });

    const second = await runOnce(opts({ limit: 2 }));
    expect(fake.calls[1]).toEqual({ filters: buildFilters(Object.keys(CONTRACTS)), cursor: fake.events[1]!.id, limit: 2 });
    expect(second).toEqual({ processed: 1, cursor: endOf(1_000) });
    expect(await store.cursor()).toEqual({ ledger: 1_000, pagingToken: endOf(1_000) });
    expect(await quests()).toBe(3);
    expect(await chainMetadata()).toEqual([{ chain_id: 0, start_block: 100, block_height: 1_000, latest_processed_block: 1_000 }]);
  });

  it("handler_error_rolls_back_page", async () => {
    fake.events = [deposited(150), deposited(160), deposited(170), deposited(180)];
    const failing = recorder((e) => e.block.number === 180);
    await expect(runOnce(opts({ limit: 2, dispatch: failing.dispatch }))).rejects.toThrow("handler failed on 180");
    // page one (150, 160) is committed; page two (170, 180) left nothing behind, cursor included
    expect(await store.cursor()).toEqual({ ledger: 159, pagingToken: fake.events[1]!.id });
    expect(await quests()).toBe(2);
    expect((await chainMetadata())[0]?.latest_processed_block).toBe(159);

    // the next run retries the same page instead of skipping it
    const fixed = recorder();
    await runOnce(opts({ limit: 2, dispatch: fixed.dispatch }));
    expect(fixed.seen.map((e) => e.block.number)).toEqual([170, 180]);
    expect(await quests()).toBe(4);
  });

  it("gap_logged_when_cursor_older_than_oldestLedger", async () => {
    await commitCursor(100, endOf(100));
    fake.oldestLedger = 500;
    fake.events = [deposited(300), deposited(600)];
    const r = recorder();
    await runOnce(opts({ dispatch: r.dispatch }));
    expect(log.warn).toHaveBeenCalledWith("INDEXER GAP: ledgers 101..499 are outside RPC retention");
    expect(await store.getMeta("gap")).toEqual({ from: 101, to: 499 });
    expect(fake.calls[0]).toMatchObject({ startLedger: 500 });
    expect(r.seen.map((e) => e.block.number)).toEqual([600]);
    expect((await store.cursor())?.ledger).toBe(1_000);
  });

  it("gap_logged_when_start_ledger_older_than_oldestLedger", async () => {
    fake.oldestLedger = 500;
    await runOnce(opts({ startLedger: 10 }));
    expect(log.warn).toHaveBeenCalledWith("INDEXER GAP: ledgers 10..499 are outside RPC retention");
    expect(await store.getMeta("gap")).toEqual({ from: 10, to: 499 });
  });

  it("no_gap_when_resume_point_is_retained", async () => {
    await commitCursor(499, endOf(499));
    fake.oldestLedger = 500;
    await runOnce(opts());
    expect(log.warn).not.toHaveBeenCalled();
    expect(await store.getMeta("gap")).toBeUndefined();
    // the cursor's own ledger has left retention, so it restarts at the next ledger instead
    expect(fake.calls[0]).toMatchObject({ startLedger: 500 });
  });

  it("resumes_after_stored_cursor", async () => {
    await commitCursor(700, endOf(700));
    fake.events = [deposited(650), deposited(701)];
    const r = recorder();
    await runOnce(opts({ dispatch: r.dispatch }));
    expect(fake.calls[0]).toEqual({ filters: buildFilters(Object.keys(CONTRACTS)), cursor: endOf(700), limit: 1_000 });
    expect(r.seen.map((e) => e.block.number)).toEqual([701]);
  });

  it("gap_when_getEvents_says_start_is_before_oldest", async () => {
    // retention moves on between getHealth and getEvents
    await commitCursor(399, endOf(399));
    fake.oldestLedger = 400;
    fake.beforeGetEvents = () => (fake.oldestLedger = 450);
    fake.events = [deposited(420), deposited(460)];
    const r = recorder();
    await runOnce(opts({ dispatch: r.dispatch }));
    expect(log.warn).toHaveBeenCalledWith("INDEXER GAP: ledgers 400..449 are outside RPC retention");
    expect(await store.getMeta("gap")).toEqual({ from: 400, to: 449 });
    expect(r.seen.map((e) => e.block.number)).toEqual([460]);
  });

  it("gaps_merge_into_one_range", async () => {
    await store.setMeta("gap", { from: 10, to: 99 });
    await commitCursor(200, endOf(200));
    fake.oldestLedger = 300;
    await runOnce(opts());
    expect(await store.getMeta("gap")).toEqual({ from: 10, to: 299 });
  });

  it("empty_response_advances_cursor", async () => {
    const out = await runOnce(opts());
    expect(out).toEqual({ processed: 0, cursor: endOf(1_000) });
    expect(await store.cursor()).toEqual({ ledger: 1_000, pagingToken: endOf(1_000) });
    fake.latestLedger = 1_010;
    fake.events = [deposited(1_005)];
    const next = await runOnce(opts());
    expect(fake.calls.at(-1)).toMatchObject({ cursor: endOf(1_000) });
    expect(next.processed).toBe(1);
  });

  it("follows_pages_until_caught_up", async () => {
    fake.scanLimit = 100; // the RPC scans a bounded window per request
    fake.events = [deposited(120), deposited(350), deposited(351), deposited(352), deposited(990)];
    const r = recorder();
    const out = await runOnce(opts({ limit: 2, dispatch: r.dispatch }));
    expect(r.seen.map((e) => e.block.number)).toEqual([120, 350, 351, 352, 990]);
    expect(out.processed).toBe(5);
    expect(await store.cursor()).toEqual({ ledger: 1_000, pagingToken: endOf(1_000) });
  });

  it("skips_events_without_handler_and_unknown_topics", async () => {
    fake.events = [
      rawEvent({ contract: CONTRACT_IDS.SplitVault, ledger: 150, topics: [sym("strategy_set"), u64(1)], data: map({}) }),
      rawEvent({ contract: CONTRACT_IDS.SplitVault, ledger: 151, topics: [sym("brand_new"), u64(1)], data: map({}) }),
      deposited(152),
    ];
    const calls: string[] = [];
    const out = await runOnce(opts({ dispatch: async (_tx, e) => (calls.push(e.event), e.event === "Deposited") }));
    expect(calls).toEqual(["StrategySet", "Deposited"]);
    expect(out.processed).toBe(1);
    expect(log.warn).toHaveBeenCalledOnce();
  });

  it("requests_only_listed_contracts_in_chunked_filters", async () => {
    await runOnce(opts());
    const req = fake.calls[0]!;
    expect(req.limit).toBe(1_000);
    expect(req.filters).toEqual([
      { type: "contract", contractIds: Object.keys(CONTRACTS).slice(0, 5) },
      { type: "contract", contractIds: Object.keys(CONTRACTS).slice(5) },
    ]);
  });
});

/** CreatorRegistry `CreatorRegistered`: topics (creator_id, owner). */
const creatorRegistered = (ledger: number, creatorId: bigint) =>
  rawEvent({
    contract: CONTRACT_IDS.CreatorRegistry,
    ledger,
    topics: [sym("creator_registered"), u64(creatorId), addr(ALICE)],
    data: map({ handle: str(`guild${creatorId}`), creator_bps: u32(8_000), treasury_bps: u32(1_500), community_bps: u32(500) }),
  });

const creatorBalance = async (id: string) =>
  (await pg.query<{ creatorBalance: string }>(`select "creatorBalance" from "Creator" where id = $1`, [id])).rows[0]?.creatorBalance;

describe("runOnce after a gap", () => {
  it("event_needing_an_entity_from_the_gap_is_skipped_and_recorded", async () => {
    await commitCursor(100, endOf(100));
    fake.oldestLedger = 500;
    const lostDeposit = deposited(600, { creatorId: 7n });
    fake.events = [creatorRegistered(300, 7n), lostDeposit, creatorRegistered(610, 8n), deposited(620, { creatorId: 8n })];
    // the real handlers: Deposited reads its Creator with getOrThrow
    const out = await runOnce(opts({ dispatch: undefined }));
    const message = "Entity 'Creator' with ID '7' is expected to exist.";
    expect(log.warn).toHaveBeenCalledWith(`INDEXER SKIP: SplitVault.Deposited ${lostDeposit.id}: ${message}`);
    expect(await store.getMeta("skipped")).toEqual({
      count: 1,
      events: [{ id: lostDeposit.id, contract: "SplitVault", event: "Deposited", error: message }],
    } satisfies Skipped);
    // the rest of the page is applied and the cursor moves on
    expect(out.processed).toBe(2);
    expect(await creatorBalance("8")).toBe("4000000");
    expect(await creatorBalance("7")).toBeUndefined();
    expect((await store.cursor())?.ledger).toBe(1_000);
  });

  it("a_skipped_event_leaves_none_of_its_writes", async () => {
    await store.setMeta("gap", { from: 10, to: 99 });
    fake.events = [deposited(150), deposited(160), deposited(170)];
    // writes (bumps Protocol.quests) and then throws on ledger 160
    const failing = recorder((e) => e.block.number === 160);
    const out = await runOnce(opts({ dispatch: failing.dispatch }));
    expect(failing.seen.map((e) => e.block.number)).toEqual([150, 160, 170]);
    expect(out.processed).toBe(2);
    expect(await quests()).toBe(2);
    expect(await store.getMeta("skipped")).toEqual({
      count: 1,
      events: [{ id: fake.events[1]!.id, contract: "SplitVault", event: "Deposited", error: "handler failed on 160" }],
    });
  });

  it("skips_accumulate_in_a_bounded_list_with_a_count", async () => {
    await store.setMeta("gap", { from: 10, to: 99 });
    fake.events = Array.from({ length: SKIPPED_CAP + 5 }, (_, i) => deposited(150 + i));
    await runOnce(opts({ dispatch: recorder(() => true).dispatch }));
    fake.latestLedger = 2_000;
    fake.events.push(deposited(1_500));
    await runOnce(opts({ dispatch: recorder(() => true).dispatch }));
    const skipped = (await store.getMeta("skipped")) as Skipped;
    expect(skipped.count).toBe(SKIPPED_CAP + 6);
    expect(skipped.events).toHaveLength(SKIPPED_CAP);
    // the most recent ones are kept
    expect(skipped.events.at(-1)!.id).toBe(fake.events.at(-1)!.id);
    expect(skipped.events[0]!.id).toBe(fake.events[6]!.id);
  });

  it("without_a_gap_a_failing_handler_still_rejects_the_page", async () => {
    fake.events = [creatorRegistered(150, 8n), deposited(160, { creatorId: 7n })];
    await expect(runOnce(opts({ dispatch: undefined }))).rejects.toThrow("Entity 'Creator' with ID '7' is expected to exist.");
    expect(await store.cursor()).toBeUndefined();
    expect(await creatorBalance("8")).toBeUndefined();
    expect(await store.getMeta("skipped")).toBeUndefined();
    expect(log.warn).not.toHaveBeenCalled();
  });
});

describe("buildFilters", () => {
  it("chunks_ids_five_per_filter_and_caps_at_five_filters", () => {
    const ids = Array.from({ length: 12 }, (_, i) => `C${i}`);
    expect(buildFilters(ids).map((f) => f.contractIds)).toEqual([ids.slice(0, 5), ids.slice(5, 10), ids.slice(10)]);
    expect(buildFilters(Array.from({ length: 25 }, (_, i) => `C${i}`))).toHaveLength(5);
    expect(() => buildFilters(Array.from({ length: 26 }, (_, i) => `C${i}`))).toThrow(/25/);
    expect(() => buildFilters([])).toThrow();
  });
});

describe("deployment", () => {
  it("indexes_only_jagomoko_contracts", () => {
    const d = loadDeployment();
    const byId = indexedContracts(d);
    expect(Object.values(byId).sort()).toEqual(
      ["ClipBoard", "CommunityTreasury", "CreatorRegistry", "Character", "Jury", "PredictionBattle", "QuestEscrow", "SplitVault"].sort(),
    );
    for (const name of ["MockUSDC", "XLM", "Reflector", "PracticeFaucet", "PoolVault", "MockYieldVault", "MockLstLeg"]) {
      expect(byId[d.contracts[name]!]).toBeUndefined();
    }
    expect(chainConfig(d).QuestEscrow).toEqual({ addresses: [d.contracts.QuestEscrow] });
    expect(() => indexedContracts({ ...d, contracts: { Jury: d.contracts.Jury! } })).toThrow(/CreatorRegistry/);
  });

  it("deployment_json_in_sync_with_contracts_stellar", () => {
    const source = JSON.parse(readFileSync(new URL("../../contracts-stellar/deployments/testnet.json", import.meta.url), "utf8"));
    const d = loadDeployment();
    expect(d).toEqual({ network: source.network, startLedger: source.startLedger, contracts: source.contracts });
  });
});

async function commitCursor(ledger: number, pagingToken: string) {
  const tx = await store.begin();
  tx.setCursor({ ledger, pagingToken });
  await tx.commit();
}
