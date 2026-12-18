//! Treasury yield: the USDC treasury bucket can be put to work in one admin-approved Vault4626
//! strategy (the community pool). Port of the yield half of `SplitVault.sol`.
//!
//! The strategy is an external contract, so every movement is measured from real balance
//! changes (the vault's token balance and its strategy share balance, before and after) rather
//! than trusted return values.
use crate::{storage, storage::DataKey, Error, TreasuryDivested, TreasuryInvested};
use common::{auth::authorize_transfer, clients::Vault4626Client, ttl};
use soroban_sdk::{panic_with_error, token::TokenClient, Address, Env};

/// Most of a creator's treasury the community can allocate to the strategy.
pub const MAX_INVEST_BPS: u32 = 5_000;
/// A rebalance smaller than this share of the treasury is skipped (keeps it dust-proof).
pub const MIN_REBALANCE_BPS: u32 = 100;

pub fn strategy(e: &Env) -> Option<Address> {
    e.storage()
        .instance()
        .get(&DataKey::Strategy)
        .unwrap_or(None)
}

pub fn set_strategy(e: &Env, s: &Option<Address>) {
    e.storage().instance().set(&DataKey::Strategy, s);
}

/// Panics `NoStrategy` when none is set.
pub fn require_strategy(e: &Env) -> Address {
    strategy(e).unwrap_or_else(|| panic_with_error!(e, Error::NoStrategy))
}

pub fn total_shares(e: &Env) -> i128 {
    e.storage()
        .instance()
        .get(&DataKey::TotalShares)
        .unwrap_or(0)
}

fn set_total_shares(e: &Env, v: i128) {
    e.storage().instance().set(&DataKey::TotalShares, &v);
}

fn read_persistent<V: soroban_sdk::TryFromVal<Env, soroban_sdk::Val>>(
    e: &Env,
    key: &DataKey,
) -> Option<V> {
    let v = e.storage().persistent().get(key);
    if v.is_some() {
        ttl::bump_persistent(e, key);
    }
    v
}

pub fn shares(e: &Env, creator_id: u64) -> i128 {
    read_persistent(e, &DataKey::TShares(creator_id)).unwrap_or(0)
}

fn set_shares(e: &Env, creator_id: u64, v: i128) {
    let key = DataKey::TShares(creator_id);
    e.storage().persistent().set(&key, &v);
    ttl::bump_persistent(e, &key);
}

pub fn target_bps(e: &Env, creator_id: u64) -> u32 {
    read_persistent(e, &DataKey::Target(creator_id)).unwrap_or(0)
}

pub fn set_target_bps(e: &Env, creator_id: u64, bps: u32) {
    let key = DataKey::Target(creator_id);
    e.storage().persistent().set(&key, &bps);
    ttl::bump_persistent(e, &key);
}

/// What the invested part of a creator's treasury would pay out right now.
pub fn invested_value(e: &Env, creator_id: u64) -> i128 {
    let held = shares(e, creator_id);
    if held == 0 {
        return 0;
    }
    Vault4626Client::new(e, &require_strategy(e)).preview_redeem(&held)
}

fn usdc(e: &Env) -> Address {
    storage::get_addr(e, DataKey::Usdc)
}

/// Moves `assets` of the liquid treasury into the strategy.
pub fn invest(e: &Env, creator_id: u64, assets: i128) {
    let s = Vault4626Client::new(e, &require_strategy(e));
    let usdc = usdc(e);
    let token = TokenClient::new(e, &usdc);
    let me = e.current_contract_address();
    let token_before = token.balance(&me);
    let shares_before = s.balance(&me);
    authorize_transfer(e, &usdc, &s.address, assets);
    s.deposit(&me, &assets);
    let spent = token_before - token.balance(&me);
    let minted = s.balance(&me) - shares_before;
    let mut b = storage::buckets(e, creator_id, &usdc);
    if spent > b.treasury {
        panic_with_error!(e, Error::InsufficientBalance);
    }
    b.treasury -= spent;
    storage::save(e, creator_id, &usdc, &b);
    set_shares(e, creator_id, shares(e, creator_id) + minted);
    set_total_shares(e, total_shares(e) + minted);
    TreasuryInvested {
        creator_id,
        assets: spent,
        shares: minted,
    }
    .publish(e);
}

/// Redeems `count` of a creator's strategy shares back into the liquid treasury.
pub fn divest_shares(e: &Env, creator_id: u64, count: i128) {
    if count <= 0 {
        return;
    }
    let s = Vault4626Client::new(e, &require_strategy(e));
    let usdc = usdc(e);
    let token = TokenClient::new(e, &usdc);
    let me = e.current_contract_address();
    let token_before = token.balance(&me);
    let shares_before = s.balance(&me);
    s.redeem(&me, &count, &me);
    let got = token.balance(&me) - token_before;
    let burned = shares_before - s.balance(&me);
    let held = shares(e, creator_id);
    if burned > held {
        panic_with_error!(e, Error::InsufficientBalance);
    }
    set_shares(e, creator_id, held - burned);
    set_total_shares(e, total_shares(e) - burned);
    let mut b = storage::buckets(e, creator_id, &usdc);
    b.treasury += got;
    storage::save(e, creator_id, &usdc, &b);
    TreasuryDivested {
        creator_id,
        assets: got,
        shares: burned,
    }
    .publish(e);
}

/// Redeems enough shares to free `assets` (or everything, if that is all there is).
pub fn divest_assets(e: &Env, creator_id: u64, assets: i128) {
    let needed = Vault4626Client::new(e, &require_strategy(e)).preview_withdraw(&assets);
    divest_shares(e, creator_id, needed.min(shares(e, creator_id)));
}
