//! Share ledger and share math of a Vault4626 (`mock_yield_vault`, `pool_vault`).
//!
//! Decimals offset 3, like OZ ERC-4626 with `_decimalsOffset() = 3`: an empty vault mints 1000
//! shares per asset unit, which defeats the first-depositor inflation attack. The storage keys
//! belong to each contract: the holder balance lives under a persistent key, the supply under an
//! instance key, both passed in.
use crate::{
    math::{mul_div_ceil_or_err, mul_div_floor_or_err},
    ttl,
};
use soroban_sdk::{panic_with_error, Env, IntoVal, SpecShakingMarker, Val};

/// Virtual shares (`10^3`).
pub const VIRTUAL_SHARES: i128 = 1_000;

/// Shares minted for depositing `assets`: `floor(assets * (supply + 1000) / (total + 1))`.
pub fn for_deposit(e: &Env, assets: i128, supply: i128, total_assets: i128) -> i128 {
    mul_div_floor_or_err(e, assets, supply + VIRTUAL_SHARES, total_assets + 1)
}

/// Shares burned to withdraw exactly `assets`: `ceil(assets * (supply + 1000) / (total + 1))`.
pub fn for_withdraw(e: &Env, assets: i128, supply: i128, total_assets: i128) -> i128 {
    mul_div_ceil_or_err(e, assets, supply + VIRTUAL_SHARES, total_assets + 1)
}

/// Assets paid for redeeming `shares`: `floor(shares * (total + 1) / (supply + 1000))`.
pub fn for_redeem(e: &Env, shares: i128, supply: i128, total_assets: i128) -> i128 {
    mul_div_floor_or_err(e, shares, total_assets + 1, supply + VIRTUAL_SHARES)
}

/// Shares held under the persistent `holder` key (0 if none). Extends the entry's TTL on a hit.
pub fn balance<K: IntoVal<Env, Val>>(e: &Env, holder: &K) -> i128 {
    match e.storage().persistent().get::<_, i128>(holder) {
        Some(v) => {
            ttl::bump_persistent(e, holder);
            v
        }
        None => 0,
    }
}

/// Total shares, kept under the instance `supply_key`.
pub fn supply<S: IntoVal<Env, Val>>(e: &Env, supply_key: &S) -> i128 {
    e.storage().instance().get(supply_key).unwrap_or(0)
}

fn write<K: IntoVal<Env, Val>>(e: &Env, holder: &K, v: i128) {
    e.storage().persistent().set(holder, &v);
    ttl::bump_persistent(e, holder);
}

/// Adds `shares` to `holder` and to the supply.
pub fn mint<K: IntoVal<Env, Val>, S: IntoVal<Env, Val>>(
    e: &Env,
    holder: &K,
    supply_key: &S,
    shares: i128,
) {
    write(e, holder, balance(e, holder) + shares);
    e.storage()
        .instance()
        .set(supply_key, &(supply(e, supply_key) + shares));
}

/// Removes `shares` from `holder` and from the supply. Panics with `insufficient` (the
/// contract's own error) when the holder has fewer.
pub fn burn<K, S, E>(e: &Env, holder: &K, supply_key: &S, shares: i128, insufficient: E)
where
    K: IntoVal<Env, Val>,
    S: IntoVal<Env, Val>,
    E: Into<soroban_sdk::Error> + SpecShakingMarker,
{
    let bal = balance(e, holder);
    if shares > bal {
        panic_with_error!(e, insufficient);
    }
    write(e, holder, bal - shares);
    e.storage()
        .instance()
        .set(supply_key, &(supply(e, supply_key) - shares));
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{
        contract, contracterror, symbol_short,
        testutils::{storage::Persistent, Address as _},
        Address,
    };

    #[contract]
    struct Dummy;

    #[contracterror]
    #[derive(Copy, Clone, Debug, Eq, PartialEq)]
    #[repr(u32)]
    enum TestError {
        Short = 77,
    }

    #[test]
    fn conversions_have_offset_3() {
        let e = Env::default();
        // empty vault: 1000 shares per unit, and back
        assert_eq!(for_deposit(&e, 5, 0, 0), 5_000);
        assert_eq!(for_redeem(&e, 5_000, 0, 0), 5);
        // 1_000_000 shares backing 1_000 assets + 10 yield
        assert_eq!(for_deposit(&e, 100, 1_000_000, 1_010), 99_010);
        assert_eq!(for_withdraw(&e, 100, 1_000_000, 1_010), 99_011);
        assert_eq!(for_redeem(&e, 99_011, 1_000_000, 1_010), 100);
        assert_eq!(for_redeem(&e, 1, 1_000_000, 1_010), 0);
        // exact division does not round up
        assert_eq!(for_withdraw(&e, 2, 0, 0), 2_000);
    }

    #[test]
    fn mint_burn_track_holder_and_supply() {
        let e = Env::default();
        let id = e.register(Dummy, ());
        let a = (symbol_short!("S"), Address::generate(&e));
        let b = (symbol_short!("S"), Address::generate(&e));
        let sup = symbol_short!("SUP");
        e.as_contract(&id, || {
            assert_eq!(balance(&e, &a), 0);
            assert_eq!(supply(&e, &sup), 0);
            mint(&e, &a, &sup, 700);
            mint(&e, &b, &sup, 300);
            mint(&e, &a, &sup, 5);
            assert_eq!(balance(&e, &a), 705);
            assert_eq!(supply(&e, &sup), 1_005);
            assert_eq!(e.storage().persistent().get_ttl(&a), ttl::EXTEND_TO);
            burn(&e, &a, &sup, 705, TestError::Short);
            assert_eq!(balance(&e, &a), 0);
            assert_eq!(balance(&e, &b), 300);
            assert_eq!(supply(&e, &sup), 300);
        });
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #77)")]
    fn burn_more_than_held_panics_with_given_error() {
        let e = Env::default();
        let id = e.register(Dummy, ());
        let a = (symbol_short!("S"), Address::generate(&e));
        let sup = symbol_short!("SUP");
        e.as_contract(&id, || {
            mint(&e, &a, &sup, 10);
            burn(&e, &a, &sup, 11, TestError::Short);
        });
    }
}
