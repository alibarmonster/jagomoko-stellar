//! Mock Reflector (SEP-40) price oracle for tests and localnet only.
//!
//! WARNING: no authorization at all. Anyone can set or clear the price. Never deploy this on a
//! public network. It returns the same price for every asset.
#![no_std]

use common::clients::{OracleAsset, PriceData};
use soroban_sdk::{contract, contractimpl, contracttype, Env};

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Decimals,
    Price,
}

#[contract]
pub struct MockReflector;

#[contractimpl]
impl MockReflector {
    pub fn __constructor(e: Env, decimals: u32) {
        e.storage().instance().set(&DataKey::Decimals, &decimals);
    }

    /// Sets the price returned for every asset. No auth (test/localnet only).
    pub fn set_price(e: Env, price: i128, timestamp: u64) {
        e.storage()
            .instance()
            .set(&DataKey::Price, &PriceData { price, timestamp });
    }

    /// Makes `lastprice` return `None`. No auth (test/localnet only).
    pub fn clear_price(e: Env) {
        e.storage().instance().remove(&DataKey::Price);
    }

    /// No auth (test/localnet only).
    pub fn set_decimals(e: Env, d: u32) {
        e.storage().instance().set(&DataKey::Decimals, &d);
    }

    /// Ignores `asset`.
    pub fn lastprice(e: Env, _asset: OracleAsset) -> Option<PriceData> {
        e.storage().instance().get(&DataKey::Price)
    }

    pub fn decimals(e: Env) -> u32 {
        e.storage().instance().get(&DataKey::Decimals).unwrap_or(0)
    }

    /// Seconds between price updates (Reflector's usual 5 minutes).
    pub fn resolution(_e: Env) -> u32 {
        300
    }
}
