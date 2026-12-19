/**
 * Pure mappers from the indexer's GraphQL rows to the view-models in ./types. No network here, so
 * they are unit-tested with fixtures. Two conversions matter everywhere:
 *  - the indexer stores BigInt as strings and timestamps in SECONDS; the screens want bigint money
 *    and epoch MILLISECONDS
 *  - text fields were already sanitized by the indexer, so they are shown as-is (as plain text)
 */
import { CONTRACTS } from "../chain/config";
import type { Role } from "../domain/roles";
import type { ClipPlatform } from "../utils/sanitize";
import type { Usd } from "../utils/money";
import type {
  Activity,
  ActivityKind,
  Battle,
  Bounty,
  BountyStatus,
  Clip,
  ClipPayout,
  Creator,
  JuryCase,
  MarketStatus,
  Member,
  Player,
  Proposal,
  ProposalStatus,
  ProtocolStats,
  Quest,
  Verdict,
} from "./types";

type Big = string | number | null | undefined;

/** What an anonymous tipper is called on every screen. */
export const ANONYMOUS_NAME = "Anonymous";

export const big = (v: Big): bigint => BigInt(v ?? 0);
/** seconds (as the chain and indexer count them) to milliseconds */
export const ms = (v: Big): number => Number(v ?? 0) * 1000;
const msOpt = (v: Big): number | undefined => (v === null || v === undefined ? undefined : ms(v));
const orUndefined = <T>(v: T | null | undefined): T | undefined => (v === null || v === undefined ? undefined : v);

// ---- rows ---------------------------------------------------------------------------------------

export interface CreatorRow {
  id: string;
  owner: string;
  handle: string;
  handleKey: string;
  creatorBps: number;
  treasuryBps: number;
  communityBps: number;
  pendingCreatorBps?: number | null;
  pendingTreasuryBps?: number | null;
  pendingCommunityBps?: number | null;
  pendingEffectiveAt?: Big;
  creatorBalance: Big;
  treasuryBalance: Big;
  treasuryInvestedCost?: Big;
  communityBalance: Big;
  /** stroops; missing in an index from before XLM tips */
  creatorBalanceXlm?: Big;
  totalReceived: Big;
  tipCount: number;
  createdAt: Big;
  moderators?: { account: string }[];
}

export interface PlayerRow {
  id: string;
  name: string;
  role: Role;
  xp: Big;
  level: number;
  totalTipped: Big;
  totalBacked: Big;
  totalWon: Big;
  battlesWon: number;
  juryVotes: number;
  enlisted: boolean;
  createdAt: Big;
}

export interface QuestRow {
  id: string;
  creator_id: string;
  title: string;
  goalDeadline: Big;
  pool: Big;
  backers: number;
  status: MarketStatus;
  proposedVerdict: Verdict;
  proposer?: string | null;
  proofUrl?: string | null;
  challengeDeadline?: Big;
  disputer?: string | null;
  juryCase_id?: string | null;
  toCreatorVault: Big;
  toTreasury: Big;
  refundable: Big;
  createdAt: Big;
  resolvedAt?: Big;
  creator?: { handle: string } | null;
}

export interface BattleRow {
  id: string;
  creator_id: string;
  question: string;
  sideA: string;
  sideB: string;
  closeTime: Big;
  pointsMode: boolean;
  poolA: Big;
  poolB: Big;
  playersA: number;
  playersB: number;
  status: MarketStatus;
  proposedVerdict: Verdict;
  proposer?: string | null;
  proofUrl?: string | null;
  challengeDeadline?: Big;
  juryCase_id?: string | null;
  refundAll: boolean;
  toTreasury: Big;
  winnings: Big;
  createdAt: Big;
  resolvedAt?: Big;
  creator?: { handle: string } | null;
}

export interface JuryCaseRow {
  id: string;
  marketType: "Quest" | "Battle";
  marketId: string;
  creator_id: string;
  jurors: string[];
  deadline: Big;
  yesVotes: number;
  noVotes: number;
  resolved: boolean;
  verdict: Verdict;
}

export interface ProposalRow {
  id: string;
  creator_id: string;
  proposer: string;
  kind?: "Spend" | "Allocate";
  recipient: string;
  /** the token a spend pays out in (absent from an index without the field) */
  asset?: string | null;
  amount: Big;
  description: string;
  endsAt: Big;
  forWeight: Big;
  againstWeight: Big;
  voters: number;
  status: ProposalStatus;
  createdAt: Big;
}

export interface ActivityRow {
  id: string;
  creator_id?: string | null;
  actor: string;
  kind: ActivityKind;
  amount: Big;
  refId: string;
  text: string;
  anonymous?: boolean | null;
  timestamp: Big;
  txHash?: string | null;
}

/** The part of a tip's Deposit the feed needs: `amount` is in `asset` units (stroops for XLM), `usdValue` USD. */
export interface DepositRow {
  id: string;
  asset: string;
  amount: Big;
  usdValue: Big;
}

/** One of an account's own tips (its history on the "me" page). */
export interface MyTipRow {
  amount: Big;
  usdValue: Big;
  memo: string;
  timestamp: Big;
}

export interface MemberRow {
  id: string;
  creator_id: string;
  guildXp: Big;
  totalTipped: Big;
  totalBacked: Big;
  totalPicked: Big;
  actions: number;
  joinedAt: Big;
  lastActiveAt: Big;
  player?: PersonRow | null;
}

/** The few player fields a guild or clip row needs; `name` is the on-chain stand-in until renamed. */
export interface PersonRow {
  id: string;
  name: string;
  role: Role;
  level: number;
}

export interface BountyRow {
  id: string;
  creator_id: string;
  by: string;
  title: string;
  escrow: Big;
  communityFunds: Big;
  submitEnd: Big;
  voteEnd: Big;
  clipCount: number;
  voteCount: number;
  status: BountyStatus;
  winner_id?: string | null;
  paidOut: Big;
  createdAt: Big;
}

export interface ClipRow {
  id: string;
  bounty_id: string;
  author: string;
  url?: string | null;
  platform?: string | null;
  weight: Big;
  votes: number;
  hidden: boolean;
  won: boolean;
  createdAt: Big;
  authorPlayer?: PersonRow | null;
}

export interface PayoutRow extends ProposalRow {
  attachedTo_id?: string | null;
  returned: boolean;
}

export interface ProtocolRow {
  creators: number;
  players: number;
  totalVolume: Big;
  totalTreasury: Big;
  quests: number;
  battles: number;
}

// ---- mappers ------------------------------------------------------------------------------------

export function mapCreator(r: CreatorRow): Creator {
  const pendingAt = r.pendingEffectiveAt;
  const hasPending =
    r.pendingCreatorBps !== null &&
    r.pendingCreatorBps !== undefined &&
    r.pendingTreasuryBps !== null &&
    r.pendingTreasuryBps !== undefined &&
    r.pendingCommunityBps !== null &&
    r.pendingCommunityBps !== undefined &&
    pendingAt !== null &&
    pendingAt !== undefined;
  return {
    id: r.id,
    owner: r.owner,
    handle: r.handle,
    handleKey: r.handleKey,
    creatorBps: r.creatorBps,
    treasuryBps: r.treasuryBps,
    communityBps: r.communityBps,
    creatorBalance: big(r.creatorBalance),
    // the indexer tracks the liquid part; money put to work counts at what it cost (earned yield shows once it is pulled back out)
    treasuryBalance: big(r.treasuryBalance) + big(r.treasuryInvestedCost),
    communityBalance: big(r.communityBalance),
    creatorBalanceXlm: big(r.creatorBalanceXlm),
    totalReceived: big(r.totalReceived),
    tipCount: r.tipCount,
    createdAt: ms(r.createdAt),
    treasuryInvestedCost: r.treasuryInvestedCost === undefined ? undefined : big(r.treasuryInvestedCost),
    moderators: r.moderators?.map((m) => m.account),
    pendingSplit: hasPending
      ? {
          split: { creatorBps: r.pendingCreatorBps!, treasuryBps: r.pendingTreasuryBps!, communityBps: r.pendingCommunityBps! },
          effectiveAt: ms(pendingAt),
        }
      : undefined,
  };
}

export function mapPlayer(r: PlayerRow): Player {
  return {
    id: r.id,
    name: r.name,
    role: r.role,
    xp: big(r.xp),
    level: r.level,
    totalTipped: big(r.totalTipped),
    totalBacked: big(r.totalBacked),
    totalWon: big(r.totalWon),
    battlesWon: r.battlesWon,
    juryVotes: r.juryVotes,
    enlisted: r.enlisted,
    createdAt: ms(r.createdAt),
  };
}

export function mapQuest(r: QuestRow): Quest {
  return {
    id: r.id,
    creatorId: r.creator_id,
    title: r.title,
    goalDeadline: ms(r.goalDeadline),
    pool: big(r.pool),
    backers: r.backers,
    status: r.status,
    proposedVerdict: r.proposedVerdict,
    proposer: orUndefined(r.proposer),
    proofUrl: orUndefined(r.proofUrl),
    challengeDeadline: msOpt(r.challengeDeadline),
    disputer: orUndefined(r.disputer),
    juryCaseId: orUndefined(r.juryCase_id),
    toCreatorVault: big(r.toCreatorVault),
    toTreasury: big(r.toTreasury),
    refundable: big(r.refundable),
    createdAt: ms(r.createdAt),
    resolvedAt: msOpt(r.resolvedAt),
  };
}

export function mapBattle(r: BattleRow): Battle {
  return {
    id: r.id,
    creatorId: r.creator_id,
    question: r.question,
    sideA: r.sideA,
    sideB: r.sideB,
    closeTime: ms(r.closeTime),
    pointsMode: r.pointsMode,
    poolA: big(r.poolA),
    poolB: big(r.poolB),
    playersA: r.playersA,
    playersB: r.playersB,
    status: r.status,
    proposedVerdict: r.proposedVerdict,
    proposer: orUndefined(r.proposer),
    proofUrl: orUndefined(r.proofUrl),
    challengeDeadline: msOpt(r.challengeDeadline),
    juryCaseId: orUndefined(r.juryCase_id),
    refundAll: r.refundAll,
    toTreasury: big(r.toTreasury),
    winnings: big(r.winnings),
    createdAt: ms(r.createdAt),
    resolvedAt: msOpt(r.resolvedAt),
  };
}

export function mapProposal(r: ProposalRow, names: ReadonlyMap<string, string>): Proposal {
  // an XLM spend's amount is stroops: kept apart so it is never read (or added up) as dollars
  const xlm = r.kind !== "Allocate" && CONTRACTS.xlm && r.asset === CONTRACTS.xlm ? big(r.amount) : undefined;
  return {
    id: r.id,
    creatorId: r.creator_id,
    proposer: r.proposer,
    kind: r.kind ?? "Spend",
    recipient: r.recipient,
    recipientName: names.get(r.recipient),
    amount: xlm === undefined ? big(r.amount) : 0n,
    ...(xlm === undefined ? {} : { xlm }),
    description: r.description,
    endsAt: ms(r.endsAt),
    forWeight: big(r.forWeight),
    againstWeight: big(r.againstWeight),
    voters: r.voters,
    status: r.status,
    createdAt: ms(r.createdAt),
  };
}

/**
 * `deposits` holds the Deposits of the tips in the list, by id: a Tip's `refId` points at its Deposit,
 * which says what asset it was sent in. Its USD value is the amount shown; an XLM tip also keeps
 * its XLM amount. Without its Deposit a tip shows the USD amount the feed row carries.
 */
export function mapActivity(r: ActivityRow, players: ReadonlyMap<string, Player>, deposits: ReadonlyMap<string, DepositRow> = new Map()): Activity {
  // an anonymous tip never takes the name, role or level of any player, whatever `actor` holds
  const anonymous = r.anonymous === true;
  const actor = anonymous ? undefined : players.get(r.actor);
  const deposit = r.kind === "Tip" ? deposits.get(r.refId) : undefined;
  return {
    id: r.id,
    creatorId: r.creator_id ?? "",
    actor: anonymous ? "" : r.actor,
    actorName: anonymous ? ANONYMOUS_NAME : actor?.name,
    actorRole: actor?.role,
    actorLevel: actor?.level,
    anonymous: anonymous || undefined,
    kind: r.kind,
    amount: deposit ? big(deposit.usdValue) : big(r.amount),
    xlm: deposit && CONTRACTS.xlm && deposit.asset === CONTRACTS.xlm ? big(deposit.amount) : undefined,
    refId: r.refId,
    text: r.kind === "BattleResolved" ? battleResultText(r.text) : r.text,
    timestamp: ms(r.timestamp),
    txHash: r.txHash ?? undefined,
  };
}

/** One of an account's tips. Its USD value counts, so XLM tips add up with USDC ones in dollars. */
export function mapMyTip(r: MyTipRow): { amount: Usd; memo: string; at: number } {
  return { amount: big(r.usdValue), memo: r.memo, at: ms(r.timestamp) };
}

/**
 * The indexer words a battle result as "<side> wins!", which misreads when a side is called "No"
 * ("No wins!"). The side's name goes in quotes instead.
 */
export function battleResultText(text: string): string {
  const side = /^(.+) wins!$/s.exec(text)?.[1];
  return side === undefined ? text : `"${side}" won the battle`;
}

/** Gives a player the name they chose (kept off chain); see lib/profile/name.ts. */
export type NameOf = (p: PersonRow) => string;

/** A member row, or null for one whose player is missing (the index never makes those). */
export function mapMember(r: MemberRow, nameOf: NameOf): Member | null {
  if (!r.player) return null;
  return {
    id: r.id,
    creatorId: r.creator_id,
    player: { id: r.player.id, name: nameOf(r.player), role: r.player.role, level: r.player.level },
    guildXp: big(r.guildXp),
    totalTipped: big(r.totalTipped),
    totalBacked: big(r.totalBacked),
    totalPicked: big(r.totalPicked),
    actions: r.actions,
    joinedAt: ms(r.joinedAt),
    lastActiveAt: ms(r.lastActiveAt),
  };
}

export function mapBounty(r: BountyRow): Bounty {
  return {
    id: r.id,
    creatorId: r.creator_id,
    by: r.by,
    title: r.title,
    escrow: big(r.escrow),
    communityFunds: big(r.communityFunds),
    submitEnd: ms(r.submitEnd),
    voteEnd: ms(r.voteEnd),
    clipCount: r.clipCount,
    voteCount: r.voteCount,
    status: r.status,
    winnerClipId: orUndefined(r.winner_id),
    paidOut: big(r.paidOut),
    createdAt: ms(r.createdAt),
  };
}

const PLATFORMS: readonly ClipPlatform[] = ["tiktok", "youtube", "twitch", "instagram", "x"];

export function mapClip(r: ClipRow, nameOf: NameOf): Clip {
  const platform = PLATFORMS.find((p) => p === r.platform);
  return {
    id: r.id,
    bountyId: r.bounty_id,
    author: r.author,
    authorName: r.authorPlayer ? nameOf(r.authorPlayer) : "A viewer",
    authorRole: r.authorPlayer?.role,
    authorLevel: r.authorPlayer?.level,
    // the indexer only stores links it accepted; a link without a known platform is not shown either
    url: platform ? orUndefined(r.url) : undefined,
    platform,
    weight: big(r.weight),
    votes: r.votes,
    hidden: r.hidden,
    won: r.won,
    createdAt: ms(r.createdAt),
  };
}

export function mapPayout(r: PayoutRow): ClipPayout {
  return {
    proposalId: r.id,
    amount: big(r.amount),
    description: r.description,
    status: r.status,
    endsAt: ms(r.endsAt),
    forWeight: big(r.forWeight),
    againstWeight: big(r.againstWeight),
    attachedTo: orUndefined(r.attachedTo_id),
    returned: r.returned,
  };
}

export function mapProtocol(r: ProtocolRow | undefined, questsCompleted: number): ProtocolStats {
  return {
    creators: r?.creators ?? 0,
    players: r?.players ?? 0,
    totalVolume: big(r?.totalVolume),
    totalTreasury: big(r?.totalTreasury),
    quests: r?.quests ?? 0,
    battles: r?.battles ?? 0,
    questsCompleted,
  };
}

/**
 * The plain-words claim a jury is asked to judge. It is what the creator reported, so the jury
 * decides whether to believe it. `market` is the quest or battle the case is about.
 */
export function mapJuryCase(r: JuryCaseRow, market: (QuestRow | BattleRow) | undefined): JuryCase {
  const who = market?.creator?.handle ?? "The creator";
  let claim = `${who} reported a result.`;
  let proofUrl: string | undefined;
  if (market && r.marketType === "Quest") {
    const q = market as QuestRow;
    claim = `${who} says “${q.title}” ${q.proposedVerdict === "Yes" ? "was completed" : "failed"}.`;
    proofUrl = orUndefined(q.proofUrl);
  } else if (market && r.marketType === "Battle") {
    const b = market as BattleRow;
    claim = `${who} says ${b.proposedVerdict === "Yes" ? b.sideA : b.sideB} won “${b.question}”.`;
    proofUrl = orUndefined(b.proofUrl);
  }
  return {
    id: r.id,
    marketType: r.marketType,
    marketId: r.marketId,
    creatorId: r.creator_id,
    claim,
    proofUrl,
    jurors: r.jurors.length,
    deadline: ms(r.deadline),
    yesVotes: r.yesVotes,
    noVotes: r.noVotes,
    resolved: r.resolved,
    verdict: r.verdict,
  };
}

/** One Bard's record for the leaderboard: clips sent, clip bounties won and what those paid. */
export interface ClipStat {
  /** the author's address, lowercased */
  author: string;
  clips: number;
  won: number;
  earned: bigint;
}

/** Adds up clips per author. `paidOut` is the bounty's payout, counted only for the clip that won it. */
export function clipStats(clips: { author: string; won: boolean; paidOut: bigint }[]): ClipStat[] {
  const by = new Map<string, ClipStat>();
  for (const c of clips) {
    const author = c.author.toLowerCase();
    const s = by.get(author) ?? { author, clips: 0, won: 0, earned: 0n };
    s.clips += 1;
    if (c.won) {
      s.won += 1;
      s.earned += c.paidOut;
    }
    by.set(author, s);
  }
  return [...by.values()];
}
