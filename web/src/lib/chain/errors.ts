import { CONTRACTS } from "./config";
import { COMMON_ERRORS, CONTRACT_ERRORS, XLM_ERRORS, type ErrorContract } from "./spec";

/**
 * Turns anything that can go wrong (a contract error, a cancelled passkey, a relayer problem, a dropped
 * connection) into one plain sentence. Viewers never see "HostError", "Error(Contract, #14)", a contract
 * id or a hash.
 */

const BY_NAME: Record<string, string> = {
  AlreadyEnlisted: "You are already on the jury list.",
  AlreadyHasCharacter: "You already have a character.",
  AlreadyRegistered: "You already have a guild.",
  AlreadySubmitted: "You already sent a clip for this bounty.",
  AlreadyResolved: "This one is already settled.",
  AlreadyVoted: "You already voted on this.",
  BadAmount: "That amount doesn't work here. Check the number and try again.",
  BadCloseTime: "That time isn't valid.",
  BadDeadline: "That time isn't valid.",
  BadSide: "Pick a side first.",
  BadVerdict: "Choose yes or no.",
  BattleClosed: "Picks are closed for this battle.",
  BattleStillOpen: "This battle is still open.",
  BadWindow: "Those times don't work. Give clips and votes at least a minute each, and end within 30 days.",
  BountyClosed: "This bounty is closed.",
  ChallengeWindowClosed: "The window to dispute this has closed.",
  ChallengeWindowOpen: "The dispute window is still open. Try again when it ends.",
  ClipIsHidden: "The creator hid that clip.",
  HandleTaken: "That name is taken.",
  InsufficientBalance: "There isn't enough there.",
  InvalidAllocation: "That share is too high. The community can put up to 50% of the treasury to work.",
  InvalidDescription: "Tell the community what it's for, in a sentence or two.",
  InvalidHandle: "That name isn't allowed.",
  InvalidName: "Pick a name between 1 and 24 characters.",
  InvalidSplit: "The split has to add up to 100%, with at least 2% for the community.",
  InvalidText: "Ask a question and name both sides, keeping each one short.",
  InvalidTitle: "Give it a title (up to 80 characters).",
  InvalidUrl: "Paste the full https:// link to your clip.",
  InvalidTarget: "That share is too high. The community can put up to 50% of the treasury to work.",
  NoCharacter: "Create your character first.",
  NoPendingSplit: "There is no change waiting.",
  NoStrategy: "There's nothing to put the treasury into yet.",
  NoWeight: "You need some XP to vote. Back a quest or send a tip first.",
  NotAPayout: "That community payout hasn't reached the clip board yet.",
  NotAllowed: "You can't do that in this bounty.",
  NotBard: "Only Bards can send clips.",
  NotActive: "That isn't open any more.",
  NotCreator: "Only the creator can do that.",
  NotEligible: "You need to be a Judge at level 5 or higher.",
  NotEnlisted: "You aren't on the jury list.",
  NotJuror: "You weren't picked for this jury.",
  NotOperator: "Only the creator or a moderator can do that.",
  NotParticipant: "Only people who took part can do that.",
  NotResolved: "That isn't settled yet.",
  NotSeated: "The jury for this case hasn't been picked yet.",
  NothingToClaim: "There's nothing to claim here.",
  OperatorCannotPlay: "Creators and moderators can't play in their own guild.",
  OwnClip: "You can't vote for your own clip.",
  ProposalUsed: "That community payout was already used.",
  QuestClosed: "Backing is closed for this quest.",
  SideLocked: "You already picked the other side.",
  StrategyInUse: "That can't change while money is in it.",
  SubmissionsClosed: "Clips are closed for this bounty.",
  TooEarly: "It's too early. Try again a bit later.",
  TooManyClips: "This bounty already has 50 clips.",
  UnknownBattle: "We couldn't find that battle.",
  UnknownBounty: "We couldn't find that bounty.",
  UnknownCase: "We couldn't find that case.",
  UnknownClip: "We couldn't find that clip.",
  UnknownCreator: "We couldn't find that guild.",
  UnknownProposal: "We couldn't find that proposal.",
  UnknownQuest: "We couldn't find that quest.",
  VotingActive: "Voting is still open.",
  VotingClosed: "Voting has ended.",
  VotingEnded: "Voting has ended.",
  WrongAsset: "That doesn't use the same money.",
  WrongCreator: "That payout belongs to another guild.",
  WrongStage: "That can't be done at this stage.",
  ZeroAmount: "Enter an amount greater than zero.",
  Cooldown: "Practice gold is on cooldown. You can claim more in about an hour.",
  NotAuthorized: "You can't do that.",
  Overflow: "That number is too large.",
  InvalidMix: "That share is too high for liquid staking.",
  // XLM tips, priced by Reflector in the vault
  PriceUnavailable: "XLM tips are paused: there's no XLM price right now. Try again later, or tip in USDC.",
  PriceStale: "The XLM price is out of date. Try again in a few minutes, or tip in USDC.",
  BadPrice: "XLM tips are paused: the XLM price looks wrong right now. Try again later, or tip in USDC.",
  TipTooSmall: "Tips start at $1.",
  TipTooLarge: "Tips go up to $100 each.",
};

/** Where a name means something more specific on one contract. */
const BY_CONTRACT_NAME: Partial<Record<ErrorContract | "xlm", Record<string, string>>> = {
  // the practice gold token
  usd: {
    InsufficientBalance: "You need more practice gold for that.",
    InsufficientAllowance: "Something went wrong with the payment. Try again.",
  },
  xlm: {
    BalanceError: "You need more XLM for that.",
    AccountMissingError: "That account doesn't exist on Stellar yet.",
    TrustlineMissingError: "That account can't receive this yet.",
    NegativeAmountError: "Enter an amount greater than zero.",
  },
};

const RELAY_OFF_TEXT = "Transactions are off on this server. Add CHANNELS_API_KEY to turn them on (see the README).";

/** What the viewer reads when this server has no fee relay (CHANNELS_API_KEY unset): nothing can be sent. */
export const RELAY_OFF = RELAY_OFF_TEXT;

/** [pattern on the error text, message]. Checked in order, first match wins. */
const BY_TEXT: [RegExp, string][] = [
  // a passkey prompt the viewer closed (WebAuthn says NotAllowedError, also on its own timeout)
  [/NotAllowedError|timed out or was not allowed|user (rejected|denied|cancel)|rejected the request|request (was )?(rejected|denied)|cancell?ed/i, "Cancelled."],
  [/NotSupportedError|webauthn is not supported|PublicKeyCredential is not defined/i, "This browser can't use passkeys. Try Chrome, Safari or Edge."],
  [/invalid (email )?(verification |login )?code|incorrect (verification )?code|code (is )?(invalid|incorrect|expired)|too many attempts/i, "That code isn't right, or it expired. Check it and try again."],
  [/rate limit|too many requests|\b429\b/i, "Slow down a little, then try again."],
  // Channels took the transaction but stopped waiting for it: it may still land, so no blind retry
  [/it may still submit|WAIT_TIMEOUT/i, "This is taking longer than usual. Check again in a minute before you try again."],
  // Channels' pool is busy, or the signature would expire before it could be sent: a retry fixes both
  [/too many transactions queued|POOL_CAPACITY|signatureExpirationLedger too close/i, "That didn't go through. Try again in a moment."],
  // the relay is switched off on this server, or refuses this call: retrying will not change either
  [/RELAY_NOT_CONFIGURED|fee relay is not configured|CHANNELS_API_KEY is not set/i, RELAY_OFF_TEXT],
  [/POLICY_REJECTED|not covered by the relay/i, "The app doesn't cover the fee for this action, so it wasn't sent."],
  // the relay (/api/relay, lib/server/relay-proxy.ts) and OpenZeppelin Channels behind it pay the fee
  [/\brelay|\bchannels?\b|insufficient ?fee|tx_?insufficient_?fee|sponsor|daily limit|quota|exceeds remaining budget|FEE_LIMIT_EXCEEDED/i, "We couldn't cover the network fee just now. Try again in a moment."],
  [/tx_?bad_?seq|tx_?too_?late|tx_?too_?early|already known|try_again_later|TRY_AGAIN_LATER/i, "That didn't go through. Try again in a moment."],
  [/failed to fetch|networkerror|network request failed|timed? ?out|offline|ECONN|socket hang up|ENOTFOUND/i, "Can't reach the network. Check your connection and try again."],
  [/not (yet )?deployed/i, "This isn't switched on yet."],
  [/HostError|Error\(\w+, ?[#\w]+\)|tx_?failed|txFailed|reverted|trapped/i, "That didn't go through. Check the details and try again."],
];

export const GENERIC_ERROR = "Something went wrong. Please try again.";

/** An error whose message is already written for the viewer; friendlyError passes it through untouched. */
export class FriendlyError extends Error {}

/** Everything readable from an error and the errors that caused it, plus the contract a read was sent to. */
function inspect(error: unknown): { text: string; contractId?: string } {
  const parts: string[] = [];
  let contractId: string | undefined;
  const seen = new Set<unknown>();
  let current: unknown = error;
  for (let depth = 0; current && depth < 8 && !seen.has(current); depth++) {
    seen.add(current);
    if (typeof current === "string") {
      parts.push(current);
      break;
    }
    const e = current as { message?: unknown; name?: unknown; details?: unknown; cause?: unknown; contractId?: unknown };
    for (const key of ["name", "message", "details"] as const) {
      const v = e[key];
      if (typeof v === "string") parts.push(v);
    }
    if (typeof e.contractId === "string") contractId ??= e.contractId;
    current = e.cause;
  }
  return { text: parts.join("\n"), contractId };
}

const ID_TO_CONTRACT = new Map<string, ErrorContract | "xlm">(
  (Object.entries(CONTRACTS) as [keyof typeof CONTRACTS, string][]).flatMap(([key, id]) =>
    id && key !== "reflector" ? [[id, key as ErrorContract | "xlm"] as const] : [],
  ),
);

function nameIn(contract: ErrorContract | "xlm", code: number): string | undefined {
  if (contract === "xlm") return XLM_ERRORS[code];
  return COMMON_ERRORS[code] ?? CONTRACT_ERRORS[contract][code];
}

/**
 * The message for a contract error code. The diagnostic log lists events newest first, so its last
 * error event is the contract the failure started in (an outer contract repeats the same code). Without
 * a contract in the text, the one a read was sent to (`contractId`), then the contract that was called.
 * With no contract at all, a code is used only when every contract agrees on what it means.
 */
function contractError(text: string, contractId: string | undefined): { name: string; contract?: ErrorContract | "xlm" } | undefined {
  const codeMatch = /Error\(Contract, ?#(\d+)\)/.exec(text);
  if (!codeMatch) return undefined;
  const code = Number(codeMatch[1]);

  const origins = [...text.matchAll(/contract:(C[A-Z2-7]{55})[^\n]*Error\(Contract, ?#(\d+)\)/g)];
  const origin = origins.at(-1);
  const called = /fn_call, ?(C[A-Z2-7]{55})/.exec(text)?.[1];
  const id = origin?.[1] ?? contractId ?? called;
  const errorCode = origin ? Number(origin[2]) : code;

  let name: string | undefined;
  let contract: ErrorContract | "xlm" | undefined;
  if (id) {
    contract = ID_TO_CONTRACT.get(id);
    name = contract ? nameIn(contract, errorCode) : undefined;
  } else {
    const names = new Set((Object.keys(CONTRACT_ERRORS) as ErrorContract[]).map((c) => nameIn(c, errorCode)).filter(Boolean));
    name = names.size === 1 ? [...names][0] : undefined;
  }
  return name ? { name, contract } : undefined;
}

function contractMessage(text: string, contractId: string | undefined): string | undefined {
  const found = contractError(text, contractId);
  if (!found) return undefined;
  return (found.contract && BY_CONTRACT_NAME[found.contract]?.[found.name]) ?? BY_NAME[found.name];
}

/** The contract error's name (e.g. "PriceStale"), found the same way friendlyError finds it; undefined if it is not one. */
export function contractErrorName(error: unknown): string | undefined {
  const { text, contractId } = inspect(error);
  return contractError(text, contractId)?.name;
}

export function friendlyError(error: unknown): string {
  if (error instanceof FriendlyError) return error.message;
  const { text, contractId } = inspect(error);

  const fromContract = contractMessage(text, contractId);
  if (fromContract) return fromContract;

  for (const [pattern, message] of BY_TEXT) if (pattern.test(text)) return message;
  return GENERIC_ERROR;
}
