extern crate std;

use crate::test::{create, dispute_to_invalid, funded, resolve_by_finalize, setup};
use crate::{Error, TREASURY_CUT_BPS};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, .. ProptestConfig::default() })]

    /// 1..20 players on random sides with random stakes, verdict side A, side B or Invalid.
    /// The claims never pay out more than the pool minus the treasury cut, every winner gets at
    /// least their stake back (exactly their stake on a refund), and the rounding dust left in
    /// the contract is below one unit per winner.
    #[test]
    fn prop_payouts_bounded(
        players in prop::collection::vec((any::<bool>(), 1i128..=1_000_000_000_000), 1..20),
        outcome in 0u8..3,
    ) {
        let x = setup();
        let id = create(&x, false);
        let mut joined = std::vec::Vec::new();
        for (on_a, stake) in &players {
            let p = funded(&x, *stake);
            let side = if *on_a { 0u32 } else { 1 };
            x.b.join(&p, &id, &side, stake);
            joined.push((p, side, *stake));
        }
        let pool_a: i128 = joined.iter().filter(|j| j.1 == 0).map(|j| j.2).sum();
        let pool_b: i128 = joined.iter().filter(|j| j.1 == 1).map(|j| j.2).sum();
        let total = pool_a + pool_b;

        let winner = match outcome {
            0 => { resolve_by_finalize(&x, id, true); Some(0u32) }
            1 => { resolve_by_finalize(&x, id, false); Some(1u32) }
            _ => { dispute_to_invalid(&x, id, &joined[0].0); None }
        };
        let (winning, losing) = match winner {
            Some(0) => (pool_a, pool_b),
            Some(_) => (pool_b, pool_a),
            None => (0, 0),
        };
        let refund_all = winner.is_none() || winning == 0 || losing == 0;
        let cut = if refund_all { 0 } else { losing * TREASURY_CUT_BPS as i128 / 10_000 };
        let b = x.b.get_battle(&id);
        prop_assert_eq!(b.refund_all, refund_all);
        prop_assert_eq!(x.usdc.balance(&x.b.address), total - cut);

        let mut paid = 0i128;
        let mut winners = 0i128;
        for (p, side, stake) in &joined {
            if refund_all || Some(*side) == winner {
                let (payout, _) = x.b.claim(p, &id);
                if refund_all {
                    prop_assert_eq!(payout, *stake);
                } else {
                    prop_assert!(payout >= *stake);
                }
                paid += payout;
                winners += 1;
            } else {
                prop_assert_eq!(
                    x.b.try_claim(p, &id).err(),
                    Some(Ok(Error::NothingToClaim.into()))
                );
            }
        }
        prop_assert!(paid <= total - cut);
        prop_assert!(total - cut - paid < winners.max(1));
        prop_assert_eq!(x.usdc.balance(&x.b.address), total - cut - paid);
    }
}
