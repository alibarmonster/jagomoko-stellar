//! TTL helpers. Persistent writes call [`bump_persistent`], every public entrypoint calls
//! [`bump_instance`]. Both extend to ~30 days once the remaining life drops below ~7 days.
use soroban_sdk::{Env, IntoVal, TryFromVal, Val};

/// Extend target: 518_400 ledgers (~30 days at 5s).
pub const EXTEND_TO: u32 = 518_400;
/// Only extend when fewer than this many ledgers remain (~7 days).
pub const THRESHOLD: u32 = 120_960;

pub fn bump_instance(e: &Env) {
    e.storage().instance().extend_ttl(THRESHOLD, EXTEND_TO);
}

/// `key` must exist in persistent storage of the current contract.
pub fn bump_persistent<K: IntoVal<Env, Val>>(e: &Env, key: &K) {
    e.storage()
        .persistent()
        .extend_ttl(key, THRESHOLD, EXTEND_TO);
}

/// Reads a persistent entry of the current contract, extending its TTL on a hit.
pub fn read_persistent<K, V>(e: &Env, key: &K) -> Option<V>
where
    K: IntoVal<Env, Val>,
    V: TryFromVal<Env, Val>,
{
    let v: Option<V> = e.storage().persistent().get(key);
    if v.is_some() {
        bump_persistent(e, key);
    }
    v
}

/// Writes a persistent entry of the current contract and extends its TTL.
pub fn write_persistent<K, V>(e: &Env, key: &K, v: &V)
where
    K: IntoVal<Env, Val>,
    V: IntoVal<Env, Val>,
{
    e.storage().persistent().set(key, v);
    bump_persistent(e, key);
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{
        contract, symbol_short,
        testutils::{storage::Persistent, Ledger},
        Env,
    };

    #[contract]
    struct Dummy;

    #[test]
    fn read_write_persistent_bump_ttl() {
        let env = Env::default();
        let id = env.register(Dummy, ());
        let key = symbol_short!("K");
        env.as_contract(&id, || {
            assert_eq!(read_persistent::<_, u32>(&env, &key), None);
            write_persistent(&env, &key, &7u32);
            assert_eq!(env.storage().persistent().get_ttl(&key), EXTEND_TO);
        });
        env.ledger().with_mut(|l| l.sequence_number += 500_000);
        env.as_contract(&id, || {
            assert_eq!(read_persistent::<_, u32>(&env, &key), Some(7));
            assert_eq!(env.storage().persistent().get_ttl(&key), EXTEND_TO);
        });
    }

    #[test]
    fn persistent_entry_survives_after_bump() {
        let env = Env::default();
        let id = env.register(Dummy, ());
        let key = symbol_short!("K");
        env.as_contract(&id, || {
            env.storage().persistent().set(&key, &42u32);
            bump_persistent(&env, &key);
            // The SDK auto-restores archived entries in tests, so reading back is not proof by
            // itself; pin the TTL that the bump produced as well.
            assert_eq!(env.storage().persistent().get_ttl(&key), EXTEND_TO);
        });
        env.ledger().with_mut(|l| l.sequence_number += 500_000);
        env.as_contract(&id, || {
            assert_eq!(env.storage().persistent().get::<_, u32>(&key), Some(42));
            assert_eq!(
                env.storage().persistent().get_ttl(&key),
                EXTEND_TO - 500_000
            );
        });
    }
}
