import { describe, expect, it, vi } from "vitest";
import { decodeEvent, logIndexOf, toIndexedEvent } from "../src/rpc/decode.js";
import { EVENT_TABLE } from "../src/rpc/events.js";
import {
  ALICE,
  BOB,
  CONTRACT_IDS,
  CONTRACTS,
  addr,
  bool,
  deposited,
  eventId,
  i128,
  i64,
  map,
  none,
  rawEvent,
  str,
  sym,
  u32,
  u64,
  vec,
} from "./support/events.js";
import { parseContractEvents, toSnakeCase } from "./support/rust-events.js";

const SOURCES = new URL("../../contracts-stellar/contracts/", import.meta.url);

/** Which crates emit each indexed contract's events (resolver events are published by quests and battles). */
const CRATES: Record<string, readonly string[]> = {
  CreatorRegistry: ["creator_registry/src/lib.rs"],
  Character: ["character/src/lib.rs"],
  SplitVault: ["split_vault/src/lib.rs"],
  Jury: ["jury/src/lib.rs"],
  QuestEscrow: ["quest_escrow/src/lib.rs", "common/src/resolver.rs"],
  PredictionBattle: ["prediction_battle/src/lib.rs", "common/src/resolver.rs"],
  CommunityTreasury: ["community_treasury/src/lib.rs"],
  ClipBoard: ["clip_board/src/lib.rs"],
};

const silent = { warn: vi.fn() };

describe("event table", () => {
  it("snake_case_matches_heck", () => {
    expect(toSnakeCase("XPChanged")).toBe("xp_changed");
    expect(toSnakeCase("CaseOpened")).toBe("case_opened");
    expect(toSnakeCase("ProposalFundsReturned")).toBe("proposal_funds_returned");
    expect(toSnakeCase("ABC")).toBe("abc");
    expect(toSnakeCase("Erc20Token")).toBe("erc20_token");
  });

  it("table_matches_rust_sources", () => {
    expect(Object.keys(EVENT_TABLE).sort()).toEqual(Object.keys(CRATES).sort());
    for (const [contract, files] of Object.entries(CRATES)) {
      const fromRust: Record<string, unknown> = {};
      for (const file of files) {
        for (const e of parseContractEvents(new URL(file, SOURCES).pathname)) {
          expect(e.dataFormat, `${contract}.${e.struct}`).toBe("map");
          fromRust[e.symbol] = { event: e.struct, topics: e.topics, data: e.data };
        }
      }
      expect(Object.keys(fromRust).length, contract).toBeGreaterThan(0);
      expect(EVENT_TABLE[contract], contract).toEqual(fromRust);
    }
  });
});

describe("decodeEvent", () => {
  it("deposited_fields_camelcased_and_bigint", () => {
    const out = decodeEvent(deposited(100, { creatorId: 7n, amount: 5_000_000n, memo: "it's\na \"tip\"" }), CONTRACTS, silent);
    expect(out).toEqual({
      contract: "SplitVault",
      event: "Deposited",
      params: {
        creatorId: 7n,
        from: ALICE,
        asset: CONTRACT_IDS.MockUSDC,
        amount: 5_000_000n,
        usdValue: 5_000_000n,
        creatorCut: 4_000_000n,
        treasuryCut: 750_000n,
        communityCut: 250_000n,
        memo: "it's\na \"tip\"",
      },
    });
  });

  it("unknown_contract_ignored", () => {
    // a look-alike event from a contract that is not in the deployment
    const evil = rawEvent({ ...fixtureOf(deposited(100)), contract: CONTRACT_IDS.MockUSDC });
    expect(decodeEvent(evil, CONTRACTS, silent)).toBeNull();
    // and nothing is matched by event name alone: the same contract id must be listed
    expect(decodeEvent(deposited(100), {}, silent)).toBeNull();
  });

  it("unknown_topic_on_known_contract_warns", () => {
    const log = { warn: vi.fn() };
    const ev = rawEvent({ contract: CONTRACT_IDS.SplitVault, ledger: 5, topics: [sym("mystery"), u64(1)], data: map({}) });
    expect(decodeEvent(ev, CONTRACTS, log)).toBeNull();
    expect(log.warn).toHaveBeenCalledOnce();
    expect(String(log.warn.mock.calls[0]![0])).toContain("SplitVault");
    expect(String(log.warn.mock.calls[0]![0])).toContain("mystery");
  });

  it("verdict_enum_to_bigint", () => {
    const ev = rawEvent({
      contract: CONTRACT_IDS.Jury,
      ledger: 9,
      topics: [sym("case_resolved"), u64(3)],
      data: map({ verdict: u32(2), yes_votes: u32(1), no_votes: u32(2) }),
    });
    expect(decodeEvent(ev, CONTRACTS, silent)).toEqual({
      contract: "Jury",
      event: "CaseResolved",
      params: { caseId: 3n, verdict: 2n, yesVotes: 1n, noVotes: 2n },
    });
  });

  it("acronym_event_name_and_negative_i64", () => {
    const ev = rawEvent({
      contract: CONTRACT_IDS.Character,
      ledger: 9,
      topics: [sym("xp_changed"), addr(BOB), u64(12)],
      data: map({ new_xp: u64(90), delta: i64(-10), kind: u32(2) }),
    });
    expect(decodeEvent(ev, CONTRACTS, silent)).toEqual({
      contract: "Character",
      event: "XPChanged",
      params: { player: BOB, tokenId: 12n, newXp: 90n, delta: -10n, kind: 2n },
    });
  });

  it("i128_beyond_64_bits_and_negative", () => {
    const big = 2n ** 100n + 1n;
    const ev = rawEvent({
      contract: CONTRACT_IDS.SplitVault,
      ledger: 9,
      topics: [sym("treasury_divested"), u64(1)],
      data: map({ assets: i128(big), shares: i128(-big) }),
    });
    expect(decodeEvent(ev, CONTRACTS, silent)?.params).toEqual({ creatorId: 1n, assets: big, shares: -big });
  });

  it("topic_order_follows_declaration_with_data_between", () => {
    // OutcomeProposed declares market_id (topic), verdict (data), proposer (topic): topics are market_id, proposer
    const ev = rawEvent({
      contract: CONTRACT_IDS.QuestEscrow,
      ledger: 9,
      topics: [sym("outcome_proposed"), u64(4), addr(ALICE)],
      data: map({ verdict: u32(1), proof_uri: str("https://clip"), challenge_deadline: u64(1_700_000_120) }),
    });
    expect(decodeEvent(ev, CONTRACTS, silent)).toEqual({
      contract: "QuestEscrow",
      event: "OutcomeProposed",
      params: { marketId: 4n, proposer: ALICE, verdict: 1n, proofUri: "https://clip", challengeDeadline: 1_700_000_120n },
    });
  });

  it("vec_of_addresses_to_array", () => {
    const ev = rawEvent({
      contract: CONTRACT_IDS.Jury,
      ledger: 9,
      topics: [sym("case_opened"), u64(1), addr(CONTRACT_IDS.QuestEscrow), u64(4)],
      data: map({ creator_id: u64(7), jurors: vec([addr(ALICE), addr(BOB)]), deadline: u64(99) }),
    });
    expect(decodeEvent(ev, CONTRACTS, silent)?.params).toEqual({
      caseId: 1n,
      client: CONTRACT_IDS.QuestEscrow,
      marketId: 4n,
      creatorId: 7n,
      jurors: [ALICE, BOB],
      deadline: 99n,
    });
  });

  it("option_void_topic_is_undefined", () => {
    const unset = rawEvent({ contract: CONTRACT_IDS.SplitVault, ledger: 9, topics: [sym("strategy_set"), none()], data: map({}) });
    const out = decodeEvent(unset, CONTRACTS, silent);
    expect(out).toEqual({ contract: "SplitVault", event: "StrategySet", params: { strategy: undefined } });
    expect(Object.keys(out!.params)).toEqual(["strategy"]);

    const set = rawEvent({ contract: CONTRACT_IDS.SplitVault, ledger: 9, topics: [sym("strategy_set"), addr(CONTRACT_IDS.PoolVault)], data: map({}) });
    expect(decodeEvent(set, CONTRACTS, silent)?.params).toEqual({ strategy: CONTRACT_IDS.PoolVault });
  });

  it("omitted_option_field_is_undefined_and_bool_kept", () => {
    // the data map is sparse: a None field is left out of the map entirely
    const ev = rawEvent({
      contract: CONTRACT_IDS.CommunityTreasury,
      ledger: 9,
      topics: [sym("proposal_created"), u64(2), u64(7), addr(ALICE)],
      data: map({ kind: u32(1), asset: addr(CONTRACT_IDS.MockUSDC), amount: i128(10), description: str("allocate"), ends_at: u64(5) }),
    });
    const out = decodeEvent(ev, CONTRACTS, silent);
    expect(out?.params).toEqual({
      proposalId: 2n,
      creatorId: 7n,
      proposer: ALICE,
      kind: 1n,
      asset: CONTRACT_IDS.MockUSDC,
      recipient: undefined,
      amount: 10n,
      description: "allocate",
      endsAt: 5n,
    });
    expect("recipient" in out!.params).toBe(true);

    const voted = rawEvent({
      contract: CONTRACT_IDS.CommunityTreasury,
      ledger: 9,
      topics: [sym("proposal_voted"), u64(2), addr(BOB)],
      data: map({ support: bool(false), weight: u64(3) }),
    });
    expect(decodeEvent(voted, CONTRACTS, silent)?.params).toEqual({ proposalId: 2n, voter: BOB, support: false, weight: 3n });
  });

  it("wrong_topic_count_throws", () => {
    // a known event whose shape does not match the table is a decoder bug: fail loudly, never guess
    const ev = rawEvent({ contract: CONTRACT_IDS.Jury, ledger: 9, topics: [sym("case_resolved")], data: map({ verdict: u32(1) }) });
    expect(() => decodeEvent(ev, CONTRACTS, silent)).toThrow(/Jury\.CaseResolved/);
  });
});

describe("event metadata", () => {
  it("indexed_event_carries_ledger_tx_and_contract", () => {
    const raw = rawEvent({ ...fixtureOf(deposited(6_318_600)), tx: 3, index: 2, closedAt: "2026-12-18T10:00:05Z", txHash: "f".repeat(64) });
    const decoded = decodeEvent(raw, CONTRACTS, silent)!;
    const ev = toIndexedEvent(raw, decoded);
    expect(ev).toMatchObject({
      contract: "SplitVault",
      event: "Deposited",
      params: decoded.params,
      chainId: 0,
      srcAddress: CONTRACT_IDS.SplitVault,
      block: { number: 6_318_600, timestamp: Date.parse("2026-12-18T10:00:05Z") / 1000, hash: "6318600" },
      transaction: { hash: "f".repeat(64) },
    });
    expect(ev.logIndex).toBe(logIndexOf(raw.id));
  });

  it("log_index_preserves_order_within_a_ledger", () => {
    const ids = [eventId(50, 1, 0, 0), eventId(50, 1, 0, 1), eventId(50, 1, 0, 7), eventId(50, 2, 0, 0), eventId(50, 2, 1, 0), eventId(50, 900, 3, 4)];
    const indexes = ids.map(logIndexOf);
    expect([...indexes].sort((a, b) => a - b)).toEqual(indexes);
    expect(new Set(indexes).size).toBe(ids.length);
    for (const i of indexes) expect(Number.isSafeInteger(i)).toBe(true);
    // the ledger is not part of logIndex (eventId is `${block.number}-${logIndex}`)
    expect(logIndexOf(eventId(51, 2, 0, 0))).toBe(logIndexOf(eventId(50, 2, 0, 0)));
  });
});

/** The fixture fields of a raw event, to re-make it with some changed. */
function fixtureOf(raw: ReturnType<typeof rawEvent>) {
  return { contract: raw.contractId!.contractId(), topics: raw.topic, data: raw.value, ledger: raw.ledger };
}
