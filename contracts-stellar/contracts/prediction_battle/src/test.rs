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
use split_vault::{SplitVault, SplitVaultClient, TreasuryFunded};

pub(crate) const T0: u64 = 100_000;
pub(crate) const WINDOW: u64 = 120;
pub(crate) const CLOSE: u64 = T0 + 600;
const USDC: i128 = 1_000_000;
const QUESTION: &str = "Does the streamer win this match?";
const PROOF: &str = "https://clips.example/vod";

pub(crate) struct Ctx {
    pub e: Env,
    pub admin: Address,
    pub owner: Address,
    pub reg: CreatorRegistryClient<'static>,
    pub usdc: MockUsdcClient<'static>,
    pub chr: CharacterClient<'static>,
    pub vault: SplitVaultClient<'static>,
    pub jury: JuryClient<'static>,
    pub b: PredictionBattleClient<'static>,
    pub creator_id: u64,
}

/// Real usdc, registry, character, split vault and jury (empty juror pool, so a dispute
/// resolves Invalid at once). The battle holds XP_GRANTER and CLIENT.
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
    let b_id = e.register(
        PredictionBattle,
        (&usdc_id, &reg_id, &chr_id, &vault_id, &j_id, &WINDOW),
    );

    let chr = CharacterClient::new(&e, &chr_id);
    let xp_granter = Symbol::new(&e, "XP_GRANTER");
    for who in [&vault_id, &j_id, &b_id] {
        chr.grant_role(&admin, &xp_granter, who);
    }
    let vault = SplitVaultClient::new(&e, &vault_id);
    vault.grant_role(&admin, &Symbol::new(&e, "CSPEND"), &j_id);
    let jury = JuryClient::new(&e, &j_id);
    jury.grant_role(&admin, &Symbol::new(&e, "CLIENT"), &b_id);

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
        b: PredictionBattleClient::new(&e, &b_id),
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

pub(crate) fn create(x: &Ctx, points_mode: bool) -> u64 {
    x.b.create_battle(
        &x.owner,
        &x.creator_id,
        &s(x, QUESTION),
        &s(x, "Win"),
        &s(x, "Lose"),
        &CLOSE,
        &points_mode,
    )
}

/// A fresh address holding `amount` USDC.
pub(crate) fn funded(x: &Ctx, amount: i128) -> Address {
    let a = Address::generate(&x.e);
    if amount > 0 {
        x.usdc.mint(&x.admin, &a, &amount);
    }
    a
}

/// A funded address with a character of `role` (Predict is only a Seer specialty).
fn hero(x: &Ctx, role: Role, amount: i128) -> Address {
    let a = funded(x, amount);
    x.chr.mint(&a, &role, &s(x, "hero"));
    a
}

pub(crate) fn advance_to(x: &Ctx, t: u64) {
    x.e.ledger().set_timestamp(t);
}

/// After close, the operator proposes, the window passes and anyone finalizes (no mocked auth).
pub(crate) fn resolve_by_finalize(x: &Ctx, id: u64, side_a_won: bool) {
    advance_to(x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &side_a_won, &s(x, PROOF));
    advance_to(x, CLOSE + WINDOW);
    x.e.set_auths(&[]);
    x.b.finalize(&id);
    x.e.mock_all_auths();
}

/// After close, the operator proposes side A, `disputer` disputes; the empty jury pool resolves
/// Invalid at once.
pub(crate) fn dispute_to_invalid(x: &Ctx, id: u64, disputer: &Address) {
    advance_to(x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &true, &s(x, PROOF));
    x.b.dispute(disputer, &id);
    let case_id = x.b.resolution_of(&id).case_id;
    x.e.set_auths(&[]);
    x.jury.resolve(&case_id);
    x.e.mock_all_auths();
}

fn battle_events(x: &Ctx) -> ContractEvents {
    x.e.events().all().filter_by_contract(&x.b.address)
}

fn err(code: Error) -> soroban_sdk::Error {
    code.into()
}

fn signers(x: &Ctx) -> std::vec::Vec<Address> {
    x.e.auths().into_iter().map(|a| a.0).collect()
}

fn settled(
    id: u64,
    verdict: Verdict,
    refund_all: bool,
    to_treasury: i128,
    winnings: i128,
) -> BattleSettled {
    BattleSettled {
        battle_id: id,
        verdict: verdict as u32,
        refund_all,
        to_treasury,
        winnings,
    }
}

// ---- tests ----

#[test]
fn only_operator_creates() {
    let x = setup();
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.b.try_create_battle(
            &stranger,
            &x.creator_id,
            &s(&x, QUESTION),
            &s(&x, "Win"),
            &s(&x, "Lose"),
            &CLOSE,
            &false
        )
        .err(),
        Some(Ok(err(Error::NotOperator)))
    );

    let id = create(&x, false);
    assert_eq!(id, 1);
    assert_eq!(
        battle_events(&x),
        [BattleCreated {
            battle_id: 1,
            creator_id: x.creator_id,
            question: s(&x, QUESTION),
            side_a: s(&x, "Win"),
            side_b: s(&x, "Lose"),
            close_time: CLOSE,
            points_mode: false,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&x.owner));
    assert_eq!(
        x.b.get_battle(&1),
        Battle {
            creator_id: x.creator_id,
            question: s(&x, QUESTION),
            side_a: s(&x, "Win"),
            side_b: s(&x, "Lose"),
            close_time: CLOSE,
            points_mode: false,
            pool_a: 0,
            pool_b: 0,
            players_a: 0,
            players_b: 0,
            winnings: 0,
            refund_all: false,
        }
    );
    let r = x.b.resolution_of(&1);
    assert_eq!(
        (r.stage, r.verdict, r.case_id, r.proposer),
        (Stage::Open, Verdict::None, 0, x.b.address.clone())
    );
    x.e.as_contract(&x.b.address, || {
        assert_eq!(
            x.e.storage().persistent().get_ttl(&DataKey::Battle(1)),
            ttl::EXTEND_TO
        );
    });

    // moderators are operators too; points mode is recorded
    let moderator = Address::generate(&x.e);
    x.reg
        .set_moderator(&x.owner, &x.creator_id, &moderator, &true);
    let id2 = x.b.create_battle(
        &moderator,
        &x.creator_id,
        &s(&x, "Top 3?"),
        &s(&x, "Yes"),
        &s(&x, "No"),
        &CLOSE,
        &true,
    );
    assert_eq!(id2, 2);
    assert!(x.b.get_battle(&2).points_mode);

    // close time must be in the future
    assert_eq!(
        x.b.try_create_battle(
            &x.owner,
            &x.creator_id,
            &s(&x, QUESTION),
            &s(&x, "Win"),
            &s(&x, "Lose"),
            &T0,
            &false
        )
        .err(),
        Some(Ok(err(Error::BadCloseTime)))
    );
    // question 1..=200 bytes, side labels 1..=32 bytes
    let q201: std::string::String = "q".repeat(201);
    let side33: std::string::String = "s".repeat(33);
    for (q, a, b) in [
        ("", "Win", "Lose"),
        (q201.as_str(), "Win", "Lose"),
        (QUESTION, "", "Lose"),
        (QUESTION, "Win", ""),
        (QUESTION, side33.as_str(), "Lose"),
        (QUESTION, "Win", side33.as_str()),
    ] {
        assert_eq!(
            x.b.try_create_battle(
                &x.owner,
                &x.creator_id,
                &s(&x, q),
                &s(&x, a),
                &s(&x, b),
                &CLOSE,
                &false
            )
            .err(),
            Some(Ok(err(Error::InvalidText)))
        );
    }
    assert_eq!(
        x.b.create_battle(
            &x.owner,
            &x.creator_id,
            &s(&x, &q201[..200]),
            &s(&x, &side33[..32]),
            &s(&x, &side33[..32]),
            &CLOSE,
            &false
        ),
        3
    );
    assert_eq!(
        x.b.try_get_battle(&99).err(),
        Some(Ok(err(Error::UnknownBattle)))
    );
    assert_eq!(
        x.b.try_resolution_of(&99).err(),
        Some(Ok(err(Error::UnknownBattle)))
    );
}

#[test]
fn operator_cannot_join() {
    let x = setup();
    let id = create(&x, false);
    x.usdc.mint(&x.admin, &x.owner, &(10 * USDC));
    assert_eq!(
        x.b.try_join(&x.owner, &id, &0, &USDC).err(),
        Some(Ok(err(Error::OperatorCannotPlay)))
    );
    let moderator = funded(&x, 10 * USDC);
    x.reg
        .set_moderator(&x.owner, &x.creator_id, &moderator, &true);
    assert_eq!(
        x.b.try_join(&moderator, &id, &1, &USDC).err(),
        Some(Ok(err(Error::OperatorCannotPlay)))
    );
    // operators cannot play in points mode either
    let pts = create(&x, true);
    assert_eq!(
        x.b.try_join(&moderator, &pts, &0, &0).err(),
        Some(Ok(err(Error::OperatorCannotPlay)))
    );
    assert_eq!(x.usdc.balance(&x.b.address), 0);
    assert!(!x.b.position_of(&id, &x.owner).joined);

    // other join guards
    let p = funded(&x, 10 * USDC);
    assert_eq!(
        x.b.try_join(&p, &99, &0, &USDC).err(),
        Some(Ok(err(Error::UnknownBattle)))
    );
    assert_eq!(
        x.b.try_join(&p, &id, &2, &USDC).err(),
        Some(Ok(err(Error::BadSide)))
    );
    for bad in [0i128, -1] {
        assert_eq!(
            x.b.try_join(&p, &id, &0, &bad).err(),
            Some(Ok(err(Error::ZeroAmount)))
        );
    }
    advance_to(&x, CLOSE - 1);
    x.b.join(&p, &id, &0, &USDC);
    advance_to(&x, CLOSE);
    assert_eq!(
        x.b.try_join(&p, &id, &0, &USDC).err(),
        Some(Ok(err(Error::BattleClosed)))
    );
    assert_eq!(x.b.get_battle(&id).pool_a, USDC);
}

#[test]
fn side_locked_after_first_join() {
    let x = setup();
    let id = create(&x, false);
    let p1 = hero(&x, Role::Knight, 30 * USDC);
    let p2 = funded(&x, 5 * USDC);

    x.b.join(&p1, &id, &0, &(10 * USDC));
    assert_eq!(
        battle_events(&x),
        [BattleJoined {
            battle_id: id,
            player: p1.clone(),
            side: 0,
            amount: 10 * USDC,
            pool_a: 10 * USDC,
            pool_b: 0,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&p1));
    assert_eq!(x.chr.xp_of(&p1), JOIN_XP);

    // top-up on the same side: no extra player, no extra XP
    x.b.join(&p1, &id, &0, &(5 * USDC));
    assert_eq!(x.chr.xp_of(&p1), JOIN_XP);
    // switching sides is refused
    assert_eq!(
        x.b.try_join(&p1, &id, &1, &(5 * USDC)).err(),
        Some(Ok(err(Error::SideLocked)))
    );
    x.b.join(&p2, &id, &1, &(5 * USDC));
    assert_eq!(
        battle_events(&x),
        [BattleJoined {
            battle_id: id,
            player: p2.clone(),
            side: 1,
            amount: 5 * USDC,
            pool_a: 15 * USDC,
            pool_b: 5 * USDC,
        }
        .to_xdr(&x.e, &x.b.address)]
    );

    let b = x.b.get_battle(&id);
    assert_eq!(
        (b.pool_a, b.pool_b, b.players_a, b.players_b),
        (15 * USDC, 5 * USDC, 1, 1)
    );
    assert_eq!(
        x.b.position_of(&id, &p1),
        Position {
            joined: true,
            side: 0,
            stake: 15 * USDC,
            claimed: false,
        }
    );
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.b.position_of(&id, &stranger),
        Position {
            joined: false,
            side: 0,
            stake: 0,
            claimed: false,
        }
    );
    assert!(x.b.is_participant(&id, &p1));
    assert!(x.b.is_participant(&id, &p2));
    assert!(!x.b.is_participant(&id, &stranger));
    assert_eq!(x.usdc.balance(&x.b.address), 20 * USDC);
    assert_eq!(x.usdc.balance(&p1), 15 * USDC);
    x.e.as_contract(&x.b.address, || {
        assert_eq!(
            x.e.storage()
                .persistent()
                .get_ttl(&DataKey::Position(id, p1.clone())),
            ttl::EXTEND_TO
        );
    });
}

#[test]
fn points_mode_rejects_stake() {
    let x = setup();
    let id = create(&x, true);
    let p = hero(&x, Role::Knight, 10 * USDC);
    assert_eq!(
        x.b.try_join(&p, &id, &0, &USDC).err(),
        Some(Ok(err(Error::BadAmount)))
    );
    assert_eq!(
        x.b.try_join(&p, &id, &0, &-1).err(),
        Some(Ok(err(Error::BadAmount)))
    );
    x.b.join(&p, &id, &1, &0);
    assert_eq!(
        battle_events(&x),
        [BattleJoined {
            battle_id: id,
            player: p.clone(),
            side: 1,
            amount: 0,
            pool_a: 0,
            pool_b: 0,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    // a points player joins once, on either side
    for side in [0u32, 1] {
        assert_eq!(
            x.b.try_join(&p, &id, &side, &0).err(),
            Some(Ok(err(Error::BadAmount)))
        );
    }
    let b = x.b.get_battle(&id);
    assert_eq!((b.players_a, b.players_b, b.pool_b), (0, 1, 0));
    assert_eq!(x.chr.xp_of(&p), JOIN_XP);
    assert_eq!(x.usdc.balance(&p), 10 * USDC);
    assert_eq!(x.usdc.balance(&x.b.address), 0);
}

#[test]
fn winner_gets_stake_plus_share() {
    let x = setup();
    let id = create(&x, false);
    let a1 = hero(&x, Role::Knight, 30 * USDC);
    let a2 = hero(&x, Role::Knight, 10 * USDC);
    let b1 = funded(&x, 50 * USDC);
    x.b.join(&a1, &id, &0, &(30 * USDC));
    x.b.join(&a2, &id, &0, &(10 * USDC));
    x.b.join(&b1, &id, &1, &(50 * USDC));

    // losing pool 50: cut 1, winnings 49
    resolve_by_finalize(&x, id, true);
    let b = x.b.get_battle(&id);
    assert_eq!((b.winnings, b.refund_all), (49 * USDC, false));

    // a1: profit 49 * 30 / 40 = 36.75 USDC, XP 50 + 367
    assert_eq!(x.b.claim(&a1, &id), (66_750_000, 417));
    assert_eq!(
        battle_events(&x),
        [BattleClaimed {
            battle_id: id,
            player: a1.clone(),
            payout: 66_750_000,
            xp: 417,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&a1));
    // a2: profit 12.25 USDC, XP 50 + 122
    assert_eq!(x.b.claim(&a2, &id), (22_250_000, 172));
    assert_eq!(x.usdc.balance(&a1), 66_750_000);
    assert_eq!(x.usdc.balance(&a2), 22_250_000);
    assert_eq!(x.chr.xp_of(&a1), JOIN_XP + 417);
    assert_eq!(x.chr.xp_of(&a2), JOIN_XP + 172);
    assert_eq!(x.usdc.balance(&x.b.address), 0);
    assert!(x.b.position_of(&id, &a1).claimed);
}

#[test]
fn one_sided_pool_refunds_all() {
    let x = setup();
    // only side A played and side A won: no counterparty
    let id = create(&x, false);
    let a1 = hero(&x, Role::Knight, 7 * USDC);
    let a2 = funded(&x, 3 * USDC);
    x.b.join(&a1, &id, &0, &(7 * USDC));
    x.b.join(&a2, &id, &0, &(3 * USDC));
    let xp_before = x.chr.xp_of(&a1);
    resolve_by_finalize(&x, id, true);
    let all = x.e.events().all();
    assert_eq!(
        all.filter_by_contract(&x.b.address),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::Yes as u32,
            }
            .to_xdr(&x.e, &x.b.address),
            settled(id, Verdict::Yes, true, 0, 0).to_xdr(&x.e, &x.b.address),
        ]
    );
    assert_eq!(all.filter_by_contract(&x.vault.address), []);
    assert_eq!(x.b.claim(&a1, &id), (7 * USDC, 0));
    assert_eq!(
        battle_events(&x),
        [BattleClaimed {
            battle_id: id,
            player: a1.clone(),
            payout: 7 * USDC,
            xp: 0,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(x.b.claim(&a2, &id), (3 * USDC, 0));
    assert_eq!(x.chr.xp_of(&a1), xp_before);

    // only side B played and side A won: the winning pool is empty
    let id2 = x.b.create_battle(
        &x.owner,
        &x.creator_id,
        &s(&x, QUESTION),
        &s(&x, "Win"),
        &s(&x, "Lose"),
        &(CLOSE + 1_000),
        &false,
    );
    let b1 = funded(&x, 4 * USDC);
    x.b.join(&b1, &id2, &1, &(4 * USDC));
    advance_to(&x, CLOSE + 1_000);
    x.b.propose_outcome(&x.owner, &id2, &true, &s(&x, PROOF));
    advance_to(&x, CLOSE + 1_000 + WINDOW);
    x.b.finalize(&id2);
    assert!(x.b.get_battle(&id2).refund_all);
    assert_eq!(x.b.claim(&b1, &id2), (4 * USDC, 0));
    assert_eq!(x.usdc.balance(&x.b.address), 0);
    assert_eq!(x.usdc.balance(&x.vault.address), 0);
}

#[test]
fn invalid_refunds_all() {
    let x = setup();
    let id = create(&x, false);
    let a1 = hero(&x, Role::Knight, 7 * USDC);
    let b1 = funded(&x, 3 * USDC);
    x.b.join(&a1, &id, &0, &(7 * USDC));
    x.b.join(&b1, &id, &1, &(3 * USDC));
    let xp_before = x.chr.xp_of(&a1);

    advance_to(&x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &true, &s(&x, PROOF));
    x.b.dispute(&b1, &id);
    assert_eq!(
        battle_events(&x),
        [OutcomeDisputed {
            market_id: id,
            disputer: b1.clone(),
            case_id: 1,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&b1));
    let r = x.b.resolution_of(&id);
    assert_eq!((r.stage, r.case_id), (Stage::Disputed, 1));
    assert_eq!(
        x.b.try_finalize(&id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );

    // empty juror pool: the jury resolves Invalid and calls back (no mocked auth)
    x.e.set_auths(&[]);
    x.jury.resolve(&1);
    assert_eq!(
        battle_events(&x),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::Invalid as u32,
            }
            .to_xdr(&x.e, &x.b.address),
            settled(id, Verdict::Invalid, true, 0, 0).to_xdr(&x.e, &x.b.address),
        ]
    );
    x.e.mock_all_auths();
    assert_eq!(x.b.claim(&a1, &id), (7 * USDC, 0));
    assert_eq!(x.b.claim(&b1, &id), (3 * USDC, 0));
    assert_eq!(x.usdc.balance(&x.b.address), 0);
    assert_eq!(x.usdc.balance(&x.vault.address), 0);
    assert_eq!(x.chr.xp_of(&a1), xp_before);
}

#[test]
fn loser_claim_rejected() {
    let x = setup();
    let id = create(&x, false);
    let a1 = funded(&x, 10 * USDC);
    let b1 = funded(&x, 10 * USDC);
    x.b.join(&a1, &id, &0, &(10 * USDC));
    x.b.join(&b1, &id, &1, &(10 * USDC));
    assert_eq!(
        x.b.try_claim(&a1, &id).err(),
        Some(Ok(err(Error::NotResolved)))
    );
    advance_to(&x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &false, &s(&x, PROOF));
    assert_eq!(
        x.b.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NotResolved)))
    );
    advance_to(&x, CLOSE + WINDOW);
    x.b.finalize(&id);

    // side B won: a1 lost
    assert_eq!(
        x.b.try_claim(&a1, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert!(!x.b.position_of(&id, &a1).claimed);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.b.try_claim(&stranger, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    // the winner claims once: 10 + (10 - 0.2)
    assert_eq!(x.b.claim(&b1, &id), (19_800_000, 0));
    assert_eq!(
        x.b.try_claim(&b1, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert_eq!(x.usdc.balance(&a1), 0);
    assert_eq!(x.usdc.balance(&b1), 19_800_000);
    assert_eq!(x.usdc.balance(&x.b.address), 0);
}

#[test]
fn two_percent_of_losing_pool_to_treasury() {
    let x = setup();
    let id = create(&x, false);
    let a1 = hero(&x, Role::Knight, 5 * USDC);
    let b1 = funded(&x, 12_345_678);
    x.b.join(&a1, &id, &0, &(5 * USDC));
    x.b.join(&b1, &id, &1, &12_345_678);

    advance_to(&x, CLOSE - 1);
    assert_eq!(
        x.b.try_propose_outcome(&x.owner, &id, &true, &s(&x, PROOF))
            .err(),
        Some(Ok(err(Error::BattleStillOpen)))
    );
    advance_to(&x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &true, &s(&x, PROOF));
    assert_eq!(
        battle_events(&x),
        [OutcomeProposed {
            market_id: id,
            verdict: Verdict::Yes as u32,
            proposer: x.owner.clone(),
            proof_uri: s(&x, PROOF),
            challenge_deadline: CLOSE + WINDOW,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    advance_to(&x, CLOSE + WINDOW - 1);
    assert_eq!(
        x.b.try_finalize(&id).err(),
        Some(Ok(ResolverError::ChallengeWindowOpen.into()))
    );
    advance_to(&x, CLOSE + WINDOW);

    // no mocked auth: the battle authorizes the vault's token pull itself.
    // cut = floor(12_345_678 * 200 / 10_000) = 246_913, winnings 12_098_765
    x.e.set_auths(&[]);
    x.b.finalize(&id);
    let all = x.e.events().all();
    assert_eq!(
        all.filter_by_contract(&x.b.address),
        [
            MarketResolved {
                market_id: id,
                verdict: Verdict::Yes as u32,
            }
            .to_xdr(&x.e, &x.b.address),
            settled(id, Verdict::Yes, false, 246_913, 12_098_765).to_xdr(&x.e, &x.b.address),
        ]
    );
    assert_eq!(
        all.filter_by_contract(&x.vault.address),
        [TreasuryFunded {
            creator_id: x.creator_id,
            from: x.b.address.clone(),
            amount: 246_913,
            reason: s(&x, "Battle cut"),
        }
        .to_xdr(&x.e, &x.vault.address)]
    );
    assert_eq!(
        x.vault.buckets(&x.creator_id, &x.usdc.address),
        Buckets {
            creator: 0,
            treasury: 246_913,
            community: 0,
        }
    );
    assert_eq!(x.usdc.balance(&x.b.address), 5 * USDC + 12_098_765);
    assert_eq!(
        x.b.try_finalize(&id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    x.e.mock_all_auths();
    // profit 12.098765 USDC: XP 50 + 120
    assert_eq!(x.b.claim(&a1, &id), (5 * USDC + 12_098_765, 170));
    assert_eq!(x.usdc.balance(&x.b.address), 0);

    // a losing pool under 50 units rounds the cut to 0: nothing goes to the vault
    let id2 = x.b.create_battle(
        &x.owner,
        &x.creator_id,
        &s(&x, QUESTION),
        &s(&x, "Win"),
        &s(&x, "Lose"),
        &(CLOSE + 10_000),
        &false,
    );
    let a2 = funded(&x, 100);
    let b2 = funded(&x, 49);
    x.b.join(&a2, &id2, &0, &100);
    x.b.join(&b2, &id2, &1, &49);
    advance_to(&x, CLOSE + 10_000);
    x.b.propose_outcome(&x.owner, &id2, &true, &s(&x, PROOF));
    advance_to(&x, CLOSE + 10_000 + WINDOW);
    x.b.finalize(&id2);
    let all = x.e.events().all();
    assert_eq!(all.filter_by_contract(&x.vault.address), []);
    assert_eq!(
        all.filter_by_contract(&x.b.address).events().last(),
        Some(&settled(id2, Verdict::Yes, false, 0, 49).to_xdr(&x.e, &x.b.address))
    );
    assert_eq!(x.b.claim(&a2, &id2), (149, 0));
}

#[test]
fn points_mode_win_grants_xp_only() {
    let x = setup();
    let id = create(&x, true);
    let seer = hero(&x, Role::Seer, 0);
    let knight = hero(&x, Role::Knight, 0);
    let nobody = funded(&x, 0);
    let loser = hero(&x, Role::Knight, 0);
    x.b.join(&seer, &id, &1, &0);
    x.b.join(&knight, &id, &1, &0);
    x.b.join(&nobody, &id, &1, &0);
    x.b.join(&loser, &id, &0, &0);
    // Predict is the Seer specialty: 5 * 1.5
    assert_eq!(x.chr.xp_of(&seer), 7);
    assert_eq!(x.chr.xp_of(&knight), JOIN_XP);

    resolve_by_finalize(&x, id, false);
    let all = x.e.events().all();
    assert_eq!(
        all.filter_by_contract(&x.b.address).events().last(),
        Some(&settled(id, Verdict::No, false, 0, 0).to_xdr(&x.e, &x.b.address))
    );
    assert_eq!(all.filter_by_contract(&x.vault.address), []);

    // the returned XP is what the character actually granted
    assert_eq!(x.b.claim(&seer, &id), (0, 75));
    assert_eq!(
        battle_events(&x),
        [BattleClaimed {
            battle_id: id,
            player: seer.clone(),
            payout: 0,
            xp: 75,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(x.b.claim(&knight, &id), (0, WIN_XP));
    assert_eq!(x.chr.xp_of(&seer), 7 + 75);
    assert_eq!(x.chr.xp_of(&knight), JOIN_XP + WIN_XP);
    // without a character nothing is granted, but the claim still goes through once
    assert_eq!(x.b.claim(&nobody, &id), (0, 0));
    assert_eq!(
        x.b.try_claim(&nobody, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert_eq!(
        x.b.try_claim(&loser, &id).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );

    // a points-mode refund (Invalid) owes nothing
    let id2 = x.b.create_battle(
        &x.owner,
        &x.creator_id,
        &s(&x, QUESTION),
        &s(&x, "Win"),
        &s(&x, "Lose"),
        &(CLOSE + 1_000),
        &true,
    );
    x.b.join(&knight, &id2, &0, &0);
    advance_to(&x, CLOSE + 1_000);
    x.b.propose_outcome(&x.owner, &id2, &true, &s(&x, PROOF));
    x.b.dispute(&knight, &id2);
    x.jury.resolve(&x.b.resolution_of(&id2).case_id);
    assert!(x.b.get_battle(&id2).refund_all);
    assert_eq!(
        x.b.try_claim(&knight, &id2).err(),
        Some(Ok(err(Error::NothingToClaim)))
    );
    assert_eq!(x.usdc.balance(&x.b.address), 0);
}

#[test]
fn propose_only_by_operator_after_close() {
    let x = setup();
    let id = create(&x, false);
    let p = funded(&x, USDC);
    x.b.join(&p, &id, &0, &USDC);
    let uri = s(&x, PROOF);
    advance_to(&x, CLOSE);
    for who in [p.clone(), Address::generate(&x.e)] {
        assert_eq!(
            x.b.try_propose_outcome(&who, &id, &true, &uri).err(),
            Some(Ok(err(Error::NotOperator)))
        );
    }
    assert_eq!(
        x.b.try_propose_outcome(&x.owner, &99, &true, &uri).err(),
        Some(Ok(err(Error::UnknownBattle)))
    );
    // a moderator may propose
    let moderator = Address::generate(&x.e);
    x.reg
        .set_moderator(&x.owner, &x.creator_id, &moderator, &true);
    x.b.propose_outcome(&moderator, &id, &false, &uri);
    assert_eq!(
        battle_events(&x),
        [OutcomeProposed {
            market_id: id,
            verdict: Verdict::No as u32,
            proposer: moderator.clone(),
            proof_uri: uri.clone(),
            challenge_deadline: CLOSE + WINDOW,
        }
        .to_xdr(&x.e, &x.b.address)]
    );
    assert_eq!(signers(&x), std::slice::from_ref(&moderator));
    let r = x.b.resolution_of(&id);
    assert_eq!(
        (r.stage, r.proposed, r.proposer),
        (Stage::Proposed, Verdict::No, moderator.clone())
    );
    // only once
    assert_eq!(
        x.b.try_propose_outcome(&x.owner, &id, &true, &uri).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
}

#[test]
fn dispute_requires_participant_within_window() {
    let x = setup();
    let id = create(&x, false);
    let p = funded(&x, USDC);
    x.b.join(&p, &id, &0, &USDC);
    assert_eq!(
        x.b.try_dispute(&p, &id).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    assert_eq!(
        x.b.try_dispute(&p, &99).err(),
        Some(Ok(err(Error::UnknownBattle)))
    );
    advance_to(&x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &true, &s(&x, PROOF));
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.b.try_dispute(&stranger, &id).err(),
        Some(Ok(err(Error::NotParticipant)))
    );
    advance_to(&x, CLOSE + WINDOW);
    assert_eq!(
        x.b.try_dispute(&p, &id).err(),
        Some(Ok(ResolverError::ChallengeWindowClosed.into()))
    );
    assert_eq!(x.b.resolution_of(&id).stage, Stage::Proposed);
}

#[test]
fn on_jury_verdict_only_from_jury_while_disputed() {
    let x = setup();
    let id = create(&x, false);
    let p = funded(&x, USDC);
    x.b.join(&p, &id, &0, &USDC);
    advance_to(&x, CLOSE);
    x.b.propose_outcome(&x.owner, &id, &true, &s(&x, PROOF));
    // jury auth mocked, but the market is not Disputed
    assert_eq!(
        x.b.try_on_jury_verdict(&id, &Verdict::No).err(),
        Some(Ok(ResolverError::WrongStage.into()))
    );
    x.b.dispute(&p, &id);
    // without the jury's auth a direct call is rejected
    x.e.set_auths(&[]);
    assert_eq!(
        x.b.try_on_jury_verdict(&id, &Verdict::No).err(),
        Some(Ok(soroban_sdk::Error::from_type_and_code(
            ScErrorType::Context,
            ScErrorCode::InvalidAction
        )))
    );
    assert_eq!(x.b.resolution_of(&id).stage, Stage::Disputed);
    // the real jury callback (positive control) settles it
    x.jury.resolve(&x.b.resolution_of(&id).case_id);
    assert_eq!(x.b.resolution_of(&id).stage, Stage::Resolved);
    assert!(x.b.get_battle(&id).refund_all);
}
