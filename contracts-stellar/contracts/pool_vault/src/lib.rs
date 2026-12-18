//! The Community Pool: where guild treasuries earn yield. Port of `CommunityPoolVault.sol`.
//! It is the split_vault's strategy, so a guild still decides only how much of its treasury goes
//! in, and every dollar in here keeps counting as treasury money a spend can pull back out.
//!
//! The pool splits what it holds between two legs:
//! - token staking: a Vault4626 over mUSDC (`mock_yield_vault`);
//! - liquid staking: `mock_lst_leg`.
//!
//! The curator sets the liquid staking share, at most 50%. Paying out takes idle money first,
//! then token staking, then liquid staking through its instant exit, so a treasury spend never
//! waits for unbonding.
//!
//! Only the depositor (the split_vault) may deposit, and a deposit mints shares for the value it
//! actually added (after the liquid staking leg's exit fee), so each guild pays its own entry
//! cost. Share math uses decimals offset 3, like the EVM version.
#![no_std]

use common::{
    auth::authorize_transfer,
    clients::{LstLegClient, Vault4626Client},
    math::{mul_div_floor_or_err, to_assets, to_shares},
    roles, ttl,
    types::BPS,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, Address, Env, Symbol,
};

#[cfg(test)]
mod test;

/// The most of the pool the curator can put into liquid staking.
pub const MAX_LST_BPS: u32 = 5_000;
/// A leg move smaller than this share of the pool is skipped (keeps it dust-proof).
pub const MIN_MOVE_BPS: u32 = 100;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    ZeroAmount = 10,
    NotDepositor = 11,
    InvalidMix = 12,
    WrongAsset = 13,
    InsufficientShares = 14,
}

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Usdc,
    Stable,
    LstLeg,
    Depositor,
    LstBps,
    IsParked,
    Supply,
    Shares(Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MixSet {
    pub lst_bps: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LegsRebalanced {
    pub to_lst: i128,
    pub to_stable: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Parked {
    pub parked: bool,
}

fn curator_role(e: &Env) -> Symbol {
    Symbol::new(e, "CURATOR")
}

fn addr(e: &Env, key: DataKey) -> Address {
    e.storage().instance().get(&key).unwrap()
}

fn token(e: &Env) -> TokenClient<'_> {
    TokenClient::new(e, &addr(e, DataKey::Usdc))
}

fn stable(e: &Env) -> Vault4626Client<'_> {
    Vault4626Client::new(e, &addr(e, DataKey::Stable))
}

fn lst(e: &Env) -> LstLegClient<'_> {
    LstLegClient::new(e, &addr(e, DataKey::LstLeg))
}

fn lst_bps(e: &Env) -> u32 {
    e.storage().instance().get(&DataKey::LstBps).unwrap_or(0)
}

fn is_parked(e: &Env) -> bool {
    e.storage()
        .instance()
        .get(&DataKey::IsParked)
        .unwrap_or(false)
}

fn set_parked(e: &Env, parked: bool) {
    e.storage().instance().set(&DataKey::IsParked, &parked);
    Parked { parked }.publish(e);
}

fn set_mix(e: &Env, bps: u32) {
    if bps > MAX_LST_BPS {
        panic_with_error!(e, Error::InvalidMix);
    }
    e.storage().instance().set(&DataKey::LstBps, &bps);
    MixSet { lst_bps: bps }.publish(e);
}

fn supply(e: &Env) -> i128 {
    e.storage().instance().get(&DataKey::Supply).unwrap_or(0)
}

fn set_supply(e: &Env, v: i128) {
    e.storage().instance().set(&DataKey::Supply, &v);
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

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

// ---- value ----

fn idle(e: &Env) -> i128 {
    token(e).balance(&e.current_contract_address())
}

/// What the token staking leg would pay out now.
fn stable_value(e: &Env) -> i128 {
    let s = stable(e);
    let shares = s.balance(&e.current_contract_address());
    if shares == 0 {
        0
    } else {
        s.preview_redeem(&shares)
    }
}

/// What the liquid staking leg would pay out now (after its exit fee).
fn lst_value(e: &Env) -> i128 {
    lst(e).total_value()
}

fn total(e: &Env) -> i128 {
    idle(e) + stable_value(e) + lst_value(e)
}

fn lst_part(e: &Env, assets: i128) -> i128 {
    mul_div_floor_or_err(e, assets, lst_bps(e) as i128, BPS as i128)
}

// ---- moving money ----

fn to_stable(e: &Env, assets: i128) {
    if assets <= 0 {
        return;
    }
    let s = stable(e);
    authorize_transfer(e, &addr(e, DataKey::Usdc), &s.address, assets);
    s.deposit(&e.current_contract_address(), &assets);
}

fn to_lst(e: &Env, assets: i128) {
    if assets <= 0 {
        return;
    }
    let l = lst(e);
    authorize_transfer(e, &addr(e, DataKey::Usdc), &l.address, assets);
    l.deposit(&e.current_contract_address(), &assets);
}

fn from_lst(e: &Env, assets: i128) {
    let me = e.current_contract_address();
    lst(e).withdraw(&me, &assets, &me);
}

/// Puts newly deposited money to work in the curator's mix.
fn deploy(e: &Env, assets: i128) {
    let l = lst_part(e, assets);
    to_stable(e, assets - l);
    to_lst(e, l);
}

/// Makes sure `assets` sit idle here: takes from token staking first, then liquid staking.
fn free(e: &Env, assets: i128) {
    let have = idle(e);
    if have >= assets {
        return;
    }
    let mut need = assets - have;
    let from_stable = need.min(stable_value(e));
    if from_stable > 0 {
        let me = e.current_contract_address();
        stable(e).withdraw(&me, &from_stable, &me);
        need -= from_stable;
    }
    if need > 0 {
        from_lst(e, need);
    }
}

/// Burns `shares` of `owner`, frees `assets` and pays them to `to`.
fn exit(e: &Env, owner: &Address, shares: i128, assets: i128, to: &Address) {
    let bal = shares_of(e, owner);
    if shares > bal {
        panic_with_error!(e, Error::InsufficientShares);
    }
    free(e, assets);
    set_shares(e, owner, bal - shares);
    set_supply(e, supply(e) - shares);
    if assets > 0 {
        token(e).transfer(&e.current_contract_address(), to, &assets);
    }
}

#[contract]
pub struct PoolVault;

#[contractimpl]
impl PoolVault {
    /// Grants `CURATOR` to `admin`. `stable` and `lst_leg` must both be over `usdc`.
    pub fn __constructor(
        e: Env,
        admin: Address,
        usdc: Address,
        stable: Address,
        lst_leg: Address,
        depositor: Address,
        lst_bps: u32,
    ) {
        if Vault4626Client::new(&e, &stable).asset() != usdc
            || LstLegClient::new(&e, &lst_leg).asset() != usdc
        {
            panic_with_error!(&e, Error::WrongAsset);
        }
        roles::set_admin(&e, &admin);
        roles::grant_unchecked(&e, curator_role(&e), &admin);
        let s = e.storage().instance();
        s.set(&DataKey::Usdc, &usdc);
        s.set(&DataKey::Stable, &stable);
        s.set(&DataKey::LstLeg, &lst_leg);
        s.set(&DataKey::Depositor, &depositor);
        set_mix(&e, lst_bps);
        ttl::bump_instance(&e);
    }

    pub fn grant_role(e: Env, admin: Address, role: Symbol, who: Address) {
        ttl::bump_instance(&e);
        roles::grant(&e, &admin, role, &who);
    }

    pub fn has_role(e: Env, role: Symbol, who: Address) -> bool {
        ttl::bump_instance(&e);
        roles::has(&e, role, &who)
    }

    // ---- the mix ----

    /// Role `CURATOR`. Sets the liquid staking share (0 = leave liquid staking), at most
    /// `MAX_LST_BPS`. Takes effect on `rebalance_mix`.
    pub fn set_mix(e: Env, curator: Address, bps: u32) {
        ttl::bump_instance(&e);
        roles::require_role(&e, curator_role(&e), &curator);
        set_mix(&e, bps);
    }

    /// Moves money toward the curator's mix: idle money goes to token staking first, then the
    /// legs are evened out. Anyone can call it. A leg move under `MIN_MOVE_BPS` of the pool is
    /// skipped, except that a mix of zero always leaves liquid staking completely. Does nothing
    /// while parked.
    pub fn rebalance_mix(e: Env) -> bool {
        ttl::bump_instance(&e);
        if is_parked(&e) {
            return false;
        }
        let mut moved_to_stable = idle(&e);
        to_stable(&e, moved_to_stable);

        let total = total(&e);
        let current = lst_value(&e);
        let bps = lst_bps(&e);
        let target = mul_div_floor_or_err(&e, total, bps as i128, BPS as i128);
        let min_move = mul_div_floor_or_err(&e, total, MIN_MOVE_BPS as i128, BPS as i128);
        let mut moved_to_lst = 0;
        if target > current && target - current >= min_move {
            moved_to_lst = target - current;
            free(&e, moved_to_lst);
            to_lst(&e, moved_to_lst);
        } else if current > target && (bps == 0 || current - target >= min_move) {
            let out = if bps == 0 { current } else { current - target };
            from_lst(&e, out);
            to_stable(&e, out);
            moved_to_stable += out;
        }
        let moved = moved_to_lst != 0 || moved_to_stable != 0;
        if moved {
            LegsRebalanced {
                to_lst: moved_to_lst,
                to_stable: moved_to_stable,
            }
            .publish(&e);
        }
        moved
    }

    /// Admin only. Safety valve: pulls everything out of both legs and keeps it idle (the
    /// treasuries can still be paid) until the admin resumes. Sets the mix to 0.
    pub fn emergency_exit(e: Env, admin: Address) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        set_parked(&e, true);
        set_mix(&e, 0);
        let in_lst = lst_value(&e);
        if in_lst > 0 {
            from_lst(&e, in_lst);
        }
        let me = e.current_contract_address();
        let s = stable(&e);
        let shares = s.balance(&me);
        if shares > 0 {
            s.redeem(&me, &shares, &me);
        }
    }

    /// Admin only. Ends an emergency exit; idle money goes back to work on the next
    /// `rebalance_mix`.
    pub fn resume(e: Env, admin: Address) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        set_parked(&e, false);
    }

    pub fn idle_assets(e: Env) -> i128 {
        ttl::bump_instance(&e);
        idle(&e)
    }

    pub fn stable_value(e: Env) -> i128 {
        ttl::bump_instance(&e);
        stable_value(&e)
    }

    pub fn lst_value(e: Env) -> i128 {
        ttl::bump_instance(&e);
        lst_value(&e)
    }

    pub fn lst_bps(e: Env) -> u32 {
        ttl::bump_instance(&e);
        lst_bps(&e)
    }

    pub fn parked(e: Env) -> bool {
        ttl::bump_instance(&e);
        is_parked(&e)
    }

    // ---- Vault4626 ----

    pub fn asset(e: Env) -> Address {
        ttl::bump_instance(&e);
        addr(&e, DataKey::Usdc)
    }

    /// Depositor only. Pulls `assets` from `from` (which calls
    /// `common::auth::authorize_transfer` first), puts them to work unless parked, and mints
    /// shares to `from` for the value actually added, not for what was sent. There is no mint
    /// entrypoint (`maxMint` is 0 on EVM).
    pub fn deposit(e: Env, from: Address, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        from.require_auth();
        if from != addr(&e, DataKey::Depositor) {
            panic_with_error!(&e, Error::NotDepositor);
        }
        require_positive(&e, assets);
        let before = total(&e);
        let supply_before = supply(&e);
        token(&e).transfer(&from, e.current_contract_address(), &assets);
        if !is_parked(&e) {
            deploy(&e, assets);
        }
        let added = total(&e) - before;
        let shares = to_shares(&e, added, supply_before, before, false);
        set_shares(&e, &from, shares_of(&e, &from) + shares);
        set_supply(&e, supply_before + shares);
        shares
    }

    /// Burns `shares` of `owner` and pays their assets (rounded down) to `to`, freeing
    /// liquidity from the legs as needed.
    pub fn redeem(e: Env, owner: Address, shares: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, shares);
        let assets = to_assets(&e, shares, supply(&e), total(&e), false);
        exit(&e, &owner, shares, assets, &to);
        assets
    }

    /// Pays exactly `assets` to `to`, burning the shares it costs (rounded up).
    pub fn withdraw(e: Env, owner: Address, assets: i128, to: Address) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        require_positive(&e, assets);
        let shares = to_shares(&e, assets, supply(&e), total(&e), true);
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

    /// An estimate that stays at or under what `deposit` mints (2 units of rounding margin).
    pub fn preview_deposit(e: Env, assets: i128) -> i128 {
        ttl::bump_instance(&e);
        let (supply, total) = (supply(&e), total(&e));
        if is_parked(&e) {
            return to_shares(&e, assets, supply, total, false);
        }
        let l = lst_part(&e, assets);
        let added = assets - l + lst(&e).preview_value_added(&l);
        to_shares(&e, (added - 2).max(0), supply, total, false)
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
