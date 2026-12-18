//! The community pool's liquid staking leg, as a mock. It stands in for `LstStrategy.sol` plus
//! `MokoSwap`, `MockLST` and `MockMON`: no MON and no swap, just mUSDC principal that earns a
//! simulated staking APR (minted, so this leg must be a mUSDC minter) and leaves through an
//! instant door that charges `instant_fee_bps`.
//!
//! The position is valued at what that instant exit would pay now, so the pool never counts
//! money it cannot hand back. Only the bound pool may move money; the pool and this leg point
//! at each other, so the pool is bound once after both exist.
#![no_std]

use common::{
    clients::MintClient,
    math::{mul_div_ceil_or_err, mul_div_floor_or_err},
    roles, ttl,
    types::BPS,
};
use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, token::TokenClient,
    Address, Env,
};

#[cfg(test)]
mod test;

/// Demo knob, same cap as `MockLST.sol`.
pub const MAX_APR_BPS: u32 = 1_000_000;
pub const MAX_INSTANT_FEE_BPS: u32 = 100;
/// Seconds in the 365-day year the APR is quoted over.
pub const YEAR: u64 = 31_536_000;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    ZeroAmount = 10,
    NotPool = 11,
    AlreadyBound = 12,
    NotEnoughValue = 13,
    AprTooHigh = 14,
    FeeTooHigh = 15,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Usdc,
    Apr,
    Fee,
    LastAccrual,
    Pool,
}

fn usdc(e: &Env) -> Address {
    e.storage().instance().get(&DataKey::Usdc).unwrap()
}

fn apr(e: &Env) -> u32 {
    e.storage().instance().get(&DataKey::Apr).unwrap_or(0)
}

fn fee(e: &Env) -> u32 {
    e.storage().instance().get(&DataKey::Fee).unwrap_or(0)
}

fn bound_pool(e: &Env) -> Option<Address> {
    e.storage().instance().get(&DataKey::Pool)
}

/// `pool.require_auth()`, then panics `NotPool` unless it is the bound pool.
fn require_pool(e: &Env, who: &Address) {
    who.require_auth();
    if bound_pool(e).as_ref() != Some(who) {
        panic_with_error!(e, Error::NotPool);
    }
}

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

/// The staked principal: every mUSDC this leg holds.
fn principal(e: &Env) -> i128 {
    TokenClient::new(e, &usdc(e)).balance(&e.current_contract_address())
}

/// `principal * apr * dt / (BPS * YEAR)`: rewards since the last accrual, not minted yet.
fn pending(e: &Env) -> i128 {
    let last: u64 = e.storage().instance().get(&DataKey::LastAccrual).unwrap();
    let dt = e.ledger().timestamp().saturating_sub(last) as i128;
    mul_div_floor_or_err(
        e,
        principal(e),
        apr(e) as i128 * dt,
        BPS as i128 * YEAR as i128,
    )
}

fn accrue(e: &Env) {
    let minted = pending(e);
    e.storage()
        .instance()
        .set(&DataKey::LastAccrual, &e.ledger().timestamp());
    if minted > 0 {
        let me = e.current_contract_address();
        MintClient::new(e, &usdc(e)).mint(&me, &me, &minted);
    }
}

/// What `gross` principal pays through the instant door: `gross * (BPS - fee) / BPS`.
fn net_of(e: &Env, gross: i128) -> i128 {
    mul_div_floor_or_err(e, gross, (BPS - fee(e)) as i128, BPS as i128)
}

#[contract]
pub struct MockLstLeg;

#[contractimpl]
impl MockLstLeg {
    pub fn __constructor(
        e: Env,
        admin: Address,
        usdc: Address,
        apr_bps: u32,
        instant_fee_bps: u32,
    ) {
        if apr_bps > MAX_APR_BPS {
            panic_with_error!(&e, Error::AprTooHigh);
        }
        if instant_fee_bps > MAX_INSTANT_FEE_BPS {
            panic_with_error!(&e, Error::FeeTooHigh);
        }
        roles::set_admin(&e, &admin);
        let s = e.storage().instance();
        s.set(&DataKey::Usdc, &usdc);
        s.set(&DataKey::Apr, &apr_bps);
        s.set(&DataKey::Fee, &instant_fee_bps);
        s.set(&DataKey::LastAccrual, &e.ledger().timestamp());
        ttl::bump_instance(&e);
    }

    /// Admin only, once: the pool allowed to move money.
    pub fn bind(e: Env, admin: Address, pool: Address) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        if bound_pool(&e).is_some() {
            panic_with_error!(&e, Error::AlreadyBound);
        }
        e.storage().instance().set(&DataKey::Pool, &pool);
    }

    /// Pulls `usd_in` from the pool (which calls `common::auth::authorize_transfer` first) and
    /// stakes it.
    pub fn deposit(e: Env, pool: Address, usd_in: i128) {
        ttl::bump_instance(&e);
        require_pool(&e, &pool);
        require_positive(&e, usd_in);
        accrue(&e);
        TokenClient::new(&e, &usdc(&e)).transfer(&pool, e.current_contract_address(), &usd_in);
    }

    /// Sends exactly `usd_out` to `to` through the instant door: burns the fewest principal
    /// units whose net covers it (the fee part is burned). Asking for everything
    /// (`total_value()`) exits the whole position. Panics `NotEnoughValue` beyond that.
    pub fn withdraw(e: Env, pool: Address, usd_out: i128, to: Address) {
        ttl::bump_instance(&e);
        require_pool(&e, &pool);
        require_positive(&e, usd_out);
        accrue(&e);
        let held = principal(&e);
        let value = net_of(&e, held);
        if usd_out > value {
            panic_with_error!(&e, Error::NotEnoughValue);
        }
        let gross = if usd_out == value {
            held
        } else {
            mul_div_ceil_or_err(&e, usd_out, BPS as i128, (BPS - fee(&e)) as i128)
        };
        let token = TokenClient::new(&e, &usdc(&e));
        let me = e.current_contract_address();
        token.transfer(&me, &to, &usd_out);
        if gross > usd_out {
            token.burn(&me, &(gross - usd_out));
        }
    }

    pub fn asset(e: Env) -> Address {
        ttl::bump_instance(&e);
        usdc(&e)
    }

    pub fn pool(e: Env) -> Option<Address> {
        ttl::bump_instance(&e);
        bound_pool(&e)
    }

    /// mUSDC this leg would hand back if it left completely right now (fee taken off).
    pub fn total_value(e: Env) -> i128 {
        ttl::bump_instance(&e);
        net_of(&e, principal(&e) + pending(&e))
    }

    /// What depositing `usd_in` adds to `total_value` (the exit fee taken off).
    pub fn preview_value_added(e: Env, usd_in: i128) -> i128 {
        ttl::bump_instance(&e);
        if usd_in <= 0 {
            return 0;
        }
        net_of(&e, usd_in)
    }

    pub fn apr_bps(e: Env) -> u32 {
        ttl::bump_instance(&e);
        apr(&e)
    }

    pub fn instant_fee_bps(e: Env) -> u32 {
        ttl::bump_instance(&e);
        fee(&e)
    }

    /// Always 0: this mock only has the instant door.
    pub fn unbonding_period(e: Env) -> u64 {
        ttl::bump_instance(&e);
        0
    }
}
