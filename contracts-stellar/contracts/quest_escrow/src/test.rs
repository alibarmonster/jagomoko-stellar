extern crate std;

use super::*;
use character::{Character, CharacterClient};
use common::{
    clients::OracleAsset,
    resolver::{MarketResolved, OutcomeDisputed, OutcomeProposed, ResolverError},
    ttl,
    types::{Buckets, Role, Split},
};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use jury::{Jury, JuryClient};
use mock_reflector::MockReflector;
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    events::Event,
    testutils::{storage::Persistent, Address as _, ContractEvents, Events, Ledger},
    xdr::{ScErrorCode, ScErrorType},
    Symbol,
};
use split_vault::{Deposited, SplitVault, SplitVaultClient, TreasuryFunded};

pub(crate) const T0: u64 = 100_000;
pub(crate) const WINDOW: u64 = 120;
pub(crate) const DEADLINE: u64 = T0 + 3_600;
const USDC: i128 = 1_000_000;
const TITLE: &str = "Beat the boss in < 1h";

pub(crate) struct Ctx {
    pub e: Env,
    pub admin: Address,
    pub owner: Address,
    pub reg: CreatorRegistryClient<'static>,
    pub usdc: MockUsdcClient<'static>,
    pub chr: CharacterClient<'static>,
    pub vault: SplitVaultClient<'static>,
    pub jury: JuryClient<'static>,
    pub q: QuestEscrowClient<'static>,
    pub creator_id: u64,
}

/// Real usdc, registry, character, split vault and jury (empty juror pool, so a dispute
/// resolves Invalid at once). The quest holds XP_GRANTER and CLIENT.
pub(crate) fn setup() -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(T0);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let oracle_id = e.register(MockReflector, (14u32,));
    let reg_id = e.register(CreatorRegistry, ());
    let chr_id = e.register(Character, (&admin,));
    let vault_id = e.register(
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
    let j_id = e.register(
        Jury,
        (&admin, &chr_id, &vault_id, &2u64, &3u32, &300u64, &0i128),
    );
    let q_id = e.register(
        QuestEscrow,
        (&usdc_id, &reg_id, &chr_id, &vault_id, &j_id, &WINDOW),
    );

    let chr = CharacterClient::new(&e, &chr_id);
    let xp_granter = Symbol::new(&e, "XP_GRANTER");
    for who in [&vault_id, &j_id, &q_id] {
        chr.grant_role(&admin, &xp_granter, who);
    }
    let vault = SplitVaultClient::new(&e, &vault_id);
    vault.grant_role(&admin, &Symbol::new(&e, "CSPEND"), &j_id);
    let jury = JuryClient::new(&e, &j_id);
    jury.grant_role(&admin, &Symbol::new(&e, "CLIENT"), &q_id);

    let owner = Address::generate(&e);
    let reg = CreatorRegistryClient::new(&e, &reg_id);
    let creator_id = reg.register(
        &owner,
        &String::from_str(&e, "alice"),
        &Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        },
    );
    Ctx {
        usdc: MockUsdcClient::new(&e, &usdc_id),
        q: QuestEscrowClient::new(&e, &q_id),
        e,
        admin,
        owner,
        reg,
        chr,
        vault,
        jury,
        creator_id,
    }
}

pub(crate) fn s(x: &Ctx, v: &str) -> String {
    String::from_str(&x.e, v)
}

pub(crate) fn create(x: &Ctx) -> u64 {
    x.q.create_quest(&x.owner, &x.creator_id, &s(x, TITLE), &DEADLINE)
}

/// A fresh address holding `amount` USDC.
pub(crate) fn funded(x: &Ctx, amount: i128) -> Address {
    let a = Address::generate(&x.e);
    x.usdc.mint(&x.admin, &a, &amount);
    a
}

/// A funded address with a Seer character (Back is not a Seer specialty, so XP is exact).
fn seer(x: &Ctx, amount: i128) -> Address {
    let a = funded(x, amount);
    x.chr.mint(&a, &Role::Seer, &s(x, "hero"));
    a
}

pub(crate) fn propose(x: &Ctx, id: u64, success: bool) {
    x.q.propose_outcome(&x.owner, &id, &success, &s(x, "https://clips.example/vod"));
}

pub(crate) fn advance(x: &Ctx, secs: u64) {
    let now = x.e.ledger().timestamp();
    x.e.ledger().set_timestamp(now + secs);
}

/// Operator proposes failure, the window passes, anyone finalizes (no mocked auth).
pub(crate) fn fail_and_finalize(x: &Ctx, id: u64) {
    propose(x, id, false);
    advance(x, WINDOW);
    x.e.set_auths(&[]);
    x.q.finalize(&id);
    x.e.mock_all_auths();
}

/// Operator proposes success, `disputer` disputes; the empty jury pool resolves Invalid at once.
pub(crate) fn dispute_to_invalid(x: &Ctx, id: u64, disputer: &Address) {
    propose(x, id, true);
    x.q.dispute(disputer, &id);
    let case_id = x.q.resolution_of(&id).case_id;
    x.e.set_auths(&[]);
    x.jury.resolve(&case_id);
    x.e.mock_all_auths();
}

fn quest_events(x: &Ctx) -> ContractEvents {
    x.e.events().all().filter_by_contract(&x.q.address)
}

fn err(code: Error) -> soroban_sdk::Error {
    code.into()
}

fn signers(x: &Ctx) -> std::vec::Vec<Address> {
    x.e.auths().into_iter().map(|a| a.0).collect()
}

// ---- tests ----

#[test]
fn only_operator_creates() {
    let x = setup();
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.q.try_create_quest(&stranger, &x.creator_id, &s(&x, TITLE), &DEADLINE)
            .err(),
        Some(Ok(err(Error::NotOperator)))
    );

    let id = create(&x);
    assert_eq!(id, 1);
    assert_eq!(
        quest_events(&x),
        [QuestCreated {
            quest_id: 1,
            creator_id: x.creator_id,
            title: s(&x, TITLE),
            goal_deadline: DEADLINE,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&x.owner));
    assert_eq!(
        x.q.get_quest(&1),
        Quest {
            creator_id: x.creator_id,
            title: s(&x, TITLE),
            goal_deadline: DEADLINE,
            pool: 0,
            refundable: 0,
            backers: 0,
        }
    );
    let r = x.q.resolution_of(&1);
    assert_eq!(
        (r.stage, r.verdict, r.case_id),
        (Stage::Open, Verdict::None, 0)
    );

    // moderators are operators too
    let moderator = Address::generate(&x.e);
    x.reg
        .set_moderator(&x.owner, &x.creator_id, &moderator, &true);
    assert_eq!(
        x.q.create_quest(&moderator, &x.creator_id, &s(&x, "x"), &DEADLINE),
        2
    );

    // deadline must be in the future
    assert_eq!(
        x.q.try_create_quest(&x.owner, &x.creator_id, &s(&x, TITLE), &T0)
            .err(),
        Some(Ok(err(Error::BadDeadline)))
    );
    // title is 1..=80 bytes
    let long: std::string::String = "a".repeat(81);
    for bad in ["", long.as_str()] {
        assert_eq!(
            x.q.try_create_quest(&x.owner, &x.creator_id, &s(&x, bad), &DEADLINE)
                .err(),
            Some(Ok(err(Error::InvalidTitle)))
        );
    }
    assert_eq!(
        x.q.create_quest(&x.owner, &x.creator_id, &s(&x, &long[..80]), &DEADLINE),
        3
    );
    assert_eq!(
        x.q.try_get_quest(&99).err(),
        Some(Ok(err(Error::UnknownQuest)))
    );
    assert_eq!(
        x.q.try_resolution_of(&99).err(),
        Some(Ok(err(Error::UnknownQuest)))
    );
}

#[test]
fn back_after_deadline_rejected() {
    let x = setup();
    let id = create(&x);
    let b = funded(&x, 10 * USDC);
    for bad in [0i128, -1] {
        assert_eq!(
            x.q.try_back(&b, &id, &bad).err(),
            Some(Ok(err(Error::ZeroAmount)))
        );
    }
    assert_eq!(
        x.q.try_back(&b, &99, &USDC).err(),
        Some(Ok(err(Error::UnknownQuest)))
    );
    x.e.ledger().set_timestamp(DEADLINE - 1);
    x.q.back(&b, &id, &USDC);
    x.e.ledger().set_timestamp(DEADLINE);
    assert_eq!(
        x.q.try_back(&b, &id, &USDC).err(),
        Some(Ok(err(Error::QuestClosed)))
    );
    assert_eq!(x.q.get_quest(&id).pool, USDC);

    // closed as soon as an outcome is proposed, even before the deadline
    let id2 =
        x.q.create_quest(&x.owner, &x.creator_id, &s(&x, TITLE), &(DEADLINE + 10_000));
    propose(&x, id2, true);
    assert_eq!(
        x.q.try_back(&b, &id2, &USDC).err(),
        Some(Ok(err(Error::QuestClosed)))
    );
    assert_eq!(x.usdc.balance(&b), 9 * USDC);
}

#[test]
fn back_counts_unique_backers() {
    let x = setup();
    let id = create(&x);
    let b1 = seer(&x, 30 * USDC);
    let b2 = funded(&x, 5 * USDC);

    x.q.back(&b1, &id, &(10 * USDC));
    assert_eq!(
        quest_events(&x),
        [QuestBacked {
            quest_id: id,
            backer: b1.clone(),
            amount: 10 * USDC,
            new_pool: 10 * USDC,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&b1));
    assert_eq!(x.chr.xp_of(&b1), 100);
    assert_eq!(x.q.get_quest(&id).backers, 1);

    x.q.back(&b1, &id, &(20 * USDC));
    assert_eq!(
        quest_events(&x),
        [QuestBacked {
            quest_id: id,
            backer: b1.clone(),
            amount: 20 * USDC,
            new_pool: 30 * USDC,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    x.q.back(&b2, &id, &(5 * USDC));

    let q = x.q.get_quest(&id);
    assert_eq!((q.pool, q.backers, q.refundable), (35 * USDC, 2, 0));
    assert_eq!(x.q.backed_of(&id, &b1), 30 * USDC);
    assert_eq!(x.q.backed_of(&id, &b2), 5 * USDC);
    let stranger = Address::generate(&x.e);
    assert_eq!(x.q.backed_of(&id, &stranger), 0);
    assert!(x.q.is_participant(&id, &b1));
    assert!(!x.q.is_participant(&id, &stranger));
    assert_eq!(x.usdc.balance(&x.q.address), 35 * USDC);
    assert_eq!((x.usdc.balance(&b1), x.usdc.balance(&b2)), (0, 0));
    assert_eq!(x.chr.xp_of(&b1), 300);

    x.e.as_contract(&x.q.address, || {
        let p = x.e.storage().persistent();
        assert_eq!(p.get_ttl(&DataKey::Quest(id)), ttl::EXTEND_TO);
        assert_eq!(p.get_ttl(&DataKey::Backed(id, b1.clone())), ttl::EXTEND_TO);
    });
}

#[test]
fn success_pool_goes_through_vault_split() {
    let x = setup();
    let id = create(&x);
    let b1 = funded(&x, 60 * USDC);
    let b2 = funded(&x, 40 * USDC);
    x.q.back(&b1, &id, &(60 * USDC));
    x.q.back(&b2, &id, &(40 * USDC));

    propose(&x, id, true);
    assert_eq!(
        quest_events(&x),
        [OutcomeProposed {
            market_id: id,
            verdict: Verdict::Yes as u32,
            proposer: x.owner.clone(),
            proof_uri: s(&x, "https://clips.example/vod"),
            challenge_deadline: T0 + WINDOW,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    advance(&x, WINDOW - 1);
    assert_eq!(
        x.q.try_finalize(&id).err(),
        Some(Ok(ResolverError::ChallengeWindowOpen.into()))
    );
    advance(&x, 1);

    // no mocked auth: the quest authorizes the vault's token pull itself
    x.e.set_auths(&[]);
    x.q.finalize(&id);
    let all = x.e.events().all();
    assert_eq!(
        all.filter_by_contract(&x.q.address),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::Yes as u32,
            }
            .to_xdr(&x.e, &x.q.address),
            QuestSettled {
                quest_id: id,
                verdict: Verdict::Yes as u32,
                to_creator_vault: 100 * USDC,
                to_treasury: 0,
                refundable: 0,
            }
            .to_xdr(&x.e, &x.q.address),
        ]
    );
    assert_eq!(
        all.filter_by_contract(&x.vault.address),
        [Deposited {
            creator_id: x.creator_id,
            from: x.q.address.clone(),
            asset: x.usdc.address.clone(),
            amount: 100 * USDC,
            usd_value: 100 * USDC,
            creator_cut: 90 * USDC,
            treasury_cut: 5 * USDC,
            community_cut: 5 * USDC,
            memo: s(&x, "Quest complete: Beat the boss in < 1h"),
        }
        .to_xdr(&x.e, &x.vault.address)]
    );
    assert_eq!(x.usdc.balance(&x.q.address), 0);
    assert_eq!(x.usdc.balance(&x.vault.address), 100 * USDC);
    assert_eq!(
        x.vault.buckets(&x.creator_id, &x.usdc.address),
        Buckets {
            creator: 90 * USDC,
            treasury: 5 * USDC,
            community: 5 * USDC,
        }
    );
    let r = x.q.resolution_of(&id);
    assert_eq!((r.stage, r.verdict), (Stage::Resolved, Verdict::Yes));
    assert_eq!(x.q.get_quest(&id).refundable, 0);
    assert_eq!(
        x.q.try_finalize(&id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
}

#[test]
fn success_with_empty_pool_skips_vault() {
    let x = setup();
    let id = create(&x);
    propose(&x, id, true);
    advance(&x, WINDOW);
    x.q.finalize(&id);
    let all = x.e.events().all();
    assert_eq!(all.filter_by_contract(&x.vault.address), []);
    assert_eq!(
        all.filter_by_contract(&x.q.address).events().last(),
        Some(
            &QuestSettled {
                quest_id: id,
                verdict: Verdict::Yes as u32,
                to_creator_vault: 0,
                to_treasury: 0,
                refundable: 0,
            }
            .to_xdr(&x.e, &x.q.address)
        )
    );
}

#[test]
fn fail_refunds_90_percent_pro_rata() {
    let x = setup();
    let id = create(&x);
    let b1 = seer(&x, 1_000_001);
    let b2 = funded(&x, 2_000_000);
    x.q.back(&b1, &id, &1_000_001);
    x.q.back(&b2, &id, &2_000_000);
    let xp_before = x.chr.xp_of(&b1);

    // pool 3_000_001: cut floor(300_000.1) = 300_000, refundable 2_700_001
    propose(&x, id, false);
    advance(&x, WINDOW);
    x.e.set_auths(&[]);
    x.q.finalize(&id);
    let all = x.e.events().all();
    assert_eq!(
        all.filter_by_contract(&x.q.address),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::No as u32,
            }
            .to_xdr(&x.e, &x.q.address),
            QuestSettled {
                quest_id: id,
                verdict: Verdict::No as u32,
                to_creator_vault: 0,
                to_treasury: 300_000,
                refundable: 2_700_001,
            }
            .to_xdr(&x.e, &x.q.address),
        ]
    );
    assert_eq!(
        all.filter_by_contract(&x.vault.address),
        [TreasuryFunded {
            creator_id: x.creator_id,
            from: x.q.address.clone(),
            amount: 300_000,
            reason: s(&x, "Quest failed"),
        }
        .to_xdr(&x.e, &x.vault.address)]
    );
    assert_eq!(
        x.vault.buckets(&x.creator_id, &x.usdc.address),
        Buckets {
            creator: 0,
            treasury: 300_000,
            community: 0,
        }
    );
    assert_eq!(x.q.get_quest(&id).refundable, 2_700_001);
    x.e.mock_all_auths();

    // floor(2_700_001 * 1_000_001 / 3_000_001) and floor(2_700_001 * 2_000_000 / 3_000_001)
    assert_eq!(x.q.claim(&b1, &id), 900_000);
    assert_eq!(
        quest_events(&x),
        [QuestClaimed {
            quest_id: id,
            backer: b1.clone(),
            refund: 900_000,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&b1));
    assert_eq!(x.q.claim(&b2, &id), 1_800_000);
    assert_eq!(x.usdc.balance(&b1), 900_000);
    assert_eq!(x.usdc.balance(&b2), 1_800_000);
    // 1 unit of rounding dust stays in the escrow
    assert_eq!(x.usdc.balance(&x.q.address), 1);
    // no completion bonus on failure
    assert_eq!(x.chr.xp_of(&b1), xp_before);
}

#[test]
fn invalid_refunds_all() {
    let x = setup();
    let id = create(&x);
    let b1 = seer(&x, 7 * USDC);
    let b2 = funded(&x, 3 * USDC);
    x.q.back(&b1, &id, &(7 * USDC));
    x.q.back(&b2, &id, &(3 * USDC));
    let xp_before = x.chr.xp_of(&b1);

    propose(&x, id, true);
    x.q.dispute(&b2, &id);
    assert_eq!(
        quest_events(&x),
        [OutcomeDisputed {
            market_id: id,
            disputer: b2.clone(),
            case_id: 1,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    let r = x.q.resolution_of(&id);
    assert_eq!((r.stage, r.case_id), (Stage::Disputed, 1));
    assert_eq!(
        x.q.try_finalize(&id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );

    // empty juror pool: the jury resolves Invalid and calls back (no mocked auth)
    x.e.set_auths(&[]);
    x.jury.resolve(&1);
    assert_eq!(
        quest_events(&x),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::Invalid as u32,
            }
            .to_xdr(&x.e, &x.q.address),
            QuestSettled {
                quest_id: id,
                verdict: Verdict::Invalid as u32,
                to_creator_vault: 0,
                to_treasury: 0,
                refundable: 10 * USDC,
            }
            .to_xdr(&x.e, &x.q.address),
        ]
    );
    x.e.mock_all_auths();
    assert_eq!(x.q.claim(&b1, &id), 7 * USDC);
    assert_eq!(x.q.claim(&b2, &id), 3 * USDC);
    assert_eq!(x.usdc.balance(&x.q.address), 0);
    assert_eq!(x.usdc.balance(&x.vault.address), 0);
    assert_eq!(x.chr.xp_of(&b1), xp_before);
}

#[test]
fn stranger_can_propose_fail_after_grace_only() {
    let x = setup();
    let id = create(&x);
    let stranger = Address::generate(&x.e);
    let uri = s(&x, "https://clips.example/none");
    assert_eq!(
        x.q.try_propose_outcome(&stranger, &id, &true, &uri).err(),
        Some(Ok(err(Error::NotOperator)))
    );
    x.e.ledger().set_timestamp(DEADLINE + STALE_GRACE - 1);
    assert_eq!(
        x.q.try_propose_outcome(&stranger, &id, &false, &uri).err(),
        Some(Ok(err(Error::NotOperator)))
    );
    x.e.ledger().set_timestamp(DEADLINE + STALE_GRACE);
    assert_eq!(
        x.q.try_propose_outcome(&stranger, &id, &true, &uri).err(),
        Some(Ok(err(Error::NotOperator)))
    );
    x.q.propose_outcome(&stranger, &id, &false, &uri);
    assert_eq!(
        quest_events(&x),
        [OutcomeProposed {
            market_id: id,
            verdict: Verdict::No as u32,
            proposer: stranger.clone(),
            proof_uri: uri.clone(),
            challenge_deadline: DEADLINE + STALE_GRACE + WINDOW,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&stranger));
    let r = x.q.resolution_of(&id);
    assert_eq!(
        (r.stage, r.proposed, r.proposer),
        (Stage::Proposed, Verdict::No, stranger.clone())
    );
    // only once
    assert_eq!(
        x.q.try_propose_outcome(&x.owner, &id, &true, &uri).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    assert_eq!(
        x.q.try_propose_outcome(&x.owner, &99, &true, &uri).err(),
        Some(Ok(err(Error::UnknownQuest)))
    );

    // the operator may report failure any time, even before the deadline
    let id2 =
        x.q.create_quest(&x.owner, &x.creator_id, &s(&x, TITLE), &(DEADLINE + 10_000));
    x.q.propose_outcome(&x.owner, &id2, &false, &uri);
    assert_eq!(x.q.resolution_of(&id2).proposed, Verdict::No);
}

#[test]
fn claim_twice_rejected() {
    let x = setup();
    let id = create(&x);
    let b1 = funded(&x, 10 * USDC);
    x.q.back(&b1, &id, &(10 * USDC));
    assert_eq!(
        x.q.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NotResolved)))
    );
    propose(&x, id, false);
    assert_eq!(
        x.q.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NotResolved)))
    );
    advance(&x, WINDOW);
    x.q.finalize(&id);

    assert_eq!(x.q.claim(&b1, &id), 9 * USDC);
    assert_eq!(
        x.q.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.q.try_claim(&stranger, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert_eq!(x.usdc.balance(&b1), 9 * USDC);
    assert_eq!(x.usdc.balance(&x.q.address), 0);
}

#[test]
fn success_claim_grants_25xp_no_refund() {
    let x = setup();
    let id = create(&x);
    let b1 = seer(&x, 10 * USDC);
    x.q.back(&b1, &id, &(10 * USDC));
    assert_eq!(x.chr.xp_of(&b1), 100);
    propose(&x, id, true);
    advance(&x, WINDOW);
    x.q.finalize(&id);

    assert_eq!(x.q.claim(&b1, &id), 0);
    assert_eq!(
        quest_events(&x),
        [QuestClaimed {
            quest_id: id,
            backer: b1.clone(),
            refund: 0,
        }
        .to_xdr(&x.e, &x.q.address)]
    );
    assert_eq!(x.chr.xp_of(&b1), 100 + COMPLETE_BONUS_XP);
    assert_eq!(x.usdc.balance(&b1), 0);
    assert_eq!(
        x.q.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert_eq!(x.chr.xp_of(&b1), 125);
}

#[test]
fn dispute_requires_participant_within_window() {
    let x = setup();
    let id = create(&x);
    let b1 = funded(&x, USDC);
    x.q.back(&b1, &id, &USDC);
    assert_eq!(
        x.q.try_dispute(&b1, &id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    propose(&x, id, true);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.q.try_dispute(&stranger, &id).err(),
        Some(Ok(err(Error::NotParticipant)))
    );
    advance(&x, WINDOW);
    assert_eq!(
        x.q.try_dispute(&b1, &id).err(),
        Some(Ok(ResolverError::ChallengeWindowClosed.into()))
    );
    assert_eq!(x.q.resolution_of(&id).stage, Stage::Proposed);
}

#[test]
fn on_jury_verdict_only_from_jury_while_disputed() {
    let x = setup();
    let id = create(&x);
    let b1 = funded(&x, USDC);
    x.q.back(&b1, &id, &USDC);
    propose(&x, id, true);
    // jury auth mocked, but the market is not Disputed
    assert_eq!(
        x.q.try_on_jury_verdict(&id, &Verdict::No).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    x.q.dispute(&b1, &id);
    // without the jury's auth a direct call is rejected
    x.e.set_auths(&[]);
    assert_eq!(
        x.q.try_on_jury_verdict(&id, &Verdict::No).err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    assert_eq!(x.q.resolution_of(&id).stage, Stage::Disputed);
    // the real jury callback (positive control) settles it
    x.jury.resolve(&x.q.resolution_of(&id).case_id);
    assert_eq!(x.q.resolution_of(&id).stage, Stage::Resolved);
}
