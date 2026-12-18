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
use split_vault::{Deposited, TreasuryFunded};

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

/// Backed amounts of the three backers (pool 100 USDC).
const BACKED: [i128; 3] = [20 * USDC, 30 * USDC, 50 * USDC];

/// A quest whose success claim was disputed and handed to a seated jury.
struct Disputed {
    d: Deployed,
    creator_id: u64,
    quest_id: u64,
    backers: [Address; 3],
    case_id: u64,
    seated: std::vec::Vec<Address>,
}

/// Six eligible judges enlist in the order J, B, J, B, J, B, where every B also backs the quest.
/// `open_case` returns all six (3 seats x 3 = 9 wanted) in pool order from a random start, so
/// any 3 consecutive candidates hold a backer: only the quest's participant filter keeps them
/// off the jury. The operator claims success and the first backer disputes.
fn disputed_quest(e: &Env) -> Disputed {
    e.ledger().set_timestamp(T0);
    let d = deploy(e);
    let owner = Address::generate(e);
    let creator_id = d.register_creator(&owner, "alice");

    let judges: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(e)).collect();
    let backers = [
        Address::generate(e),
        Address::generate(e),
        Address::generate(e),
    ];
    for (j, b) in judges.iter().zip(backers.iter()) {
        become_judge(&d, j, creator_id);
        become_judge(&d, b, creator_id);
    }
    assert_eq!(d.jury.pool_size(), 6);
    // 6 tips of 10 USDC, split 90/5/5
    assert_eq!(
        d.vault.buckets(&creator_id, &d.usdc.address),
        Buckets {
            creator: 54 * USDC,
            treasury: 3 * USDC,
            community: 3 * USDC,
        }
    );

    // the operator opens a quest
    let title = String::from_str(e, "No-hit run");
    let deadline = T0 + 3_600;
    allow(
        e,
        &owner,
        &call(
            &d.quest.address,
            "create_quest",
            (&owner, creator_id, &title, deadline).into_val(e),
            &[],
        ),
    );
    let quest_id = d.quest.create_quest(&owner, &creator_id, &title, &deadline);

    for (b, amount) in backers.iter().zip(BACKED) {
        d.mint_usdc(b, amount);
    }
    // without the backer's authorization the call is refused (a missing auth surfaces as
    // Error(Context, InvalidAction) in tests); the same call with it succeeds just below
    e.set_auths(&[]);
    assert_eq!(
        d.quest.try_back(&backers[0], &quest_id, &BACKED[0]).err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    for (b, amount) in backers.iter().zip(BACKED) {
        back(&d, b, quest_id, amount);
    }
    assert_eq!(d.usdc.balance(&d.quest.address), 100 * USDC);

    // the operator claims success; the first backer disputes
    let proof = String::from_str(e, "https://clips.example/vod/1");
    allow(
        e,
        &owner,
        &call(
            &d.quest.address,
            "propose_outcome",
            (&owner, quest_id, true, &proof).into_val(e),
            &[],
        ),
    );
    d.quest.propose_outcome(&owner, &quest_id, &true, &proof);
    e.ledger().set_timestamp(T0 + CHALLENGE_WINDOW - 1);
    // only the disputer signs: the quest authorizes jury.open_case / jury.seat as the direct
    // invoker
    let disputer = &backers[0];
    allow(
        e,
        disputer,
        &call(
            &d.quest.address,
            "dispute",
            (disputer, quest_id).into_val(e),
            &[],
        ),
    );
    d.quest.dispute(disputer, &quest_id);
    let events = e.events().all();
    let case_id = d.quest.resolution_of(&quest_id).case_id;
    let case = d.jury.get_case(&case_id);
    assert_eq!(case_id, 1);
    // exactly the three non-backing judges, whatever the start index
    assert_eq!(case.jurors.len(), 3);
    for j in judges.iter() {
        assert!(
            case.jurors.contains(j),
            "a non-participant judge was skipped"
        );
    }
    for b in backers.iter() {
        assert!(!case.jurors.contains(b), "a backer was seated");
    }
    assert_eq!(
        events.filter_by_contract(&d.quest.address),
        [OutcomeDisputed {
            market_id: quest_id,
            disputer: disputer.clone(),
            case_id,
        }
        .to_xdr(e, &d.quest.address)]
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
        .to_xdr(e, &d.jury.address)]
    );
    Disputed {
        d,
        creator_id,
        quest_id,
        backers,
        case_id,
        seated: case.jurors.iter().collect(),
    }
}

#[test]
fn dispute_seats_non_participants_and_jury_settles_quest() {
    let e = Env::default();
    let Disputed {
        d,
        creator_id,
        quest_id,
        backers,
        case_id,
        seated,
    } = disputed_quest(&e);

    // the jury overturns the claim: 2 No, 1 Yes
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
        3 * USDC + 10 * USDC
    );
    assert_eq!(d.usdc.balance(&d.quest.address), 90 * USDC);
    // majority: 100 Tip XP + 150 Jury XP (Judge specialty); minority: 100 - 50
    assert_eq!(d.character.xp_of(&seated[0]), 250);
    assert_eq!(d.character.xp_of(&seated[1]), 250);
    assert_eq!(d.character.xp_of(&seated[2]), 50);

    // backers take back 90% pro rata
    assert_eq!(claim(&d, &backers[0], quest_id), 18 * USDC);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [QuestClaimed {
            quest_id,
            backer: backers[0].clone(),
            refund: 18 * USDC,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    assert_eq!(claim(&d, &backers[1], quest_id), 27 * USDC);
    assert_eq!(claim(&d, &backers[2], quest_id), 45 * USDC);
    assert_eq!(d.usdc.balance(&backers[0]), 18 * USDC);
    assert_eq!(d.usdc.balance(&backers[1]), 27 * USDC);
    assert_eq!(d.usdc.balance(&backers[2]), 45 * USDC);
    assert_eq!(d.usdc.balance(&d.quest.address), 0);
}

/// Deepest chain: jury.resolve -> quest.on_jury_verdict -> vault.deposit -> usdc.transfer, with
/// no auth mocked at all (the quest pre-authorizes the vault's pull of its own tokens).
#[test]
fn jury_upholds_success_and_quest_deposits_through_vault() {
    let e = Env::default();
    let Disputed {
        d,
        creator_id,
        quest_id,
        backers,
        case_id,
        seated,
    } = disputed_quest(&e);

    // the jury upholds the claim: 2 Yes, 1 No
    vote(&d, &seated[0], case_id, Verdict::Yes);
    vote(&d, &seated[1], case_id, Verdict::Yes);
    vote(&d, &seated[2], case_id, Verdict::No);

    e.set_auths(&[]);
    d.jury.resolve(&case_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.quest.address),
        [
            MarketResolved {
                market_id: quest_id,
                verdict: Verdict::Yes as u32,
            }
            .to_xdr(&e, &d.quest.address),
            QuestSettled {
                quest_id,
                verdict: Verdict::Yes as u32,
                to_creator_vault: 100 * USDC,
                to_treasury: 0,
                refundable: 0,
            }
            .to_xdr(&e, &d.quest.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [Deposited {
            creator_id,
            from: d.quest.address.clone(),
            asset: d.usdc.address.clone(),
            amount: 100 * USDC,
            usd_value: 100 * USDC,
            creator_cut: 90 * USDC,
            treasury_cut: 5 * USDC,
            community_cut: 5 * USDC,
            memo: String::from_str(&e, "Quest complete: No-hit run"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(
        d.vault.buckets(&creator_id, &d.usdc.address),
        Buckets {
            creator: 54 * USDC + 90 * USDC,
            treasury: 3 * USDC + 5 * USDC,
            community: 3 * USDC + 5 * USDC,
        }
    );
    assert_eq!(d.usdc.balance(&d.quest.address), 0);
    assert_eq!(d.character.xp_of(&seated[0]), 250);
    assert_eq!(d.character.xp_of(&seated[2]), 50);

    // backers get no refund, only the 25 XP completion bonus
    let xp_before = d.character.xp_of(&backers[1]);
    assert_eq!(claim(&d, &backers[1], quest_id), 0);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [QuestClaimed {
            quest_id,
            backer: backers[1].clone(),
            refund: 0,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    assert_eq!(d.character.xp_of(&backers[1]), xp_before + 25);
    assert_eq!(d.usdc.balance(&backers[1]), 0);
}
