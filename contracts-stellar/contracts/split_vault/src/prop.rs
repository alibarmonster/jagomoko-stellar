use crate::{usdc::split_amount, xlm::usd_value, SplitVault};
use common::clients::OracleAsset;
use common::types::{Split, BPS};
use mock_reflector::{MockReflector, MockReflectorClient};
use proptest::prelude::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, Env, Symbol,
};

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, .. ProptestConfig::default() })]

    #[test]
    fn prop_split_conserves_amount(
        amount in 1i128..=1_000_000_000_000_000,
        sum in 200u32..=10_000,
        t_frac in 0u32..=10_000,
    ) {
        // treasury + community == sum, split randomly between them.
        let t = (sum as u64 * t_frac as u64 / 10_000) as u32;
        let m = sum - t;
        let s = Split { creator_bps: BPS - sum, treasury_bps: t, community_bps: m };
        let e = Env::default();
        let (c, tr, co) = split_amount(&e, amount, &s);
        prop_assert_eq!(c + tr + co, amount);
        prop_assert_eq!(tr, amount * t as i128 / BPS as i128);
        prop_assert_eq!(co, amount * m as i128 / BPS as i128);
        prop_assert!(c >= 0 && tr >= 0 && co >= 0);
    }

    #[test]
    fn prop_quote_monotonic_no_overflow(
        a in 1i128..=1_000_000_000_000_000,
        b in 1i128..=1_000_000_000_000_000,
        price in 1i128..=1_000_000_000_000_000_000,
        decimals in 7u32..=18,
    ) {
        let (lo, hi) = (a.min(b), a.max(b));
        let e = Env::default();
        e.ledger().set_timestamp(1_000);
        let oracle = e.register(MockReflector, (decimals,));
        MockReflectorClient::new(&e, &oracle).set_price(&price, &1_000);
        let v = e.register(
            SplitVault,
            (
                &Address::generate(&e),
                &Address::generate(&e),
                &Address::generate(&e),
                &Address::generate(&e),
                &Address::generate(&e),
                &oracle,
                &OracleAsset::Other(Symbol::new(&e, "XLM")),
            ),
        );
        let (q_lo, q_hi) = e.as_contract(&v, || (usd_value(&e, lo), usd_value(&e, hi)));
        prop_assert!(q_lo >= 0);
        prop_assert!(q_lo <= q_hi);
    }
}
