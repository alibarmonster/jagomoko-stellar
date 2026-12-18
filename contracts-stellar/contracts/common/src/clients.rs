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
