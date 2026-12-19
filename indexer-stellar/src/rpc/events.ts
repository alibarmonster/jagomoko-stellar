// Every `#[contractevent]` struct of the indexed contracts, keyed by contract name (as in
// deployment.json and Envio's config.yaml) and then by the event's first topic: the snake_case symbol
// soroban-sdk derives from the struct name. `event` is the struct name, which is the Solidity event
// name handlers register with. `topics` are the `#[topic]` fields after the symbol, in declaration
// order; `data` are the remaining fields, sent as a map keyed by field name (the default data_format).
// Spelled out by hand on purpose: a mechanical snake → Pascal conversion gets acronyms wrong
// (xp_changed is XPChanged). test/decode.test.ts checks this table against the Rust sources.

export type EventSpec = { readonly event: string; readonly topics: readonly string[]; readonly data: readonly string[] };

/** Published by QuestEscrow and PredictionBattle through common::resolver. */
const RESOLVER_EVENTS: Readonly<Record<string, EventSpec>> = {
  outcome_proposed: { event: "OutcomeProposed", topics: ["market_id", "proposer"], data: ["verdict", "proof_uri", "challenge_deadline"] },
  outcome_disputed: { event: "OutcomeDisputed", topics: ["market_id", "disputer"], data: ["case_id"] },
  market_resolved: { event: "MarketResolved", topics: ["market_id"], data: ["verdict"] },
};

export const EVENT_TABLE: Readonly<Record<string, Readonly<Record<string, EventSpec>>>> = {
  CreatorRegistry: {
    creator_registered: { event: "CreatorRegistered", topics: ["creator_id", "owner"], data: ["handle", "creator_bps", "treasury_bps", "community_bps"] },
    split_change_queued: { event: "SplitChangeQueued", topics: ["creator_id"], data: ["creator_bps", "treasury_bps", "community_bps", "effective_at"] },
    split_changed: { event: "SplitChanged", topics: ["creator_id"], data: ["creator_bps", "treasury_bps", "community_bps"] },
    moderator_set: { event: "ModeratorSet", topics: ["creator_id", "moderator"], data: ["enabled"] },
  },
  Character: {
    character_minted: { event: "CharacterMinted", topics: ["player", "token_id"], data: ["role", "name"] },
    xp_changed: { event: "XPChanged", topics: ["player", "token_id"], data: ["new_xp", "delta", "kind"] },
  },
  SplitVault: {
    deposited: { event: "Deposited", topics: ["creator_id", "from"], data: ["asset", "amount", "usd_value", "creator_cut", "treasury_cut", "community_cut", "memo"] },
    treasury_funded: { event: "TreasuryFunded", topics: ["creator_id", "from"], data: ["amount", "reason"] },
    creator_withdrawn: { event: "CreatorWithdrawn", topics: ["creator_id", "to"], data: ["asset", "amount"] },
    treasury_spent: { event: "TreasurySpent", topics: ["creator_id", "to"], data: ["asset", "amount"] },
    community_spent: { event: "CommunitySpent", topics: ["creator_id", "to"], data: ["amount"] },
    strategy_set: { event: "StrategySet", topics: ["strategy"], data: [] },
    treasury_target_set: { event: "TreasuryTargetSet", topics: ["creator_id"], data: ["bps"] },
    treasury_invested: { event: "TreasuryInvested", topics: ["creator_id"], data: ["assets", "shares"] },
    treasury_divested: { event: "TreasuryDivested", topics: ["creator_id"], data: ["assets", "shares"] },
  },
  Jury: {
    juror_enlisted: { event: "JurorEnlisted", topics: ["juror"], data: [] },
    juror_left: { event: "JurorLeft", topics: ["juror"], data: [] },
    case_opened: { event: "CaseOpened", topics: ["case_id", "client", "market_id"], data: ["creator_id", "jurors", "deadline"] },
    jury_voted: { event: "JuryVoted", topics: ["case_id", "juror"], data: ["verdict"] },
    case_resolved: { event: "CaseResolved", topics: ["case_id"], data: ["verdict", "yes_votes", "no_votes"] },
    juror_rewarded: { event: "JurorRewarded", topics: ["case_id", "juror"], data: ["fee"] },
    params_set: { event: "ParamsSet", topics: [], data: ["min_level", "jurors_per_case", "vote_window", "juror_fee"] },
  },
  QuestEscrow: {
    quest_created: { event: "QuestCreated", topics: ["quest_id", "creator_id"], data: ["title", "goal_deadline"] },
    quest_backed: { event: "QuestBacked", topics: ["quest_id", "backer"], data: ["amount", "new_pool"] },
    quest_settled: { event: "QuestSettled", topics: ["quest_id"], data: ["verdict", "to_creator_vault", "to_treasury", "refundable"] },
    quest_claimed: { event: "QuestClaimed", topics: ["quest_id", "backer"], data: ["refund"] },
    ...RESOLVER_EVENTS,
  },
  PredictionBattle: {
    battle_created: { event: "BattleCreated", topics: ["battle_id", "creator_id"], data: ["question", "side_a", "side_b", "close_time", "points_mode"] },
    battle_joined: { event: "BattleJoined", topics: ["battle_id", "player"], data: ["side", "amount", "pool_a", "pool_b"] },
    battle_settled: { event: "BattleSettled", topics: ["battle_id"], data: ["verdict", "refund_all", "to_treasury", "winnings"] },
    battle_claimed: { event: "BattleClaimed", topics: ["battle_id", "player"], data: ["payout", "xp"] },
    ...RESOLVER_EVENTS,
  },
  CommunityTreasury: {
    proposal_created: {
      event: "ProposalCreated",
      topics: ["proposal_id", "creator_id", "proposer"],
      data: ["kind", "asset", "recipient", "amount", "description", "ends_at"],
    },
    proposal_voted: { event: "ProposalVoted", topics: ["proposal_id", "voter"], data: ["support", "weight"] },
    proposal_finalized: { event: "ProposalFinalized", topics: ["proposal_id"], data: ["status"] },
  },
  ClipBoard: {
    bounty_created: { event: "BountyCreated", topics: ["bounty_id", "creator_id", "by"], data: ["title", "reward", "submit_end", "vote_end"] },
    bounty_funded: { event: "BountyFunded", topics: ["bounty_id", "proposal_id"], data: ["amount"] },
    proposal_funds_returned: { event: "ProposalFundsReturned", topics: ["proposal_id", "creator_id"], data: ["amount"] },
    clip_submitted: { event: "ClipSubmitted", topics: ["clip_id", "bounty_id", "author"], data: ["url"] },
    clip_voted: { event: "ClipVoted", topics: ["clip_id", "bounty_id", "voter"], data: ["weight"] },
    clip_hidden: { event: "ClipHidden", topics: ["clip_id", "bounty_id"], data: ["hidden"] },
    bounty_won: { event: "BountyWon", topics: ["bounty_id", "clip_id", "author"], data: ["amount"] },
    bounty_refunded: { event: "BountyRefunded", topics: ["bounty_id"], data: ["to_funder", "to_treasury"] },
  },
};

/** The contracts the worker indexes (no tokens, oracle or yield mocks: no handler reads them). */
export const INDEXED_CONTRACTS: readonly string[] = Object.keys(EVENT_TABLE);
