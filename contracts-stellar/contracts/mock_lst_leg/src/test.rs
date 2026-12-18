extern crate std;

use super::*;
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, Env,
};

struct Ctx {
    e: Env,
    admin: Address,
    usdc: MockUsdcClient<'static>,
    leg: MockLstLegClient<'static>,
    pool: Address,
}

/// apr 10%, instant fee 20 bps (defaultPoolConfig), bound to `pool`, which holds 2000 USDC.
fn setup(apr: u32, fee: u32) -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(1_000);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let leg_id = e.register(MockLstLeg, (&admin, &usdc_id, apr, fee));
    let usdc = MockUsdcClient::new(&e, &usdc_id);
    usdc.set_minter(&admin, &leg_id, &true);
    let leg = MockLstLegClient::new(&e, &leg_id);
    let pool = Address::generate(&e);
    leg.bind(&admin, &pool);
    usdc.mint(&admin, &pool, &2_000_000_000);
    Ctx {
        e,
        admin,
        usdc,
        leg,
        pool,
    }
}

#[test]
fn views() {
    let x = setup(1_000, 20);
    assert_eq!(x.leg.apr_bps(), 1_000);
    assert_eq!(x.leg.instant_fee_bps(), 20);
    assert_eq!(x.leg.unbonding_period(), 0);
    assert_eq!(x.leg.asset(), x.usdc.address);
    assert_eq!(x.leg.pool(), Some(x.pool.clone()));
    assert_eq!(x.leg.total_value(), 0);
    assert_eq!(x.leg.preview_value_added(&1_000_000_000), 998_000_000);
    assert_eq!(x.leg.preview_value_added(&0), 0);
}

#[test]
fn lst_leg_withdraw_charges_fee() {
    let x = setup(0, 20);
    x.leg.deposit(&x.pool, &1_000_000_000);
    assert_eq!(x.usdc.balance(&x.leg.address), 1_000_000_000);
    // valued at the instant exit: 0.2% fee off
    assert_eq!(x.leg.total_value(), 998_000_000);

    let to = Address::generate(&x.e);
    // 499 USDC net needs ceil(499e6 / 0.998) = 500 USDC gross; the 1 USDC fee is burned
    x.leg.withdraw(&x.pool, &499_000_000, &to);
    assert_eq!(x.usdc.balance(&to), 499_000_000);
    assert_eq!(x.usdc.balance(&x.leg.address), 500_000_000);
    assert_eq!(x.leg.total_value(), 499_000_000);

    // asking for everything burns the whole position, no dust left behind
    x.leg.withdraw(&x.pool, &499_000_000, &to);
    assert_eq!(x.usdc.balance(&to), 998_000_000);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);
    assert_eq!(x.leg.total_value(), 0);
}

#[test]
fn full_exit_with_rounding_takes_everything() {
    let x = setup(0, 20);
    x.leg.deposit(&x.pool, &1_234_567);
    // floor(1_234_567 * 0.998) = 1_232_097
    assert_eq!(x.leg.total_value(), 1_232_097);
    let to = Address::generate(&x.e);
    x.leg.withdraw(&x.pool, &1_232_097, &to);
    assert_eq!(x.usdc.balance(&to), 1_232_097);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);
}

#[test]
fn withdraw_more_than_value_rejected() {
    let x = setup(0, 20);
    x.leg.deposit(&x.pool, &1_000_000_000);
    let to = Address::generate(&x.e);
    assert_eq!(
        x.leg.try_withdraw(&x.pool, &998_000_001, &to).err(),
        Some(Ok(Error::NotEnoughValue.into()))
    );
    assert_eq!(
        x.leg.try_withdraw(&x.pool, &0, &to).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.leg.try_deposit(&x.pool, &0).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn accrues_apr_by_minting() {
    let x = setup(1_000, 20);
    x.leg.deposit(&x.pool, &1_000_000_000);
    x.e.ledger().with_mut(|l| l.timestamp += YEAR);
    // 10% a year, valued net of the exit fee
    assert_eq!(x.leg.total_value(), 1_097_800_000);
    let to = Address::generate(&x.e);
    x.leg.withdraw(&x.pool, &1_097_800_000, &to);
    assert_eq!(x.usdc.balance(&to), 1_097_800_000);
    assert_eq!(x.usdc.balance(&x.leg.address), 0);
}

#[test]
fn deposit_accrues_before_adding() {
    let x = setup(1_000, 0);
    x.leg.deposit(&x.pool, &1_000_000_000);
    x.e.ledger().with_mut(|l| l.timestamp += YEAR);
    x.leg.deposit(&x.pool, &1_000_000);
    // the year of yield was minted at the old principal, the new deposit earned nothing yet
    assert_eq!(x.usdc.balance(&x.leg.address), 1_101_000_000);
    assert_eq!(x.leg.total_value(), 1_101_000_000);
}

#[test]
fn only_bound_pool_moves_money() {
    let x = setup(0, 20);
    let other = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &other, &10);
    assert_eq!(
        x.leg.try_deposit(&other, &10).err(),
        Some(Ok(Error::NotPool.into()))
    );
    x.leg.deposit(&x.pool, &10);
    assert_eq!(
        x.leg.try_withdraw(&other, &1, &other).err(),
        Some(Ok(Error::NotPool.into()))
    );
    // the pool's signature is required
    x.e.set_auths(&[]);
    assert!(x.leg.try_deposit(&x.pool, &1).is_err());
    assert!(x.leg.try_withdraw(&x.pool, &1, &x.pool).is_err());
}

#[test]
fn bind_once_by_admin() {
    let e = Env::default();
    e.mock_all_auths();
    let admin = Address::generate(&e);
    let usdc = e.register(MockUsdc, (&admin,));
    let leg = MockLstLegClient::new(&e, &e.register(MockLstLeg, (&admin, &usdc, 0u32, 20u32)));
    let pool = Address::generate(&e);
    // unbound: nobody may deposit
    assert_eq!(
        leg.try_deposit(&pool, &1).err(),
        Some(Ok(Error::NotPool.into()))
    );
    assert_eq!(
        leg.try_bind(&pool, &pool).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    leg.bind(&admin, &pool);
    assert_eq!(
        leg.try_bind(&admin, &Address::generate(&e)).err(),
        Some(Ok(Error::AlreadyBound.into()))
    );
    assert_eq!(leg.pool(), Some(pool));
}

#[test]
#[should_panic(expected = "Error(Contract, #15)")]
fn constructor_rejects_fee_above_100() {
    let e = Env::default();
    let a = Address::generate(&e);
    e.register(MockLstLeg, (&a, &Address::generate(&e), 0u32, 101u32));
}

#[test]
#[should_panic(expected = "Error(Contract, #14)")]
fn constructor_rejects_apr_above_max() {
    let e = Env::default();
    let a = Address::generate(&e);
    e.register(MockLstLeg, (&a, &Address::generate(&e), 1_000_001u32, 0u32));
}
