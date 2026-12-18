//! Practice-gold tap: mints 100 mUSDC per claim, once an hour per address. Holds no balance; it
//! must be a minter on mock_usdc.
#![no_std]

use common::ttl;
use soroban_sdk::{
    contract, contractclient, contracterror, contractevent, contractimpl, contracttype, Address,
    Env,
};

#[cfg(test)]
mod test;

/// 100 mUSDC (6 decimals).
pub const AMOUNT: i128 = 100_000_000;
/// One hour, in seconds.
pub const COOLDOWN: u64 = 3600;

/// Minimal view of mock_usdc used by the faucet.
#[contractclient(name = "MintClient")]
pub trait Mint {
    fn mint(env: Env, minter: Address, to: Address, amount: i128);
}

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    Cooldown = 10,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Token,
    LastClaim(Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Claimed {
    #[topic]
    pub to: Address,
    pub amount: i128,
}

#[contract]
pub struct PracticeFaucet;

#[contractimpl]
impl PracticeFaucet {
    pub fn __constructor(e: Env, token: Address) {
        ttl::bump_instance(&e);
        e.storage().instance().set(&DataKey::Token, &token);
    }

    /// Mints `AMOUNT` to `to`. Fails with `Cooldown` if `to` claimed less than an hour ago; read
    /// `next_claim_at` for the retry time (contract errors cannot carry data).
    pub fn claim(e: Env, to: Address) -> Result<i128, Error> {
        ttl::bump_instance(&e);
        to.require_auth();
        let now = e.ledger().timestamp();
        let key = DataKey::LastClaim(to.clone());
        if let Some(last) = e.storage().persistent().get::<_, u64>(&key) {
            if now < last + COOLDOWN {
                return Err(Error::Cooldown);
            }
        }
        e.storage().persistent().set(&key, &now);
        ttl::bump_persistent(&e, &key);
        let token: Address = e.storage().instance().get(&DataKey::Token).unwrap();
        MintClient::new(&e, &token).mint(&e.current_contract_address(), &to, &AMOUNT);
        Claimed { to, amount: AMOUNT }.publish(&e);
        Ok(AMOUNT)
    }

    /// Earliest timestamp `to` may claim again; 0 if `to` has never claimed.
    pub fn next_claim_at(e: Env, to: Address) -> u64 {
        ttl::bump_instance(&e);
        e.storage()
            .persistent()
            .get::<_, u64>(&DataKey::LastClaim(to))
            .map(|last| last + COOLDOWN)
            .unwrap_or(0)
    }
}
