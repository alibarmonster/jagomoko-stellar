extern crate std;

use crate::test::{create, dispute_to_invalid, fail_and_finalize, funded, setup};
use crate::FAIL_TREASURY_BPS;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, .. ProptestConfig::default() })]

    /// 1..=20 backers with random amounts, verdict No or Invalid: the claims never pay out more
    /// than `refundable`, and the rounding dust left behind is below one unit per backer.
    #[test]
    fn prop_refunds_never_exceed_refundable(
        amounts in prop::collection::vec(1i128..=1_000_000_000_000, 1..=20),
        invalid in any::<bool>(),
    ) {
        let x = setup();
        let id = create(&x);
        let mut backers = std::vec::Vec::new();
        for a in &amounts {
            let b = funded(&x, *a);
            x.q.back(&b, &id, a);
            backers.push(b);
        }
        let pool: i128 = amounts.iter().sum();
        if invalid {
            dispute_to_invalid(&x, id, &backers[0]);
        } else {
            fail_and_finalize(&x, id);
        }
        let refundable = x.q.get_quest(&id).refundable;
        let expected = if invalid { pool } else { pool - pool * FAIL_TREASURY_BPS as i128 / 10_000 };
        prop_assert_eq!(refundable, expected);

        let mut paid = 0i128;
        for b in &backers {
            paid += x.q.claim(b, &id);
        }
        prop_assert!(paid <= refundable);
        prop_assert!(refundable - paid < backers.len() as i128);
        prop_assert_eq!(x.usdc.balance(&x.q.address), refundable - paid);
    }
}
