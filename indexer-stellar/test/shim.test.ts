import { StrKey } from "@stellar/stellar-sdk";
import { describe, it } from "vitest";
import {
  createTestIndexer,
  indexer,
  processEvent,
  registry,
  TestHelpers,
  type Activity,
  type Address,
  type EvmEvent,
  type EvmOnEventContext,
  type Protocol,
  type Quest,
} from "envio";
import { MemoryStore } from "../src/store/memory.js";

// the same type lookups indexer/src/lib/domain.ts makes
type Ctx = EvmOnEventContext;
const kind: Activity["kind"] = "QuestBacked";
const status: Quest["status"] = "Succeeded";
const [alice, bob] = TestHelpers.Addresses.mockAddresses;

const FIELDS = { block: ["timestamp"], transaction: ["hash"] } as const;
const seen: EvmEvent[] = [];

async function bump(context: Ctx, by: number) {
  const p = await context.Protocol.getOrCreate({ id: "global", creators: 0, players: 0, totalVolume: 0n, totalTreasury: 0n, quests: 0, battles: 0 });
  context.Protocol.set({ ...p, players: p.players + by });
}

indexer.onEvent({ contract: "Demo", event: "Joined", fields: FIELDS }, async ({ event, context }) => {
  seen.push(event);
  await bump(context, 1);
  context.Activity.set({
    id: `${event.block.number}-${event.logIndex}`,
    creator_id: undefined,
    actor: event.params.player,
    kind,
    amount: event.params.amount,
    refId: "",
    text: status,
    anonymous: false,
    via: undefined,
    timestamp: BigInt(event.block.timestamp),
    txHash: event.transaction.hash,
  });
});

indexer.onEvent({ contract: "Demo", event: "Left" }, async ({ event, context }) => {
  seen.push(event);
  await bump(context, -1);
  context.Activity.deleteUnsafe(event.params.activityId);
});

indexer.onEvent({ contract: "Demo", event: "Broken" }, async ({ context }) => {
  await bump(context, 100);
  throw new Error("handler blew up");
});

// rows that Postgres would refuse: a misspelled field, and a non-null field left out
indexer.onEvent({ contract: "Demo", event: "Typo" }, async ({ context }) => {
  await bump(context, 1);
  context.Protocol.set({ id: "other", creators: 0, players: 0, totalVolume: 0n, totalTreasury: 0n, quests: 0, battles: 0, totalVolumn: 1n } as Protocol);
});

indexer.onEvent({ contract: "Demo", event: "Incomplete" }, async ({ context }) => {
  await bump(context, 1);
  context.Protocol.set({ id: "other", creators: 0, players: 0, totalVolume: 0n, totalTreasury: undefined, quests: 0, battles: 0 } as unknown as Protocol);
});

const joined = (player: Address, amount: bigint, number: number) =>
  ({ contract: "Demo", event: "Joined", block: { number, timestamp: 1_000 + number }, params: { player, amount } }) as const;

describe("envio shim", () => {
  it("dispatches_simulated_events_to_registered_handlers", async (t) => {
    const ti = createTestIndexer();
    await ti.process({ chains: { 0: { simulate: [joined(alice, 5n, 7), joined(bob, 6n, 8)] } } });

    t.expect(await ti.Protocol.getOrThrow("global")).toMatchObject({ players: 2 });
    const activities = await ti.Activity.getAll();
    t.expect(activities.map((a) => [a.id, a.actor, a.amount, a.kind, a.text, a.timestamp])).toEqual([
      ["7-0", alice, 5n, "QuestBacked", "Succeeded", 1_007n],
      ["8-1", bob, 6n, "QuestBacked", "Succeeded", 1_008n],
    ]);

    // state carries over to the next process call; deleteUnsafe removes rows
    await ti.process({ chains: { 0: { simulate: [{ contract: "Demo", event: "Left", params: { activityId: "7-0" } }] } } });
    t.expect((await ti.Protocol.getOrThrow("global")).players).toBe(1);
    t.expect(await ti.Activity.get("7-0")).toBeUndefined();
    await t.expect(ti.Activity.getOrThrow("7-0")).rejects.toThrow("Entity 'Activity' with ID '7-0' is expected to exist.");
  });

  it("fills_event_defaults", async (t) => {
    seen.length = 0;
    const ti = createTestIndexer();
    indexer.chains[0] = { Demo: { addresses: ["CDEMO"] } };
    await ti.process({
      chains: {
        0: { simulate: [joined(alice, 1n, 5), joined(bob, 1n, 5), joined(alice, 1n, 6), { contract: "Demo", event: "Left", params: { activityId: "x" } }] },
        31337: { simulate: [{ ...joined(bob, 1n, 9), logIndex: 40, transaction: { hash: "abc" } }] },
      },
    });
    delete indexer.chains[0];

    t.expect(seen.map((e) => e.logIndex)).toEqual([0, 1, 2, 3, 40]);
    t.expect(seen.map((e) => e.chainId)).toEqual([0, 0, 0, 0, 31337]);
    const [a, b, c, left, other] = seen as [EvmEvent, EvmEvent, EvmEvent, EvmEvent, EvmEvent];
    // one block = one transaction, as in Envio's simulator
    t.expect(a.transaction.hash).toBe(b.transaction.hash);
    t.expect(a.transaction.hash).not.toBe(c.transaction.hash);
    t.expect(a.transaction.hash).toMatch(/^[0-9a-f]{64}$/);
    t.expect(a.block.hash).toMatch(/^[0-9a-f]{64}$/);
    t.expect(a.block.hash).not.toBe(a.transaction.hash);
    // an event without a block stays in the previous one
    t.expect(left.block).toEqual(c.block);
    t.expect(left.transaction).toEqual(c.transaction);
    // srcAddress: the configured address, else a stable contract address
    t.expect(a.srcAddress).toBe("CDEMO");
    t.expect(StrKey.isValidContract(other.srcAddress)).toBe(true);
    t.expect(other.transaction.hash).toBe("abc");
  });

  it("handler_error_rejects_and_writes_nothing", async (t) => {
    const ti = createTestIndexer();
    await t.expect(ti.process({ chains: { 0: { simulate: [joined(alice, 1n, 1), { contract: "Demo", event: "Broken" }] } } })).rejects.toThrow("handler blew up");
    t.expect(await ti.Protocol.getAll()).toEqual([]);
    t.expect(await ti.Activity.getAll()).toEqual([]);
  });

  it("test_indexer_rejects_unknown_fields_like_postgres", async (t) => {
    const ti = createTestIndexer();
    await t.expect(ti.process({ chains: { 0: { simulate: [{ contract: "Demo", event: "Typo" }] } } })).rejects.toThrow("Protocol has no field totalVolumn");
    t.expect(await ti.Protocol.getAll()).toEqual([]);
  });

  it("test_indexer_rejects_missing_non_null_fields_like_postgres", async (t) => {
    const ti = createTestIndexer();
    await t
      .expect(ti.process({ chains: { 0: { simulate: [{ contract: "Demo", event: "Incomplete" }] } } }))
      .rejects.toThrow('null value in column "totalTreasury" of relation "Protocol" violates not-null constraint');
    t.expect(await ti.Protocol.getAll()).toEqual([]);

    const store = new MemoryStore();
    const tx = await store.begin();
    t.expect(() => tx.set("Nope", { id: "1" })).toThrow("Unknown entity Nope");
    tx.set("Moderator", { id: "1-G", creator_id: "1", account: "G" }); // enabled missing
    await t.expect(tx.commit()).rejects.toThrow('null value in column "enabled" of relation "Moderator"');
    t.expect(store.get("Moderator", "1-G")).toBeUndefined();
  });

  it("unregistered_event_rejects_in_tests", async (t) => {
    const ti = createTestIndexer();
    await t.expect(ti.process({ chains: { 0: { simulate: [{ contract: "Demo", event: "Nope" }] } } })).rejects.toThrow("No handler registered for Demo.Nope");
  });

  it("process_event_skips_unregistered_events", async (t) => {
    const store = new MemoryStore();
    const tx = await store.begin();
    const base = { params: {}, chainId: 0, srcAddress: "C", logIndex: 0, block: { number: 1, timestamp: 1, hash: "h" }, transaction: { hash: "t" } };
    t.expect(await processEvent(tx, { ...base, contract: "Demo", event: "Nope" })).toBe(false);
    t.expect(await processEvent(tx, { ...base, contract: "Demo", event: "Left", params: { activityId: "x" } })).toBe(true);
    await tx.commit();
    t.expect(store.get("Protocol", "global")).toMatchObject({ players: -1 });
  });

  it("registry_is_keyed_contract_dot_event_and_rejects_duplicates", (t) => {
    // test/setup.ts registers the real handlers too
    t.expect([...registry().keys()].filter((k) => k.startsWith("Demo."))).toEqual(["Demo.Joined", "Demo.Left", "Demo.Broken", "Demo.Typo", "Demo.Incomplete"]);
    t.expect(registry().has("SplitVault.Deposited")).toBe(true);
    t.expect(() => indexer.onEvent({ contract: "Demo", event: "Left" }, () => undefined)).toThrow("A handler for Demo.Left is already registered");
  });

  it("mock_addresses_are_distinct_stellar_accounts", (t) => {
    const all = TestHelpers.Addresses.mockAddresses;
    t.expect(all).toHaveLength(20);
    t.expect(new Set(all).size).toBe(20);
    for (const a of all) t.expect(StrKey.isValidEd25519PublicKey(a), a).toBe(true);
    t.expect(TestHelpers.Addresses.defaultAddress).toBe(all[0]);
  });
});
