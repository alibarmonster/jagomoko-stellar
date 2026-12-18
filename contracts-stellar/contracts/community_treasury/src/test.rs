extern crate std;

use super::*;
use character::{Character, CharacterClient};
use common::{
    clients::OracleAsset,
    types::{ProposalKind, ProposalStatus, Role, Split, XpKind},
};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use mock_reflector::{MockReflector, MockReflectorClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    events::Event,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    token::{StellarAssetClient, TokenClient},
    Symbol,
};
use split_vault::{SplitVault, SplitVaultClient};

const T0: u64 = 100_000;
const PERIOD: u64 = 1_000;
const QUORUM: u64 = 3;
const USDC: i128 = 1_000_000;

struct Ctx {
    e: Env,
    admin: Address,
    owner: Address,
    usdc: MockUsdcClient<'static>,
    xlm: TokenClient<'static>,
    xlm_admin: StellarAssetClient<'static>,
    chr: CharacterClient<'static>,
    v: SplitVaultClient<'static>,
    t: CommunityTreasuryClient<'static>,
    id: u64,
}

fn s(e: &Env, v: &str) -> String {
    String::from_str(e, v)
}

/// Real usdc, registry, character, split vault (with an XLM oracle) and treasury. The treasury
/// holds TSPEND on the vault and XP_GRANTER on the character; the vault holds XP_GRANTER.
fn setup() -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(T0);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let oracle_id = e.register(MockReflector, (14u32,));
    MockReflectorClient::new(&e, &oracle_id).set_price(&12_000_000_000_000, &T0);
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
    let t_id = e.register(
        CommunityTreasury,
        (&reg_id, &chr_id, &v_id, &PERIOD, &QUORUM),
    );
    let chr = CharacterClient::new(&e, &chr_id);
    let granter = Symbol::new(&e, "XP_GRANTER");
    for who in [&v_id, &t_id, &admin] {
        chr.grant_role(&admin, &granter, who);
    }
    let v = SplitVaultClient::new(&e, &v_id);
    v.grant_role(&admin, &Symbol::new(&e, "TSPEND"), &t_id);
    let reg = CreatorRegistryClient::new(&e, &reg_id);
    let owner = Address::generate(&e);
    let id = reg.register(
        &owner,
        &s(&e, "alice"),
        &Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        },
    );
    Ctx {
        usdc: MockUsdcClient::new(&e, &usdc_id),
        xlm: TokenClient::new(&e, &xlm_id),
        xlm_admin: StellarAssetClient::new(&e, &xlm_id),
        t: CommunityTreasuryClient::new(&e, &t_id),
        v,
        chr,
        e,
        admin,
        owner,
        id,
    }
}

/// A viewer with a character holding exactly `xp` (sqrt(xp) voting weight).
fn viewer(x: &Ctx, xp: u64) -> Address {
    let a = Address::generate(&x.e);
    x.chr.mint(&a, &Role::Knight, &s(&x.e, "v"));
    if xp > 0 {
        x.chr.grant_xp(&x.admin, &a, &xp, &XpKind::Tip);
    }
    a
}

fn fund_treasury(x: &Ctx, amount: i128) {
    let from = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &from, &amount);
    x.v.fund_treasury(&from, &x.id, &amount, &s(&x.e, "seed"));
}

fn spend(x: &Ctx, proposer: &Address, to: &Address, amount: i128) -> u64 {
    x.t.propose(
        proposer,
        &x.id,
        &x.usdc.address,
        to,
        &amount,
        &s(&x.e, "buy a mic"),
    )
}

fn past_end(x: &Ctx) {
    x.e.ledger().set_timestamp(T0 + PERIOD);
}

fn with_yield_vault(x: &Ctx) -> Address {
    let sv = x.e.register(
        mock_yield_vault::MockYieldVault,
        (&x.admin, &x.usdc.address, 0u32),
    );
    x.usdc.set_minter(&x.admin, &sv, &true);
    x.v.set_strategy(&x.admin, &Some(sv.clone()));
    sv
}

#[test]
fn propose_requires_character() {
    let x = setup();
    with_yield_vault(&x);
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.t.try_propose(
            &nobody,
            &x.id,
            &x.usdc.address,
            &nobody,
            &USDC,
            &s(&x.e, "mic")
        )
        .err(),
        Some(Ok(Error::NoCharacter.into()))
    );
    assert_eq!(
        x.t.try_propose_allocation(&nobody, &x.id, &0, &s(&x.e, "mic"))
            .err(),
        Some(Ok(Error::NoCharacter.into()))
    );
}

#[test]
fn propose_stores_grants_xp_and_emits() {
    let x = setup();
    let p = viewer(&x, 0);
    let to = Address::generate(&x.e);
    let pid = spend(&x, &p, &to, 5 * USDC);
    assert_eq!(pid, 1);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.t.address),
        [ProposalCreated {
            proposal_id: 1,
            creator_id: x.id,
            proposer: p.clone(),
            kind: 0,
            asset: x.usdc.address.clone(),
            recipient: Some(to.clone()),
            amount: 5 * USDC,
            description: s(&x.e, "buy a mic"),
            ends_at: T0 + PERIOD,
        }
        .to_xdr(&x.e, &x.t.address)]
    );
    let want = Proposal {
        creator_id: x.id,
        proposer: p.clone(),
        asset: x.usdc.address.clone(),
        recipient: Some(to.clone()),
        amount: 5 * USDC,
        description: s(&x.e, "buy a mic"),
        ends_at: T0 + PERIOD,
        for_weight: 0,
        against_weight: 0,
        status: ProposalStatus::Active,
        kind: ProposalKind::Spend,
    };
    assert_eq!(x.t.get_proposal(&1), want);
    assert_eq!(x.chr.xp_of(&p), 10);
    assert_eq!(spend(&x, &viewer(&x, 0), &Address::generate(&x.e), 1), 2);
}

#[test]
fn propose_validates_inputs() {
    let x = setup();
    let p = viewer(&x, 0);
    let to = Address::generate(&x.e);
    let usdc = x.usdc.address.clone();
    assert_eq!(
        x.t.try_propose(&p, &x.id, &usdc, &to, &0, &s(&x.e, "mic"))
            .err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.t.try_propose(&p, &x.id, &usdc, &to, &-1, &s(&x.e, "mic"))
            .err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    assert_eq!(
        x.t.try_propose(&p, &x.id, &usdc, &to, &1, &s(&x.e, ""))
            .err(),
        Some(Ok(Error::InvalidDescription.into()))
    );
    let long = "a".repeat(281);
    assert_eq!(
        x.t.try_propose(&p, &x.id, &usdc, &to, &1, &s(&x.e, &long))
            .err(),
        Some(Ok(Error::InvalidDescription.into()))
    );
    let max = "a".repeat(280);
    x.t.propose(&p, &x.id, &usdc, &to, &1, &s(&x.e, &max));
    // unknown creator surfaces the registry error (UnknownCreator), nothing is stored
    assert!(x
        .t
        .try_propose(&p, &99, &usdc, &to, &1, &s(&x.e, "mic"))
        .is_err());
    assert_eq!(
        x.t.try_get_proposal(&2).err(),
        Some(Ok(Error::UnknownProposal.into()))
    );
}

#[test]
fn propose_requires_auth() {
    let x = setup();
    let p = viewer(&x, 0);
    x.e.set_auths(&[]);
    assert!(x
        .t
        .try_propose(&p, &x.id, &x.usdc.address, &p, &1, &s(&x.e, "mic"))
        .is_err());
}

#[test]
fn vote_weight_is_sqrt_xp() {
    let x = setup();
    let p = viewer(&x, 0);
    let pid = spend(&x, &p, &p, USDC);
    let a = viewer(&x, 100);
    let b = viewer(&x, 49);
    x.t.vote(&a, &pid, &true);
    x.t.vote(&b, &pid, &false);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.t.address),
        [ProposalVoted {
            proposal_id: pid,
            voter: b.clone(),
            support: false,
            weight: 7,
        }
        .to_xdr(&x.e, &x.t.address)]
    );
    let got = x.t.get_proposal(&pid);
    assert_eq!((got.for_weight, got.against_weight), (10, 7));
    assert!(x.t.has_voted(&pid, &a));
    assert!(x.t.has_voted(&pid, &b));
    assert!(!x.t.has_voted(&pid, &p));
    // VOTE_XP 5 granted
    assert_eq!(x.chr.xp_of(&a), 105);
    assert_eq!(x.chr.xp_of(&b), 54);
}

#[test]
fn vote_rejects_no_weight_and_no_character() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    let zero = viewer(&x, 0);
    assert_eq!(
        x.t.try_vote(&zero, &pid, &true).err(),
        Some(Ok(Error::NoWeight.into()))
    );
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.t.try_vote(&nobody, &pid, &true).err(),
        Some(Ok(Error::NoWeight.into()))
    );
    assert!(!x.t.has_voted(&pid, &zero));
}

#[test]
fn double_vote_rejected() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    let a = viewer(&x, 16);
    x.t.vote(&a, &pid, &true);
    assert_eq!(
        x.t.try_vote(&a, &pid, &false).err(),
        Some(Ok(Error::AlreadyVoted.into()))
    );
    assert_eq!(x.t.get_proposal(&pid).for_weight, 4);
}

#[test]
fn vote_window_and_status() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    let a = viewer(&x, 16);
    x.e.ledger().set_timestamp(T0 + PERIOD - 1);
    x.t.vote(&a, &pid, &true);
    past_end(&x);
    assert_eq!(
        x.t.try_vote(&viewer(&x, 16), &pid, &true).err(),
        Some(Ok(Error::VotingEnded.into()))
    );
    x.t.execute(&pid);
    assert_eq!(
        x.t.try_vote(&viewer(&x, 16), &pid, &true).err(),
        Some(Ok(Error::NotActive.into()))
    );
    assert_eq!(
        x.t.try_vote(&a, &99, &true).err(),
        Some(Ok(Error::UnknownProposal.into()))
    );
}

#[test]
fn execute_before_end_rejected() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    x.e.ledger().set_timestamp(T0 + PERIOD - 1);
    assert_eq!(
        x.t.try_execute(&pid).err(),
        Some(Ok(Error::VotingActive.into()))
    );
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Active);
}

#[test]
fn passes_needs_majority_and_quorum() {
    let x = setup();
    fund_treasury(&x, 100 * USDC);
    let to = Address::generate(&x.e);
    // quorum 3: weight 2 for, 0 against -> defeated
    let low = spend(&x, &viewer(&x, 0), &to, USDC);
    x.t.vote(&viewer(&x, 4), &low, &true);
    // tie 3-3 -> defeated
    let tie = spend(&x, &viewer(&x, 0), &to, USDC);
    x.t.vote(&viewer(&x, 9), &tie, &true);
    x.t.vote(&viewer(&x, 9), &tie, &false);
    // 3 for, 2 against -> passes
    let ok = spend(&x, &viewer(&x, 0), &to, USDC);
    x.t.vote(&viewer(&x, 9), &ok, &true);
    x.t.vote(&viewer(&x, 4), &ok, &false);
    past_end(&x);
    for pid in [low, tie, ok] {
        x.t.execute(&pid);
    }
    assert_eq!(x.t.get_proposal(&low).status, ProposalStatus::Defeated);
    assert_eq!(x.t.get_proposal(&tie).status, ProposalStatus::Defeated);
    assert_eq!(x.t.get_proposal(&ok).status, ProposalStatus::Executed);
    assert_eq!(x.usdc.balance(&to), USDC);
    // no votes at all -> defeated
    let none = spend(&x, &viewer(&x, 0), &to, USDC);
    x.e.ledger().set_timestamp(T0 + 2 * PERIOD);
    x.t.execute(&none);
    assert_eq!(x.t.get_proposal(&none).status, ProposalStatus::Defeated);
    assert_eq!(
        x.t.try_execute(&none).err(),
        Some(Ok(Error::NotActive.into()))
    );
}

#[test]
fn spend_pays_recipient_in_asset() {
    let x = setup();
    fund_treasury(&x, 5 * USDC);
    assert_eq!(x.v.treasury_total(&x.id, &x.usdc.address), 5 * USDC);
    let to = Address::generate(&x.e);
    let pid = spend(&x, &viewer(&x, 0), &to, 3 * USDC);
    x.t.vote(&viewer(&x, 16), &pid, &true);
    past_end(&x);
    x.t.execute(&pid);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.t.address),
        [ProposalFinalized {
            proposal_id: pid,
            status: 1,
        }
        .to_xdr(&x.e, &x.t.address)]
    );
    assert_eq!(x.usdc.balance(&to), 3 * USDC);
    assert_eq!(x.v.treasury_total(&x.id, &x.usdc.address), 2 * USDC);
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Executed);
}

#[test]
fn spend_xlm_pays_recipient_from_xlm_bucket() {
    let x = setup();
    // 1000 XLM at 0.12 = 120 USD is over the 100 USD cap, so tip 500 XLM (60 USD)
    let tipper = Address::generate(&x.e);
    let tip = 5_000_000_000i128;
    x.xlm_admin.mint(&tipper, &tip);
    x.v.tip_xlm(&tipper, &x.id, &tip, &s(&x.e, "gm"));
    let xlm = x.xlm.address.clone();
    let treasury = x.v.buckets(&x.id, &xlm).treasury;
    assert_eq!(treasury, tip * 500 / 10_000);
    let to = Address::generate(&x.e);
    let pid = x.t.propose(
        &viewer(&x, 0),
        &x.id,
        &xlm,
        &to,
        &treasury,
        &s(&x.e, "xlm spend"),
    );
    assert_eq!(x.t.get_proposal(&pid).asset, xlm);
    x.t.vote(&viewer(&x, 16), &pid, &true);
    past_end(&x);
    x.t.execute(&pid);
    assert_eq!(x.xlm.balance(&to), treasury);
    assert_eq!(x.v.buckets(&x.id, &xlm).treasury, 0);
    assert_eq!(x.usdc.balance(&to), 0);
}

#[test]
fn spend_more_than_treasury_defeated() {
    let x = setup();
    fund_treasury(&x, 5 * USDC);
    let to = Address::generate(&x.e);
    let pid = spend(&x, &viewer(&x, 0), &to, 5 * USDC + 1);
    x.t.vote(&viewer(&x, 16), &pid, &true);
    past_end(&x);
    x.t.execute(&pid);
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Defeated);
    assert_eq!(x.usdc.balance(&to), 0);
    assert_eq!(x.v.treasury_total(&x.id, &x.usdc.address), 5 * USDC);
}

#[test]
fn allocation_validates_and_records_usdc_asset() {
    let x = setup();
    let p = viewer(&x, 0);
    // no strategy yet
    assert_eq!(
        x.t.try_propose_allocation(&p, &x.id, &1000, &s(&x.e, "invest"))
            .err(),
        Some(Ok(Error::NoStrategy.into()))
    );
    with_yield_vault(&x);
    assert_eq!(
        x.t.try_propose_allocation(&p, &x.id, &5001, &s(&x.e, "invest"))
            .err(),
        Some(Ok(Error::InvalidAllocation.into()))
    );
    let pid = x.t.propose_allocation(&p, &x.id, &5000, &s(&x.e, "invest"));
    let got = x.t.get_proposal(&pid);
    assert_eq!(got.kind, ProposalKind::Allocate);
    assert_eq!(got.recipient, None);
    assert_eq!(got.amount, 5000);
    assert_eq!(got.asset, x.usdc.address);
    assert_eq!(x.chr.xp_of(&p), 10);
    // zero is allowed (pull everything back)
    x.t.propose_allocation(&p, &x.id, &0, &s(&x.e, "divest"));
}

#[test]
fn allocation_sets_target_and_rebalances() {
    let x = setup();
    let sv = with_yield_vault(&x);
    fund_treasury(&x, 50 * USDC);
    let pid =
        x.t.propose_allocation(&viewer(&x, 0), &x.id, &4000, &s(&x.e, "invest"));
    x.t.vote(&viewer(&x, 16), &pid, &true);
    past_end(&x);
    x.t.execute(&pid);
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Executed);
    assert_eq!(x.v.treasury_target_bps(&x.id), 4000);
    assert_eq!(x.v.invested_value(&x.id), 20 * USDC);
    assert_eq!(x.usdc.balance(&sv), 20 * USDC);
    assert_eq!(x.v.treasury_total(&x.id, &x.usdc.address), 50 * USDC);

    // pull everything back out
    let back =
        x.t.propose_allocation(&viewer(&x, 0), &x.id, &0, &s(&x.e, "divest"));
    x.t.vote(&viewer(&x, 16), &back, &true);
    x.e.ledger().set_timestamp(T0 + 2 * PERIOD);
    x.t.execute(&back);
    assert_eq!(x.v.treasury_target_bps(&x.id), 0);
    assert_eq!(x.v.invested_value(&x.id), 0);
    assert_eq!(x.usdc.balance(&sv), 0);
}

#[test]
fn allocation_defeated_when_strategy_removed() {
    let x = setup();
    with_yield_vault(&x);
    let pid =
        x.t.propose_allocation(&viewer(&x, 0), &x.id, &1000, &s(&x.e, "invest"));
    x.t.vote(&viewer(&x, 16), &pid, &true);
    x.v.set_strategy(&x.admin, &None);
    past_end(&x);
    x.t.execute(&pid);
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Defeated);
    assert_eq!(x.v.treasury_target_bps(&x.id), 0);
}

#[test]
fn veto_only_owner_while_active() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.t.try_veto(&stranger, &pid).err(),
        Some(Ok(Error::NotCreator.into()))
    );
    x.t.veto(&x.owner, &pid);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.t.address),
        [ProposalFinalized {
            proposal_id: pid,
            status: 3,
        }
        .to_xdr(&x.e, &x.t.address)]
    );
    assert_eq!(x.t.get_proposal(&pid).status, ProposalStatus::Vetoed);
    assert_eq!(
        x.t.try_veto(&x.owner, &pid).err(),
        Some(Ok(Error::NotActive.into()))
    );
    assert_eq!(
        x.t.try_vote(&viewer(&x, 16), &pid, &true).err(),
        Some(Ok(Error::NotActive.into()))
    );
    past_end(&x);
    assert_eq!(
        x.t.try_execute(&pid).err(),
        Some(Ok(Error::NotActive.into()))
    );
    // executed proposals cannot be vetoed either
    let p2 = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    x.e.ledger().set_timestamp(T0 + 2 * PERIOD);
    x.t.execute(&p2);
    assert_eq!(
        x.t.try_veto(&x.owner, &p2).err(),
        Some(Ok(Error::NotActive.into()))
    );
}

#[test]
fn veto_requires_owner_auth() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    x.e.set_auths(&[]);
    assert!(x.t.try_veto(&x.owner, &pid).is_err());
}

#[test]
fn proposal_entry_ttl_is_bumped() {
    let x = setup();
    let pid = spend(&x, &viewer(&x, 0), &Address::generate(&x.e), USDC);
    x.e.as_contract(&x.t.address, || {
        // proposal and voted entries are persistent with a full extension
        let ttl = x.e.storage().persistent().get_ttl(&DataKey::Proposal(pid));
        assert_eq!(ttl, common::ttl::EXTEND_TO);
    });
    let a = viewer(&x, 16);
    x.t.vote(&a, &pid, &true);
    x.e.as_contract(&x.t.address, || {
        let ttl =
            x.e.storage()
                .persistent()
                .get_ttl(&DataKey::Voted(pid, a.clone()));
        assert_eq!(ttl, common::ttl::EXTEND_TO);
    });
}
