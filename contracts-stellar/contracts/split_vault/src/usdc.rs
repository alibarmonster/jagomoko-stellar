//! USDC flows: the pure split and the deposit / fund / payout helpers behind the entrypoints.
use crate::storage;
use common::{
    math::mul_div_floor_or_err,
    types::{Buckets, Split, BPS},
};
use soroban_sdk::{Address, Env};

/// XP per whole dollar tipped.
pub const XP_PER_USD: i128 = 10;
/// 1 USD in token units (6 decimals).
pub const UNIT: i128 = 1_000_000;

/// `(creator, treasury, community)`: treasury and community are floored, rounding dust goes to
/// the creator, so the three always sum to `amount`.
pub fn split_amount(e: &Env, amount: i128, s: &Split) -> (i128, i128, i128) {
    let treasury = mul_div_floor_or_err(e, amount, s.treasury_bps as i128, BPS as i128);
    let community = mul_div_floor_or_err(e, amount, s.community_bps as i128, BPS as i128);
    (amount - treasury - community, treasury, community)
}

/// Credits the split of `amount` to the `(creator_id, asset)` buckets, returns the cuts.
pub fn credit_split(
    e: &Env,
    creator_id: u64,
    asset: &Address,
    amount: i128,
    s: &Split,
) -> (i128, i128, i128) {
    let (creator, treasury, community) = split_amount(e, amount, s);
    let mut b = storage::buckets(e, creator_id, asset);
    b.creator += creator;
    b.treasury += treasury;
    b.community += community;
    storage::save(e, creator_id, asset, &b);
    (creator, treasury, community)
}

pub fn credit_treasury(e: &Env, creator_id: u64, asset: &Address, amount: i128) {
    let mut b: Buckets = storage::buckets(e, creator_id, asset);
    b.treasury += amount;
    storage::save(e, creator_id, asset, &b);
}

/// XP for a USD-denominated amount (6 decimals): `amount * 10 / 1_000_000`.
pub fn xp_for(e: &Env, usd_amount: i128) -> u64 {
    let xp = mul_div_floor_or_err(e, usd_amount, XP_PER_USD, UNIT);
    u64::try_from(xp)
        .unwrap_or_else(|_| soroban_sdk::panic_with_error!(e, common::CommonError::Overflow))
}
