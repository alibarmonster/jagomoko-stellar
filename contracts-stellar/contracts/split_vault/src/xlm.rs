//! XLM pricing through the Reflector oracle (SEP-40). Replaces the Chainlink feed of the EVM
//! `TipSender`: same USD floor/ceiling, same staleness idea.
use crate::{storage, storage::DataKey, Error};
use common::{
    clients::{OracleAsset, ReflectorClient},
    math::mul_div_floor_or_err,
    CommonError,
};
use soroban_sdk::{panic_with_error, Env};

/// A price older than this many seconds is rejected.
pub const MAX_PRICE_AGE: u64 = 900;

/// USD value (6 decimals) of `amount` stroops (7 decimals) at the oracle's latest price:
/// `floor(amount * price / 10^(decimals + 1))`. The oracle price is USD per 1 XLM with
/// `decimals` decimals, so stroops need one extra factor of 10 over USD's 6 decimals.
pub fn usd_value(e: &Env, amount: i128) -> i128 {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
    let oracle = ReflectorClient::new(e, &storage::get_addr(e, DataKey::Oracle));
    let asset: OracleAsset = e.storage().instance().get(&DataKey::OracleAsset).unwrap();
    let Some(p) = oracle.lastprice(&asset) else {
        panic_with_error!(e, Error::PriceUnavailable);
    };
    let now = e.ledger().timestamp();
    if p.timestamp > now || now - p.timestamp > MAX_PRICE_AGE {
        panic_with_error!(e, Error::PriceStale);
    }
    if p.price <= 0 {
        panic_with_error!(e, Error::BadPrice);
    }
    let scale = 10i128
        .checked_pow(oracle.decimals() + 1)
        .unwrap_or_else(|| panic_with_error!(e, CommonError::Overflow));
    mul_div_floor_or_err(e, amount, p.price, scale)
}
