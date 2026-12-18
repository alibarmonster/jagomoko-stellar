use crate::usdc::split_amount;
use common::types::{Split, BPS};
use proptest::prelude::*;
use soroban_sdk::Env;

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
}
