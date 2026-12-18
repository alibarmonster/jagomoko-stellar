//! Cross-contract client traits shared by several contracts. Later tasks append the client trait
//! of each contract they own here (Registry, Character, Vault, Jury, ...). Only the Reflector
//! oracle (SEP-40) client exists so far.
use soroban_sdk::{contractclient, contracttype, Address, Env, Symbol};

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
}
