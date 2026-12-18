//! Testnet stand-in for a yield strategy: an ERC-4626-style vault over mUSDC whose share price
//! rises at a simulated APR. Port of `MockYieldVault.sol`.
//!
//! Yield is minted (this vault must be a mUSDC minter) when the vault is touched. Until then it
//! is counted virtually in `total_assets`, so previews and conversions stay consistent. Share
//! math uses decimals offset 3 (virtual shares), which defeats the first-depositor attack.
#![no_std]

use common::{
    clients::MintClient,
    math::{mul_div_floor_or_err, to_assets, to_shares},
    roles, ttl,
    types::BPS,
};
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, token::TokenClient,
    Address, Env,
};

#[cfg(test)]
mod test;

/// Demo knob: lets the admin crank yield up so it is visible within minutes.
pub const MAX_APR_BPS: u32 = 1_000_000;
/// Seconds in the 365-day year the APR is quoted over.
pub const YEAR: u64 = 31_536_000;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    ZeroAmount = 10,
    AprTooHigh = 11,
    InsufficientShares = 12,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Usdc,
    Apr,
    LastAccrual,
    Supply,
    Shares(Address),
}

fn usdc(e: &Env) -> Address {
    e.storage().instance().get(&DataKey::Usdc).unwrap()
}

fn apr(e: &Env) -> u32 {
    e.storage().instance().get(&DataKey::Apr).unwrap_or(0)
}

fn set_apr_unchecked(e: &Env, bps: u32) {
    if bps > MAX_APR_BPS {
        panic_with_error!(e, Error::AprTooHigh);
    }
    e.storage().instance().set(&DataKey::Apr, &bps);
}

fn supply(e: &Env) -> i128 {
    e.storage().instance().get(&DataKey::Supply).unwrap_or(0)
}

fn shares_of(e: &Env, who: &Address) -> i128 {
    let key = DataKey::Shares(who.clone());
    match e.storage().persistent().get::<_, i128>(&key) {
        Some(v) => {
            ttl::bump_persistent(e, &key);
            v
        }
        None => 0,
    }
}

fn set_shares(e: &Env, who: &Address, v: i128) {
    let key = DataKey::Shares(who.clone());
    e.storage().persistent().set(&key, &v);
    ttl::bump_persistent(e, &key);
}

fn held(e: &Env) -> i128 {
    TokenClient::new(e, &usdc(e)).balance(&e.current_contract_address())
}

/// `held * apr * dt / (BPS * YEAR)`: yield since the last accrual, not minted yet.
fn pending(e: &Env) -> i128 {
    let last: u64 = e.storage().instance().get(&DataKey::LastAccrual).unwrap();
    let dt = e.ledger().timestamp().saturating_sub(last) as i128;
    mul_div_floor_or_err(e, held(e), apr(e) as i128 * dt, BPS as i128 * YEAR as i128)
}

fn total(e: &Env) -> i128 {
    held(e) + pending(e)
}

fn accrue_inner(e: &Env) -> i128 {
    let minted = pending(e);
    e.storage()
        .instance()
        .set(&DataKey::LastAccrual, &e.ledger().timestamp());
    if minted > 0 {
        let me = e.current_contract_address();
        MintClient::new(e, &usdc(e)).mint(&me, &me, &minted);
    }
    minted
}

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

/// Burns `shares` of `owner` and pays `assets` to `to`. The caller has accrued already.
fn exit(e: &Env, owner: &Address, shares: i128, assets: i128, to: &Address) {
    let bal = shares_of(e, owner);
    if shares > bal {
        panic_with_error!(e, Error::InsufficientShares);
    }
    set_shares(e, owner, bal - shares);
    e.storage()
        .instance()
        .set(&DataKey::Supply, &(supply(e) - shares));
    if assets > 0 {
        TokenClient::new(e, &usdc(e)).transfer(&e.current_contract_address(), to, &assets);
    }
}

#[contract]
pub struct MockYieldVault;

#[contractimpl]
impl MockYieldVault {
    pub fn __constructor(e: Env, admin: Address, usdc: Address, apr_bps: u32) {
        roles::set_admin(&e, &admin);
        e.storage().instance().set(&DataKey::Usdc, &usdc);
        set_apr_unchecked(&e, apr_bps);
        e.storage()
            .instance()
            .set(&DataKey::LastAccrual, &e.ledger().timestamp());
        ttl::bump_instance(&e);
    }

    /// Mints the pending yield to the vault. Anyone can call it; returns what was minted.
    pub fn accrue(e: Env) -> i128 {
        ttl::bump_instance(&e);
        accrue_inner(&e)
    }

    /// Admin only. Accrues first, so a rate change never applies retroactively.
    pub fn set_apr(e: Env, admin: Address, bps: u32) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        accrue_inner(&e);
        set_apr_unchecked(&e, bps);
    }

    pub fn apr_bps(e: Env) -> u32 {
        ttl::bump_instance(&e);
        apr(&e)
    }

    pub fn pending_yield(e: Env) -> i128 {
        ttl::bump_instance(&e);
        pending(&e)
    }

    // ---- Vault4626 ----

    pub fn asset(e: Env) -> Address {
        ttl::bump_instance(&e);
        usdc(&e)
    }

    /// Pulls `assets` from `from` and mints the shares to `from`. A contract `from` calls
    /// `common::auth::authorize_transfer` first.
    pub fn deposit(e: Env, from: Address, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        from.require_auth();
        require_positive(&e, assets);
        accrue_inner(&e);
        let shares = to_shares(&e, assets, supply(&e), held(&e), false);
        TokenClient::new(&e, &usdc(&e)).transfer(&from, e.current_contract_address(), &assets);
        set_shares(&e, &from, shares_of(&e, &from) + shares);
        e.storage()
            .instance()
            .set(&DataKey::Supply, &(supply(&e) + shares));
        shares
    }

    /// Burns `shares` of `owner` and pays their assets (rounded down) to `to`.
    pub fn redeem(e: Env, owner: Address, shares: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, shares);
        accrue_inner(&e);
        let assets = to_assets(&e, shares, supply(&e), held(&e), false);
        exit(&e, &owner, shares, assets, &to);
        assets
    }

    /// Pays exactly `assets` to `to`, burning the shares it costs (rounded up).
    pub fn withdraw(e: Env, owner: Address, assets: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, assets);
        accrue_inner(&e);
        let shares = to_shares(&e, assets, supply(&e), held(&e), true);
        exit(&e, &owner, shares, assets, &to);
        shares
    }

    pub fn preview_redeem(e: Env, shares: i128) -> i128 {
        ttl::bump_instance(&e);
        to_assets(&e, shares, supply(&e), total(&e), false)
    }

    pub fn preview_withdraw(e: Env, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        to_shares(&e, assets, supply(&e), total(&e), true)
    }

    pub fn preview_deposit(e: Env, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        to_shares(&e, assets, supply(&e), total(&e), false)
    }

    pub fn balance(e: Env, owner: Address) -> i128 {
        ttl::bump_instance(&e);
        shares_of(&e, &owner)
    }

    pub fn total_assets(e: Env) -> i128 {
        ttl::bump_instance(&e);
        total(&e)
    }

    pub fn total_supply(e: Env) -> i128 {
        ttl::bump_instance(&e);
        supply(&e)
    }
}
