import { describe, expect, it } from "vitest";
import { scValToNative, StrKey, type xdr } from "@stellar/stellar-sdk";
import { createCalls, toId, type Call } from "./calls";
import { liveFlags, parseContracts, type Contracts } from "./config";
import { usd } from "../utils/money";
import { FriendlyError } from "./errors";

/** A valid contract id (C…) per number, and a viewer account (G…). */
const cid = (n: number) => StrKey.encodeContract(Buffer.alloc(32, n));
const VIEWER = StrKey.encodeEd25519PublicKey(Buffer.alloc(32, 200));
const OTHER = StrKey.encodeEd25519PublicKey(Buffer.alloc(32, 201));

const C: Contracts = {
  registry: cid(1),
  character: cid(2),
  vault: cid(3),
  jury: cid(4),
  quests: cid(5),
  battles: cid(6),
  treasury: cid(7),
  clips: cid(8),
  usd: cid(9),
  xlm: cid(10),
  practiceFaucet: cid(11),
  yieldVault: cid(12),
  lstLeg: cid(13),
  pool: cid(14),
  reflector: cid(15),
};
const calls = createCalls(C, VIEWER);
const USD = 1_000_000n;

/** The single call a builder returns, decoded back to plain values (what decodeFunctionData did for the EVM). */
function only(list: Call[]) {
  expect(list).toHaveLength(1);
  const call = list[0]!;
  return { contract: call.contract, method: call.method, args: call.args.map((a) => scValToNative(a) as unknown), types: call.args.map(typeOf) };
}
const typeOf = (v: xdr.ScVal) => v.type.replace(/^scv/, "").toLowerCase();

describe("every action is one invocation, viewer first (no approve)", () => {
  it("tip_is_single_invocation_with_viewer_first", () => {
    const tip = only(calls.tip(1n, usd(5), "gg"));
    expect(tip).toEqual({
      contract: C.vault,
      method: "deposit",
      args: [VIEWER, 1n, 5n * USD, "gg"],
      types: ["address", "u64", "i128", "string"],
    });
  });

  it("tipXlm_targets_vault_tip_xlm", () => {
    const tip = only(calls.tipXlm(2n, 125_000_000n, "from XLM"));
    expect(tip).toEqual({
      contract: C.vault,
      method: "tip_xlm",
      args: [VIEWER, 2n, 125_000_000n, "from XLM"],
      types: ["address", "u64", "i128", "string"],
    });
  });

  it("backing a quest goes to the escrow, which pulls the money itself", () => {
    expect(only(calls.backQuest(7n, usd(10)))).toMatchObject({ contract: C.quests, method: "back", args: [VIEWER, 7n, 10n * USD], types: ["address", "u64", "i128"] });
  });

  it("joining a battle with money stakes the amount, the side as a u32", () => {
    expect(only(calls.joinBattle(3n, 1, usd(2.5), false))).toMatchObject({
      contract: C.battles,
      method: "join",
      args: [VIEWER, 3n, 1, 2_500_000n],
      types: ["address", "u64", "u32", "i128"],
    });
  });

  it("joinBattle_points_mode_amount_zero", () => {
    expect(only(calls.joinBattle(3n, 0, usd(99), true))).toMatchObject({ contract: C.battles, method: "join", args: [VIEWER, 3n, 0, 0n] });
  });

  it("every builder returns exactly one call", () => {
    const all: Call[][] = [
      calls.faucet(),
      calls.mintCharacter("Seer", "x"),
      calls.tip(1n, 1n, ""),
      calls.tipXlm(1n, 1n, ""),
      calls.backQuest(1n, 1n),
      calls.joinBattle(1n, 0, 1n, false),
      calls.setPoolMix(1_000),
      calls.createBounty(1n, "Best clip", usd(25), 1n, 2n),
      calls.withdrawEarnings(1n, VIEWER),
      calls.withdrawCreator(1n, C.xlm, VIEWER),
    ];
    for (const list of all) expect(list).toHaveLength(1);
  });

  it("refuses a viewer that is not a Stellar address", () => {
    expect(() => createCalls(C, "0x1234").tip(1n, 1n, "")).toThrow();
  });
});

describe("character, claims and disputes", () => {
  it("maps each role to its contract enum (u32)", () => {
    const index = (role: "Knight" | "Seer" | "Judge" | "Bard") => only(calls.mintCharacter(role, "Ada")).args[1];
    expect([index("Knight"), index("Seer"), index("Judge"), index("Bard")]).toEqual([0, 1, 2, 3]);
  });

  it("mints on the character contract", () => {
    expect(only(calls.mintCharacter("Judge", "Ada"))).toEqual({ contract: C.character, method: "mint", args: [VIEWER, 2, "Ada"], types: ["address", "u32", "string"] });
  });

  it("claims go to the contract that holds the money", () => {
    expect(only(calls.claimQuest(4n))).toMatchObject({ contract: C.quests, method: "claim", args: [VIEWER, 4n] });
    expect(only(calls.claimBattle(4n))).toMatchObject({ contract: C.battles, method: "claim", args: [VIEWER, 4n] });
  });

  it("disputes a quest", () => {
    expect(only(calls.disputeQuest(2n))).toMatchObject({ contract: C.quests, method: "dispute", args: [VIEWER, 2n] });
  });

  it("claims practice gold from PracticeFaucet, to the viewer", () => {
    expect(only(calls.faucet())).toEqual({ contract: C.practiceFaucet, method: "claim", args: [VIEWER], types: ["address"] });
  });

  it("refuses to build a faucet claim when no PracticeFaucet is deployed (no call to an empty contract id)", () => {
    const noFaucet = createCalls({ ...C, practiceFaucet: "" }, VIEWER);
    expect(() => noFaucet.faucet()).toThrow(new FriendlyError("Practice gold isn't switched on yet."));
  });
});

describe("jury and treasury", () => {
  it("encodes jury votes as the Verdict enum (Yes = 1, No = 2)", () => {
    expect(only(calls.voteJury(5n, "yes"))).toMatchObject({ contract: C.jury, method: "vote", args: [VIEWER, 5n, 1], types: ["address", "u64", "u32"] });
    expect(only(calls.voteJury(5n, "no")).args).toEqual([VIEWER, 5n, 2]);
  });

  it("anyone closes a jury case: no account in the call", () => {
    expect(only(calls.resolveJuryCase(9n))).toEqual({ contract: C.jury, method: "resolve", args: [9n], types: ["u64"] });
  });

  it("enlists and leaves", () => {
    expect(only(calls.enlist())).toMatchObject({ contract: C.jury, method: "enlist", args: [VIEWER] });
    expect(only(calls.leaveJury())).toMatchObject({ contract: C.jury, method: "leave", args: [VIEWER] });
  });

  it("votes, proposes a USDC spend, and proposes an allocation on the treasury", () => {
    expect(only(calls.voteProposal(3n, true))).toEqual({ contract: C.treasury, method: "vote", args: [VIEWER, 3n, true], types: ["address", "u64", "bool"] });
    expect(only(calls.proposeSpend(1n, OTHER, usd(20), "Clip bounty"))).toEqual({
      contract: C.treasury,
      method: "propose",
      args: [VIEWER, 1n, C.usd, OTHER, 20n * USD, "Clip bounty"],
      types: ["address", "u64", "address", "address", "i128", "string"],
    });
    expect(only(calls.proposeAllocation(1n, 2_500, "Put a quarter to work"))).toEqual({
      contract: C.treasury,
      method: "propose_allocation",
      args: [VIEWER, 1n, 2_500, "Put a quarter to work"],
      types: ["address", "u64", "u32", "string"],
    });
  });

  it("anyone executes a proposal or rebalances a treasury", () => {
    expect(only(calls.executeProposal(3n))).toEqual({ contract: C.treasury, method: "execute", args: [3n], types: ["u64"] });
    expect(only(calls.rebalanceTreasury(1n))).toEqual({ contract: C.vault, method: "rebalance", args: [1n], types: ["u64"] });
  });
});

describe("creator (streamer) calls", () => {
  const split = { creatorBps: 9_800, treasuryBps: 100, communityBps: 100 };
  const splitStruct = { community_bps: 100, creator_bps: 9_800, treasury_bps: 100 };

  it("opens a realm with the handle and the split struct", () => {
    expect(only(calls.registerCreator("karambol", split))).toEqual({
      contract: C.registry,
      method: "register",
      args: [VIEWER, "karambol", splitStruct],
      types: ["address", "string", "map"],
    });
  });

  it("writes the split as a map with sorted symbol keys and u32 values", () => {
    const value = calls.registerCreator("karambol", split)[0]!.args[2]!;
    if (value.type !== "scvMap") throw new Error(`expected a map, got ${value.type}`);
    const entries = value.map ?? [];
    expect(entries.map((e) => (e.key.type === "scvSymbol" ? e.key.sym.toString() : e.key.type))).toEqual(["community_bps", "creator_bps", "treasury_bps"]);
    expect(entries.map((e) => e.val.type)).toEqual(["scvU32", "scvU32", "scvU32"]);
  });

  it("queues and applies split changes, and manages moderators", () => {
    expect(only(calls.queueSplit(2n, split))).toMatchObject({ contract: C.registry, method: "queue_split", args: [VIEWER, 2n, splitStruct] });
    expect(only(calls.applySplit(2n))).toEqual({ contract: C.registry, method: "apply_split", args: [2n], types: ["u64"] });
    expect(only(calls.setModerator(2n, OTHER, true))).toEqual({
      contract: C.registry,
      method: "set_moderator",
      args: [VIEWER, 2n, OTHER, true],
      types: ["address", "u64", "address", "bool"],
    });
  });

  it("creates quests and battles with unix deadlines (u64)", () => {
    expect(only(calls.createQuest(1n, "Beat the boss", 1_800_000_000n))).toEqual({
      contract: C.quests,
      method: "create_quest",
      args: [VIEWER, 1n, "Beat the boss", 1_800_000_000n],
      types: ["address", "u64", "string", "u64"],
    });
    expect(only(calls.createBattle(1n, "Win this match?", "Win", "Lose", 1_800_000_300n, false))).toEqual({
      contract: C.battles,
      method: "create_battle",
      args: [VIEWER, 1n, "Win this match?", "Win", "Lose", 1_800_000_300n, false],
      types: ["address", "u64", "string", "string", "string", "u64", "bool"],
    });
  });

  it("reports and finalizes results on the contract that holds the market", () => {
    expect(only(calls.proposeQuestOutcome(4n, true, "https://youtu.be/x?t=10"))).toMatchObject({
      contract: C.quests,
      method: "propose_outcome",
      args: [VIEWER, 4n, true, "https://youtu.be/x?t=10"],
    });
    expect(only(calls.proposeBattleOutcome(4n, false, "https://youtu.be/y"))).toMatchObject({
      contract: C.battles,
      method: "propose_outcome",
      args: [VIEWER, 4n, false, "https://youtu.be/y"],
    });
    expect(only(calls.finalizeQuest(4n))).toEqual({ contract: C.quests, method: "finalize", args: [4n], types: ["u64"] });
    expect(only(calls.finalizeBattle(4n))).toEqual({ contract: C.battles, method: "finalize", args: [4n], types: ["u64"] });
  });

  it("withdraws USDC earnings, or any asset, from the vault to the given address", () => {
    expect(only(calls.withdrawEarnings(1n, OTHER))).toEqual({
      contract: C.vault,
      method: "withdraw_creator",
      args: [VIEWER, 1n, C.usd, OTHER],
      types: ["address", "u64", "address", "address"],
    });
    expect(only(calls.withdrawCreator(1n, C.xlm, OTHER))).toMatchObject({ contract: C.vault, method: "withdraw_creator", args: [VIEWER, 1n, C.xlm, OTHER] });
  });
});

describe("pool calls", () => {
  it("anyone rebalances the pool: no arguments", () => {
    expect(only(calls.rebalancePool())).toEqual({ contract: C.pool, method: "rebalance_mix", args: [], types: [] });
  });

  it("the curator sets the mix (rebalancing is its own call)", () => {
    expect(only(calls.setPoolMix(3_000))).toEqual({ contract: C.pool, method: "set_mix", args: [VIEWER, 3_000], types: ["address", "u32"] });
  });
});

describe("clip bounty calls", () => {
  it("posts a bounty in one call, the reward pulled by the board itself", () => {
    expect(only(calls.createBounty(1n, "Best clip", usd(25), 1_800_000_000n, 1_800_003_600n))).toEqual({
      contract: C.clips,
      method: "create_bounty",
      args: [VIEWER, 1n, "Best clip", 25n * USD, 1_800_000_000n, 1_800_003_600n],
      types: ["address", "u64", "string", "i128", "u64", "u64"],
    });
    expect(only(calls.createBounty(1n, "Community funded", 0n, 1n, 2n)).args[3]).toBe(0n);
  });

  it("asks the community through a USDC treasury payout to the clip board", () => {
    expect(only(calls.askCommunity(1n, usd(20), "Clip bounty pool"))).toMatchObject({
      contract: C.treasury,
      method: "propose",
      args: [VIEWER, 1n, C.usd, C.clips, 20n * USD, "Clip bounty pool"],
    });
  });

  it("sends every other bounty action to the clip board", () => {
    const cases: [Call[], string, unknown[]][] = [
      [calls.fundBounty(2n, 7n), "fund_from_proposal", [VIEWER, 2n, 7n]],
      [calls.returnPayout(7n), "return_proposal_funds", [VIEWER, 7n]],
      [calls.submitClip(2n, "https://youtu.be/dQw4w9WgXcQ"), "submit_clip", [VIEWER, 2n, "https://youtu.be/dQw4w9WgXcQ"]],
      [calls.voteClip(3n), "vote", [VIEWER, 3n]],
      [calls.hideClip(3n, true), "hide", [VIEWER, 3n, true]],
      [calls.finalizeBounty(2n), "finalize", [2n]],
    ];
    for (const [list, method, args] of cases) expect(only(list)).toMatchObject({ contract: C.clips, method, args });
  });
});

describe("toId", () => {
  it("accepts plain integers only", () => {
    expect(toId("12")).toBe(12n);
    expect(toId("0")).toBe(0n);
    for (const bad of ["", "-1", "1.5", "0x10", "12a", " 1", "1 ", "9".repeat(21)]) expect(toId(bad)).toBeNull();
  });
});

describe("parseContracts", () => {
  const good = {
    CreatorRegistry: cid(1),
    Character: cid(2),
    SplitVault: cid(3),
    Jury: cid(4),
    QuestEscrow: cid(5),
    PredictionBattle: cid(6),
    CommunityTreasury: cid(7),
    ClipBoard: cid(8),
    MockUSDC: cid(9),
    XLM: cid(10),
    PracticeFaucet: cid(11),
    MockYieldVault: cid(12),
    MockLstLeg: cid(13),
    PoolVault: cid(14),
    Reflector: cid(15),
  };

  it("maps deployment names to fields", () => {
    expect(parseContracts(good)).toEqual(C);
  });

  it("rejects a missing or malformed contract id", () => {
    expect(() => parseContracts({ ...good, Jury: "0x123" })).toThrow(/Jury/);
    expect(() => parseContracts({ ...good, Jury: VIEWER })).toThrow(/Jury/); // an account, not a contract
    const { SplitVault: _gone, ...rest } = good;
    expect(() => parseContracts(rest)).toThrow(/SplitVault/);
  });

  it("parseContracts_missing_pool_disables_pool", () => {
    const { PoolVault: _later, ...before } = good;
    const parsed = parseContracts(before);
    expect(parsed.pool).toBe("");
    expect(liveFlags(parsed)).toEqual({ deployed: true, clipsLive: true, poolLive: false, faucetLive: true });
    expect(liveFlags(parseContracts(good)).poolLive).toBe(true);
  });

  it("switches off clips and the faucet when they are missing, and rejects a malformed optional id", () => {
    const { ClipBoard: _a, PracticeFaucet: _b, ...older } = good;
    const parsed = parseContracts(older);
    expect([parsed.clips, parsed.practiceFaucet]).toEqual(["", ""]);
    expect(liveFlags(parsed)).toMatchObject({ clipsLive: false, faucetLive: false });
    expect(() => parseContracts({ ...good, ClipBoard: "0x123" })).toThrow(/ClipBoard/);
  });
});
