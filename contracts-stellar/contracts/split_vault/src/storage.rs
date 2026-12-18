//! Storage layout. Balances are keyed by `(creator_id, asset)` so XLM (Task 4b) and any later
//! asset reuse the same buckets.
use common::{ttl, types::Buckets};
use soroban_sdk::{contracttype, Address, Env};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    Usdc,
    Xlm,
    Registry,
    Character,
    Oracle,
    OracleAsset,
    Bal(u64, Address),
    /// `Option<Address>`: the strategy every treasury allocation goes into (instance)
    Strategy,
    /// strategy shares held for all treasuries together (instance)
    TotalShares,
    /// strategy shares held for one creator's treasury (persistent)
    TShares(u64),
    /// share of the treasury the community wants invested, bps (persistent)
    Target(u64),
}

pub fn get_addr(e: &Env, key: DataKey) -> Address {
    e.storage().instance().get(&key).unwrap()
}

pub const ZERO: Buckets = Buckets {
    creator: 0,
    treasury: 0,
    community: 0,
};

pub fn buckets(e: &Env, creator_id: u64, asset: &Address) -> Buckets {
    let key = DataKey::Bal(creator_id, asset.clone());
    match e.storage().persistent().get::<_, Buckets>(&key) {
        Some(b) => {
            ttl::bump_persistent(e, &key);
            b
        }
        None => ZERO,
    }
}

pub fn save(e: &Env, creator_id: u64, asset: &Address, b: &Buckets) {
    let key = DataKey::Bal(creator_id, asset.clone());
    e.storage().persistent().set(&key, b);
    ttl::bump_persistent(e, &key);
}
