use crate::setup::{allow, call, deploy, Deployed, CHALLENGE_WINDOW, VOTE_WINDOW};
use common::{
    resolver::{MarketResolved, OutcomeDisputed},
    types::{Buckets, Role, Verdict},
};
use jury::CaseOpened;
use quest_escrow::{QuestClaimed, QuestSettled};
use soroban_sdk::{
    events::Event,
    testutils::{Address as _, Events, Ledger},
    xdr::{ScErrorCode, ScErrorType},
    Address, Env, IntoVal, String,
};
use split_vault::TreasuryFunded;

const T0: u64 = 1_000_000;
const USDC: i128 = 1_000_000;

/// Mints a Judge character for `who`, tips the creator 10 USDC (100 Tip XP -> level 2) and
/// enlists in the jury pool.
fn become_judge(d: &Deployed, who: &Address, creator_id: u64) {
    let e = &d.e;
    let name = String::from_str(e, "judge");
    allow(
        e,
        who,
        &call(
            &d.character.address,
            "mint",
            (who, Role::Judge, &name).into_val(e),
            &[],
        ),
    );
    d.character.mint(who, &Role::Judge, &name);
    d.mint_usdc(who, 10 * USDC);
    d.tip(who, creator_id, 10 * USDC);
    allow(
        e,
        who,
        &call(&d.jury.address, "enlist", (who,).into_val(e), &[]),
    );
    d.jury.enlist(who);
}

fn back(d: &Deployed, backer: &Address, quest_id: u64, amount: i128) {
    let e = &d.e;
    let pull = [call(
        &d.usdc.address,
        "transfer",
        (backer, &d.quest.address, amount).into_val(e),
        &[],
    )];
    allow(
        e,
        backer,
        &call(
            &d.quest.address,
            "back",
            (backer, quest_id, amount).into_val(e),
            &pull,
        ),
    );
    d.quest.back(backer, &quest_id, &amount);
}

fn vote(d: &Deployed, juror: &Address, case_id: u64, verdict: Verdict) {
    let e = &d.e;
    allow(
        e,
        juror,
        &call(
            &d.jury.address,
            "vote",
            (juror, case_id, verdict).into_val(e),
            &[],
        ),
    );
    d.jury.vote(juror, &case_id, &verdict);
}

fn claim(d: &Deployed, backer: &Address, quest_id: u64) -> i128 {
    let e = &d.e;
    allow(
        e,
        backer,
        &call(
            &d.quest.address,
            "claim",
            (backer, quest_id).into_val(e),
            &[],
        ),
    );
    d.quest.claim(backer, &quest_id)
}

#[test]
fn dispute_seats_non_participants_and_jury_settles_quest() {
    let e = Env::default();
    e.ledger().set_timestamp(T0);
    let d = deploy(&e);
    let owner = Address::generate(&e);
    let creator_id = d.register_creator(&owner, "alice");

    // b1 is an enlisted judge AND a backer: the quest must never seat it
    let b1 = Address::generate(&e);
    let b2 = Address::generate(&e);
    let judges: std::vec::Vec<Address> = (0..4).map(|_| Address::generate(&e)).collect();
    for j in judges.iter().chain([&b1]) {
        become_judge(&d, j, creator_id);
    }
    assert_eq!(d.jury.pool_size(), 5);
    // 5 tips of 10 USDC, split 90/5/5
    assert_eq!(
        d.vault.buckets(&creator_id, &d.usdc.address),
        Buckets {
            creator: 45 * USDC,
            treasury: 2_500_000,
            community: 2_500_000,
        }
    );

    // the operator opens a quest
    let title = String::from_str(&e, "No-hit run");
    let deadline = T0 + 3_600;
    allow(
        &e,
        &owner,
        &call(
            &d.quest.address,
            "create_quest",
            (&owner, creator_id, &title, deadline).into_val(&e),
            &[],
        ),
    );
    let quest_id = d.quest.create_quest(&owner, &creator_id, &title, &deadline);

    d.mint_usdc(&b1, 30 * USDC);
    d.mint_usdc(&b2, 70 * USDC);
    // without the backer's authorization the call is refused (a missing auth surfaces as
    // Error(Context, InvalidAction) in tests); the same call with it succeeds just below
    e.set_auths(&[]);
    assert_eq!(
        d.quest.try_back(&b2, &quest_id, &(70 * USDC)).err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    back(&d, &b1, quest_id, 30 * USDC);
    back(&d, &b2, quest_id, 70 * USDC);
    assert_eq!(d.usdc.balance(&d.quest.address), 100 * USDC);

    // the operator claims success; b2 disputes
    let proof = String::from_str(&e, "https://clips.example/vod/1");
    allow(
        &e,
        &owner,
        &call(
            &d.quest.address,
            "propose_outcome",
            (&owner, quest_id, true, &proof).into_val(&e),
            &[],
        ),
    );
    d.quest.propose_outcome(&owner, &quest_id, &true, &proof);
    e.ledger().set_timestamp(T0 + CHALLENGE_WINDOW - 1);
    // only b2 signs: the quest authorizes jury.open_case / jury.seat as the direct invoker
    allow(
        &e,
        &b2,
        &call(
            &d.quest.address,
            "dispute",
            (&b2, quest_id).into_val(&e),
            &[],
        ),
    );
    d.quest.dispute(&b2, &quest_id);
    let events = e.events().all();
    let case_id = d.quest.resolution_of(&quest_id).case_id;
    let case = d.jury.get_case(&case_id);
    assert_eq!(case_id, 1);
    assert_eq!(case.jurors.len(), 3);
    for j in case.jurors.iter() {
        assert!(judges.contains(&j), "seated a non-judge or a participant");
    }
    assert!(!case.jurors.contains(&b1));
    assert_eq!(
        events.filter_by_contract(&d.quest.address),
        [OutcomeDisputed {
            market_id: quest_id,
            disputer: b2.clone(),
            case_id,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    assert_eq!(
        events.filter_by_contract(&d.jury.address),
        [CaseOpened {
            case_id,
            client: d.quest.address.clone(),
            market_id: quest_id,
            creator_id,
            jurors: case.jurors.clone(),
            deadline: T0 + CHALLENGE_WINDOW - 1 + VOTE_WINDOW,
        }
        .to_xdr(&e, &d.jury.address)]
    );

    // the jury overturns the claim: 2 No, 1 Yes
    let seated: std::vec::Vec<Address> = case.jurors.iter().collect();
    vote(&d, &seated[0], case_id, Verdict::No);
    vote(&d, &seated[1], case_id, Verdict::No);
    vote(&d, &seated[2], case_id, Verdict::Yes);

    // anyone resolves; the jury calls back and the quest pays the 10% cut into the treasury
    // with its own authorize_transfer (no auth mocked at all)
    e.set_auths(&[]);
    d.jury.resolve(&case_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.quest.address),
        [
            MarketResolved {
                market_id: quest_id,
                verdict: Verdict::No as u32,
            }
            .to_xdr(&e, &d.quest.address),
            QuestSettled {
                quest_id,
                verdict: Verdict::No as u32,
                to_creator_vault: 0,
                to_treasury: 10 * USDC,
                refundable: 90 * USDC,
            }
            .to_xdr(&e, &d.quest.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [TreasuryFunded {
            creator_id,
            from: d.quest.address.clone(),
            amount: 10 * USDC,
            reason: String::from_str(&e, "Quest failed"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(
        d.vault.buckets(&creator_id, &d.usdc.address).treasury,
        2_500_000 + 10 * USDC
    );
    assert_eq!(d.usdc.balance(&d.quest.address), 90 * USDC);
    // majority: 100 Tip XP + 150 Jury XP (Judge specialty); minority: 100 - 50
    assert_eq!(d.character.xp_of(&seated[0]), 250);
    assert_eq!(d.character.xp_of(&seated[1]), 250);
    assert_eq!(d.character.xp_of(&seated[2]), 50);

    // backers take back 90% pro rata
    assert_eq!(claim(&d, &b1, quest_id), 27 * USDC);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [QuestClaimed {
            quest_id,
            backer: b1.clone(),
            refund: 27 * USDC,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    assert_eq!(claim(&d, &b2, quest_id), 63 * USDC);
    assert_eq!(d.usdc.balance(&b1), 27 * USDC);
    assert_eq!(d.usdc.balance(&b2), 63 * USDC);
    assert_eq!(d.usdc.balance(&d.quest.address), 0);
}
