extern crate std;

use super::*;
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    testutils::{storage::Persistent, Address as _, Ledger},
    Address, Env,
};

struct Ctx {
    e: Env,
    admin: Address,
    usdc: MockUsdcClient<'static>,
    v: MockYieldVaultClient<'static>,
}

const T0: u64 = 1_000;

fn setup(apr: u32) -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(T0);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let v_id = e.register(MockYieldVault, (&admin, &usdc_id, apr));
    let usdc = MockUsdcClient::new(&e, &usdc_id);
    usdc.set_minter(&admin, &v_id, &true);
    Ctx {
        v: MockYieldVaultClient::new(&e, &v_id),
        usdc,
        e,
        admin,
    }
}

fn funded(x: &Ctx, amount: i128) -> Address {
    let a = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &a, &amount);
    a
}

fn advance(x: &Ctx, secs: u64) {
    x.e.ledger().with_mut(|l| l.timestamp += secs);
}

#[test]
fn yield_vault_accrues_apr_over_year() {
    let x = setup(800);
    assert_eq!(x.v.apr_bps(), 800);
    assert_eq!(x.v.asset(), x.usdc.address);
    let alice = funded(&x, 1_000_000_000);
    // empty vault: 1000 shares per unit (decimals offset 3)
    assert_eq!(x.v.preview_deposit(&1_000_000_000), 1_000_000_000_000);
    assert_eq!(x.v.deposit(&alice, &1_000_000_000), 1_000_000_000_000);
    assert_eq!(x.v.balance(&alice), 1_000_000_000_000);
    assert_eq!(x.v.total_supply(), 1_000_000_000_000);
    assert_eq!(x.usdc.balance(&x.v.address), 1_000_000_000);

    advance(&x, YEAR);
    // 8% of 1000 USDC, counted virtually until accrued
    assert_eq!(x.v.pending_yield(), 80_000_000);
    assert_eq!(x.v.total_assets(), 1_080_000_000);
    assert_eq!(x.v.preview_redeem(&1_000_000_000_000), 1_079_999_999);
    assert_eq!(x.usdc.balance(&x.v.address), 1_000_000_000);

    assert_eq!(x.v.accrue(), 80_000_000);
    assert_eq!(x.usdc.balance(&x.v.address), 1_080_000_000);
    assert_eq!(x.v.pending_yield(), 0);
    assert_eq!(x.v.accrue(), 0);

    let to = Address::generate(&x.e);
    assert_eq!(x.v.redeem(&alice, &1_000_000_000_000, &to), 1_079_999_999);
    assert_eq!(x.usdc.balance(&to), 1_079_999_999);
    assert_eq!(x.v.balance(&alice), 0);
    assert_eq!(x.v.total_supply(), 0);
}

#[test]
fn redeem_accrues_first() {
    let x = setup(800);
    let alice = funded(&x, 1_000_000_000);
    x.v.deposit(&alice, &1_000_000_000);
    advance(&x, YEAR);
    // no explicit accrue: redeem mints the pending yield before paying
    let to = Address::generate(&x.e);
    assert_eq!(x.v.redeem(&alice, &1_000_000_000_000, &to), 1_079_999_999);
    assert_eq!(x.usdc.balance(&to), 1_079_999_999);
    assert_eq!(x.usdc.balance(&x.v.address), 1);
}

#[test]
fn withdraw_burns_shares_rounded_up() {
    let x = setup(0);
    let alice = funded(&x, 5_000_000);
    x.v.deposit(&alice, &5_000_000);
    // ceil(2_000_000 * (5e9 + 1000) / (5e6 + 1)) == 2e9 exactly
    assert_eq!(x.v.preview_withdraw(&2_000_000), 2_000_000_000);
    // 1 asset needs ceil(1 * 5_000_001_000 / 5_000_001) = 1000 shares
    assert_eq!(x.v.preview_withdraw(&1), 1_000);
    let to = Address::generate(&x.e);
    assert_eq!(x.v.withdraw(&alice, &2_000_000, &to), 2_000_000_000);
    assert_eq!(x.usdc.balance(&to), 2_000_000);
    assert_eq!(x.v.balance(&alice), 3_000_000_000);
    assert_eq!(x.v.total_assets(), 3_000_000);
    // more than the owner holds
    assert_eq!(
        x.v.try_withdraw(&alice, &3_000_001, &to).err(),
        Some(Ok(Error::InsufficientShares.into()))
    );
    assert_eq!(
        x.v.try_redeem(&alice, &3_000_000_001, &to).err(),
        Some(Ok(Error::InsufficientShares.into()))
    );
}

#[test]
fn zero_amounts_rejected() {
    let x = setup(0);
    let alice = funded(&x, 5);
    for r in [
        x.v.try_deposit(&alice, &0).err(),
        x.v.try_redeem(&alice, &0, &alice).err(),
        x.v.try_withdraw(&alice, &-1, &alice).err(),
    ] {
        assert_eq!(r, Some(Ok(Error::ZeroAmount.into())));
    }
}

#[test]
fn set_apr_accrues_at_old_rate_first() {
    let x = setup(800);
    let alice = funded(&x, 1_000_000_000);
    x.v.deposit(&alice, &1_000_000_000);
    advance(&x, YEAR / 2);
    x.v.set_apr(&x.admin, &1_600);
    assert_eq!(x.v.apr_bps(), 1_600);
    // half a year at 8% was minted before the change
    assert_eq!(x.usdc.balance(&x.v.address), 1_040_000_000);
    advance(&x, YEAR / 2);
    // the second half earns 16% on the grown balance
    assert_eq!(x.v.pending_yield(), 83_200_000);
    assert_eq!(x.v.total_assets(), 1_123_200_000);
}

#[test]
fn set_apr_admin_only_and_capped() {
    let x = setup(800);
    let other = Address::generate(&x.e);
    assert_eq!(
        x.v.try_set_apr(&other, &1).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    assert_eq!(
        x.v.try_set_apr(&x.admin, &1_000_001).err(),
        Some(Ok(Error::AprTooHigh.into()))
    );
    x.v.set_apr(&x.admin, &MAX_APR_BPS);
    assert_eq!(x.v.apr_bps(), 1_000_000);
}

#[test]
#[should_panic(expected = "Error(Contract, #11)")]
fn constructor_rejects_apr_above_max() {
    let e = Env::default();
    let admin = Address::generate(&e);
    e.register(
        MockYieldVault,
        (&admin, &Address::generate(&e), 1_000_001u32),
    );
}

#[test]
fn deposit_and_redeem_need_owner_auth() {
    let x = setup(0);
    let alice = funded(&x, 10);
    x.v.deposit(&alice, &10);
    x.e.set_auths(&[]);
    assert!(x.v.try_deposit(&alice, &1).is_err());
    assert!(x.v.try_redeem(&alice, &1_000, &alice).is_err());
    assert!(x.v.try_withdraw(&alice, &1, &alice).is_err());
    assert_eq!(x.v.balance(&alice), 10_000);
}

#[test]
fn share_entry_ttl_is_extended() {
    let x = setup(0);
    let alice = funded(&x, 10);
    x.v.deposit(&alice, &10);
    x.e.as_contract(&x.v.address, || {
        assert_eq!(
            x.e.storage()
                .persistent()
                .get_ttl(&DataKey::Shares(alice.clone())),
            common::ttl::EXTEND_TO
        );
    });
}
