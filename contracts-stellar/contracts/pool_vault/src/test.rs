extern crate std;

use super::*;
use mock_lst_leg::{MockLstLeg, MockLstLegClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use mock_yield_vault::{MockYieldVault, MockYieldVaultClient};
use proptest::prelude::*;
use soroban_sdk::{
    events::Event,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    Address, Env, Symbol,
};

struct Ctx {
    e: Env,
    admin: Address,
    usdc: MockUsdcClient<'static>,
    stable: MockYieldVaultClient<'static>,
    leg: MockLstLegClient<'static>,
    pool: PoolVaultClient<'static>,
    /// stands in for the split_vault
    depositor: Address,
}

fn setup_with(apr: u32, fee: u32, lst_bps: u32) -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(1_000);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let stable_id = e.register(MockYieldVault, (&admin, &usdc_id, apr));
    let leg_id = e.register(MockLstLeg, (&admin, &usdc_id, apr, fee));
    let depositor = Address::generate(&e);
    let pool_id = e.register(
        PoolVault,
        (&admin, &usdc_id, &stable_id, &leg_id, &depositor, lst_bps),
    );
    let usdc = MockUsdcClient::new(&e, &usdc_id);
    usdc.set_minter(&admin, &stable_id, &true);
    usdc.set_minter(&admin, &leg_id, &true);
    let leg = MockLstLegClient::new(&e, &leg_id);
    leg.bind(&admin, &pool_id);
    usdc.mint(&admin, &depositor, &10_000_000_000);
    Ctx {
        stable: MockYieldVaultClient::new(&e, &stable_id),
        pool: PoolVaultClient::new(&e, &pool_id),
        e,
        admin,
        usdc,
        leg,
        depositor,
    }
}

/// no yield, 20 bps instant fee, 30% liquid staking (defaultPoolConfig minus the APR)
fn setup() -> Ctx {
    setup_with(0, 20, 3_000)
}

fn curator(e: &Env) -> Symbol {
    Symbol::new(e, "CURATOR")
}

#[test]
fn constructor_wires_roles_and_views() {
    let x = setup();
    assert!(x.pool.has_role(&curator(&x.e), &x.admin));
    assert!(!x.pool.has_role(&curator(&x.e), &x.depositor));
    assert_eq!(x.pool.lst_bps(), 3_000);
    assert!(!x.pool.parked());
    assert_eq!(x.pool.asset(), x.usdc.address);
    assert_eq!(x.pool.total_assets(), 0);
    assert_eq!(x.pool.total_supply(), 0);
}

#[test]
#[should_panic(expected = "Error(Contract, #13)")]
fn constructor_rejects_stable_over_other_asset() {
    let e = Env::default();
    e.mock_all_auths();
    let admin = Address::generate(&e);
    let usdc = e.register(MockUsdc, (&admin,));
    let other = e.register(MockUsdc, (&admin,));
    let stable = e.register(MockYieldVault, (&admin, &other, 0u32));
    let leg = e.register(MockLstLeg, (&admin, &usdc, 0u32, 0u32));
    e.register(
        PoolVault,
        (&admin, &usdc, &stable, &leg, &Address::generate(&e), 0u32),
    );
}

#[test]
#[should_panic(expected = "Error(Contract, #13)")]
fn constructor_rejects_lst_leg_over_other_asset() {
    let e = Env::default();
    e.mock_all_auths();
    let admin = Address::generate(&e);
    let usdc = e.register(MockUsdc, (&admin,));
    let other = e.register(MockUsdc, (&admin,));
    let stable = e.register(MockYieldVault, (&admin, &usdc, 0u32));
    let leg = e.register(MockLstLeg, (&admin, &other, 0u32, 0u32));
    e.register(
        PoolVault,
        (&admin, &usdc, &stable, &leg, &Address::generate(&e), 0u32),
    );
}

#[test]
fn pool_deposit_only_depositor() {
    let x = setup();
    let stranger = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &stranger, &1_000_000);
    assert_eq!(
        x.pool.try_deposit(&stranger, &1_000_000).err(),
        Some(Ok(Error::NotDepositor.into()))
    );
    assert_eq!(
        x.pool.try_deposit(&x.depositor, &0).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    // estimate stays under what deposit mints (2 units of margin)
    assert_eq!(x.pool.preview_deposit(&1_000_000_000), 999_399_998_000);
    // 700 to token staking, 300 to liquid staking which is worth 299.4 after its exit fee:
    // shares are minted for the 999.4 actually added, not for the 1000 sent
    assert_eq!(
        x.pool.deposit(&x.depositor, &1_000_000_000),
        999_400_000_000
    );
    assert_eq!(x.pool.balance(&x.depositor), 999_400_000_000);
    assert_eq!(x.pool.idle_assets(), 0);
    assert_eq!(x.pool.stable_value(), 700_000_000);
    assert_eq!(x.pool.lst_value(), 299_400_000);
    assert_eq!(x.pool.total_assets(), 999_400_000);
    assert_eq!(x.usdc.balance(&x.depositor), 9_000_000_000);
    assert_eq!(x.usdc.balance(&x.stable.address), 700_000_000);
    assert_eq!(x.usdc.balance(&x.leg.address), 300_000_000);
}

#[test]
fn pool_mix_above_5000_rejected() {
    let x = setup();
    assert_eq!(
        x.pool.try_set_mix(&x.admin, &5_001).err(),
        Some(Ok(Error::InvalidMix.into()))
    );
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.pool.try_set_mix(&nobody, &1_000).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    x.pool.set_mix(&x.admin, &5_000);
    let expected = MixSet { lst_bps: 5_000 }.to_xdr(&x.e, &x.pool.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.pool.lst_bps(), 5_000);
    // a granted curator may set it too
    let cur = Address::generate(&x.e);
    x.pool.grant_role(&x.admin, &curator(&x.e), &cur);
    x.pool.set_mix(&cur, &0);
    assert_eq!(x.pool.lst_bps(), 0);
}

#[test]
#[should_panic(expected = "Error(Contract, #12)")]
fn constructor_rejects_mix_above_5000() {
    setup_with(0, 20, 5_001);
}

#[test]
fn pool_rebalance_moves_to_target() {
    let x = setup_with(0, 20, 0);
    x.pool.deposit(&x.depositor, &1_000_000_000);
    assert_eq!(x.pool.stable_value(), 1_000_000_000);
    assert_eq!(x.pool.lst_value(), 0);
    // nothing to do at the current mix
    assert!(!x.pool.rebalance_mix());

    x.pool.set_mix(&x.admin, &3_000);
    assert!(x.pool.rebalance_mix());
    let expected = LegsRebalanced {
        to_lst: 300_000_000,
        to_stable: 0,
    }
    .to_xdr(&x.e, &x.pool.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.pool.stable_value(), 700_000_000);
    assert_eq!(x.pool.lst_value(), 299_400_000);

    // the remaining drift (0.042% of the pool) is under MIN_MOVE_BPS
    assert!(!x.pool.rebalance_mix());

    // mix 0 always leaves liquid staking completely
    x.pool.set_mix(&x.admin, &0);
    assert!(x.pool.rebalance_mix());
    let expected = LegsRebalanced {
        to_lst: 0,
        to_stable: 299_400_000,
    }
    .to_xdr(&x.e, &x.pool.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.pool.lst_value(), 0);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);
    assert_eq!(x.pool.stable_value(), 999_400_000);
    assert_eq!(x.pool.idle_assets(), 0);
}

#[test]
fn pool_rebalance_partial_exit_from_lst() {
    let x = setup_with(0, 0, 5_000);
    x.pool.deposit(&x.depositor, &1_000_000_000);
    x.pool.set_mix(&x.admin, &2_000);
    assert!(x.pool.rebalance_mix());
    assert_eq!(x.pool.lst_value(), 200_000_000);
    assert_eq!(x.pool.stable_value(), 800_000_000);
}

#[test]
fn pool_emergency_exit_parks_and_frees_all() {
    let x = setup();
    x.pool.deposit(&x.depositor, &1_000_000_000);
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.pool.try_emergency_exit(&nobody).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );

    x.pool.emergency_exit(&x.admin);
    let events = x.e.events().all();
    for ev in [
        Parked { parked: true }.to_xdr(&x.e, &x.pool.address),
        MixSet { lst_bps: 0 }.to_xdr(&x.e, &x.pool.address),
    ] {
        assert!(events.events().contains(&ev));
    }
    assert!(x.pool.parked());
    assert_eq!(x.pool.lst_bps(), 0);
    assert_eq!(x.pool.idle_assets(), 999_400_000);
    assert_eq!(x.pool.stable_value(), 0);
    assert_eq!(x.pool.lst_value(), 0);
    assert_eq!(x.stable.balance(&x.pool.address), 0);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);

    // parked: nothing goes back to work, new money stays idle
    assert!(!x.pool.rebalance_mix());
    assert_eq!(x.pool.deposit(&x.depositor, &100_000_000), 100_000_000_000);
    assert_eq!(x.pool.idle_assets(), 1_099_400_000);

    // the treasuries can still be paid while parked
    let to = Address::generate(&x.e);
    assert_eq!(
        x.pool.redeem(&x.depositor, &100_000_000_000, &to),
        100_000_000
    );
    assert_eq!(x.usdc.balance(&to), 100_000_000);

    assert_eq!(
        x.pool.try_resume(&nobody).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    x.pool.resume(&x.admin);
    let expected = Parked { parked: false }.to_xdr(&x.e, &x.pool.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert!(!x.pool.parked());
    // idle money goes back to work on the next rebalance
    x.pool.set_mix(&x.admin, &3_000);
    assert!(x.pool.rebalance_mix());
    let expected = LegsRebalanced {
        to_lst: 299_820_000,
        to_stable: 999_400_000,
    }
    .to_xdr(&x.e, &x.pool.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.pool.idle_assets(), 0);
}

#[test]
fn redeem_frees_idle_then_stable_then_lst() {
    let x = setup();
    let shares = x.pool.deposit(&x.depositor, &1_000_000_000);
    assert_eq!(x.pool.preview_redeem(&shares), 999_400_000);
    let to = Address::generate(&x.e);
    assert_eq!(x.pool.redeem(&x.depositor, &shares, &to), 999_400_000);
    assert_eq!(x.usdc.balance(&to), 999_400_000);
    assert_eq!(x.pool.balance(&x.depositor), 0);
    assert_eq!(x.pool.total_supply(), 0);
    assert_eq!(x.pool.total_assets(), 0);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);
    assert_eq!(x.usdc.balance(&x.stable.address), 0);
}

#[test]
fn withdraw_takes_token_staking_first() {
    let x = setup();
    x.pool.deposit(&x.depositor, &1_000_000_000);
    assert_eq!(x.pool.preview_withdraw(&500_000_000), 500_000_000_000);
    let to = Address::generate(&x.e);
    assert_eq!(
        x.pool.withdraw(&x.depositor, &500_000_000, &to),
        500_000_000_000
    );
    assert_eq!(x.usdc.balance(&to), 500_000_000);
    assert_eq!(x.pool.stable_value(), 200_000_000);
    assert_eq!(x.pool.lst_value(), 299_400_000);
    // more than the stable leg holds: the rest comes out of liquid staking
    assert_eq!(
        x.pool.withdraw(&x.depositor, &400_000_000, &to),
        400_000_000_000
    );
    assert_eq!(x.pool.stable_value(), 0);
    // 200 net cost ceil(200 / 0.998) = 200.400802 gross; 99.599198 left is worth 99.399999
    assert_eq!(x.pool.lst_value(), 99_399_999);
    assert_eq!(x.usdc.balance(&to), 900_000_000);
}

#[test]
fn withdraw_errors() {
    let x = setup();
    let shares = x.pool.deposit(&x.depositor, &1_000_000);
    let to = Address::generate(&x.e);
    assert_eq!(
        x.pool.try_redeem(&x.depositor, &(shares + 1), &to).err(),
        Some(Ok(Error::InsufficientShares.into()))
    );
    assert_eq!(
        x.pool.try_withdraw(&x.depositor, &1_000_000, &to).err(),
        Some(Ok(Error::InsufficientShares.into()))
    );
    assert_eq!(
        x.pool.try_redeem(&x.depositor, &0, &to).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.pool.try_withdraw(&x.depositor, &0, &to).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn owner_auth_required() {
    let x = setup();
    let shares = x.pool.deposit(&x.depositor, &1_000_000);
    x.e.set_auths(&[]);
    assert!(x.pool.try_deposit(&x.depositor, &1).is_err());
    assert!(x
        .pool
        .try_redeem(&x.depositor, &shares, &x.depositor)
        .is_err());
    assert!(x.pool.try_withdraw(&x.depositor, &1, &x.depositor).is_err());
    assert_eq!(x.pool.balance(&x.depositor), shares);
}

#[test]
fn rebalance_mix_needs_no_signature() {
    let x = setup_with(0, 20, 0);
    x.pool.deposit(&x.depositor, &1_000_000_000);
    x.pool.set_mix(&x.admin, &3_000);
    x.e.set_auths(&[]);
    assert!(x.pool.rebalance_mix());
    assert_eq!(x.pool.lst_value(), 299_400_000);
}

#[test]
fn deposit_after_yield_gets_fair_shares() {
    let x = setup_with(1_000, 0, 0);
    x.pool.deposit(&x.depositor, &1_000_000_000);
    x.e.ledger()
        .with_mut(|l| l.timestamp += mock_yield_vault::YEAR);
    // 10% a year in the stable leg
    assert_eq!(x.pool.total_assets(), 1_099_999_999);
    let shares = x.pool.deposit(&x.depositor, &1_100_000_000);
    // the new money buys at the grown price: about 1e12 shares for 1.1x the assets
    assert_eq!(shares, 1_000_000_001_000);
    let to = Address::generate(&x.e);
    assert!(x.pool.redeem(&x.depositor, &shares, &to) <= 1_100_000_000);
}

#[test]
fn share_entry_ttl_is_extended() {
    let x = setup();
    x.pool.deposit(&x.depositor, &1_000_000);
    x.e.as_contract(&x.pool.address, || {
        assert_eq!(
            x.e.storage()
                .persistent()
                .get_ttl(&DataKey::Shares(x.depositor.clone())),
            common::ttl::EXTEND_TO
        );
    });
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, .. ProptestConfig::default() })]

    /// Without APR a deposit redeemed in full never pays more than it put in, and loses no more
    /// than the liquid staking exit fee on its share plus 2 units of rounding.
    #[test]
    fn prop_pool_round_trip_no_profit(
        seed in 0i128..=1_000_000_000_000,
        d in 1i128..=1_000_000_000_000,
        lst_bps in 0u32..=5_000,
        fee in 0u32..=100,
        rebalance_between in any::<bool>(),
    ) {
        let x = setup_with(0, fee, lst_bps);
        x.usdc.mint(&x.admin, &x.depositor, &(seed + d));
        if seed > 0 {
            x.pool.deposit(&x.depositor, &seed);
            if rebalance_between {
                x.pool.rebalance_mix();
            }
        }
        let shares = x.pool.deposit(&x.depositor, &d);
        let to = Address::generate(&x.e);
        let got = if shares > 0 { x.pool.redeem(&x.depositor, &shares, &to) } else { 0 };
        prop_assert_eq!(x.usdc.balance(&to), got);
        let to_lst = d * lst_bps as i128 / 10_000;
        let fee_cost = (to_lst * fee as i128 + 9_999) / 10_000;
        prop_assert!(got <= d, "got {} > deposit {}", got, d);
        prop_assert!(got >= d - fee_cost - 2, "got {} < {} - {} - 2", got, d, fee_cost);
    }
}
