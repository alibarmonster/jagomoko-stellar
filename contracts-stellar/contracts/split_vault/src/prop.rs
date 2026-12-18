use crate::test::{setup, treasury, with_pool};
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

    /// APR 0 and no exit fee: moving a treasury into the community pool and back never makes
    /// `treasury_total` drop by more than 2 units of rounding.
    #[test]
    fn prop_rebalance_conserves_total(
        amount in 1i128..=1_000_000_000_000,
        lst_bps in 0u32..=5_000,
        t1 in 0u32..=5_000,
        t2 in 0u32..=5_000,
        spend_frac in 0u32..=10_000,
    ) {
        let x = setup();
        with_pool(&x, 0, lst_bps);
        let ts = treasury(&x, amount);
        let usdc = x.usdc.address.clone();
        let mut before = x.v.treasury_total(&x.id, &usdc);
        prop_assert_eq!(before, amount);
        for t in [t1, t2] {
            x.v.set_treasury_target(&ts, &x.id, &t);
            x.v.rebalance(&x.id);
            let after = x.v.treasury_total(&x.id, &usdc);
            prop_assert!(after >= before - 2, "target {}: {} -> {}", t, before, after);
            prop_assert!(after <= before, "target {}: {} -> {} (profit)", t, before, after);
            before = after;
        }
        // a spend may pull its shortfall out of the pool; the rest keeps its value
        let spend = before * spend_frac as i128 / 10_000;
        if spend > 0 {
            x.v.spend_treasury(&ts, &x.id, &usdc, &Address::generate(&x.e), &spend);
            let after = x.v.treasury_total(&x.id, &usdc);
            prop_assert!(after >= before - spend - 2, "spend {}: {} -> {}", spend, before, after);
            before = after;
        }
        // target 0 exits fully
        x.v.set_treasury_target(&ts, &x.id, &0);
        x.v.rebalance(&x.id);
        let after = x.v.treasury_total(&x.id, &usdc);
        prop_assert!(after >= before - 2, "exit: {} -> {}", before, after);
        prop_assert_eq!(x.v.invested_value(&x.id), 0);
        prop_assert_eq!(x.usdc.balance(&x.v.address), after);
    }
}
