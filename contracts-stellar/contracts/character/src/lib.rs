//! Soulbound viewer character: one profile per address, XP earned only through game actions.
//! There is no transfer entrypoint at all. Port of `Character.sol`.
#![no_std]

use common::{
    math::isqrt_u64,
    roles, ttl,
    types::{Role, XpKind, BPS},
    CommonError,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, Address,
    Env, String, Symbol,
};

#[cfg(test)]
mod test;

/// +50% XP when the kind matches the role.
pub const SPECIALTY_BONUS_BPS: u32 = 15_000;
/// Level L requires `XP_PER_LEVEL_UNIT * (L-1)^2` xp.
pub const XP_PER_LEVEL_UNIT: u64 = 100;
pub const MAX_NAME_LEN: u32 = 24;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AlreadyHasCharacter = 10,
    InvalidName = 11,
    NoCharacter = 12,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Profile {
    pub role: Role,
    pub name: String,
    pub xp: u64,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextId,
    Profile(u64),
    CharacterOf(Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharacterMinted {
    #[topic]
    pub player: Address,
    #[topic]
    pub token_id: u64,
    pub role: u32,
    pub name: String,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XPChanged {
    #[topic]
    pub player: Address,
    #[topic]
    pub token_id: u64,
    pub new_xp: u64,
    /// Positive on grant, negative on slash.
    pub delta: i64,
    pub kind: u32,
}

fn xp_granter(e: &Env) -> Symbol {
    Symbol::new(e, "XP_GRANTER")
}

fn id_of(e: &Env, player: &Address) -> u64 {
    let key = DataKey::CharacterOf(player.clone());
    let id: Option<u64> = e.storage().persistent().get(&key);
    match id {
        Some(id) => {
            ttl::bump_persistent(e, &key);
            id
        }
        None => 0,
    }
}

fn load(e: &Env, id: u64) -> Profile {
    let key = DataKey::Profile(id);
    let p: Profile = e.storage().persistent().get(&key).unwrap();
    ttl::bump_persistent(e, &key);
    p
}

fn save(e: &Env, id: u64, p: &Profile) {
    let key = DataKey::Profile(id);
    e.storage().persistent().set(&key, p);
    ttl::bump_persistent(e, &key);
}

fn profile_or_panic(e: &Env, player: &Address) -> Profile {
    match id_of(e, player) {
        0 => panic_with_error!(e, Error::NoCharacter),
        id => load(e, id),
    }
}

fn is_specialty(role: Role, kind: XpKind) -> bool {
    matches!(
        (role, kind),
        (Role::Knight, XpKind::Back)
            | (Role::Seer, XpKind::Predict)
            | (Role::Judge, XpKind::Jury)
            | (Role::Bard, XpKind::Clip)
    )
}

fn level_for(xp: u64) -> u64 {
    isqrt_u64(xp / XP_PER_LEVEL_UNIT) + 1
}

#[contract]
pub struct Character;

#[contractimpl]
impl Character {
    pub fn __constructor(e: Env, admin: Address) {
        roles::set_admin(&e, &admin);
        e.storage().instance().set(&DataKey::NextId, &1u64);
        ttl::bump_instance(&e);
    }

    /// Mints the caller's one soulbound character. `name` must be 1..=24 bytes.
    pub fn mint(e: Env, player: Address, role: Role, name: String) -> u64 {
        ttl::bump_instance(&e);
        player.require_auth();
        if id_of(&e, &player) != 0 {
            panic_with_error!(&e, Error::AlreadyHasCharacter);
        }
        let len = name.len();
        if len == 0 || len > MAX_NAME_LEN {
            panic_with_error!(&e, Error::InvalidName);
        }
        let id: u64 = e.storage().instance().get(&DataKey::NextId).unwrap();
        e.storage().instance().set(&DataKey::NextId, &(id + 1));
        let key = DataKey::CharacterOf(player.clone());
        e.storage().persistent().set(&key, &id);
        ttl::bump_persistent(&e, &key);
        save(
            &e,
            id,
            &Profile {
                role,
                name: name.clone(),
                xp: 0,
            },
        );
        CharacterMinted {
            player,
            token_id: id,
            role: role as u32,
            name,
        }
        .publish(&e);
        id
    }

    /// Grants XP (with the specialty bonus). Returns the XP granted; 0 and no state change when
    /// `player` has no character or `amount` is 0, so game actions never fail for that reason.
    pub fn grant_xp(e: Env, caller: Address, player: Address, amount: u64, kind: XpKind) -> u64 {
        ttl::bump_instance(&e);
        roles::require_role(&e, xp_granter(&e), &caller);
        let id = id_of(&e, &player);
        if id == 0 || amount == 0 {
            return 0;
        }
        let mut p = load(&e, id);
        let granted: u64 = if is_specialty(p.role, kind) {
            let g = (amount as u128) * (SPECIALTY_BONUS_BPS as u128) / (BPS as u128);
            u64::try_from(g).unwrap_or_else(|_| panic_with_error!(&e, CommonError::Overflow))
        } else {
            amount
        };
        let delta =
            i64::try_from(granted).unwrap_or_else(|_| panic_with_error!(&e, CommonError::Overflow));
        p.xp =
            p.xp.checked_add(granted)
                .unwrap_or_else(|| panic_with_error!(&e, CommonError::Overflow));
        save(&e, id, &p);
        XPChanged {
            player,
            token_id: id,
            new_xp: p.xp,
            delta,
            kind: kind as u32,
        }
        .publish(&e);
        granted
    }

    /// Removes up to `amount` XP (never below 0). No-op without a character or for 0.
    pub fn slash_xp(e: Env, caller: Address, player: Address, amount: u64, kind: XpKind) {
        ttl::bump_instance(&e);
        roles::require_role(&e, xp_granter(&e), &caller);
        let id = id_of(&e, &player);
        if id == 0 || amount == 0 {
            return;
        }
        let mut p = load(&e, id);
        let cut = amount.min(p.xp);
        p.xp -= cut;
        save(&e, id, &p);
        XPChanged {
            player,
            token_id: id,
            new_xp: p.xp,
            delta: -(cut.min(i64::MAX as u64) as i64),
            kind: kind as u32,
        }
        .publish(&e);
    }

    pub fn grant_role(e: Env, admin: Address, role: Symbol, who: Address) {
        ttl::bump_instance(&e);
        roles::grant(&e, &admin, role, &who);
    }

    // ---- views ----

    /// Panics with `NoCharacter` when `player` has none.
    pub fn profile_of(e: Env, player: Address) -> Profile {
        ttl::bump_instance(&e);
        profile_or_panic(&e, &player)
    }

    /// 0 for an address without a character.
    pub fn xp_of(e: Env, player: Address) -> u64 {
        ttl::bump_instance(&e);
        match id_of(&e, &player) {
            0 => 0,
            id => load(&e, id).xp,
        }
    }

    /// Panics with `NoCharacter` when `player` has none.
    pub fn role_of(e: Env, player: Address) -> Role {
        ttl::bump_instance(&e);
        profile_or_panic(&e, &player).role
    }

    pub fn has_character(e: Env, player: Address) -> bool {
        ttl::bump_instance(&e);
        id_of(&e, &player) != 0
    }

    /// 1 for an address without a character.
    pub fn level_of(e: Env, player: Address) -> u64 {
        level_for(Self::xp_of(e, player))
    }

    pub fn level_for_xp(e: Env, xp: u64) -> u64 {
        ttl::bump_instance(&e);
        level_for(xp)
    }

    /// `isqrt(xp)`; 0 for an address without a character.
    pub fn voting_weight(e: Env, player: Address) -> u64 {
        isqrt_u64(Self::xp_of(e, player))
    }

    /// 0 when none.
    pub fn character_of(e: Env, player: Address) -> u64 {
        ttl::bump_instance(&e);
        id_of(&e, &player)
    }
}
