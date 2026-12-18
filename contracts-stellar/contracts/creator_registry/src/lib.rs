//! Creators register a handle and a revenue split. Splits always reserve a community share and
//! changes are timelocked. Port of `CreatorRegistry.sol`.
#![no_std]

use common::{
    ttl,
    types::{Split, BPS},
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, Address,
    Bytes, BytesN, Env, String,
};

#[cfg(test)]
mod test;

/// Treasury + community must be at least 2%.
pub const MIN_COMMUNITY_BPS: u32 = 200;
/// One day, in seconds.
pub const SPLIT_DELAY: u64 = 86_400;
pub const MIN_HANDLE_LEN: u32 = 2;
pub const MAX_HANDLE_LEN: u32 = 32;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    InvalidSplit = 10,
    HandleTaken = 11,
    InvalidHandle = 12,
    AlreadyRegistered = 13,
    NotCreator = 14,
    NoPendingSplit = 15,
    TooEarly = 16,
    UnknownCreator = 17,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Creator {
    pub owner: Address,
    pub handle: String,
    pub split: Split,
    pub pending_split: Split,
    /// 0 = none
    pub pending_at: u64,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Count,
    Creator(u64),
    /// sha256 of the raw handle bytes (case-sensitive).
    Handle(BytesN<32>),
    Owner(Address),
    Moderator(u64, Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatorRegistered {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub owner: Address,
    pub handle: String,
    pub creator_bps: u32,
    pub treasury_bps: u32,
    pub community_bps: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitChangeQueued {
    #[topic]
    pub creator_id: u64,
    pub creator_bps: u32,
    pub treasury_bps: u32,
    pub community_bps: u32,
    pub effective_at: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SplitChanged {
    #[topic]
    pub creator_id: u64,
    pub creator_bps: u32,
    pub treasury_bps: u32,
    pub community_bps: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModeratorSet {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub moderator: Address,
    pub enabled: bool,
}

fn validate(e: &Env, s: &Split) {
    // u32 sums cannot overflow for values that matter: reject any field above BPS first.
    if s.creator_bps > BPS || s.treasury_bps > BPS || s.community_bps > BPS {
        panic_with_error!(e, Error::InvalidSplit);
    }
    if s.creator_bps + s.treasury_bps + s.community_bps != BPS
        || s.treasury_bps + s.community_bps < MIN_COMMUNITY_BPS
    {
        panic_with_error!(e, Error::InvalidSplit);
    }
}

fn handle_key(e: &Env, handle: &String) -> DataKey {
    let len = handle.len() as usize;
    let mut buf = [0u8; MAX_HANDLE_LEN as usize];
    handle.copy_into_slice(&mut buf[..len]);
    let hash = e.crypto().sha256(&Bytes::from_slice(e, &buf[..len]));
    DataKey::Handle(hash.to_bytes())
}

fn load(e: &Env, id: u64) -> Option<Creator> {
    let key = DataKey::Creator(id);
    let c: Option<Creator> = e.storage().persistent().get(&key);
    if c.is_some() {
        ttl::bump_persistent(e, &key);
    }
    c
}

fn load_or_panic(e: &Env, id: u64) -> Creator {
    load(e, id).unwrap_or_else(|| panic_with_error!(e, Error::UnknownCreator))
}

fn save(e: &Env, id: u64, c: &Creator) {
    let key = DataKey::Creator(id);
    e.storage().persistent().set(&key, c);
    ttl::bump_persistent(e, &key);
}

fn set_index<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(e: &Env, key: &DataKey, v: &V) {
    e.storage().persistent().set(key, v);
    ttl::bump_persistent(e, key);
}

/// Requires auth of `owner` and that `owner` owns `creator_id`.
fn require_creator(e: &Env, owner: &Address, creator_id: u64) -> Creator {
    owner.require_auth();
    let c = load_or_panic(e, creator_id);
    if c.owner != *owner {
        panic_with_error!(e, Error::NotCreator);
    }
    c
}

#[contract]
pub struct CreatorRegistry;

#[contractimpl]
impl CreatorRegistry {
    pub fn register(e: Env, owner: Address, handle: String, split: Split) -> u64 {
        ttl::bump_instance(&e);
        owner.require_auth();
        if handle.len() < MIN_HANDLE_LEN || handle.len() > MAX_HANDLE_LEN {
            panic_with_error!(&e, Error::InvalidHandle);
        }
        let hkey = handle_key(&e, &handle);
        if e.storage().persistent().has(&hkey) {
            panic_with_error!(&e, Error::HandleTaken);
        }
        let okey = DataKey::Owner(owner.clone());
        if e.storage().persistent().has(&okey) {
            panic_with_error!(&e, Error::AlreadyRegistered);
        }
        validate(&e, &split);

        let id: u64 = e.storage().instance().get(&DataKey::Count).unwrap_or(0) + 1;
        e.storage().instance().set(&DataKey::Count, &id);
        let c = Creator {
            owner: owner.clone(),
            handle: handle.clone(),
            split,
            pending_split: Split {
                creator_bps: 0,
                treasury_bps: 0,
                community_bps: 0,
            },
            pending_at: 0,
        };
        save(&e, id, &c);
        set_index(&e, &hkey, &id);
        set_index(&e, &okey, &id);

        CreatorRegistered {
            creator_id: id,
            owner,
            handle,
            creator_bps: split.creator_bps,
            treasury_bps: split.treasury_bps,
            community_bps: split.community_bps,
        }
        .publish(&e);
        id
    }

    pub fn queue_split(e: Env, owner: Address, creator_id: u64, split: Split) {
        ttl::bump_instance(&e);
        let mut c = require_creator(&e, &owner, creator_id);
        validate(&e, &split);
        let effective_at = e.ledger().timestamp() + SPLIT_DELAY;
        c.pending_split = split;
        c.pending_at = effective_at;
        save(&e, creator_id, &c);
        SplitChangeQueued {
            creator_id,
            creator_bps: split.creator_bps,
            treasury_bps: split.treasury_bps,
            community_bps: split.community_bps,
            effective_at,
        }
        .publish(&e);
    }

    /// Permissionless: anyone may apply a queued split once its delay has elapsed.
    pub fn apply_split(e: Env, creator_id: u64) {
        ttl::bump_instance(&e);
        let mut c = match load(&e, creator_id) {
            Some(c) if c.pending_at != 0 => c,
            _ => panic_with_error!(&e, Error::NoPendingSplit),
        };
        if e.ledger().timestamp() < c.pending_at {
            panic_with_error!(&e, Error::TooEarly);
        }
        c.split = c.pending_split;
        c.pending_at = 0;
        save(&e, creator_id, &c);
        SplitChanged {
            creator_id,
            creator_bps: c.split.creator_bps,
            treasury_bps: c.split.treasury_bps,
            community_bps: c.split.community_bps,
        }
        .publish(&e);
    }

    pub fn set_moderator(
        e: Env,
        owner: Address,
        creator_id: u64,
        moderator: Address,
        enabled: bool,
    ) {
        ttl::bump_instance(&e);
        require_creator(&e, &owner, creator_id);
        let key = DataKey::Moderator(creator_id, moderator.clone());
        if enabled {
            set_index(&e, &key, &true);
        } else {
            e.storage().persistent().remove(&key);
        }
        ModeratorSet {
            creator_id,
            moderator,
            enabled,
        }
        .publish(&e);
    }

    // ---- views ----

    pub fn owner_of(e: Env, creator_id: u64) -> Address {
        ttl::bump_instance(&e);
        load_or_panic(&e, creator_id).owner
    }

    pub fn split_of(e: Env, creator_id: u64) -> Split {
        ttl::bump_instance(&e);
        load_or_panic(&e, creator_id).split
    }

    /// Empty string for an unknown id (as the Solidity view).
    pub fn handle_of(e: Env, creator_id: u64) -> String {
        ttl::bump_instance(&e);
        match load(&e, creator_id) {
            Some(c) => c.handle,
            None => String::from_str(&e, ""),
        }
    }

    /// `(split, effective_at)`; zeros for an unknown id or when nothing is queued.
    pub fn pending_split_of(e: Env, creator_id: u64) -> (Split, u64) {
        ttl::bump_instance(&e);
        match load(&e, creator_id) {
            Some(c) => (c.pending_split, c.pending_at),
            None => (
                Split {
                    creator_bps: 0,
                    treasury_bps: 0,
                    community_bps: 0,
                },
                0,
            ),
        }
    }

    /// 0 when the handle is not registered.
    pub fn id_of_handle(e: Env, handle: String) -> u64 {
        ttl::bump_instance(&e);
        if handle.len() > MAX_HANDLE_LEN {
            return 0;
        }
        let key = handle_key(&e, &handle);
        let id: Option<u64> = e.storage().persistent().get(&key);
        if id.is_some() {
            ttl::bump_persistent(&e, &key);
        }
        id.unwrap_or(0)
    }

    /// 0 when `owner` has not registered.
    pub fn id_of_owner(e: Env, owner: Address) -> u64 {
        ttl::bump_instance(&e);
        let key = DataKey::Owner(owner);
        let id: Option<u64> = e.storage().persistent().get(&key);
        if id.is_some() {
            ttl::bump_persistent(&e, &key);
        }
        id.unwrap_or(0)
    }

    pub fn is_moderator(e: Env, creator_id: u64, account: Address) -> bool {
        ttl::bump_instance(&e);
        let key = DataKey::Moderator(creator_id, account);
        let hit = e.storage().persistent().has(&key);
        if hit {
            ttl::bump_persistent(&e, &key);
        }
        hit
    }

    /// The creator or one of their moderators. Panics `UnknownCreator` for an unknown id.
    pub fn is_operator(e: Env, creator_id: u64, account: Address) -> bool {
        ttl::bump_instance(&e);
        let owner = load_or_panic(&e, creator_id).owner;
        account == owner || Self::is_moderator(e, creator_id, account)
    }

    pub fn creator_count(e: Env) -> u64 {
        ttl::bump_instance(&e);
        e.storage().instance().get(&DataKey::Count).unwrap_or(0)
    }
}
