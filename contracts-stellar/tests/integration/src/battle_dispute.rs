use crate::setup::{
    allow, become_judge, call, deploy_all, vote, Config, Deployed, CHALLENGE_WINDOW, USDC,
    VOTE_WINDOW,
};
use common::{
    resolver::{MarketResolved, OutcomeDisputed},
    types::Verdict,
};
use jury::CaseOpened;
use prediction_battle::{BattleClaimed, BattleSettled, Error};
use soroban_sdk::{
    events::Event,
    testutils::{Address as _, Events, Ledger},
    xdr::{ScErrorCode, ScErrorType},
    Address, Env, IntoVal, String,
};
use split_vault::TreasuryFunded;

const T0: u64 = 1_000_000;
const CLOSE: u64 = T0 + 600;

fn join(d: &Deployed, player: &Address, battle_id: u64, side: u32, amount: i128) {
    let e = &d.e;
    let pull = [call(
        &d.usdc.address,
        "transfer",
        (player, &d.battle.address, amount).into_val(e),
        &[],
    )];
    allow(
        e,
        player,
        &call(
            &d.battle.address,
            "join",
            (player, battle_id, side, amount).into_val(e),
            &pull,
        ),
    );
    d.battle.join(player, &battle_id, &side, &amount);
}

fn claim(d: &Deployed, player: &Address, battle_id: u64) -> (i128, u64) {
    let e = &d.e;
    allow(
        e,
        player,
        &call(
            &d.battle.address,
            "claim",
            (player, battle_id).into_val(e),
            &[],
        ),
    );
    d.battle.claim(player, &battle_id)
}

/// Side (0 = A, 1 = B) and stake of the three players. Side A loses 50 USDC.
const PLAYS: [(u32, i128); 3] = [(1, 30 * USDC), (0, 50 * USDC), (1, 20 * USDC)];

/// Six eligible judges enlist in the order J, P, J, P, J, P, where every P also plays the
/// battle. `open_case` returns all six (3 seats x 3 = 9 wanted) in pool order from a random
/// start, so any 3 consecutive candidates hold a player: only the battle's participant filter
/// keeps players off the jury. The operator claims side A won; a side B player disputes and the
/// jury overturns it, so the battle pays the 2% cut into the treasury from inside the jury's
/// callback with nothing mocked.
#[test]
fn disputed_battle_seats_non_participants_and_jury_settles_it() {
    let e = Env::default();
    e.ledger().set_timestamp(T0);
    let d = deploy_all(&e, &Config::quick_jury());
    let owner = Address::generate(&e);
    let creator_id = d.register_creator(&owner, "alice");

    let judges: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&e)).collect();
    let players: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&e)).collect();
    for (j, p) in judges.iter().zip(players.iter()) {
        become_judge(&d, j, creator_id);
        become_judge(&d, p, creator_id);
    }
    assert_eq!(d.jury.pool_size(), 6);
    let treasury_before = d.vault.buckets(&creator_id, &d.usdc.address).treasury;
    assert_eq!(treasury_before, 3 * USDC);

    // the operator opens a money battle
    let (question, side_a, side_b) = (
        String::from_str(&e, "Does the streamer win this match?"),
        String::from_str(&e, "Win"),
        String::from_str(&e, "Lose"),
    );
    allow(
        &e,
        &owner,
        &call(
            &d.battle.address,
            "create_battle",
            (
                &owner, creator_id, &question, &side_a, &side_b, CLOSE, false,
            )
                .into_val(&e),
            &[],
        ),
    );
    let battle_id = d.battle.create_battle(
        &owner,
        &creator_id,
        &question,
        &side_a,
        &side_b,
        &CLOSE,
        &false,
    );

    for (p, (_, stake)) in players.iter().zip(PLAYS) {
        d.mint_usdc(p, stake);
    }
    // without the player's authorization the join is refused (a missing auth surfaces as
    // Error(Context, InvalidAction) in tests); the same call with it succeeds just below
    e.set_auths(&[]);
    assert_eq!(
        d.battle
            .try_join(&players[0], &battle_id, &PLAYS[0].0, &PLAYS[0].1)
            .err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    for (p, (side, stake)) in players.iter().zip(PLAYS) {
        join(&d, p, battle_id, side, stake);
    }
    assert_eq!(d.usdc.balance(&d.battle.address), 100 * USDC);

    // after close the operator claims side A won; the first (side B) player disputes
    e.ledger().set_timestamp(CLOSE);
    let proof = String::from_str(&e, "https://clips.example/vod/2");
    allow(
        &e,
        &owner,
        &call(
            &d.battle.address,
            "propose_outcome",
            (&owner, battle_id, true, &proof).into_val(&e),
            &[],
        ),
    );
    d.battle.propose_outcome(&owner, &battle_id, &true, &proof);
    e.ledger().set_timestamp(CLOSE + CHALLENGE_WINDOW - 1);
    // only the disputer signs: the battle authorizes jury.open_case / jury.seat as the direct
    // invoker
    let disputer = &players[0];
    allow(
        &e,
        disputer,
        &call(
            &d.battle.address,
            "dispute",
            (disputer, battle_id).into_val(&e),
            &[],
        ),
    );
    d.battle.dispute(disputer, &battle_id);
    let events = e.events().all();
    let case_id = d.battle.resolution_of(&battle_id).case_id;
    let case = d.jury.get_case(&case_id);
    assert_eq!(case_id, 1);
    // exactly the three non-playing judges, whatever the start index
    assert_eq!(case.jurors.len(), 3);
    for j in judges.iter() {
        assert!(
            case.jurors.contains(j),
            "a non-participant judge was skipped"
        );
    }
    for p in players.iter() {
        assert!(!case.jurors.contains(p), "a player was seated");
    }
    assert_eq!(
        events.filter_by_contract(&d.battle.address),
        [OutcomeDisputed {
            market_id: battle_id,
            disputer: disputer.clone(),
            case_id,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    assert_eq!(
        events.filter_by_contract(&d.jury.address),
        [CaseOpened {
            case_id,
            client: d.battle.address.clone(),
            market_id: battle_id,
            creator_id,
            jurors: case.jurors.clone(),
            deadline: CLOSE + CHALLENGE_WINDOW - 1 + VOTE_WINDOW,
        }
        .to_xdr(&e, &d.jury.address)]
    );

    // the jury overturns the claim (side B won): 2 No, 1 Yes
    let seated: std::vec::Vec<Address> = case.jurors.iter().collect();
    vote(&d, &seated[0], case_id, Verdict::No);
    vote(&d, &seated[1], case_id, Verdict::No);
    vote(&d, &seated[2], case_id, Verdict::Yes);

    // anyone resolves; the jury calls back and the battle pays 2% of the losing pool (50 USDC)
    // into the treasury with its own authorize_transfer (no auth mocked at all)
    e.set_auths(&[]);
    d.jury.resolve(&case_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.battle.address),
        [
            MarketResolved {
                market_id: battle_id,
                verdict: Verdict::No as u32,
            }
            .to_xdr(&e, &d.battle.address),
            BattleSettled {
                battle_id,
                verdict: Verdict::No as u32,
                refund_all: false,
                to_treasury: USDC,
                winnings: 49 * USDC,
            }
            .to_xdr(&e, &d.battle.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [TreasuryFunded {
            creator_id,
            from: d.battle.address.clone(),
            amount: USDC,
            reason: String::from_str(&e, "Battle cut"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(
        d.vault.buckets(&creator_id, &d.usdc.address).treasury,
        treasury_before + USDC
    );
    assert_eq!(d.usdc.balance(&d.battle.address), 99 * USDC);
    // majority: 100 Tip XP + 150 Jury XP (Judge specialty); minority: 100 - 50
    assert_eq!(d.character.xp_of(&seated[0]), 250);
    assert_eq!(d.character.xp_of(&seated[1]), 250);
    assert_eq!(d.character.xp_of(&seated[2]), 50);

    // side B splits the 49 USDC of winnings 30:20; side A gets nothing
    // players[0]: profit 29.4 USDC -> 59.4 USDC and 50 + 294 XP (Predict is no Judge specialty)
    let xp_before = d.character.xp_of(&players[0]);
    assert_eq!(xp_before, 100 + 5);
    assert_eq!(claim(&d, &players[0], battle_id), (59_400_000, 344));
    assert_eq!(
        e.events().all().filter_by_contract(&d.battle.address),
        [BattleClaimed {
            battle_id,
            player: players[0].clone(),
            payout: 59_400_000,
            xp: 344,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    assert_eq!(d.character.xp_of(&players[0]), xp_before + 344);
    // players[2]: profit 19.6 USDC -> 39.6 USDC and 50 + 196 XP
    assert_eq!(claim(&d, &players[2], battle_id), (39_600_000, 246));
    allow(
        &e,
        &players[1],
        &call(
            &d.battle.address,
            "claim",
            (&players[1], battle_id).into_val(&e),
            &[],
        ),
    );
    assert_eq!(
        d.battle.try_claim(&players[1], &battle_id).err(),
        Some(Ok(Error::NothingToClaim.into()))
    );
    assert_eq!(d.usdc.balance(&players[0]), 59_400_000);
    assert_eq!(d.usdc.balance(&players[1]), 0);
    assert_eq!(d.usdc.balance(&players[2]), 39_600_000);
    assert_eq!(d.usdc.balance(&d.battle.address), 0);
}
