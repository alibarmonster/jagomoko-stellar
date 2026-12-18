extern crate std;

use super::*;
use soroban_sdk::events::Event;
use soroban_sdk::{
    symbol_short,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    Env,
};

struct Ctx {
    e: Env,
    id: Address,
    admin: Address,
    granter: Address,
    c: CharacterClient<'static>,
}

fn setup() -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    let admin = Address::generate(&e);
    let id = e.register(Character, (&admin,));
    let c = CharacterClient::new(&e, &id);
    let granter = Address::generate(&e);
    c.grant_role(&admin, &Symbol::new(&e, "XP_GRANTER"), &granter);
    Ctx {
        e,
        id,
        admin,
        granter,
        c,
    }
}

fn name(e: &Env, s: &str) -> String {
    String::from_str(e, s)
}

fn mint(x: &Ctx, role: Role) -> Address {
    let p = Address::generate(&x.e);
    x.c.mint(&p, &role, &name(&x.e, "hero"));
    p
}

#[test]
fn mint_once_per_address() {
    let x = setup();
    let p = Address::generate(&x.e);
    assert!(!x.c.has_character(&p));
    assert_eq!(x.c.character_of(&p), 0);
    assert_eq!(x.c.mint(&p, &Role::Seer, &name(&x.e, "alice")), 1);
    assert_eq!(
        x.e.events().all(),
        [CharacterMinted {
            player: p.clone(),
            token_id: 1,
            role: 1,
            name: name(&x.e, "alice")
        }
        .to_xdr(&x.e, &x.id)]
    );
    assert!(x.c.has_character(&p));
    assert_eq!(x.c.character_of(&p), 1);
    assert_eq!(x.c.role_of(&p), Role::Seer);
    assert_eq!(
        x.c.profile_of(&p),
        Profile {
            role: Role::Seer,
            name: name(&x.e, "alice"),
            xp: 0
        }
    );
    assert_eq!(
        x.c.try_mint(&p, &Role::Knight, &name(&x.e, "again")).err(),
        Some(Ok(Error::AlreadyHasCharacter.into()))
    );
    let q = Address::generate(&x.e);
    assert_eq!(x.c.mint(&q, &Role::Bard, &name(&x.e, "bob")), 2);
}

#[test]
fn name_empty_or_25_bytes_rejected() {
    let x = setup();
    let p = Address::generate(&x.e);
    let bad = Some(Ok(Error::InvalidName.into()));
    assert_eq!(x.c.try_mint(&p, &Role::Knight, &name(&x.e, "")).err(), bad);
    assert_eq!(
        x.c.try_mint(&p, &Role::Knight, &name(&x.e, &"a".repeat(25)))
            .err(),
        bad
    );
    assert_eq!(x.c.mint(&p, &Role::Knight, &name(&x.e, &"a".repeat(24))), 1);
}

#[test]
fn mint_requires_player_auth() {
    let x = setup();
    x.e.set_auths(&[]);
    let p = Address::generate(&x.e);
    assert!(x.c.try_mint(&p, &Role::Knight, &name(&x.e, "x")).is_err());
}

#[test]
fn grant_without_role_fails() {
    let x = setup();
    let p = mint(&x, Role::Knight);
    let rando = Address::generate(&x.e);
    assert_eq!(
        x.c.try_grant_xp(&rando, &p, &10, &XpKind::Tip).err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
    assert_eq!(
        x.c.try_slash_xp(&rando, &p, &10, &XpKind::Tip).err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
    // only the admin can hand out the role
    assert_eq!(
        x.c.try_grant_role(&rando, &symbol_short!("X"), &rando)
            .err(),
        Some(Ok(CommonError::NotAuthorized.into()))
    );
    assert_eq!(x.c.xp_of(&p), 0);
}

#[test]
fn grant_xp_plain_emits_event() {
    let x = setup();
    let p = mint(&x, Role::Knight);
    assert_eq!(x.c.grant_xp(&x.granter, &p, &100, &XpKind::Tip), 100);
    assert_eq!(
        x.e.events().all(),
        [XPChanged {
            player: p.clone(),
            token_id: 1,
            new_xp: 100,
            delta: 100,
            kind: 4
        }
        .to_xdr(&x.e, &x.id)]
    );
    assert_eq!(x.c.xp_of(&p), 100);
}

#[test]
fn specialty_bonus_knight_back_150() {
    let x = setup();
    let knight = mint(&x, Role::Knight);
    assert_eq!(x.c.grant_xp(&x.granter, &knight, &100, &XpKind::Back), 150);
    assert_eq!(x.c.xp_of(&knight), 150);
    assert_eq!(
        x.c.grant_xp(&x.granter, &knight, &100, &XpKind::Predict),
        100
    );
    let pairs = [
        (Role::Seer, XpKind::Predict),
        (Role::Judge, XpKind::Jury),
        (Role::Bard, XpKind::Clip),
    ];
    for (r, k) in pairs {
        let p = mint(&x, r);
        assert_eq!(x.c.grant_xp(&x.granter, &p, &100, &k), 150);
        assert_eq!(x.c.grant_xp(&x.granter, &p, &100, &XpKind::Governance), 100);
    }
    // odd amounts floor: 3 * 1.5 = 4
    let k2 = mint(&x, Role::Knight);
    assert_eq!(x.c.grant_xp(&x.granter, &k2, &3, &XpKind::Back), 4);
}

#[test]
fn grant_to_player_without_character_returns_0() {
    let x = setup();
    let nobody = Address::generate(&x.e);
    assert_eq!(x.c.grant_xp(&x.granter, &nobody, &100, &XpKind::Back), 0);
    assert_eq!(x.e.events().all().events().len(), 0);
    let p = mint(&x, Role::Knight);
    assert_eq!(x.c.grant_xp(&x.granter, &p, &0, &XpKind::Back), 0);
    assert_eq!(x.e.events().all().events().len(), 0);
    x.c.slash_xp(&x.granter, &nobody, &5, &XpKind::Back);
    assert_eq!(x.c.xp_of(&nobody), 0);
}

#[test]
fn slash_never_below_zero() {
    let x = setup();
    let p = mint(&x, Role::Judge);
    x.c.grant_xp(&x.granter, &p, &100, &XpKind::Tip);
    x.c.slash_xp(&x.granter, &p, &30, &XpKind::Jury);
    assert_eq!(
        x.e.events().all(),
        [XPChanged {
            player: p.clone(),
            token_id: 1,
            new_xp: 70,
            delta: -30,
            kind: 2
        }
        .to_xdr(&x.e, &x.id)]
    );
    x.c.slash_xp(&x.granter, &p, &1000, &XpKind::Jury);
    assert_eq!(
        x.e.events().all(),
        [XPChanged {
            player: p.clone(),
            token_id: 1,
            new_xp: 0,
            delta: -70,
            kind: 2
        }
        .to_xdr(&x.e, &x.id)]
    );
    assert_eq!(x.c.xp_of(&p), 0);
}

#[test]
fn grant_overflow_is_typed_error() {
    let x = setup();
    let p = mint(&x, Role::Knight);
    x.c.grant_xp(&x.granter, &p, &(u64::MAX / 2), &XpKind::Tip);
    assert_eq!(
        x.c.try_grant_xp(&x.granter, &p, &(u64::MAX / 2 + 10), &XpKind::Tip)
            .err(),
        Some(Ok(CommonError::Overflow.into()))
    );
    // bonus itself overflowing u64
    assert_eq!(
        x.c.try_grant_xp(&x.granter, &p, &u64::MAX, &XpKind::Back)
            .err(),
        Some(Ok(CommonError::Overflow.into()))
    );
}

#[test]
fn level_for_xp_table() {
    let x = setup();
    for (xp, lvl) in [
        (0u64, 1u64),
        (99, 1),
        (100, 2),
        (399, 2),
        (400, 3),
        (900, 4),
    ] {
        assert_eq!(x.c.level_for_xp(&xp), lvl, "xp {xp}");
    }
    let p = mint(&x, Role::Bard);
    assert_eq!(x.c.level_of(&p), 1);
    x.c.grant_xp(&x.granter, &p, &400, &XpKind::Tip);
    assert_eq!(x.c.level_of(&p), 3);
}

#[test]
fn voting_weight_is_isqrt() {
    let x = setup();
    let p = mint(&x, Role::Bard);
    assert_eq!(x.c.voting_weight(&p), 0);
    x.c.grant_xp(&x.granter, &p, &1000, &XpKind::Tip);
    assert_eq!(x.c.voting_weight(&p), 31);
}

#[test]
fn absent_character_views() {
    let x = setup();
    let n = Address::generate(&x.e);
    assert_eq!(x.c.xp_of(&n), 0);
    assert_eq!(x.c.level_of(&n), 1);
    assert_eq!(x.c.voting_weight(&n), 0);
    assert_eq!(
        x.c.try_profile_of(&n).err(),
        Some(Ok(Error::NoCharacter.into()))
    );
    assert_eq!(
        x.c.try_role_of(&n).err(),
        Some(Ok(Error::NoCharacter.into()))
    );
    let _ = &x.admin;
}

#[test]
fn persistent_entries_are_bumped() {
    let x = setup();
    let p = mint(&x, Role::Knight);
    x.e.ledger().with_mut(|l| l.sequence_number += 500_000);
    x.c.grant_xp(&x.granter, &p, &10, &XpKind::Tip);
    x.e.as_contract(&x.id, || {
        assert_eq!(
            x.e.storage().persistent().get_ttl(&DataKey::Profile(1)),
            ttl::EXTEND_TO
        );
        assert_eq!(
            x.e.storage()
                .persistent()
                .get_ttl(&DataKey::CharacterOf(p.clone())),
            ttl::EXTEND_TO
        );
    });
}
