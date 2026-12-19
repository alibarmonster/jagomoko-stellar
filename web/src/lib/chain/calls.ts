import { Address, nativeToScVal, xdr } from "@stellar/stellar-sdk";
import { ROLES, type Role } from "../domain/roles";
import type { Split } from "../domain/outcomes";
import { liveFlags, type Contracts } from "./config";
import { FriendlyError } from "./errors";

/**
 * One contract invocation. On Soroban an action is exactly one invocation: the contract pulls the
 * money it needs itself (the viewer's authorization covers that transfer), so there is no approve.
 */
export interface Call {
  /** the contract id (C…) */
  contract: string;
  method: string;
  args: xdr.ScVal[];
}

/** Verdict enum in the contracts (`#[repr(u32)]`): None, Yes, No, Invalid. */
const VERDICT = { yes: 1, no: 2 } as const;

/** Screens hold ids as strings; the contracts want integers. Returns null for anything else. */
export function toId(value: string): bigint | null {
  return /^\d{1,20}$/.test(value) ? BigInt(value) : null;
}

const address = (a: string) => new Address(a).toScVal();
const u32 = (n: number) => nativeToScVal(n, { type: "u32" });
const u64 = (n: bigint) => nativeToScVal(n, { type: "u64" });
const i128 = (n: bigint) => nativeToScVal(n, { type: "i128" });
const text = (s: string) => nativeToScVal(s, { type: "string" });
const bool = (b: boolean) => xdr.ScVal.scvBool(b);

/** `common::types::Split`: a struct is a map keyed by its field names, sorted. */
const split = (s: Split) =>
  xdr.ScVal.scvMap([
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("community_bps"), val: u32(s.communityBps) }),
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("creator_bps"), val: u32(s.creatorBps) }),
    new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol("treasury_bps"), val: u32(s.treasuryBps) }),
  ]);

/**
 * Builds the call for every viewer action. Pure: no network, no wallet. `viewer` is the acting account:
 * every state-changing function takes it first and asks for its authorization. The few functions anyone
 * may call (finalize, execute, rebalance, ...) take no account. Each builder returns one call.
 */
export function createCalls(c: Contracts, viewer: string) {
  const call = (contract: string, method: string, ...args: xdr.ScVal[]): Call[] => [{ contract, method, args }];
  // built on use, so a bad viewer fails the action instead of the screen
  const me = () => address(viewer);

  return {
    /** Practice gold, once an hour per account: $100 from PracticeFaucet. Refused while no faucet is deployed. */
    faucet: () => {
      if (!liveFlags(c).faucetLive) throw new FriendlyError("Practice gold isn't switched on yet.");
      return call(c.practiceFaucet, "claim", me());
    },

    mintCharacter: (role: Role, name: string) => call(c.character, "mint", me(), u32(ROLES.indexOf(role)), text(name)),

    tip: (creatorId: bigint, amount: bigint, memo: string) => call(c.vault, "deposit", me(), u64(creatorId), i128(amount), text(memo)),
    /** A tip in XLM (stroops); the vault prices it in USD with Reflector and splits it in XLM. */
    tipXlm: (creatorId: bigint, stroops: bigint, memo: string) => call(c.vault, "tip_xlm", me(), u64(creatorId), i128(stroops), text(memo)),

    backQuest: (questId: bigint, amount: bigint) => call(c.quests, "back", me(), u64(questId), i128(amount)),

    /** Points mode joins for free: the amount is forced to 0. */
    joinBattle: (battleId: bigint, side: 0 | 1, amount: bigint, pointsMode: boolean) =>
      call(c.battles, "join", me(), u64(battleId), u32(side), i128(pointsMode ? 0n : amount)),

    claimQuest: (questId: bigint) => call(c.quests, "claim", me(), u64(questId)),
    claimBattle: (battleId: bigint) => call(c.battles, "claim", me(), u64(battleId)),

    disputeQuest: (questId: bigint) => call(c.quests, "dispute", me(), u64(questId)),

    /** Anyone can close a jury case once its voting time is up. */
    resolveJuryCase: (caseId: bigint) => call(c.jury, "resolve", u64(caseId)),
    enlist: () => call(c.jury, "enlist", me()),
    leaveJury: () => call(c.jury, "leave", me()),
    voteJury: (caseId: bigint, vote: "yes" | "no") => call(c.jury, "vote", me(), u64(caseId), u32(VERDICT[vote])),

    voteProposal: (proposalId: bigint, support: boolean) => call(c.treasury, "vote", me(), u64(proposalId), bool(support)),
    /** A USDC payout from the guild's treasury. */
    proposeSpend: (creatorId: bigint, recipient: string, amount: bigint, description: string) =>
      call(c.treasury, "propose", me(), u64(creatorId), address(c.usd), address(recipient), i128(amount), text(description)),
    /** Put `bps` basis points of the treasury to work (0 = pull it all back). */
    proposeAllocation: (creatorId: bigint, bps: number, description: string) =>
      call(c.treasury, "propose_allocation", me(), u64(creatorId), u32(bps), text(description)),
    executeProposal: (proposalId: bigint) => call(c.treasury, "execute", u64(proposalId)),
    rebalanceTreasury: (creatorId: bigint) => call(c.vault, "rebalance", u64(creatorId)),
    /** Anyone: moves the Community Pool toward the curator's mix (and puts idle money to work). */
    rebalancePool: () => call(c.pool, "rebalance_mix"),
    /** The curator: sets the liquid staking share of the pool. It takes effect on the next rebalancePool. */
    setPoolMix: (lstBps: number) => call(c.pool, "set_mix", me(), u32(lstBps)),

    // ---- creators: the streamer side ---------------------------------------------------------------

    /** Opens a realm. The caller becomes its owner; one realm per account. */
    registerCreator: (handle: string, s: Split) => call(c.registry, "register", me(), text(handle), split(s)),
    /** Takes effect after the 24 hour delay; applySplit then makes it current. */
    queueSplit: (creatorId: bigint, s: Split) => call(c.registry, "queue_split", me(), u64(creatorId), split(s)),
    applySplit: (creatorId: bigint) => call(c.registry, "apply_split", u64(creatorId)),
    setModerator: (creatorId: bigint, moderator: string, enabled: boolean) =>
      call(c.registry, "set_moderator", me(), u64(creatorId), address(moderator), bool(enabled)),

    /** `goalDeadline` is a unix timestamp in seconds. */
    createQuest: (creatorId: bigint, title: string, goalDeadline: bigint) =>
      call(c.quests, "create_quest", me(), u64(creatorId), text(title), u64(goalDeadline)),
    /** `closeTime` is a unix timestamp in seconds; picks close then. */
    createBattle: (creatorId: bigint, question: string, sideA: string, sideB: string, closeTime: bigint, pointsMode: boolean) =>
      call(c.battles, "create_battle", me(), u64(creatorId), text(question), text(sideA), text(sideB), u64(closeTime), bool(pointsMode)),

    /** Reports the result of a quest with a proof link; backers can dispute until the window ends. */
    proposeQuestOutcome: (questId: bigint, success: boolean, proofUri: string) =>
      call(c.quests, "propose_outcome", me(), u64(questId), bool(success), text(proofUri)),
    proposeBattleOutcome: (battleId: bigint, sideAWon: boolean, proofUri: string) =>
      call(c.battles, "propose_outcome", me(), u64(battleId), bool(sideAWon), text(proofUri)),
    /** Anyone can finalize once the challenge window has passed. */
    finalizeQuest: (questId: bigint) => call(c.quests, "finalize", u64(questId)),
    finalizeBattle: (battleId: bigint) => call(c.battles, "finalize", u64(battleId)),

    /** Moves everything the creator has earned in USDC out of the vault to `to`. */
    withdrawEarnings: (creatorId: bigint, to: string) => call(c.vault, "withdraw_creator", me(), u64(creatorId), address(c.usd), address(to)),
    /** The same for one asset (USDC or XLM). */
    withdrawCreator: (creatorId: bigint, asset: string, to: string) =>
      call(c.vault, "withdraw_creator", me(), u64(creatorId), address(asset), address(to)),

    // ---- clip bounties ---------------------------------------------------------------------------

    /**
     * Posts a clip bounty. A reward above zero is pulled from the caller by the board; zero waits for
     * the community to fund it. Times are unix seconds: clips until `submitEnd`, then votes until `voteEnd`.
     */
    createBounty: (creatorId: bigint, title: string, reward: bigint, submitEnd: bigint, voteEnd: bigint) =>
      call(c.clips, "create_bounty", me(), u64(creatorId), text(title), i128(reward), u64(submitEnd), u64(voteEnd)),
    /** Asks the community to fund clip bounties: a USDC treasury payout to the clip board, voted on like any other. */
    askCommunity: (creatorId: bigint, amount: bigint, description: string) =>
      call(c.treasury, "propose", me(), u64(creatorId), address(c.usd), address(c.clips), i128(amount), text(description)),
    /** Adds a passed community payout to a bounty's reward. */
    fundBounty: (bountyId: bigint, proposalId: bigint) => call(c.clips, "fund_from_proposal", me(), u64(bountyId), u64(proposalId)),
    /** Sends a community payout no bounty used back to the treasury. */
    returnPayout: (proposalId: bigint) => call(c.clips, "return_proposal_funds", me(), u64(proposalId)),
    submitClip: (bountyId: bigint, url: string) => call(c.clips, "submit_clip", me(), u64(bountyId), text(url)),
    voteClip: (clipId: bigint) => call(c.clips, "vote", me(), u64(clipId)),
    hideClip: (clipId: bigint, hidden: boolean) => call(c.clips, "hide", me(), u64(clipId), bool(hidden)),
    /** Anyone can settle a bounty once voting has ended. */
    finalizeBounty: (bountyId: bigint) => call(c.clips, "finalize", u64(bountyId)),
  };
}

export type CallBuilders = ReturnType<typeof createCalls>;
