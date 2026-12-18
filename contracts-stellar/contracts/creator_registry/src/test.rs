extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    Env,
};

fn sp(c: u32, t: u32, m: u32) -> Split {
    Split {
        creator_bps: c,
        treasury_bps: t,
        community_bps: m,
    }
}

fn setup() -> (Env, CreatorRegistryClient<'static>) {
    let e = Env::default();
    e.mock_all_auths();
    let id = e.register(CreatorRegistry, ());
    let c = CreatorRegistryClient::new(&e, &id);
    (e, c)
}

fn s(e: &Env, v: &str) -> String {
    String::from_str(e, v)
}

#[test]
fn register_assigns_sequential_ids() {
    let (e, c) = setup();
    let (a, b) = (Address::generate(&e), Address::generate(&e));
    assert_eq!(c.creator_count(), 0);
    assert_eq!(c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500)), 1);
    assert_eq!(c.register(&b, &s(&e, "bob"), &sp(8000, 1000, 1000)), 2);
    // events cover the last invocation only
    assert_eq!(e.events().all().events().len(), 1);
    assert_eq!(c.creator_count(), 2);
    assert_eq!(c.owner_of(&1), a);
    assert_eq!(c.split_of(&2), sp(8000, 1000, 1000));
    assert_eq!(c.handle_of(&1), s(&e, "alice"));
    assert_eq!(c.id_of_handle(&s(&e, "bob")), 2);
    assert_eq!(c.id_of_handle(&s(&e, "nobody")), 0);
    assert_eq!(c.id_of_owner(&a), 1);
    assert_eq!(c.id_of_owner(&Address::generate(&e)), 0);
    assert_eq!(c.handle_of(&99), s(&e, ""));
    assert_eq!(c.pending_split_of(&1), (sp(0, 0, 0), 0));
}

#[test]
fn unknown_creator_views_panic() {
    let (e, c) = setup();
    assert_eq!(
        c.try_owner_of(&1).err(),
        Some(Ok(Error::UnknownCreator.into()))
    );
    assert_eq!(
        c.try_split_of(&1).err(),
        Some(Ok(Error::UnknownCreator.into()))
    );
    assert_eq!(
        c.try_is_operator(&1, &Address::generate(&e)).err(),
        Some(Ok(Error::UnknownCreator.into()))
    );
}

#[test]
fn handle_len_1_or_33_rejected() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    let bad = Some(Ok(Error::InvalidHandle.into()));
    assert_eq!(
        c.try_register(&a, &s(&e, "a"), &sp(9000, 500, 500)).err(),
        bad
    );
    assert_eq!(
        c.try_register(&a, &s(&e, ""), &sp(9000, 500, 500)).err(),
        bad
    );
    let h33 = "a".repeat(33);
    assert_eq!(
        c.try_register(&a, &s(&e, &h33), &sp(9000, 500, 500)).err(),
        bad
    );
    // boundaries 2 and 32 are accepted
    assert_eq!(c.register(&a, &s(&e, "ab"), &sp(9000, 500, 500)), 1);
    let b = Address::generate(&e);
    assert_eq!(
        c.register(&b, &s(&e, &"a".repeat(32)), &sp(9000, 500, 500)),
        2
    );
    assert_eq!(c.id_of_handle(&s(&e, &h33)), 0);
}

#[test]
fn duplicate_handle_rejected() {
    let (e, c) = setup();
    c.register(&Address::generate(&e), &s(&e, "alice"), &sp(9000, 500, 500));
    let r = c.try_register(&Address::generate(&e), &s(&e, "alice"), &sp(9000, 500, 500));
    assert_eq!(r.err(), Some(Ok(Error::HandleTaken.into())));
    // case-sensitive: different case is a different handle
    assert_eq!(
        c.register(&Address::generate(&e), &s(&e, "Alice"), &sp(9000, 500, 500)),
        2
    );
}

#[test]
fn owner_can_register_once() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    let r = c.try_register(&a, &s(&e, "alice2"), &sp(9000, 500, 500));
    assert_eq!(r.err(), Some(Ok(Error::AlreadyRegistered.into())));
}

#[test]
fn split_must_sum_10000() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    let bad = Some(Ok(Error::InvalidSplit.into()));
    assert_eq!(
        c.try_register(&a, &s(&e, "alice"), &sp(9000, 500, 499))
            .err(),
        bad
    );
    assert_eq!(
        c.try_register(&a, &s(&e, "alice"), &sp(9000, 500, 501))
            .err(),
        bad
    );
    assert_eq!(
        c.try_register(&a, &s(&e, "alice"), &sp(u32::MAX, 1, 1))
            .err(),
        bad
    );
}

#[test]
fn community_plus_treasury_below_200_rejected() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    let bad = Some(Ok(Error::InvalidSplit.into()));
    assert_eq!(
        c.try_register(&a, &s(&e, "alice"), &sp(9801, 100, 99))
            .err(),
        bad
    );
    assert_eq!(c.register(&a, &s(&e, "alice"), &sp(9800, 100, 100)), 1);
}

#[test]
fn queue_then_apply_before_delay_fails() {
    let (e, c) = setup();
    e.ledger().with_mut(|l| l.timestamp = 1_000);
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    assert_eq!(
        c.try_apply_split(&1).err(),
        Some(Ok(Error::NoPendingSplit.into()))
    );
    c.queue_split(&a, &1, &sp(8000, 1000, 1000));
    assert_eq!(
        c.pending_split_of(&1),
        (sp(8000, 1000, 1000), 1_000 + 86_400)
    );
    e.ledger().with_mut(|l| l.timestamp = 1_000 + 86_399);
    assert_eq!(
        c.try_apply_split(&1).err(),
        Some(Ok(Error::TooEarly.into()))
    );
    assert_eq!(c.split_of(&1), sp(9000, 500, 500));
}

#[test]
fn apply_after_86400_updates_split() {
    let (e, c) = setup();
    e.ledger().with_mut(|l| l.timestamp = 1_000);
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    c.queue_split(&a, &1, &sp(8000, 1000, 1000));
    e.ledger().with_mut(|l| l.timestamp = 1_000 + 86_400);
    c.apply_split(&1);
    assert_eq!(c.split_of(&1), sp(8000, 1000, 1000));
    assert_eq!(c.pending_split_of(&1).1, 0);
    // cannot be applied twice
    assert_eq!(
        c.try_apply_split(&1).err(),
        Some(Ok(Error::NoPendingSplit.into()))
    );
}

#[test]
fn queue_validates_split() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    assert_eq!(
        c.try_queue_split(&a, &1, &sp(9900, 50, 50)).err(),
        Some(Ok(Error::InvalidSplit.into()))
    );
}

#[test]
fn non_owner_cannot_queue() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    let other = Address::generate(&e);
    assert_eq!(
        c.try_queue_split(&other, &1, &sp(8000, 1000, 1000)).err(),
        Some(Ok(Error::NotCreator.into()))
    );
    assert_eq!(
        c.try_set_moderator(&other, &1, &other, &true).err(),
        Some(Ok(Error::NotCreator.into()))
    );
}

#[test]
fn owner_auth_is_required() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    e.set_auths(&[]);
    assert!(c.try_queue_split(&a, &1, &sp(8000, 1000, 1000)).is_err());
    assert!(c
        .try_register(&Address::generate(&e), &s(&e, "bob"), &sp(9000, 500, 500))
        .is_err());
}

#[test]
fn moderator_is_operator() {
    let (e, c) = setup();
    let (a, m) = (Address::generate(&e), Address::generate(&e));
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    assert!(c.is_operator(&1, &a));
    assert!(!c.is_operator(&1, &m));
    c.set_moderator(&a, &1, &m, &true);
    assert!(c.is_moderator(&1, &m));
    assert!(c.is_operator(&1, &m));
    c.set_moderator(&a, &1, &m, &false);
    assert!(!c.is_moderator(&1, &m));
    assert!(!c.is_operator(&1, &m));
}

#[test]
fn registered_entries_have_extended_ttl() {
    let (e, c) = setup();
    let a = Address::generate(&e);
    c.register(&a, &s(&e, "alice"), &sp(9000, 500, 500));
    e.as_contract(&c.address, || {
        let p = e.storage().persistent();
        assert_eq!(p.get_ttl(&DataKey::Creator(1)), ttl::EXTEND_TO);
        assert_eq!(p.get_ttl(&DataKey::Owner(a.clone())), ttl::EXTEND_TO);
        assert_eq!(p.get_ttl(&handle_key(&e, &s(&e, "alice"))), ttl::EXTEND_TO);
    });
}
