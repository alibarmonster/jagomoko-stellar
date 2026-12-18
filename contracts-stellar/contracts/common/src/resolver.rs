//! Shared propose -> challenge window -> finalize / dispute flow. Port of
//! `OptimisticResolver.sol` as storage helpers: the state lives in the persistent storage of the
//! CALLING contract (quests, battles) under a key private to this module, and the events are
//! published by that contract. Auth, participation checks, the jury calls and settlement stay in
//! the caller.
//!
//! Dispute flow in a client: [`open_dispute`], which runs [`begin_dispute`] (stage Proposed ->
//! Disputed), the participant check, `jury.open_case` + `jury.seat`, then [`set_case`]. Jury
//! verdicts and [`finalize_check`] both end in [`resolve`].
use crate::{clients::JuryClient, ttl, types::Verdict, CommonError};
use soroban_sdk::{
    contracterror, contractevent, contracttype, panic_with_error, Address, Env, SpecShakingMarker,
    String, Vec,
};

/// Codes 3-5, clear of `CommonError` (1-2) and of contract errors (10+).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ResolverError {
    WrongStage = 3,
    ChallengeWindowOpen = 4,
    ChallengeWindowClosed = 5,
}

#[contracttype]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Stage {
    Open = 0,
    Proposed = 1,
    Disputed = 2,
    Resolved = 3,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution {
    pub stage: Stage,
    pub proposed: Verdict,
    pub verdict: Verdict,
    pub proposed_at: u64,
    pub proposer: Address,
    /// 0 until [`set_case`].
    pub case_id: u64,
    pub proof_uri: String,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutcomeProposed {
    #[topic]
    pub market_id: u64,
    pub verdict: u32,
    #[topic]
    pub proposer: Address,
    pub proof_uri: String,
    pub challenge_deadline: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutcomeDisputed {
    #[topic]
    pub market_id: u64,
    #[topic]
    pub disputer: Address,
    pub case_id: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarketResolved {
    #[topic]
    pub market_id: u64,
    pub verdict: u32,
}

/// Serialized as `["ResolverRes", market_id]`; a caller's own key enum must not reuse that name.
#[contracttype]
#[derive(Clone)]
enum Key {
    ResolverRes(u64),
}

fn save(e: &Env, market_id: u64, r: &Resolution) {
    let key = Key::ResolverRes(market_id);
    e.storage().persistent().set(&key, r);
    ttl::bump_persistent(e, &key);
}

/// Loads the resolution, panicking with `WrongStage` unless it exists and is in `want`.
fn load_in(e: &Env, market_id: u64, want: Stage) -> Resolution {
    match get(e, market_id) {
        Some(r) if r.stage == want => r,
        _ => panic_with_error!(e, ResolverError::WrongStage),
    }
}

fn deadline(e: &Env, r: &Resolution, window: u64) -> u64 {
    r.proposed_at
        .checked_add(window)
        .unwrap_or_else(|| panic_with_error!(e, CommonError::Overflow))
}

/// `None` while the market is Open (nothing proposed yet).
pub fn get(e: &Env, market_id: u64) -> Option<Resolution> {
    let key = Key::ResolverRes(market_id);
    let r: Option<Resolution> = e.storage().persistent().get(&key);
    if r.is_some() {
        ttl::bump_persistent(e, &key);
    }
    r
}

pub fn stage(e: &Env, market_id: u64) -> Stage {
    get(e, market_id).map_or(Stage::Open, |r| r.stage)
}

/// Open -> Proposed (else `WrongStage`). Emits `OutcomeProposed` with
/// `challenge_deadline = now + window`. The caller authorizes `proposer`.
pub fn propose(
    e: &Env,
    market_id: u64,
    proposer: &Address,
    verdict: Verdict,
    proof_uri: &String,
    window: u64,
) {
    if stage(e, market_id) != Stage::Open {
        panic_with_error!(e, ResolverError::WrongStage);
    }
    let r = Resolution {
        stage: Stage::Proposed,
        proposed: verdict,
        verdict: Verdict::None,
        proposed_at: e.ledger().timestamp(),
        proposer: proposer.clone(),
        case_id: 0,
        proof_uri: proof_uri.clone(),
    };
    let challenge_deadline = deadline(e, &r, window);
    save(e, market_id, &r);
    OutcomeProposed {
        market_id,
        verdict: verdict as u32,
        proposer: proposer.clone(),
        proof_uri: proof_uri.clone(),
        challenge_deadline,
    }
    .publish(e);
}

/// Proposed -> Disputed. `WrongStage` unless Proposed, `ChallengeWindowClosed` once
/// `now >= proposed_at + window`. The caller checks that the disputer is a participant.
pub fn begin_dispute(e: &Env, market_id: u64, window: u64) {
    let mut r = load_in(e, market_id, Stage::Proposed);
    if e.ledger().timestamp() >= deadline(e, &r, window) {
        panic_with_error!(e, ResolverError::ChallengeWindowClosed);
    }
    r.stage = Stage::Disputed;
    save(e, market_id, &r);
}

/// Records the jury case of a Disputed market (else `WrongStage`) and emits `OutcomeDisputed`.
pub fn set_case(e: &Env, market_id: u64, disputer: &Address, case_id: u64) {
    let mut r = load_in(e, market_id, Stage::Disputed);
    r.case_id = case_id;
    save(e, market_id, &r);
    OutcomeDisputed {
        market_id,
        disputer: disputer.clone(),
        case_id,
    }
    .publish(e);
}

/// The whole dispute of a market, run by the market contract after `disputer.require_auth()`:
/// [`begin_dispute`] (`WrongStage` / `ChallengeWindowClosed`), then `not_participant` unless
/// `is_participant(disputer)`, then `jury.open_case(self, market_id, creator_id)`. The jury's
/// candidates that are not participants are kept in order, at most `jury.jurors_per_case()` of
/// them, and seated with `jury.seat`; finally [`set_case`] records the case and emits
/// `OutcomeDisputed`. Returns the case id. Nothing calls back into the market.
#[allow(clippy::too_many_arguments)]
pub fn open_dispute<E>(
    e: &Env,
    jury: &Address,
    market_id: u64,
    creator_id: u64,
    disputer: &Address,
    window: u64,
    not_participant: E,
    is_participant: impl Fn(&Address) -> bool,
) -> u64
where
    E: Into<soroban_sdk::Error> + SpecShakingMarker,
{
    begin_dispute(e, market_id, window);
    if !is_participant(disputer) {
        panic_with_error!(e, not_participant);
    }
    let jury = JuryClient::new(e, jury);
    let me = e.current_contract_address();
    let (case_id, candidates) = jury.open_case(&me, &market_id, &creator_id);
    let want = jury.jurors_per_case();
    let mut jurors = Vec::new(e);
    for c in candidates.iter() {
        if jurors.len() >= want {
            break;
        }
        if !is_participant(&c) {
            jurors.push_back(c);
        }
    }
    jury.seat(&me, &case_id, &jurors);
    set_case(e, market_id, disputer, case_id);
    case_id
}

/// Returns the proposed verdict once the challenge window is over. `WrongStage` unless Proposed,
/// `ChallengeWindowOpen` while `now < proposed_at + window`. Changes nothing: the caller then
/// calls [`resolve`].
pub fn finalize_check(e: &Env, market_id: u64, window: u64) -> Verdict {
    let r = load_in(e, market_id, Stage::Proposed);
    if e.ledger().timestamp() < deadline(e, &r, window) {
        panic_with_error!(e, ResolverError::ChallengeWindowOpen);
    }
    r.proposed
}

/// Marks the market Resolved with `verdict` and emits `MarketResolved`. `WrongStage` when nothing
/// was proposed or it is already Resolved. Calls no hook: the caller settles afterwards.
pub fn resolve(e: &Env, market_id: u64, verdict: Verdict) {
    let mut r = match get(e, market_id) {
        Some(r) if r.stage != Stage::Resolved => r,
        _ => panic_with_error!(e, ResolverError::WrongStage),
    };
    r.stage = Stage::Resolved;
    r.verdict = verdict;
    save(e, market_id, &r);
    MarketResolved {
        market_id,
        verdict: verdict as u32,
    }
    .publish(e);
}

#[cfg(test)]
mod test {
    extern crate std;

    use super::*;
    use soroban_sdk::{
        contract, contractimpl,
        events::Event,
        symbol_short,
        testutils::{storage::Persistent, Address as _, Events, Ledger},
        vec,
    };

    const W: u64 = 120;

    /// Tiny market contract that only forwards to the resolver helpers.
    #[contract]
    struct Market;

    #[contractimpl]
    impl Market {
        pub fn get(e: Env, market_id: u64) -> Option<Resolution> {
            get(&e, market_id)
        }
        pub fn stage(e: Env, market_id: u64) -> Stage {
            stage(&e, market_id)
        }
        pub fn propose(e: Env, market_id: u64, proposer: Address, verdict: Verdict, uri: String) {
            propose(&e, market_id, &proposer, verdict, &uri, W)
        }
        pub fn begin_dispute(e: Env, market_id: u64) {
            begin_dispute(&e, market_id, W)
        }
        pub fn set_case(e: Env, market_id: u64, disputer: Address, case_id: u64) {
            set_case(&e, market_id, &disputer, case_id)
        }
        pub fn finalize_check(e: Env, market_id: u64) -> Verdict {
            finalize_check(&e, market_id, W)
        }
        pub fn resolve(e: Env, market_id: u64, verdict: Verdict) {
            resolve(&e, market_id, verdict)
        }
        /// Creator 42; `participants` stand in for the market's own participant check and a
        /// non-participant disputer fails with `NotAuthorized`.
        pub fn dispute(
            e: Env,
            jury: Address,
            market_id: u64,
            disputer: Address,
            participants: Vec<Address>,
        ) -> u64 {
            open_dispute(
                &e,
                &jury,
                market_id,
                42,
                &disputer,
                W,
                CommonError::NotAuthorized,
                |a| participants.contains(a),
            )
        }
    }

    /// Jury stand-in: `open_case` returns case 9 with fixed candidates and records its
    /// arguments; `seat` records the jurors. Both require the client's auth.
    #[contract]
    struct MockJury;

    #[contractimpl]
    impl MockJury {
        pub fn __constructor(e: Env, candidates: Vec<Address>, per_case: u32) {
            e.storage()
                .instance()
                .set(&symbol_short!("cand"), &candidates);
            e.storage().instance().set(&symbol_short!("per"), &per_case);
        }
        pub fn open_case(
            e: Env,
            client: Address,
            market_id: u64,
            creator_id: u64,
        ) -> (u64, Vec<Address>) {
            client.require_auth();
            e.storage()
                .instance()
                .set(&symbol_short!("opened"), &(client, market_id, creator_id));
            (
                9,
                e.storage().instance().get(&symbol_short!("cand")).unwrap(),
            )
        }
        pub fn jurors_per_case(e: Env) -> u32 {
            e.storage().instance().get(&symbol_short!("per")).unwrap()
        }
        pub fn seat(e: Env, client: Address, case_id: u64, jurors: Vec<Address>) {
            client.require_auth();
            e.storage()
                .instance()
                .set(&symbol_short!("seated"), &(client, case_id, jurors));
        }
        pub fn opened(e: Env) -> Option<(Address, u64, u64)> {
            e.storage().instance().get(&symbol_short!("opened"))
        }
        pub fn seated(e: Env) -> Option<(Address, u64, Vec<Address>)> {
            e.storage().instance().get(&symbol_short!("seated"))
        }
    }

    struct Ctx {
        e: Env,
        id: Address,
        m: MarketClient<'static>,
        proposer: Address,
        uri: String,
    }

    fn setup() -> Ctx {
        let e = Env::default();
        e.ledger().set_timestamp(1_000);
        let id = e.register(Market, ());
        Ctx {
            m: MarketClient::new(&e, &id),
            proposer: Address::generate(&e),
            uri: String::from_str(&e, "ipfs://proof"),
            id,
            e,
        }
    }

    fn err(code: ResolverError) -> soroban_sdk::Error {
        code.into()
    }

    fn propose_yes(x: &Ctx, market_id: u64) {
        x.m.propose(&market_id, &x.proposer, &Verdict::Yes, &x.uri);
    }

    #[test]
    fn get_and_stage_default_to_open() {
        let x = setup();
        assert_eq!(x.m.get(&7), None);
        assert_eq!(x.m.stage(&7), Stage::Open);
    }

    #[test]
    fn propose_stores_emits_and_only_once() {
        let x = setup();
        propose_yes(&x, 7);
        assert_eq!(
            x.e.events().all(),
            [OutcomeProposed {
                market_id: 7,
                verdict: Verdict::Yes as u32,
                proposer: x.proposer.clone(),
                proof_uri: x.uri.clone(),
                challenge_deadline: 1_000 + W,
            }
            .to_xdr(&x.e, &x.id)]
        );
        assert_eq!(
            x.m.get(&7),
            Some(Resolution {
                stage: Stage::Proposed,
                proposed: Verdict::Yes,
                verdict: Verdict::None,
                proposed_at: 1_000,
                proposer: x.proposer.clone(),
                case_id: 0,
                proof_uri: x.uri.clone(),
            })
        );
        assert_eq!(x.m.stage(&7), Stage::Proposed);
        // other markets are untouched
        assert_eq!(x.m.stage(&8), Stage::Open);
        assert_eq!(
            x.m.try_propose(&7, &x.proposer, &Verdict::No, &x.uri).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        // the entry gets the standard TTL bump
        x.e.as_contract(&x.id, || {
            assert_eq!(
                x.e.storage().persistent().get_ttl(&Key::ResolverRes(7)),
                ttl::EXTEND_TO
            );
        });
    }

    #[test]
    fn begin_dispute_checks_stage_and_window() {
        let x = setup();
        assert_eq!(
            x.m.try_begin_dispute(&7).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        propose_yes(&x, 7);
        propose_yes(&x, 8);
        x.e.ledger().set_timestamp(1_000 + W - 1);
        x.m.begin_dispute(&7);
        assert_eq!(x.m.stage(&7), Stage::Disputed);
        assert_eq!(
            x.m.try_begin_dispute(&7).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        x.e.ledger().set_timestamp(1_000 + W);
        assert_eq!(
            x.m.try_begin_dispute(&8).err(),
            Some(Ok(err(ResolverError::ChallengeWindowClosed)))
        );
        assert_eq!(x.m.stage(&8), Stage::Proposed);
    }

    #[test]
    fn set_case_records_case_and_emits() {
        let x = setup();
        let disputer = Address::generate(&x.e);
        propose_yes(&x, 7);
        // only after begin_dispute
        assert_eq!(
            x.m.try_set_case(&7, &disputer, &3).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        x.m.begin_dispute(&7);
        x.m.set_case(&7, &disputer, &3);
        assert_eq!(
            x.e.events().all(),
            [OutcomeDisputed {
                market_id: 7,
                disputer: disputer.clone(),
                case_id: 3,
            }
            .to_xdr(&x.e, &x.id)]
        );
        let r = x.m.get(&7).unwrap();
        assert_eq!(r.case_id, 3);
        assert_eq!(r.stage, Stage::Disputed);
    }

    #[test]
    fn open_dispute_seats_non_participants_in_order_up_to_cap() {
        let x = setup();
        let e = &x.e;
        let g = || Address::generate(e);
        let (disputer, p1, p2) = (g(), g(), g());
        let (a, b, c, d) = (g(), g(), g(), g());
        let participants = vec![e, disputer.clone(), p1.clone(), p2.clone()];
        let candidates = vec![
            e,
            p1.clone(),
            a.clone(),
            p2.clone(),
            b.clone(),
            disputer.clone(),
            c.clone(),
            d.clone(),
        ];
        let jury_id = e.register(MockJury, (&candidates, &3u32));
        let jury = MockJuryClient::new(e, &jury_id);

        // nothing proposed yet
        assert_eq!(
            x.m.try_dispute(&jury_id, &7, &disputer, &participants)
                .err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        propose_yes(&x, 7);
        // a non-participant disputer gets the market's error and nothing changes
        assert_eq!(
            x.m.try_dispute(&jury_id, &7, &a, &participants).err(),
            Some(Ok(CommonError::NotAuthorized.into()))
        );
        assert_eq!(x.m.stage(&7), Stage::Proposed);
        assert_eq!(jury.opened(), None);

        // no auth mocked: the market is the direct invoker of open_case and seat
        assert_eq!(x.m.dispute(&jury_id, &7, &disputer, &participants), 9);
        assert_eq!(
            x.e.events().all().filter_by_contract(&x.id),
            [OutcomeDisputed {
                market_id: 7,
                disputer: disputer.clone(),
                case_id: 9,
            }
            .to_xdr(e, &x.id)]
        );
        assert_eq!(jury.opened(), Some((x.id.clone(), 7, 42)));
        // participants skipped, order kept, capped at jurors_per_case (d is left out)
        assert_eq!(jury.seated(), Some((x.id.clone(), 9, vec![e, a, b, c])));
        let r = x.m.get(&7).unwrap();
        assert_eq!((r.stage, r.case_id), (Stage::Disputed, 9));

        // the window still applies
        propose_yes(&x, 8);
        x.e.ledger().set_timestamp(1_000 + W);
        assert_eq!(
            x.m.try_dispute(&jury_id, &8, &disputer, &participants)
                .err(),
            Some(Ok(err(ResolverError::ChallengeWindowClosed)))
        );
    }

    #[test]
    fn finalize_check_returns_proposed_after_window() {
        let x = setup();
        assert_eq!(
            x.m.try_finalize_check(&7).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        x.m.propose(&7, &x.proposer, &Verdict::No, &x.uri);
        x.e.ledger().set_timestamp(1_000 + W - 1);
        assert_eq!(
            x.m.try_finalize_check(&7).err(),
            Some(Ok(err(ResolverError::ChallengeWindowOpen)))
        );
        x.e.ledger().set_timestamp(1_000 + W);
        assert_eq!(x.m.finalize_check(&7), Verdict::No);
        // a check only: nothing changes
        assert_eq!(x.m.stage(&7), Stage::Proposed);
        // a disputed market cannot be finalized
        propose_yes(&x, 8);
        x.m.begin_dispute(&8);
        x.e.ledger().set_timestamp(1_000 + 10 * W);
        assert_eq!(
            x.m.try_finalize_check(&8).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
    }

    #[test]
    fn resolve_sets_verdict_and_emits_once() {
        let x = setup();
        assert_eq!(
            x.m.try_resolve(&7, &Verdict::Yes).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
        propose_yes(&x, 7);
        x.m.begin_dispute(&7);
        x.m.resolve(&7, &Verdict::Invalid);
        assert_eq!(
            x.e.events().all(),
            [MarketResolved {
                market_id: 7,
                verdict: Verdict::Invalid as u32,
            }
            .to_xdr(&x.e, &x.id)]
        );
        let r = x.m.get(&7).unwrap();
        assert_eq!(r.stage, Stage::Resolved);
        assert_eq!(r.verdict, Verdict::Invalid);
        assert_eq!(r.proposed, Verdict::Yes);
        assert_eq!(
            x.m.try_resolve(&7, &Verdict::No).err(),
            Some(Ok(err(ResolverError::WrongStage)))
        );
    }

    #[test]
    fn deadline_overflow_is_typed() {
        let x = setup();
        x.e.ledger().set_timestamp(u64::MAX - 1);
        assert_eq!(
            x.m.try_propose(&7, &x.proposer, &Verdict::Yes, &x.uri)
                .err(),
            Some(Ok(CommonError::Overflow.into()))
        );
    }
}
