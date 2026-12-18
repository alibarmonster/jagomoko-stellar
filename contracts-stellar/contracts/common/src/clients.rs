//! Cross-contract client traits shared by several contracts. Each task appends the client trait
//! of the contracts it owns here (Registry, Character, Vault, Vault4626, LstLeg, Jury, ...).
use soroban_sdk::{contractclient, contracttype, Address, Env, Symbol, Vec};

/// Reflector asset identifier.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OracleAsset {
    Stellar(Address),
    Other(Symbol),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PriceData {
    pub price: i128,
    pub timestamp: u64,
}

#[contractclient(name = "ReflectorClient")]
pub trait Reflector {
    fn lastprice(env: Env, asset: OracleAsset) -> Option<PriceData>;
    fn decimals(env: Env) -> u32;
}

/// View-only client of `creator_registry`.
#[contractclient(name = "RegistryClient")]
pub trait Registry {
    fn owner_of(env: Env, creator_id: u64) -> Address;
    fn split_of(env: Env, creator_id: u64) -> crate::types::Split;
    fn handle_of(env: Env, creator_id: u64) -> soroban_sdk::String;
    fn is_operator(env: Env, creator_id: u64, account: Address) -> bool;
    fn id_of_owner(env: Env, owner: Address) -> u64;
}

/// Client of `character` (soulbound viewer character with XP).
#[contractclient(name = "CharacterClient")]
pub trait Character {
    /// Requires `caller` to hold `XP_GRANTER`. Returns the XP actually granted (0 = no-op).
    fn grant_xp(
        env: Env,
        caller: Address,
        player: Address,
        amount: u64,
        kind: crate::types::XpKind,
    ) -> u64;
    fn slash_xp(
        env: Env,
        caller: Address,
        player: Address,
        amount: u64,
        kind: crate::types::XpKind,
    );
    fn has_character(env: Env, player: Address) -> bool;
    fn role_of(env: Env, player: Address) -> crate::types::Role;
    fn level_of(env: Env, player: Address) -> u64;
    fn voting_weight(env: Env, player: Address) -> u64;
    fn xp_of(env: Env, player: Address) -> u64;
}

/// Client of `split_vault`.
#[contractclient(name = "VaultClient")]
pub trait Vault {
    fn deposit(env: Env, from: Address, creator_id: u64, amount: i128, memo: soroban_sdk::String);
    fn tip_xlm(env: Env, from: Address, creator_id: u64, amount: i128, memo: soroban_sdk::String);
    fn quote_xlm(env: Env, amount: i128) -> i128;
    fn fund_treasury(
        env: Env,
        from: Address,
        creator_id: u64,
        amount: i128,
        reason: soroban_sdk::String,
    );
    fn withdraw_creator(
        env: Env,
        owner: Address,
        creator_id: u64,
        asset: Address,
        to: Address,
    ) -> i128;
    fn spend_treasury(
        env: Env,
        caller: Address,
        creator_id: u64,
        asset: Address,
        to: Address,
        amount: i128,
    );
    fn spend_community(
        env: Env,
        caller: Address,
        creator_id: u64,
        to: Address,
        amount: i128,
    ) -> i128;
    fn buckets(env: Env, creator_id: u64, asset: Address) -> crate::types::Buckets;
    fn set_strategy(env: Env, admin: Address, strategy: Option<Address>);
    fn set_treasury_target(env: Env, caller: Address, creator_id: u64, bps: u32);
    fn rebalance(env: Env, creator_id: u64) -> bool;
    fn exit_strategy(env: Env, admin: Address, creator_id: u64);
    fn invested_value(env: Env, creator_id: u64) -> i128;
    fn treasury_total(env: Env, creator_id: u64, asset: Address) -> i128;
    fn treasury_target_bps(env: Env, creator_id: u64) -> u32;
    fn strategy(env: Env) -> Option<Address>;
    fn usdc(env: Env) -> Address;
}

/// The mint entrypoint of `mock_usdc` (the strategies mint their simulated yield).
#[contractclient(name = "MintClient")]
pub trait Mint {
    fn mint(env: Env, minter: Address, to: Address, amount: i128);
}

/// ERC-4626-style vault over one asset, decimals offset 3 (`mock_yield_vault`, `pool_vault`).
/// `deposit` pulls `assets` from `from` with `token.transfer(from, vault, assets)`, so a
/// contract depositor calls `common::auth::authorize_transfer` first.
#[contractclient(name = "Vault4626Client")]
pub trait Vault4626 {
    fn asset(env: Env) -> Address;
    /// Returns the shares minted to `from`.
    fn deposit(env: Env, from: Address, assets: i128) -> i128;
    /// Returns the assets paid to `to`.
    fn redeem(env: Env, owner: Address, shares: i128, to: Address) -> i128;
    /// Returns the shares burned (rounded up).
    fn withdraw(env: Env, owner: Address, assets: i128, to: Address) -> i128;
    fn preview_redeem(env: Env, shares: i128) -> i128;
    /// Rounded up.
    fn preview_withdraw(env: Env, assets: i128) -> i128;
    fn preview_deposit(env: Env, assets: i128) -> i128;
    fn balance(env: Env, owner: Address) -> i128;
    fn total_assets(env: Env) -> i128;
    fn total_supply(env: Env) -> i128;
}

/// Liquid staking leg of `pool_vault` (`mock_lst_leg`). Only the bound pool moves money.
#[contractclient(name = "LstLegClient")]
pub trait LstLeg {
    fn asset(env: Env) -> Address;
    fn bind(env: Env, admin: Address, pool: Address);
    fn deposit(env: Env, pool: Address, usd_in: i128);
    fn withdraw(env: Env, pool: Address, usd_out: i128, to: Address);
    fn total_value(env: Env) -> i128;
    fn preview_value_added(env: Env, usd_in: i128) -> i128;
    fn apr_bps(env: Env) -> u32;
    fn instant_fee_bps(env: Env) -> u32;
    fn unbonding_period(env: Env) -> u64;
}

/// Client of `jury`. Selection is two-step because Soroban forbids re-entry: the client calls
/// `open_case` (role `CLIENT`) to get candidates, drops its own participants locally, then calls
/// `seat` with at most `jurors_per_case` of them.
#[contractclient(name = "JuryClient")]
pub trait Jury {
    /// Returns `(case_id, candidates)`.
    fn open_case(env: Env, client: Address, market_id: u64, creator_id: u64)
        -> (u64, Vec<Address>);
    fn seat(env: Env, client: Address, case_id: u64, jurors: Vec<Address>);
    fn get_case(env: Env, case_id: u64) -> crate::types::Case;
    fn jurors_per_case(env: Env) -> u32;
}

/// Implemented by every jury client (quests, battles). The jury calls `on_jury_verdict` last in
/// `resolve`; the implementation must check its caller with `stored_jury.require_auth()`.
#[contractclient(name = "ClientCallbackClient")]
pub trait ClientCallback {
    fn is_participant(env: Env, market_id: u64, account: Address) -> bool;
    fn on_jury_verdict(env: Env, market_id: u64, verdict: crate::types::Verdict);
}

/// View client of `community_treasury`.
#[contractclient(name = "TreasuryClient")]
pub trait Treasury {
    fn get_proposal(env: Env, id: u64) -> crate::types::Proposal;
}
