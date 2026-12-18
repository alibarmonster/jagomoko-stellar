extern crate std;

use super::*;
use character::{Character, CharacterClient};
use common::{
    clients::{ClientCallback, JuryClient as SharedJuryClient, OracleAsset},
    ttl,
    types::{Role, Split, XpKind},
    CommonError,
};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use mock_reflector::MockReflector;
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    events::Event,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    xdr::{ScErrorCode, ScErrorType},
    String,
};
use split_vault::{SplitVault, SplitVaultClient};

// ---- fake jury client (a quest/battle stand-in) ----

#[contracttype]
#[derive(Clone)]
enum FakeKey {
    Jury,
    Participant(u64, Address),
    Verdict(u64),
}

#[contract]
pub struct FakeClient;

fn fake_jury(e: &Env) -> Address {
    e.storage().instance().get(&FakeKey::Jury).unwrap()
}

#[contractimpl]
impl FakeClient {
    pub fn __constructor(e: Env, jury: Address) {
        e.storage().instance().set(&FakeKey::Jury, &jury);
    }

    pub fn set_participant(e: Env, market_id: u64, account: Address) {
        e.storage()
            .persistent()
            .set(&FakeKey::Participant(market_id, account), &true);
    }

    /// The two-step selection quests and battles use: open, drop participants locally, seat.
    pub fn dispute(e: Env, market_id: u64, creator_id: u64) -> u64 {
        let j = SharedJuryClient::new(&e, &fake_jury(&e));
        let me = e.current_contract_address();
        let (case_id, candidates) = j.open_case(&me, &market_id, &creator_id);
        let want = j.jurors_per_case();
        let mut seated = Vec::new(&e);
        for c in candidates.iter() {
            if seated.len() == want {
                break;
            }
            if !<FakeClient as ClientCallback>::is_participant(e.clone(), market_id, c.clone()) {
                seated.push_back(c);
            }
        }
        j.seat(&me, &case_id, &seated);
        case_id
    }

    pub fn verdict_of(e: Env, market_id: u64) -> Option<Verdict> {
        e.storage().persistent().get(&FakeKey::Verdict(market_id))
    }
}

#[contractimpl]
impl ClientCallback for FakeClient {
    fn is_participant(e: Env, market_id: u64, account: Address) -> bool {
        e.storage()
            .persistent()
            .get(&FakeKey::Participant(market_id, account))
            .unwrap_or(false)
    }

    fn on_jury_verdict(e: Env, market_id: u64, verdict: Verdict) {
        fake_jury(&e).require_auth();
        e.storage()
            .persistent()
            .set(&FakeKey::Verdict(market_id), &verdict);
    }
}

// ---- setup ----

const T0: u64 = 100_000;
const MIN_LEVEL: u64 = 2;
const PER_CASE: u32 = 3;
const WINDOW: u64 = 300;
const FEE: i128 = 500_000;
const MARKET: u64 = 42;
/// 5% of a 100 USDC tip with split 90/5/5.
const COMMUNITY: i128 = 5_000_000;

struct Ctx {
    e: Env,
    admin: Address,
    granter: Address,
    usdc: MockUsdcClient<'static>,
    chr: CharacterClient<'static>,
    vault: SplitVaultClient<'static>,
    j: JuryClient<'static>,
    fake: FakeClientClient<'static>,
    creator_id: u64,
}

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
        (
            &admin, &chr_id, &vault_id, &MIN_LEVEL, &PER_CASE, &WINDOW, &FEE,
        ),
    );
    let fake_id = e.register(FakeClient, (&j_id,));

    let chr = CharacterClient::new(&e, &chr_id);
    let granter = Address::generate(&e);
    let xp_granter = Symbol::new(&e, "XP_GRANTER");
    chr.grant_role(&admin, &xp_granter, &vault_id);
    chr.grant_role(&admin, &xp_granter, &j_id);
    chr.grant_role(&admin, &xp_granter, &granter);
    let vault = SplitVaultClient::new(&e, &vault_id);
    vault.grant_role(&admin, &Symbol::new(&e, "CSPEND"), &j_id);
    let j = JuryClient::new(&e, &j_id);
    j.grant_role(&admin, &Symbol::new(&e, "CLIENT"), &fake_id);

    let owner = Address::generate(&e);
    let creator_id = CreatorRegistryClient::new(&e, &reg_id).register(
        &owner,
        &String::from_str(&e, "alice"),
        &Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        },
    );
    let usdc = MockUsdcClient::new(&e, &usdc_id);
    let tipper = Address::generate(&e);
    usdc.mint(&admin, &tipper, &100_000_000);
    vault.deposit(
        &tipper,
        &creator_id,
        &100_000_000,
        &String::from_str(&e, "gm"),
    );
    assert_eq!(vault.buckets(&creator_id, &usdc_id).community, COMMUNITY);

    Ctx {
        fake: FakeClientClient::new(&e, &fake_id),
        e,
        admin,
        granter,
        usdc,
        chr,
        vault,
        j,
        creator_id,
    }
}

fn player(x: &Ctx, role: Role, xp: u64) -> Address {
    let p = Address::generate(&x.e);
    x.chr.mint(&p, &role, &String::from_str(&x.e, "hero"));
    if xp > 0 {
        // Tip is no Judge specialty, so the XP is exact
        x.chr.grant_xp(&x.granter, &p, &xp, &XpKind::Tip);
    }
    p
}

/// An enlisted Judge with 100 XP (level 2).
fn judge(x: &Ctx) -> Address {
    let p = player(x, Role::Judge, 100);
    x.j.enlist(&p);
    p
}

fn open(x: &Ctx) -> (u64, Vec<Address>) {
    x.j.open_case(&x.fake.address, &MARKET, &x.creator_id)
}

fn seated(x: &Ctx, jurors: &[Address]) -> u64 {
    let (id, _) = open(x);
    x.j.seat(&x.fake.address, &id, &addrs(x, jurors));
    id
}

fn addrs(x: &Ctx, v: &[Address]) -> Vec<Address> {
    let mut out = Vec::new(&x.e);
    for a in v {
        out.push_back(a.clone());
    }
    out
}

fn same_set(got: &Vec<Address>, want: &[Address]) -> bool {
    got.len() as usize == want.len() && want.iter().all(|a| got.contains(a))
}

/// Addresses whose auth the last invocation checked.
fn signers(x: &Ctx) -> std::vec::Vec<Address> {
    x.e.auths().into_iter().map(|a| a.0).collect()
}

fn err(code: Error) -> soroban_sdk::Error {
    code.into()
}

fn jury_events(x: &Ctx) -> std::vec::Vec<soroban_sdk::xdr::ContractEvent> {
    x.e.events()
        .all()
        .filter_by_contract(&x.j.address)
        .events()
        .to_vec()
}

fn usdc_of(x: &Ctx, a: &Address) -> i128 {
    x.usdc.balance(a)
}

fn community(x: &Ctx) -> i128 {
    x.vault.buckets(&x.creator_id, &x.usdc.address).community
}

// ---- tests ----

#[test]
fn constructor_and_set_params_emit_params_set() {
    let x = setup();
    let id2 = x.e.register(
        Jury,
        (
            &x.admin,
            &x.chr.address,
            &x.vault.address,
            &5u64,
            &3u32,
            &1_800u64,
            &FEE,
        ),
    );
    assert_eq!(
        x.e.events().all(),
        [ParamsSet {
            min_level: 5,
            jurors_per_case: 3,
            vote_window: 1_800,
            juror_fee: FEE,
        }
        .to_xdr(&x.e, &id2)]
    );
    assert_eq!(x.j.jurors_per_case(), PER_CASE);
    x.j.set_params(&x.admin, &4, &5, &600, &1);
    assert_eq!(
        x.e.events().all(),
        [ParamsSet {
            min_level: 4,
            jurors_per_case: 5,
            vote_window: 600,
            juror_fee: 1,
        }
        .to_xdr(&x.e, &x.j.address)]
    );
    assert_eq!(x.j.jurors_per_case(), 5);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.j.try_set_params(&stranger, &1, &1, &1, &1).err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
    assert_eq!(
        x.j.try_grant_role(&stranger, &Symbol::new(&x.e, "CLIENT"), &stranger)
            .err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
}

#[test]
fn enlist_requires_judge_level() {
    let x = setup();
    let nobody = Address::generate(&x.e);
    assert!(!x.j.is_eligible(&nobody));
    assert_eq!(
        x.j.try_enlist(&nobody).err(),
        Some(Ok(err(Error::NotEligible)))
    );
    let knight = player(&x, Role::Knight, 10_000);
    assert_eq!(
        x.j.try_enlist(&knight).err(),
        Some(Ok(err(Error::NotEligible)))
    );
    // 99 XP = level 1 < min level 2
    let low = player(&x, Role::Judge, 99);
    assert!(!x.j.is_eligible(&low));
    assert_eq!(
        x.j.try_enlist(&low).err(),
        Some(Ok(err(Error::NotEligible)))
    );

    let ok = player(&x, Role::Judge, 100);
    assert!(x.j.is_eligible(&ok));
    assert!(!x.j.is_enlisted(&ok));
    x.j.enlist(&ok);
    assert_eq!(signers(&x), std::vec![ok.clone()]);
    assert_eq!(
        x.e.events().all(),
        [JurorEnlisted { juror: ok.clone() }.to_xdr(&x.e, &x.j.address)]
    );
    assert!(x.j.is_enlisted(&ok));
    assert_eq!(x.j.pool_size(), 1);
    x.e.as_contract(&x.j.address, || {
        let p = x.e.storage().persistent();
        assert_eq!(p.get_ttl(&DataKey::PoolIndex(ok.clone())), ttl::EXTEND_TO);
        assert_eq!(p.get_ttl(&DataKey::PoolAt(0)), ttl::EXTEND_TO);
    });
    assert_eq!(
        x.j.try_enlist(&ok).err(),
        Some(Ok(err(Error::AlreadyEnlisted)))
    );

    x.j.leave(&ok);
    assert_eq!(
        x.e.events().all(),
        [JurorLeft { juror: ok.clone() }.to_xdr(&x.e, &x.j.address)]
    );
    assert!(!x.j.is_enlisted(&ok));
    assert_eq!(x.j.pool_size(), 0);
    assert_eq!(x.j.try_leave(&ok).err(), Some(Ok(err(Error::NotEnlisted))));
}

#[test]
fn leave_swaps_last_into_slot() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    x.j.leave(&a);
    assert_eq!(x.j.pool_size(), 2);
    assert!(!x.j.is_enlisted(&a));
    assert!(x.j.is_enlisted(&b) && x.j.is_enlisted(&c));
    let (_, cands) = open(&x);
    assert!(same_set(&cands, &[b.clone(), c.clone()]));
    // c moved into slot 0 and can still leave cleanly
    x.j.leave(&c);
    let (_, cands) = open(&x);
    assert!(same_set(&cands, std::slice::from_ref(&b)));
    x.j.enlist(&a);
    assert_eq!(x.j.pool_size(), 2);
    let (_, cands) = open(&x);
    assert!(same_set(&cands, &[a, b]));
}

#[test]
fn open_case_requires_client_role() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.j.try_open_case(&stranger, &MARKET, &x.creator_id).err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
    let (id, cands) = open(&x);
    assert_eq!(id, 1);
    assert_eq!(signers(&x), std::vec![x.fake.address.clone()]);
    // no event until seat
    assert!(x.e.events().all().events().is_empty());
    assert!(same_set(&cands, &[a, b]));
    assert_eq!(
        x.j.get_case(&1),
        Case {
            client: x.fake.address.clone(),
            market_id: MARKET,
            creator_id: x.creator_id,
            opened_at: 0,
            resolved: false,
            verdict: Verdict::None,
            yes_votes: 0,
            no_votes: 0,
            jurors: Vec::new(&x.e),
        }
    );
    assert_eq!(open(&x).0, 2);
    assert_eq!(
        x.j.try_get_case(&3).err(),
        Some(Ok(err(Error::UnknownCase)))
    );
}

#[test]
fn open_case_rechecks_eligibility() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    // b drops to level 1 after enlisting: still enlisted, no longer a candidate
    x.chr.slash_xp(&x.granter, &b, &1, &XpKind::Jury);
    assert!(x.j.is_enlisted(&b));
    assert!(!x.j.is_eligible(&b));
    let (_, cands) = open(&x);
    assert!(same_set(&cands, &[a, c]));
}

#[test]
fn seat_rejects_non_candidate() {
    let x = setup();
    let a = judge(&x);
    let _b = judge(&x);
    // eligible but never enlisted
    let outsider = player(&x, Role::Judge, 100);
    let (id, _) = open(&x);
    assert_eq!(
        x.j.try_seat(&x.fake.address, &id, &addrs(&x, &[outsider]))
            .err(),
        Some(Ok(err(Error::NotCandidate)))
    );
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.j.try_seat(&stranger, &id, &addrs(&x, std::slice::from_ref(&a)))
            .err(),
        Some(Ok(err(Error::NotClient)))
    );
    assert_eq!(
        x.j.try_seat(&x.fake.address, &99, &addrs(&x, &[a])).err(),
        Some(Ok(err(Error::UnknownCase)))
    );
}

#[test]
fn seat_rejects_duplicates_and_overflow() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    let d = judge(&x);
    let (id, cands) = open(&x);
    assert!(same_set(
        &cands,
        &[a.clone(), b.clone(), c.clone(), d.clone()]
    ));
    assert_eq!(
        x.j.try_seat(&x.fake.address, &id, &addrs(&x, &[a.clone(), a.clone()]))
            .err(),
        Some(Ok(err(Error::DuplicateJuror)))
    );
    assert_eq!(
        x.j.try_seat(
            &x.fake.address,
            &id,
            &addrs(&x, &[a.clone(), b.clone(), c.clone(), d.clone()])
        )
        .err(),
        Some(Ok(err(Error::TooManyJurors)))
    );

    let jurors = addrs(&x, &[a.clone(), b.clone(), c.clone()]);
    x.j.seat(&x.fake.address, &id, &jurors);
    assert_eq!(signers(&x), std::vec![x.fake.address.clone()]);
    assert_eq!(
        x.e.events().all(),
        [CaseOpened {
            case_id: id,
            client: x.fake.address.clone(),
            market_id: MARKET,
            creator_id: x.creator_id,
            jurors: jurors.clone(),
            deadline: T0 + WINDOW,
        }
        .to_xdr(&x.e, &x.j.address)]
    );
    let case = x.j.get_case(&id);
    assert_eq!(case.opened_at, T0);
    assert_eq!(case.jurors, jurors);
    assert_eq!(
        x.j.try_seat(&x.fake.address, &id, &addrs(&x, &[d])).err(),
        Some(Ok(err(Error::AlreadySeated)))
    );
    x.e.as_contract(&x.j.address, || {
        let p = x.e.storage().persistent();
        assert_eq!(p.get_ttl(&DataKey::Case(id)), ttl::EXTEND_TO);
        assert_eq!(p.get_ttl(&DataKey::IsJuror(id, a.clone())), ttl::EXTEND_TO);
    });
}

#[test]
fn vote_twice_rejected() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    // not seated yet: nobody is a juror
    let (unseated, _) = open(&x);
    assert_eq!(
        x.j.try_vote(&a, &unseated, &Verdict::Yes).err(),
        Some(Ok(err(Error::NotJuror)))
    );
    let id = seated(&x, &[a.clone(), b.clone()]);

    x.j.vote(&a, &id, &Verdict::Yes);
    assert_eq!(signers(&x), std::vec![a.clone()]);
    assert_eq!(
        x.e.events().all(),
        [JuryVoted {
            case_id: id,
            juror: a.clone(),
            verdict: Verdict::Yes as u32,
        }
        .to_xdr(&x.e, &x.j.address)]
    );
    assert_eq!(x.j.vote_of(&id, &a), Verdict::Yes);
    assert_eq!(x.j.vote_of(&id, &b), Verdict::None);
    assert_eq!(x.j.get_case(&id).yes_votes, 1);
    assert_eq!(
        x.j.try_vote(&a, &id, &Verdict::No).err(),
        Some(Ok(err(Error::AlreadyVoted)))
    );
    assert_eq!(
        x.j.try_vote(&c, &id, &Verdict::Yes).err(),
        Some(Ok(err(Error::NotJuror)))
    );
    assert_eq!(
        x.j.try_vote(&b, &id, &Verdict::Invalid).err(),
        Some(Ok(err(Error::BadVerdict)))
    );
    assert_eq!(
        x.j.try_vote(&b, &id, &Verdict::None).err(),
        Some(Ok(err(Error::BadVerdict)))
    );
    x.e.ledger().set_timestamp(T0 + WINDOW);
    assert_eq!(
        x.j.try_vote(&b, &id, &Verdict::No).err(),
        Some(Ok(err(Error::VotingClosed)))
    );
}

#[test]
fn resolve_before_window_and_not_all_voted_fails() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    let (id, _) = open(&x);
    assert_eq!(x.j.try_resolve(&id).err(), Some(Ok(err(Error::NotSeated))));
    x.j.seat(
        &x.fake.address,
        &id,
        &addrs(&x, &[a.clone(), b.clone(), c.clone()]),
    );
    x.j.vote(&a, &id, &Verdict::Yes);
    x.j.vote(&b, &id, &Verdict::Yes);
    assert_eq!(x.j.try_resolve(&id).err(), Some(Ok(err(Error::TooEarly))));
    x.e.ledger().set_timestamp(T0 + WINDOW - 1);
    assert_eq!(x.j.try_resolve(&id).err(), Some(Ok(err(Error::TooEarly))));
    x.e.ledger().set_timestamp(T0 + WINDOW);
    x.j.resolve(&id);
    assert!(x.j.get_case(&id).resolved);
    assert_eq!(
        x.j.try_resolve(&id).err(),
        Some(Ok(err(Error::AlreadyResolved)))
    );
    assert_eq!(
        x.j.try_resolve(&99).err(),
        Some(Ok(err(Error::UnknownCase)))
    );

    // every juror voted: resolvable before the window ends
    let id2 = seated(&x, &[a.clone(), b.clone()]);
    x.j.vote(&a, &id2, &Verdict::No);
    x.j.vote(&b, &id2, &Verdict::No);
    x.j.resolve(&id2);
    assert_eq!(x.j.get_case(&id2).verdict, Verdict::No);
}

#[test]
fn majority_rewarded_minority_slashed_absent_slashed() {
    let x = setup();
    // 4 seats; a 3 USDC fee so the second winner drains the 5 USDC pool
    x.j.set_params(&x.admin, &MIN_LEVEL, &4, &WINDOW, &3_000_000);
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    let d = judge(&x);
    let id = seated(&x, &[a.clone(), b.clone(), c.clone(), d.clone()]);
    x.j.vote(&a, &id, &Verdict::Yes);
    x.j.vote(&b, &id, &Verdict::Yes);
    x.j.vote(&c, &id, &Verdict::No);
    x.e.ledger().set_timestamp(T0 + WINDOW);
    x.j.resolve(&id);

    assert_eq!(
        jury_events(&x),
        [
            JurorRewarded {
                case_id: id,
                juror: a.clone(),
                fee: 3_000_000,
            }
            .to_xdr(&x.e, &x.j.address),
            JurorRewarded {
                case_id: id,
                juror: b.clone(),
                fee: COMMUNITY - 3_000_000,
            }
            .to_xdr(&x.e, &x.j.address),
            CaseResolved {
                case_id: id,
                verdict: Verdict::Yes as u32,
                yes_votes: 2,
                no_votes: 1,
            }
            .to_xdr(&x.e, &x.j.address),
        ]
    );
    // 100 HONEST_XP with the Judge +50% specialty bonus
    assert_eq!(x.chr.xp_of(&a), 100 + 150);
    assert_eq!(x.chr.xp_of(&b), 100 + 150);
    assert_eq!(x.chr.xp_of(&c), 100 - DISHONEST_SLASH);
    assert_eq!(x.chr.xp_of(&d), 100 - ABSENT_SLASH);
    assert_eq!(usdc_of(&x, &a), 3_000_000);
    assert_eq!(usdc_of(&x, &b), COMMUNITY - 3_000_000);
    assert_eq!(usdc_of(&x, &c), 0);
    assert_eq!(usdc_of(&x, &d), 0);
    assert_eq!(community(&x), 0);
    let case = x.j.get_case(&id);
    assert!(case.resolved);
    assert_eq!(case.verdict, Verdict::Yes);
    assert_eq!((case.yes_votes, case.no_votes), (2, 1));
    assert_eq!(x.fake.verdict_of(&MARKET), Some(Verdict::Yes));
}

#[test]
fn zero_fee_rewards_xp_only() {
    let x = setup();
    x.j.set_params(&x.admin, &MIN_LEVEL, &PER_CASE, &WINDOW, &0);
    let a = judge(&x);
    let id = seated(&x, std::slice::from_ref(&a));
    x.j.vote(&a, &id, &Verdict::No);
    x.j.resolve(&id);
    assert_eq!(
        jury_events(&x),
        [
            JurorRewarded {
                case_id: id,
                juror: a.clone(),
                fee: 0,
            }
            .to_xdr(&x.e, &x.j.address),
            CaseResolved {
                case_id: id,
                verdict: Verdict::No as u32,
                yes_votes: 0,
                no_votes: 1,
            }
            .to_xdr(&x.e, &x.j.address),
        ]
    );
    assert_eq!(x.chr.xp_of(&a), 250);
    assert_eq!(community(&x), COMMUNITY);
}

#[test]
fn tie_is_invalid_no_rewards() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    let id = seated(&x, &[a.clone(), b.clone(), c.clone()]);
    x.j.vote(&a, &id, &Verdict::Yes);
    x.j.vote(&b, &id, &Verdict::No);
    x.e.ledger().set_timestamp(T0 + WINDOW);
    x.j.resolve(&id);
    assert_eq!(
        jury_events(&x),
        [CaseResolved {
            case_id: id,
            verdict: Verdict::Invalid as u32,
            yes_votes: 1,
            no_votes: 1,
        }
        .to_xdr(&x.e, &x.j.address)]
    );
    // voters untouched, the absent juror is still slashed
    assert_eq!(x.chr.xp_of(&a), 100);
    assert_eq!(x.chr.xp_of(&b), 100);
    assert_eq!(x.chr.xp_of(&c), 100 - ABSENT_SLASH);
    assert_eq!(usdc_of(&x, &a), 0);
    assert_eq!(usdc_of(&x, &b), 0);
    assert_eq!(community(&x), COMMUNITY);
    assert_eq!(x.j.get_case(&id).verdict, Verdict::Invalid);
    assert_eq!(x.fake.verdict_of(&MARKET), Some(Verdict::Invalid));
}

#[test]
fn empty_seat_resolves_invalid_at_once() {
    let x = setup();
    let (id, cands) = open(&x);
    assert!(cands.is_empty());
    x.j.seat(&x.fake.address, &id, &Vec::new(&x.e));
    assert_eq!(
        x.e.events().all(),
        [CaseOpened {
            case_id: id,
            client: x.fake.address.clone(),
            market_id: MARKET,
            creator_id: x.creator_id,
            jurors: Vec::new(&x.e),
            deadline: T0 + WINDOW,
        }
        .to_xdr(&x.e, &x.j.address)]
    );
    // as in Jury.sol: 0 of 0 jurors voted counts as "all voted"
    x.j.resolve(&id);
    assert_eq!(x.j.get_case(&id).verdict, Verdict::Invalid);
    assert_eq!(x.fake.verdict_of(&MARKET), Some(Verdict::Invalid));
}

#[test]
fn resolve_calls_back_client_with_verdict() {
    let x = setup();
    let a = judge(&x);
    let b = judge(&x);
    let c = judge(&x);
    let d = judge(&x);
    let f = judge(&x);
    x.fake.set_participant(&MARKET, &a);
    x.fake.set_participant(&MARKET, &b);

    // no mocked auth: the fake client authorizes open_case/seat as the direct invoker
    x.e.set_auths(&[]);
    let id = x.fake.dispute(&MARKET, &x.creator_id);
    let events = jury_events(&x);
    let case = x.j.get_case(&id);
    assert!(same_set(&case.jurors, &[c.clone(), d.clone(), f.clone()]));
    assert_eq!(
        events,
        [CaseOpened {
            case_id: id,
            client: x.fake.address.clone(),
            market_id: MARKET,
            creator_id: x.creator_id,
            jurors: case.jurors.clone(),
            deadline: T0 + WINDOW,
        }
        .to_xdr(&x.e, &x.j.address)]
    );

    x.e.mock_all_auths();
    x.j.vote(&c, &id, &Verdict::No);
    x.j.vote(&d, &id, &Verdict::No);
    x.j.vote(&f, &id, &Verdict::Yes);
    x.e.set_auths(&[]);
    assert_eq!(x.fake.verdict_of(&MARKET), None);
    // anyone can resolve; the jury authorizes the callback as the direct invoker
    x.j.resolve(&id);
    assert_eq!(x.fake.verdict_of(&MARKET), Some(Verdict::No));
    // the callback is jury-only: a direct call has no jury auth
    assert_eq!(
        x.fake.try_on_jury_verdict(&MARKET, &Verdict::Yes).err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    assert_eq!(x.fake.verdict_of(&MARKET), Some(Verdict::No));
}

#[test]
fn open_case_scans_at_most_64() {
    let x = setup();
    // 64 scans make ~200 cross-contract calls; the testutils-only auth snapshot taken after each
    // call runs on the shadow budget and would exceed it. Measured contract cost of the 64-scan
    // open_case (native): ~25M instructions, ~10 MB, 202 read entries.
    x.e.cost_estimate().budget().reset_unlimited();
    let mut judges = std::vec::Vec::new();
    for _ in 0..70 {
        judges.push(judge(&x));
    }
    assert_eq!(x.j.pool_size(), 70);
    let n = judges.len();
    let window_from = |cands: &Vec<Address>| {
        let first = cands.get(0).unwrap();
        let start = judges.iter().position(|j| *j == first).unwrap();
        for (k, c) in cands.iter().enumerate() {
            assert_eq!(
                c,
                judges[(start + k) % n],
                "candidates wrap around the pool"
            );
        }
    };

    // 30 seats would allow 90 candidates, but only 64 entries are scanned
    x.j.set_params(&x.admin, &MIN_LEVEL, &30, &WINDOW, &FEE);
    let (_, cands) = open(&x);
    assert_eq!(cands.len(), MAX_SCAN);
    window_from(&cands);

    // 5 seats stop at 15 candidates
    x.j.set_params(&x.admin, &MIN_LEVEL, &5, &WINDOW, &FEE);
    let (_, cands) = open(&x);
    assert_eq!(cands.len(), 5 * CANDIDATE_FACTOR);
    window_from(&cands);

    // ineligible entries still count toward the 64 scanned
    x.j.set_params(&x.admin, &MIN_LEVEL, &30, &WINDOW, &FEE);
    for j in judges.iter().step_by(2) {
        x.chr.slash_xp(&x.granter, j, &1, &XpKind::Jury);
    }
    let (_, cands) = open(&x);
    assert_eq!(cands.len(), MAX_SCAN / 2);
    assert!(cands.iter().all(|c| x.j.is_eligible(&c)));
}

#[test]
fn open_case_start_is_deterministic() {
    // The start is sha256(case_id ‖ market_id ‖ client xdr) % pool_len, computed here
    // independently. Candidates are the 9 slots from there (wrapping), compared by pool position,
    // and are identical in two fresh envs. The old PRNG start could not satisfy this.
    use soroban_sdk::xdr::ToXdr;
    let run = || {
        let x = setup();
        let judges: std::vec::Vec<Address> = (0..12).map(|_| judge(&x)).collect();
        let mut seed = Bytes::from_array(&x.e, &1u64.to_be_bytes());
        seed.extend_from_array(&MARKET.to_be_bytes());
        seed.append(&x.fake.address.clone().to_xdr(&x.e));
        let h = x.e.crypto().sha256(&seed).to_array();
        let start = (u64::from_be_bytes(h[..8].try_into().unwrap()) % 12) as usize;
        let (case_id, cands) = open(&x);
        assert_eq!(case_id, 1);
        let got: std::vec::Vec<usize> = cands
            .iter()
            .map(|c| judges.iter().position(|j| *j == c).unwrap())
            .collect();
        let want: std::vec::Vec<usize> = (0..9).map(|k| (start + k) % 12).collect();
        assert_eq!(got, want);
        got
    };
    assert_eq!(run(), run());
}
