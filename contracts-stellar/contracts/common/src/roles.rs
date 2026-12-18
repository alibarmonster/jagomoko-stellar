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

fn require_admin(e: &Env, admin_addr: &Address) {
    admin_addr.require_auth();
    if *admin_addr != admin(e) {
        panic_with_error!(e, CommonError::NotAuthorized);
    }
}

pub fn grant(e: &Env, admin_addr: &Address, role: Symbol, who: &Address) {
    require_admin(e, admin_addr);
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

pub fn has(e: &Env, role: Symbol, who: &Address) -> bool {
    e.storage()
        .persistent()
        .get(&DataKey::Role(role, who.clone()))
        .unwrap_or(false)
}

/// `who.require_auth()`, then panics with `NotAuthorized` unless `who` holds `role`.
pub fn require_role(e: &Env, role: Symbol, who: &Address) {
    who.require_auth();
    if !has(e, role, who) {
        panic_with_error!(e, CommonError::NotAuthorized);
    }
}
