import type { Contracts } from "./config";

/**
 * The error codes each contract can fail with (`Error(Contract, #n)`), copied from the
 * `#[contracterror]` enums in contracts-stellar/contracts (spec.test.ts checks them against the Rust
 * sources, so they cannot drift). Codes 1-5 are shared through the `common` crate; each contract's own
 * codes start at 10, so the same number means different things on different contracts.
 */

/** `common::CommonError`: any contract (roles and checked math). */
export const COMMON_ERRORS: Record<number, string> = {
  1: "NotAuthorized",
  2: "Overflow",
};

/** `common::resolver::ResolverError`: the propose / challenge / finalize flow of quests and battles. */
const RESOLVER: Record<number, string> = {
  3: "WrongStage",
  4: "ChallengeWindowOpen",
  5: "ChallengeWindowClosed",
};

export type ErrorContract = Exclude<keyof Contracts, "xlm" | "reflector">;

export const CONTRACT_ERRORS: Record<ErrorContract, Record<number, string>> = {
  registry: {
    10: "InvalidSplit",
    11: "HandleTaken",
    12: "InvalidHandle",
    13: "AlreadyRegistered",
    14: "NotCreator",
    15: "NoPendingSplit",
    16: "TooEarly",
    17: "UnknownCreator",
  },
  character: {
    10: "AlreadyHasCharacter",
    11: "InvalidName",
    12: "NoCharacter",
  },
  vault: {
    10: "ZeroAmount",
    11: "NotCreator",
    12: "InsufficientBalance",
    13: "PriceUnavailable",
    14: "PriceStale",
    15: "BadPrice",
    16: "TipTooSmall",
    17: "TipTooLarge",
    18: "InvalidTarget",
    19: "NoStrategy",
    20: "StrategyInUse",
    21: "WrongAsset",
  },
  jury: {
    10: "NotEligible",
    11: "AlreadyEnlisted",
    12: "NotEnlisted",
    13: "NotJuror",
    14: "AlreadyVoted",
    15: "VotingClosed",
    16: "BadVerdict",
    17: "TooEarly",
    18: "AlreadyResolved",
    19: "NotClient",
    20: "AlreadySeated",
    21: "NotCandidate",
    22: "DuplicateJuror",
    23: "TooManyJurors",
    24: "NotSeated",
    25: "UnknownCase",
  },
  quests: {
    ...RESOLVER,
    10: "NotOperator",
    11: "BadDeadline",
    12: "QuestClosed",
    13: "ZeroAmount",
    14: "NotResolved",
    15: "NothingToClaim",
    16: "UnknownQuest",
    17: "NotParticipant",
    18: "InvalidTitle",
  },
  battles: {
    ...RESOLVER,
    10: "NotOperator",
    11: "OperatorCannotPlay",
    12: "BadCloseTime",
    13: "BadSide",
    14: "BattleClosed",
    15: "BattleStillOpen",
    16: "SideLocked",
    17: "BadAmount",
    18: "NotResolved",
    19: "NothingToClaim",
    20: "UnknownBattle",
    21: "NotParticipant",
    22: "InvalidText",
    23: "ZeroAmount",
  },
  treasury: {
    10: "NoCharacter",
    11: "NoWeight",
    12: "ZeroAmount",
    13: "VotingEnded",
    14: "VotingActive",
    15: "AlreadyVoted",
    16: "NotActive",
    17: "NotCreator",
    18: "InvalidAllocation",
    19: "NoStrategy",
    20: "InvalidDescription",
    21: "UnknownProposal",
  },
  clips: {
    10: "NotOperator",
    11: "NotAllowed",
    12: "InvalidTitle",
    13: "BadWindow",
    14: "UnknownBounty",
    15: "UnknownClip",
    16: "BountyClosed",
    17: "SubmissionsClosed",
    18: "VotingClosed",
    19: "VotingActive",
    20: "NoCharacter",
    21: "NotBard",
    22: "AlreadySubmitted",
    23: "TooManyClips",
    24: "InvalidUrl",
    25: "ClipIsHidden",
    26: "OwnClip",
    27: "AlreadyVoted",
    28: "NoWeight",
    29: "ProposalUsed",
    30: "NotAPayout",
    31: "WrongCreator",
    32: "ZeroAmount",
  },
  usd: {
    10: "ZeroAmount",
    11: "InsufficientBalance",
    12: "InsufficientAllowance",
    13: "InvalidExpiration",
  },
  practiceFaucet: {
    10: "Cooldown",
  },
  yieldVault: {
    10: "ZeroAmount",
    11: "AprTooHigh",
    12: "InsufficientShares",
  },
  lstLeg: {
    10: "ZeroAmount",
    11: "NotPool",
    12: "AlreadyBound",
    13: "NotEnoughValue",
    14: "AprTooHigh",
    15: "FeeTooHigh",
  },
  pool: {
    10: "ZeroAmount",
    11: "NotDepositor",
    12: "InvalidMix",
    13: "WrongAsset",
    14: "InsufficientShares",
  },
};

/**
 * The native XLM Stellar Asset Contract is built into the host, not one of ours: the codes of its
 * `ContractError` (soroban-env-host) that a tip can hit.
 */
export const XLM_ERRORS: Record<number, string> = {
  6: "AccountMissingError",
  8: "NegativeAmountError",
  10: "BalanceError",
  13: "TrustlineMissingError",
};

/** Where each table comes from, under contracts-stellar/contracts/ (read by spec.test.ts). */
export const ERROR_SOURCES: Record<ErrorContract, readonly string[]> = {
  registry: ["creator_registry/src/lib.rs"],
  character: ["character/src/lib.rs"],
  vault: ["split_vault/src/lib.rs"],
  jury: ["jury/src/lib.rs"],
  quests: ["quest_escrow/src/lib.rs", "common/src/resolver.rs"],
  battles: ["prediction_battle/src/lib.rs", "common/src/resolver.rs"],
  treasury: ["community_treasury/src/lib.rs"],
  clips: ["clip_board/src/lib.rs"],
  usd: ["mock_usdc/src/lib.rs"],
  practiceFaucet: ["practice_faucet/src/lib.rs"],
  yieldVault: ["mock_yield_vault/src/lib.rs"],
  lstLeg: ["mock_lst_leg/src/lib.rs"],
  pool: ["pool_vault/src/lib.rs"],
};
