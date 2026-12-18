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
