//! One admin plus a `(role, address)` flag map. Role entries live in persistent storage.
use crate::{ttl, CommonError};
use soroban_sdk::{contracttype, panic_with_error, Address, Env, Symbol};

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Role(Symbol, Address),
}

pub fn set_admin(e: &Env, admin: &Address) {
    e.storage().instance().set(&DataKey::Admin, admin);
}

/// Panics (host error) if no admin was set.
pub fn admin(e: &Env) -> Address {
    e.storage().instance().get(&DataKey::Admin).unwrap()
}

/// `admin_addr.require_auth()`, then panics with `NotAuthorized` unless it is the admin.
pub fn require_admin(e: &Env, admin_addr: &Address) {
    admin_addr.require_auth();
    if *admin_addr != admin(e) {
        panic_with_error!(e, CommonError::NotAuthorized);
    }
}

pub fn grant(e: &Env, admin_addr: &Address, role: Symbol, who: &Address) {
    require_admin(e, admin_addr);
    grant_unchecked(e, role, who);
}

/// Grants without any auth check. Only for constructors (initial roles).
pub fn grant_unchecked(e: &Env, role: Symbol, who: &Address) {
    let key = DataKey::Role(role, who.clone());
    e.storage().persistent().set(&key, &true);
    ttl::bump_persistent(e, &key);
}

pub fn revoke(e: &Env, admin_addr: &Address, role: Symbol, who: &Address) {
    require_admin(e, admin_addr);
    e.storage()
        .persistent()
        .remove(&DataKey::Role(role, who.clone()));
}

/// Extends the role entry's TTL on a hit so an in-use grant never expires.
pub fn has(e: &Env, role: Symbol, who: &Address) -> bool {
    let key = DataKey::Role(role, who.clone());
    let hit: bool = e.storage().persistent().get(&key).unwrap_or(false);
    if hit {
        ttl::bump_persistent(e, &key);
    }
    hit
}

/// `who.require_auth()`, then panics with `NotAuthorized` unless `who` holds `role`.
pub fn require_role(e: &Env, role: Symbol, who: &Address) {
    who.require_auth();
    if !has(e, role, who) {
        panic_with_error!(e, CommonError::NotAuthorized);
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{
        contract, symbol_short,
        testutils::{storage::Persistent, Address as _, Ledger},
    };

    #[contract]
    struct Dummy;

    #[test]
    fn has_extends_role_ttl() {
        let e = Env::default();
        e.mock_all_auths();
        let id = e.register(Dummy, ());
        let admin = Address::generate(&e);
        let who = Address::generate(&e);
        let role = symbol_short!("minter");
        e.as_contract(&id, || {
            set_admin(&e, &admin);
            grant(&e, &admin, role.clone(), &who);
        });
        e.ledger().with_mut(|l| l.sequence_number += 500_000);
        e.as_contract(&id, || {
            let key = DataKey::Role(role.clone(), who.clone());
            assert_eq!(
                e.storage().persistent().get_ttl(&key),
                ttl::EXTEND_TO - 500_000
            );
            assert!(has(&e, role.clone(), &who));
            assert_eq!(e.storage().persistent().get_ttl(&key), ttl::EXTEND_TO);
            // a miss must not panic
            assert!(!has(&e, role, &admin));
        });
    }
}
