extern crate std;

use super::*;
use character::{Character, CharacterClient};
use common::{
    clients::VaultClient,
    types::{Role, Split},
};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use mock_reflector::{MockReflector, MockReflectorClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    contract, contractimpl,
    events::Event,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    token::{StellarAssetClient, TokenClient},
    Env, Symbol,
};

pub(crate) struct Ctx {
    pub(crate) e: Env,
    pub(crate) admin: Address,
    pub(crate) usdc: MockUsdcClient<'static>,
    pub(crate) xlm: TokenClient<'static>,
    pub(crate) xlm_admin: StellarAssetClient<'static>,
    pub(crate) oracle: MockReflectorClient<'static>,
    pub(crate) reg: CreatorRegistryClient<'static>,
    pub(crate) chr: CharacterClient<'static>,
    pub(crate) v: SplitVaultClient<'static>,
    pub(crate) owner: Address,
    /// creator id 1, split 90/5/5
    pub(crate) id: u64,
}

fn sp(c: u32, t: u32, m: u32) -> Split {
    Split {
        creator_bps: c,
        treasury_bps: t,
        community_bps: m,
    }
}

pub(crate) fn s(e: &Env, v: &str) -> String {
    String::from_str(e, v)
}

pub(crate) fn setup() -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    // 14 decimals, price 0.12 USD, fresh at ledger time 100_000
    e.ledger().set_timestamp(100_000);
    let oracle_id = e.register(MockReflector, (14u32,));
    MockReflectorClient::new(&e, &oracle_id).set_price(&12_000_000_000_000, &100_000);
    let reg_id = e.register(CreatorRegistry, ());
    let chr_id = e.register(Character, (&admin,));
    let v_id = e.register(
        SplitVault,
        (
            &admin,
            &usdc_id,
            &xlm_id,
            &reg_id,
            &chr_id,
            &oracle_id,
            &OracleAsset::Other(Symbol::new(&e, "XLM")),
        ),
    );
    let chr = CharacterClient::new(&e, &chr_id);
    chr.grant_role(&admin, &Symbol::new(&e, "XP_GRANTER"), &v_id);
    let reg = CreatorRegistryClient::new(&e, &reg_id);
    let owner = Address::generate(&e);
    let id = reg.register(&owner, &s(&e, "alice"), &sp(9000, 500, 500));
    Ctx {
        usdc: MockUsdcClient::new(&e, &usdc_id),
        xlm: TokenClient::new(&e, &xlm_id),
        xlm_admin: StellarAssetClient::new(&e, &xlm_id),
        oracle: MockReflectorClient::new(&e, &oracle_id),
        v: SplitVaultClient::new(&e, &v_id),
        e,
        admin,
        reg,
        chr,
        owner,
        id,
    }
}

fn funded(x: &Ctx, amount: i128) -> Address {
    let a = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &a, &amount);
    a
}

pub(crate) fn grant(x: &Ctx, role: &str) -> Address {
    let a = Address::generate(&x.e);
    x.v.grant_role(&x.admin, &Symbol::new(&x.e, role), &a);
    a
}

fn b(creator: i128, treasury: i128, community: i128) -> Buckets {
    Buckets {
        creator,
        treasury,
        community,
    }
}

#[test]
fn usdc_view_returns_the_token() {
    let x = setup();
    assert_eq!(x.v.usdc(), x.usdc.address);
}

#[test]
fn constants() {
    let x = setup();
    assert_eq!(x.v.min_usd(), 1_000_000);
    assert_eq!(x.v.max_usd(), 100_000_000);
}

#[test]
fn deposit_splits_98_1_1() {
    let x = setup();
    let c2 = Address::generate(&x.e);
    let id2 = x.reg.register(&c2, &s(&x.e, "bob"), &sp(9800, 100, 100));
    let tipper = funded(&x, 1_000_000_001);
    x.v.deposit(&tipper, &id2, &1_000_000_001, &s(&x.e, "gm"));
    // floor(1_000_000_001 * 100 / 10000) = 10_000_000, dust goes to the creator
    assert_eq!(
        x.v.buckets(&id2, &x.usdc.address),
        b(980_000_001, 10_000_000, 10_000_000)
    );
    assert_eq!(x.usdc.balance(&x.v.address), 1_000_000_001);
    assert_eq!(x.usdc.balance(&tipper), 0);
    // untouched creator and other asset
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address), b(0, 0, 0));
    assert_eq!(x.v.buckets(&id2, &Address::generate(&x.e)), b(0, 0, 0));
}

#[test]
fn deposit_emits_event_and_matches_split_amount() {
    let x = setup();
    let tipper = funded(&x, 777);
    x.v.deposit(&tipper, &x.id, &777, &s(&x.e, "memo"));
    let events = x.e.events().all();
    let (c, t, m) = usdc::split_amount(&x.e, 777, &sp(9000, 500, 500));
    assert_eq!(c + t + m, 777);
    assert_eq!((t, m), (38, 38));
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address), b(c, t, m));
    let expected = Deposited {
        creator_id: x.id,
        from: tipper,
        asset: x.usdc.address.clone(),
        amount: 777,
        usd_value: 777,
        creator_cut: c,
        treasury_cut: t,
        community_cut: m,
        memo: s(&x.e, "memo"),
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(events.events().contains(&expected));
}

#[test]
fn deposit_zero_rejected() {
    let x = setup();
    let tipper = funded(&x, 10);
    assert_eq!(
        x.v.try_deposit(&tipper, &x.id, &0, &s(&x.e, "")).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.v.try_deposit(&tipper, &x.id, &-5, &s(&x.e, "")).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn deposit_unknown_creator_panics() {
    let x = setup();
    let tipper = funded(&x, 10);
    // creator_registry::Error::UnknownCreator (#17) surfaces through the cross-contract call
    assert_eq!(
        x.v.try_deposit(&tipper, &99, &10, &s(&x.e, "")).err(),
        Some(Ok(soroban_sdk::Error::from_contract_error(17)))
    );
    assert_eq!(x.usdc.balance(&tipper), 10);
}

#[test]
fn deposit_grants_10xp_per_usd() {
    let x = setup();
    let tipper = funded(&x, 5_000_000);
    x.chr.mint(&tipper, &Role::Seer, &s(&x.e, "viewer"));
    x.v.deposit(&tipper, &x.id, &2_500_000, &s(&x.e, ""));
    assert_eq!(x.chr.xp_of(&tipper), 25);
    x.v.deposit(&tipper, &x.id, &99_999, &s(&x.e, "")); // < 0.1 USD rounds to 0 XP
    assert_eq!(x.chr.xp_of(&tipper), 25);
}

#[test]
fn depositor_without_character_gets_nothing() {
    let x = setup();
    let tipper = funded(&x, 3_000_000);
    x.v.deposit(&tipper, &x.id, &3_000_000, &s(&x.e, ""));
    assert_eq!(x.chr.xp_of(&tipper), 0);
    assert!(!x.chr.has_character(&tipper));
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address).creator, 2_700_000);
}

#[test]
fn fund_treasury_credits_only_treasury_without_xp() {
    let x = setup();
    let from = funded(&x, 4_000_000);
    x.chr.mint(&from, &Role::Bard, &s(&x.e, "viewer"));
    x.v.fund_treasury(&from, &x.id, &4_000_000, &s(&x.e, "failed quest"));
    let events = x.e.events().all();
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address), b(0, 4_000_000, 0));
    assert_eq!(x.chr.xp_of(&from), 0);
    let expected = TreasuryFunded {
        creator_id: x.id,
        from: from.clone(),
        amount: 4_000_000,
        reason: s(&x.e, "failed quest"),
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(events.events().contains(&expected));
    assert_eq!(
        x.v.try_fund_treasury(&from, &x.id, &0, &s(&x.e, "")).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.v.try_fund_treasury(&from, &42, &1, &s(&x.e, "")).err(),
        Some(Ok(soroban_sdk::Error::from_contract_error(17)))
    );
}

#[test]
fn withdraw_only_owner_and_zeroes_balance() {
    let x = setup();
    let tipper = funded(&x, 1_000_000);
    x.v.deposit(&tipper, &x.id, &1_000_000, &s(&x.e, ""));
    let to = Address::generate(&x.e);
    let usdc = x.usdc.address.clone();
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.v.try_withdraw_creator(&stranger, &x.id, &usdc, &to).err(),
        Some(Ok(Error::NotCreator.into()))
    );
    assert_eq!(x.v.withdraw_creator(&x.owner, &x.id, &usdc, &to), 900_000);
    let expected = CreatorWithdrawn {
        creator_id: x.id,
        to: to.clone(),
        asset: usdc.clone(),
        amount: 900_000,
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.usdc.balance(&to), 900_000);
    assert_eq!(x.v.buckets(&x.id, &usdc), b(0, 50_000, 50_000));
    assert_eq!(
        x.v.try_withdraw_creator(&x.owner, &x.id, &usdc, &to).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn withdraw_empty_other_asset_bucket_is_zero_amount() {
    let x = setup();
    let other = Address::generate(&x.e);
    let to = Address::generate(&x.e);
    assert_eq!(
        x.v.try_withdraw_creator(&x.owner, &x.id, &other, &to).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn spend_treasury_requires_role() {
    let x = setup();
    let tipper = funded(&x, 10_000_000);
    x.v.deposit(&tipper, &x.id, &10_000_000, &s(&x.e, "")); // treasury 500_000
    let to = Address::generate(&x.e);
    let usdc = x.usdc.address.clone();
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.v.try_spend_treasury(&nobody, &x.id, &usdc, &to, &1).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    // CSPEND is not TSPEND
    let cs = grant(&x, "CSPEND");
    assert!(x.v.try_spend_treasury(&cs, &x.id, &usdc, &to, &1).is_err());

    let ts = grant(&x, "TSPEND");
    x.v.spend_treasury(&ts, &x.id, &usdc, &to, &200_000);
    let expected = TreasurySpent {
        creator_id: x.id,
        to: to.clone(),
        asset: usdc.clone(),
        amount: 200_000,
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(x.e.events().all().events().contains(&expected));
    assert_eq!(x.usdc.balance(&to), 200_000);
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 300_000);
    assert_eq!(
        x.v.try_spend_treasury(&ts, &x.id, &usdc, &to, &300_001)
            .err(),
        Some(Ok(Error::InsufficientBalance.into()))
    );
    assert_eq!(
        x.v.try_spend_treasury(&ts, &x.id, &usdc, &to, &0).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn spend_community_caps_at_balance() {
    let x = setup();
    let tipper = funded(&x, 10_000_000);
    x.v.deposit(&tipper, &x.id, &10_000_000, &s(&x.e, "")); // community 500_000
    let to = Address::generate(&x.e);
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.v.try_spend_community(&nobody, &x.id, &to, &1).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    let cs = grant(&x, "CSPEND");
    assert_eq!(x.v.spend_community(&cs, &x.id, &to, &200_000), 200_000);
    let expected = CommunitySpent {
        creator_id: x.id,
        to: to.clone(),
        amount: 200_000,
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(x.e.events().all().events().contains(&expected));
    // asks for more than is left: pays what remains
    assert_eq!(x.v.spend_community(&cs, &x.id, &to, &1_000_000), 300_000);
    assert_eq!(x.usdc.balance(&to), 500_000);
    // empty: pays 0 and emits nothing from the vault
    assert_eq!(x.v.spend_community(&cs, &x.id, &to, &10), 0);
    assert!(x
        .e
        .events()
        .all()
        .filter_by_contract(&x.v.address)
        .events()
        .is_empty());
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address).community, 0);
}

#[test]
fn grant_role_admin_only() {
    let x = setup();
    let other = Address::generate(&x.e);
    assert_eq!(
        x.v.try_grant_role(&other, &Symbol::new(&x.e, "TSPEND"), &other)
            .err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
}

#[test]
fn buckets_ttl_is_extended_on_write() {
    let x = setup();
    let tipper = funded(&x, 1_000_000);
    x.v.deposit(&tipper, &x.id, &1_000_000, &s(&x.e, ""));
    x.e.as_contract(&x.v.address, || {
        let key = DataKey::Bal(x.id, x.usdc.address.clone());
        assert_eq!(
            x.e.storage().persistent().get_ttl(&key),
            common::ttl::EXTEND_TO
        );
    });
}

// ---- contract depositor (quests / battles route pools like this) -----------------------

#[contract]
struct PoolHolder;

#[contractimpl]
impl PoolHolder {
    pub fn route(env: Env, vault: Address, token: Address, creator_id: u64, amount: i128) {
        common::auth::authorize_transfer(&env, &token, &vault, amount);
        VaultClient::new(&env, &vault).deposit(
            &env.current_contract_address(),
            &creator_id,
            &amount,
            &String::from_str(&env, "pool"),
        );
    }
}

#[test]
fn contract_can_deposit_via_authorize_transfer() {
    let x = setup();
    let holder_id = x.e.register(PoolHolder, ());
    x.usdc.mint(&x.admin, &holder_id, &2_000_000);
    // From here on only the contracts' own authorizations count.
    x.e.set_auths(&[]);
    let holder = PoolHolderClient::new(&x.e, &holder_id);
    holder.route(&x.v.address, &x.usdc.address, &x.id, &1_500_000);
    assert_eq!(x.usdc.balance(&holder_id), 500_000);
    assert_eq!(
        x.v.buckets(&x.id, &x.usdc.address),
        b(1_350_000, 75_000, 75_000)
    );
}

#[test]
fn deposit_without_auth_fails() {
    let x = setup();
    let tipper = funded(&x, 1_000_000);
    x.e.set_auths(&[]);
    assert!(x
        .v
        .try_deposit(&tipper, &x.id, &1_000_000, &s(&x.e, ""))
        .is_err());
    assert_eq!(x.usdc.balance(&tipper), 1_000_000);
}

// ---- XLM tips (Task 4b) ----

fn xlm_funded(x: &Ctx, stroops: i128) -> Address {
    let a = Address::generate(&x.e);
    x.xlm_admin.mint(&a, &stroops);
    a
}

/// 100 XLM at 0.12 USD = 12 USD.
const HUNDRED_XLM: i128 = 1_000_000_000;

#[test]
fn xlm_tip_priced_and_split() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.chr.mint(&tipper, &Role::Seer, &s(&x.e, "viewer"));
    assert_eq!(x.v.quote_xlm(&HUNDRED_XLM), 12_000_000);
    x.v.tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, "gm"));
    // events() only holds the last invocation, so capture it before any view call
    let events = x.e.events().all();
    // split 90/5/5 of the stroops
    let xlm = x.xlm.address.clone();
    assert_eq!(
        x.v.buckets(&x.id, &xlm),
        b(900_000_000, 50_000_000, 50_000_000)
    );
    assert_eq!(x.xlm.balance(&x.v.address), HUNDRED_XLM);
    assert_eq!(x.xlm.balance(&tipper), 0);
    assert_eq!(x.chr.xp_of(&tipper), 120); // 12 USD * 10
    let expected = Deposited {
        creator_id: x.id,
        from: tipper,
        asset: xlm,
        amount: HUNDRED_XLM,
        usd_value: 12_000_000,
        creator_cut: 900_000_000,
        treasury_cut: 50_000_000,
        community_cut: 50_000_000,
        memo: s(&x.e, "gm"),
    }
    .to_xdr(&x.e, &x.v.address);
    assert!(events.events().contains(&expected));
}

#[test]
fn xlm_buckets_separate_from_usdc() {
    let x = setup();
    let t1 = xlm_funded(&x, HUNDRED_XLM);
    let t2 = funded(&x, 5_000_000);
    x.v.tip_xlm(&t1, &x.id, &HUNDRED_XLM, &s(&x.e, ""));
    x.v.deposit(&t2, &x.id, &5_000_000, &s(&x.e, ""));
    assert_eq!(
        x.v.buckets(&x.id, &x.usdc.address),
        b(4_500_000, 250_000, 250_000)
    );
    assert_eq!(
        x.v.buckets(&x.id, &x.xlm.address),
        b(900_000_000, 50_000_000, 50_000_000)
    );
}

#[test]
fn stale_price_rejected() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    // exactly 900 s old is still fine
    x.e.ledger().set_timestamp(100_900);
    assert_eq!(x.v.quote_xlm(&HUNDRED_XLM), 12_000_000);
    x.e.ledger().set_timestamp(100_901);
    assert_eq!(
        x.v.try_tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""))
            .err(),
        Some(Ok(Error::PriceStale.into()))
    );
    assert_eq!(
        x.v.try_quote_xlm(&HUNDRED_XLM).err(),
        Some(Ok(Error::PriceStale.into()))
    );
    assert_eq!(x.xlm.balance(&tipper), HUNDRED_XLM);
}

#[test]
fn future_timestamp_rejected() {
    let x = setup();
    x.oracle.set_price(&12_000_000_000_000, &100_001);
    assert_eq!(
        x.v.try_quote_xlm(&HUNDRED_XLM).err(),
        Some(Ok(Error::PriceStale.into()))
    );
}

#[test]
fn missing_price_rejected() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.oracle.clear_price();
    assert_eq!(
        x.v.try_tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""))
            .err(),
        Some(Ok(Error::PriceUnavailable.into()))
    );
}

#[test]
fn negative_and_zero_price_rejected() {
    let x = setup();
    for p in [-1i128, 0] {
        x.oracle.set_price(&p, &100_000);
        assert_eq!(
            x.v.try_quote_xlm(&HUNDRED_XLM).err(),
            Some(Ok(Error::BadPrice.into()))
        );
    }
}

#[test]
fn zero_amount_rejected() {
    let x = setup();
    let tipper = xlm_funded(&x, 1);
    assert_eq!(
        x.v.try_tip_xlm(&tipper, &x.id, &0, &s(&x.e, "")).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.v.try_quote_xlm(&-5).err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
}

#[test]
fn below_1_usd_rejected() {
    let x = setup();
    // 8.33 XLM = 0.9996 USD, 8.34 XLM = 1.0008 USD
    let tipper = xlm_funded(&x, 90_000_000);
    assert_eq!(
        x.v.try_tip_xlm(&tipper, &x.id, &83_300_000, &s(&x.e, ""))
            .err(),
        Some(Ok(Error::TipTooSmall.into()))
    );
    // quote does not enforce the minimum
    assert_eq!(x.v.quote_xlm(&83_300_000), 999_600);
    x.v.tip_xlm(&tipper, &x.id, &83_400_000, &s(&x.e, ""));
    assert_eq!(x.v.buckets(&x.id, &x.xlm.address).creator, 75_060_000);
}

#[test]
fn above_100_usd_rejected() {
    let x = setup();
    // 100 USD = 833.33.. XLM
    let tipper = xlm_funded(&x, 9_000_000_000);
    assert_eq!(
        x.v.try_tip_xlm(&tipper, &x.id, &8_333_334_000, &s(&x.e, ""))
            .err(),
        Some(Ok(Error::TipTooLarge.into()))
    );
    // 100.00000008 USD floors to exactly the maximum, which is allowed
    assert_eq!(x.v.quote_xlm(&8_333_333_334), 100_000_000);
    x.v.tip_xlm(&tipper, &x.id, &8_333_333_333, &s(&x.e, ""));
    // a clearly larger one is rejected, and quote still reports it
    assert_eq!(x.v.quote_xlm(&9_000_000_000), 108_000_000);
}

#[test]
fn unknown_creator_rejected_without_moving_funds() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    assert!(x
        .v
        .try_tip_xlm(&tipper, &99, &HUNDRED_XLM, &s(&x.e, ""))
        .is_err());
    assert_eq!(x.xlm.balance(&tipper), HUNDRED_XLM);
}

#[test]
fn tip_xlm_without_auth_fails() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.e.set_auths(&[]);
    assert!(x
        .v
        .try_tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""))
        .is_err());
}

#[test]
fn oracle_decimals_18_works() {
    let x = setup();
    x.oracle.set_decimals(&18);
    x.oracle.set_price(&120_000_000_000_000_000, &100_000);
    assert_eq!(x.v.quote_xlm(&HUNDRED_XLM), 12_000_000);
}

#[test]
fn oracle_decimals_overflowing_scale_is_typed_overflow() {
    let x = setup();
    x.oracle.set_decimals(&38); // 10^39 does not fit i128
    assert_eq!(
        x.v.try_quote_xlm(&HUNDRED_XLM).err(),
        Some(Ok(common::CommonError::Overflow.into()))
    );
}

#[test]
fn withdraw_creator_xlm() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.v.tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""));
    let to = Address::generate(&x.e);
    let xlm = x.xlm.address.clone();
    assert_eq!(
        x.v.withdraw_creator(&x.owner, &x.id, &xlm, &to),
        900_000_000
    );
    assert_eq!(x.xlm.balance(&to), 900_000_000);
    assert_eq!(x.xlm.balance(&x.v.address), 100_000_000);
    assert_eq!(x.v.buckets(&x.id, &xlm), b(0, 50_000_000, 50_000_000));
}

#[test]
fn spend_treasury_xlm() {
    let x = setup();
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.v.tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""));
    let ts = grant(&x, "TSPEND");
    let to = Address::generate(&x.e);
    let xlm = x.xlm.address.clone();
    x.v.spend_treasury(&ts, &x.id, &xlm, &to, &20_000_000);
    assert_eq!(x.xlm.balance(&to), 20_000_000);
    assert_eq!(x.v.buckets(&x.id, &xlm).treasury, 30_000_000);
    assert_eq!(
        x.v.try_spend_treasury(&ts, &x.id, &xlm, &to, &30_000_001)
            .err(),
        Some(Ok(Error::InsufficientBalance.into()))
    );
    // the USDC treasury bucket is untouched and empty
    assert_eq!(
        x.v.try_spend_treasury(&ts, &x.id, &x.usdc.address, &to, &1)
            .err(),
        Some(Ok(Error::InsufficientBalance.into()))
    );
}

// ---- treasury strategy (Task 4c) ----

/// Registers a `mock_yield_vault` over mUSDC (a mUSDC minter) and makes it the strategy.
pub(crate) fn with_yield_vault(x: &Ctx, apr: u32) -> Address {
    let sv = x.e.register(
        mock_yield_vault::MockYieldVault,
        (&x.admin, &x.usdc.address, apr),
    );
    x.usdc.set_minter(&x.admin, &sv, &true);
    x.v.set_strategy(&x.admin, &Some(sv.clone()));
    sv
}

/// Registers the community pool (stable leg + liquid staking leg, no APR) with the vault as
/// its only depositor, and makes it the strategy.
pub(crate) fn with_pool(x: &Ctx, fee: u32, lst_bps: u32) -> Address {
    let usdc = &x.usdc.address;
    let stable =
        x.e.register(mock_yield_vault::MockYieldVault, (&x.admin, usdc, 0u32));
    let leg =
        x.e.register(mock_lst_leg::MockLstLeg, (&x.admin, usdc, 0u32, fee));
    let pool = x.e.register(
        pool_vault::PoolVault,
        (&x.admin, usdc, &stable, &leg, &x.v.address, lst_bps),
    );
    x.usdc.set_minter(&x.admin, &stable, &true);
    x.usdc.set_minter(&x.admin, &leg, &true);
    mock_lst_leg::MockLstLegClient::new(&x.e, &leg).bind(&x.admin, &pool);
    x.v.set_strategy(&x.admin, &Some(pool.clone()));
    pool
}

/// Funds the treasury of creator 1 with `amount` and returns a TSPEND holder.
pub(crate) fn treasury(x: &Ctx, amount: i128) -> Address {
    let from = funded(x, amount);
    x.v.fund_treasury(&from, &x.id, &amount, &s(&x.e, "seed"));
    grant(x, "TSPEND")
}

fn shares_of(x: &Ctx, id: u64) -> i128 {
    x.e.as_contract(&x.v.address, || {
        x.e.storage()
            .persistent()
            .get(&DataKey::TShares(id))
            .unwrap_or(0)
    })
}

fn has_event<E: Event>(x: &Ctx, events: &soroban_sdk::testutils::ContractEvents, ev: E) -> bool {
    events.events().contains(&ev.to_xdr(&x.e, &x.v.address))
}

#[test]
fn set_strategy_admin_only_checks_asset_and_emits() {
    let x = setup();
    assert_eq!(x.v.strategy(), None);
    let sv = x.e.register(
        mock_yield_vault::MockYieldVault,
        (&x.admin, &x.usdc.address, 0u32),
    );
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.v.try_set_strategy(&nobody, &Some(sv.clone())).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    // a strategy over another token is rejected
    let other_token = x.e.register(MockUsdc, (&x.admin,));
    let wrong = x.e.register(
        mock_yield_vault::MockYieldVault,
        (&x.admin, &other_token, 0u32),
    );
    assert_eq!(
        x.v.try_set_strategy(&x.admin, &Some(wrong)).err(),
        Some(Ok(Error::WrongAsset.into()))
    );
    x.v.set_strategy(&x.admin, &Some(sv.clone()));
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        StrategySet {
            strategy: Some(sv.clone())
        }
    ));
    assert_eq!(x.v.strategy(), Some(sv));
    x.v.set_strategy(&x.admin, &None);
    let events = x.e.events().all();
    assert!(has_event(&x, &events, StrategySet { strategy: None }));
    assert_eq!(x.v.strategy(), None);
}

#[test]
fn set_treasury_target_rules() {
    let x = setup();
    let ts = grant(&x, "TSPEND");
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.v.try_set_treasury_target(&nobody, &x.id, &1_000).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    // no strategy yet: only 0 is allowed
    assert_eq!(
        x.v.try_set_treasury_target(&ts, &x.id, &1_000).err(),
        Some(Ok(Error::NoStrategy.into()))
    );
    x.v.set_treasury_target(&ts, &x.id, &0);
    with_yield_vault(&x, 0);
    assert_eq!(
        x.v.try_set_treasury_target(&ts, &x.id, &5_001).err(),
        Some(Ok(Error::InvalidTarget.into()))
    );
    // unknown creator: registry's UnknownCreator (#17)
    assert_eq!(
        x.v.try_set_treasury_target(&ts, &42, &1_000).err(),
        Some(Ok(soroban_sdk::Error::from_contract_error(17)))
    );
    x.v.set_treasury_target(&ts, &x.id, &5_000);
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryTargetSet {
            creator_id: x.id,
            bps: 5_000
        }
    ));
    assert_eq!(x.v.treasury_target_bps(&x.id), 5_000);
}

#[test]
fn rebalance_without_strategy_rejected() {
    let x = setup();
    assert_eq!(
        x.v.try_rebalance(&x.id).err(),
        Some(Ok(Error::NoStrategy.into()))
    );
}

#[test]
fn vault_rebalance_invests_to_target() {
    let x = setup();
    let sv = with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    // anyone may rebalance, and the token pull is the vault's own authorization
    x.e.set_auths(&[]);
    assert!(x.v.rebalance(&x.id));
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryInvested {
            creator_id: x.id,
            assets: 400_000_000,
            shares: 400_000_000_000
        }
    ));
    let usdc = x.usdc.address.clone();
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 600_000_000);
    assert_eq!(x.v.invested_value(&x.id), 400_000_000);
    assert_eq!(x.v.treasury_total(&x.id, &usdc), 1_000_000_000);
    assert_eq!(shares_of(&x, x.id), 400_000_000_000);
    assert_eq!(x.usdc.balance(&x.v.address), 600_000_000);
    assert_eq!(x.usdc.balance(&sv), 400_000_000);
    // at target: nothing to do
    assert!(!x.v.rebalance(&x.id));
}

#[test]
fn vault_small_drift_skipped() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    x.v.rebalance(&x.id);
    // +10 USDC: target 404, invested 400, the 4 USDC move is under 1% of 1010
    let from = funded(&x, 10_000_000);
    x.v.fund_treasury(&from, &x.id, &10_000_000, &s(&x.e, ""));
    assert!(!x.v.rebalance(&x.id));
    // a slightly lower target: 1.05 USDC excess, also under 1%
    x.v.set_treasury_target(&ts, &x.id, &3_950);
    assert!(!x.v.rebalance(&x.id));
    assert_eq!(x.v.invested_value(&x.id), 400_000_000);
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address).treasury, 610_000_000);
    // 30% of 1010 = 303: 97 USDC comes back
    x.v.set_treasury_target(&ts, &x.id, &3_000);
    assert!(x.v.rebalance(&x.id));
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryDivested {
            creator_id: x.id,
            assets: 97_000_000,
            shares: 97_000_000_000
        }
    ));
    assert_eq!(x.v.invested_value(&x.id), 303_000_000);
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address).treasury, 707_000_000);
}

#[test]
fn vault_target_zero_exits_fully() {
    let x = setup();
    let sv = with_yield_vault(&x, 800);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    x.v.rebalance(&x.id);
    x.e.ledger()
        .with_mut(|l| l.timestamp += mock_yield_vault::YEAR);
    // 8% on the invested 400
    assert_eq!(x.v.invested_value(&x.id), 431_999_999);
    let usdc = x.usdc.address.clone();
    assert_eq!(x.v.treasury_total(&x.id, &usdc), 1_031_999_999);
    x.v.set_treasury_target(&ts, &x.id, &0);
    assert!(x.v.rebalance(&x.id));
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryDivested {
            creator_id: x.id,
            assets: 431_999_999,
            shares: 400_000_000_000
        }
    ));
    assert_eq!(shares_of(&x, x.id), 0);
    assert_eq!(x.v.invested_value(&x.id), 0);
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 1_031_999_999);
    assert_eq!(x.usdc.balance(&sv), 1); // rounding dust stays with the virtual shares
    assert!(!x.v.rebalance(&x.id));
}

#[test]
fn spend_treasury_pulls_shortfall_from_strategy() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    x.v.rebalance(&x.id);
    let usdc = x.usdc.address.clone();
    let to = Address::generate(&x.e);
    // liquid 600, invested 400: the missing 100 is divested first
    x.v.spend_treasury(&ts, &x.id, &usdc, &to, &700_000_000);
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryDivested {
            creator_id: x.id,
            assets: 100_000_000,
            shares: 100_000_000_000
        }
    ));
    assert!(has_event(
        &x,
        &events,
        TreasurySpent {
            creator_id: x.id,
            to: to.clone(),
            asset: usdc.clone(),
            amount: 700_000_000
        }
    ));
    assert_eq!(x.usdc.balance(&to), 700_000_000);
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 0);
    assert_eq!(x.v.invested_value(&x.id), 300_000_000);
    // more than liquid + invested: everything would be divested but it is still short
    assert_eq!(
        x.v.try_spend_treasury(&ts, &x.id, &usdc, &to, &300_000_001)
            .err(),
        Some(Ok(Error::InsufficientBalance.into()))
    );
    assert_eq!(x.v.invested_value(&x.id), 300_000_000);
    // exactly everything works
    x.v.spend_treasury(&ts, &x.id, &usdc, &to, &300_000_000);
    assert_eq!(x.v.treasury_total(&x.id, &usdc), 0);
    assert_eq!(shares_of(&x, x.id), 0);
}

#[test]
fn set_strategy_blocked_while_invested() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &1_000);
    x.v.rebalance(&x.id);
    let other = x.e.register(
        mock_yield_vault::MockYieldVault,
        (&x.admin, &x.usdc.address, 0u32),
    );
    assert_eq!(
        x.v.try_set_strategy(&x.admin, &Some(other.clone())).err(),
        Some(Ok(Error::StrategyInUse.into()))
    );
    assert_eq!(
        x.v.try_set_strategy(&x.admin, &None).err(),
        Some(Ok(Error::StrategyInUse.into()))
    );
    // once every treasury is out, the strategy can change
    x.v.exit_strategy(&x.admin, &x.id);
    x.v.set_strategy(&x.admin, &Some(other.clone()));
    assert_eq!(x.v.strategy(), Some(other));
}

#[test]
fn exit_strategy_admin_only_resets_target_and_divests() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &2_500);
    x.v.rebalance(&x.id);
    assert_eq!(
        x.v.try_exit_strategy(&ts, &x.id).err(),
        Some(Ok(common::CommonError::NotAuthorized.into()))
    );
    x.v.exit_strategy(&x.admin, &x.id);
    let events = x.e.events().all();
    assert!(has_event(
        &x,
        &events,
        TreasuryTargetSet {
            creator_id: x.id,
            bps: 0
        }
    ));
    assert!(has_event(
        &x,
        &events,
        TreasuryDivested {
            creator_id: x.id,
            assets: 250_000_000,
            shares: 250_000_000_000
        }
    ));
    assert_eq!(x.v.treasury_target_bps(&x.id), 0);
    assert_eq!(x.v.invested_value(&x.id), 0);
    assert_eq!(x.v.buckets(&x.id, &x.usdc.address).treasury, 1_000_000_000);
    // nothing invested: a second exit is a no-op
    x.v.exit_strategy(&x.admin, &x.id);
}

#[test]
fn treasuries_are_tracked_per_creator() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    let c2 = Address::generate(&x.e);
    let id2 = x.reg.register(&c2, &s(&x.e, "bob"), &sp(9000, 500, 500));
    let from = funded(&x, 200_000_000);
    x.v.fund_treasury(&from, &id2, &200_000_000, &s(&x.e, ""));
    x.v.set_treasury_target(&ts, &x.id, &5_000);
    x.v.set_treasury_target(&ts, &id2, &5_000);
    x.v.rebalance(&x.id);
    x.v.rebalance(&id2);
    assert_eq!(x.v.invested_value(&x.id), 500_000_000);
    assert_eq!(x.v.invested_value(&id2), 100_000_000);
    x.v.exit_strategy(&x.admin, &x.id);
    // creator 2 is still invested, so the strategy stays locked
    assert_eq!(
        x.v.try_set_strategy(&x.admin, &None).err(),
        Some(Ok(Error::StrategyInUse.into()))
    );
    assert_eq!(x.v.invested_value(&id2), 100_000_000);
}

#[test]
fn treasury_total_xlm_is_liquid_only() {
    let x = setup();
    with_yield_vault(&x, 0);
    let tipper = xlm_funded(&x, HUNDRED_XLM);
    x.v.tip_xlm(&tipper, &x.id, &HUNDRED_XLM, &s(&x.e, ""));
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &5_000);
    x.v.rebalance(&x.id);
    assert_eq!(x.v.treasury_total(&x.id, &x.xlm.address), 50_000_000);
    assert_eq!(x.v.treasury_total(&x.id, &x.usdc.address), 1_000_000_000);
}

#[test]
fn treasury_strategy_ttl_is_extended() {
    let x = setup();
    with_yield_vault(&x, 0);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    x.v.rebalance(&x.id);
    x.e.as_contract(&x.v.address, || {
        for key in [DataKey::TShares(x.id), DataKey::Target(x.id)] {
            assert_eq!(
                x.e.storage().persistent().get_ttl(&key),
                common::ttl::EXTEND_TO
            );
        }
    });
}

#[test]
fn community_pool_as_strategy_end_to_end() {
    use soroban_sdk::{testutils::MockAuth, testutils::MockAuthInvoke, IntoVal};
    let x = setup();
    let pool = with_pool(&x, 20, 3_000);
    let pool_c = pool_vault::PoolVaultClient::new(&x.e, &pool);
    let ts = treasury(&x, 1_000_000_000);
    x.v.set_treasury_target(&ts, &x.id, &4_000);
    let usdc = x.usdc.address.clone();

    // invest through the pool with only the contracts' own authorizations
    x.e.set_auths(&[]);
    assert!(x.v.rebalance(&x.id));
    let events = x.e.events().all();
    // 280 to token staking, 120 to liquid staking worth 119.76: shares for 399.76
    assert!(has_event(
        &x,
        &events,
        TreasuryInvested {
            creator_id: x.id,
            assets: 400_000_000,
            shares: 399_760_000_000
        }
    ));
    assert_eq!(pool_c.balance(&x.v.address), 399_760_000_000);
    assert_eq!(x.v.invested_value(&x.id), 399_760_000);
    assert_eq!(x.v.treasury_total(&x.id, &usdc), 999_760_000);

    // a spend larger than the liquid part pulls the shortfall back out of the pool;
    // only the spender signs, the vault -> pool -> legs calls use contract auth
    let to = Address::generate(&x.e);
    x.e.mock_auths(&[MockAuth {
        address: &ts,
        invoke: &MockAuthInvoke {
            contract: &x.v.address,
            fn_name: "spend_treasury",
            args: (&ts, x.id, &usdc, &to, 700_000_000i128).into_val(&x.e),
            sub_invokes: &[],
        },
    }]);
    x.v.spend_treasury(&ts, &x.id, &usdc, &to, &700_000_000);
    assert_eq!(x.usdc.balance(&to), 700_000_000);
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 0);
    assert_eq!(x.v.invested_value(&x.id), 299_760_000);

    // full exit: the liquid staking leg leaves through its instant door
    x.e.mock_auths(&[MockAuth {
        address: &x.admin,
        invoke: &MockAuthInvoke {
            contract: &x.v.address,
            fn_name: "exit_strategy",
            args: (&x.admin, x.id).into_val(&x.e),
            sub_invokes: &[],
        },
    }]);
    x.v.exit_strategy(&x.admin, &x.id);
    assert_eq!(x.v.buckets(&x.id, &usdc).treasury, 299_760_000);
    assert_eq!(x.v.invested_value(&x.id), 0);
    assert_eq!(pool_c.total_supply(), 0);
    assert_eq!(pool_c.total_assets(), 0);
}
