//! Testnet stand-in for a yield strategy: an ERC-4626-style vault over mUSDC whose share price
//! rises at a simulated APR. Port of `MockYieldVault.sol`.
//!
//! Yield is minted (this vault must be a mUSDC minter) when the vault is touched. Until then it
//! is counted virtually in `total_assets`, so previews and conversions stay consistent. The APR
//! math lives in `common::accrual`, the share ledger and offset-3 share math in
//! `common::shares`.
#![no_std]

use common::{accrual, roles, shares, ttl};
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, token::TokenClient,
    Address, Env,
};

#[cfg(test)]
mod test;

pub use common::accrual::{MAX_APR_BPS, YEAR_SECONDS as YEAR};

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
    shares::supply(e, &DataKey::Supply)
}

fn held(e: &Env) -> i128 {
    TokenClient::new(e, &usdc(e)).balance(&e.current_contract_address())
}

fn pending(e: &Env) -> i128 {
    accrual::pending(e, &usdc(e), apr(e))
}

fn accrue(e: &Env) -> i128 {
    accrual::accrue(e, &usdc(e), apr(e))
}

fn total(e: &Env) -> i128 {
    held(e) + pending(e)
}

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

/// Burns `shares` of `owner` and pays `assets` to `to`. The caller has accrued already.
fn exit(e: &Env, owner: &Address, shares: i128, assets: i128, to: &Address) {
    let holder = DataKey::Shares(owner.clone());
    shares::burn(
        e,
        &holder,
        &DataKey::Supply,
        shares,
        Error::InsufficientShares,
    );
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
        accrual::start(&e);
        ttl::bump_instance(&e);
    }

    /// Mints the pending yield to the vault. Anyone can call it; returns what was minted.
    pub fn accrue(e: Env) -> i128 {
        ttl::bump_instance(&e);
        accrue(&e)
    }

    /// Admin only. Accrues first, so a rate change never applies retroactively.
    pub fn set_apr(e: Env, admin: Address, bps: u32) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        accrue(&e);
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
        accrue(&e);
        let minted = shares::for_deposit(&e, assets, supply(&e), held(&e));
        TokenClient::new(&e, &usdc(&e)).transfer(&from, e.current_contract_address(), &assets);
        shares::mint(&e, &DataKey::Shares(from), &DataKey::Supply, minted);
        minted
    }

    /// Burns `shares` of `owner` and pays their assets (rounded down) to `to`.
    pub fn redeem(e: Env, owner: Address, shares: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, shares);
        accrue(&e);
        let assets = shares::for_redeem(&e, shares, supply(&e), held(&e));
        exit(&e, &owner, shares, assets, &to);
        assets
    }

    /// Pays exactly `assets` to `to`, burning the shares it costs (rounded up).
    pub fn withdraw(e: Env, owner: Address, assets: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, assets);
        accrue(&e);
        let burned = shares::for_withdraw(&e, assets, supply(&e), held(&e));
        exit(&e, &owner, burned, assets, &to);
        burned
    }

    pub fn preview_redeem(e: Env, shares: i128) -> i128 {
        ttl::bump_instance(&e);
        shares::for_redeem(&e, shares, supply(&e), total(&e))
    }

    pub fn preview_withdraw(e: Env, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        shares::for_withdraw(&e, assets, supply(&e), total(&e))
    }

    pub fn preview_deposit(e: Env, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        shares::for_deposit(&e, assets, supply(&e), total(&e))
    }

    pub fn balance(e: Env, owner: Address) -> i128 {
        ttl::bump_instance(&e);
        shares::balance(&e, &DataKey::Shares(owner))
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
