//! Mock USDC: SEP-41 token with 6 decimals. The admin and any granted minter can mint.
#![no_std]

use common::{roles, ttl};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    symbol_short, token::TokenInterface, Address, Env, MuxedAddress, String, Symbol,
};

#[cfg(test)]
mod test;

const MINTER: Symbol = symbol_short!("minter");

/// Codes start at 10 to stay clear of `common::CommonError` (1, 2).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    ZeroAmount = 10,
    InsufficientBalance = 11,
    InsufficientAllowance = 12,
    InvalidExpiration = 13,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Balance(Address),
    Allowance(Address, Address),
}

#[contracttype]
#[derive(Clone)]
struct AllowanceValue {
    amount: i128,
    live_until_ledger: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Transfer {
    #[topic]
    pub from: Address,
    #[topic]
    pub to: Address,
    pub amount: i128,
    pub to_muxed_id: Option<u64>,
}

#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mint {
    #[topic]
    pub to: Address,
    pub amount: i128,
}

#[contractevent(data_format = "single-value")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Burn {
    #[topic]
    pub from: Address,
    pub amount: i128,
}

#[contractevent(data_format = "vec")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Approve {
    #[topic]
    pub from: Address,
    #[topic]
    pub spender: Address,
    pub amount: i128,
    pub live_until_ledger: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MinterSet {
    #[topic]
    pub minter: Address,
    pub allowed: bool,
}

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

fn read_balance(e: &Env, who: &Address) -> i128 {
    e.storage()
        .persistent()
        .get(&DataKey::Balance(who.clone()))
        .unwrap_or(0)
}

fn write_balance(e: &Env, who: &Address, amount: i128) {
    let key = DataKey::Balance(who.clone());
    e.storage().persistent().set(&key, &amount);
    ttl::bump_persistent(e, &key);
}

fn spend_balance(e: &Env, who: &Address, amount: i128) {
    let bal = read_balance(e, who);
    if bal < amount {
        panic_with_error!(e, Error::InsufficientBalance);
    }
    write_balance(e, who, bal - amount);
}

fn receive_balance(e: &Env, who: &Address, amount: i128) {
    write_balance(e, who, read_balance(e, who) + amount);
}

fn read_allowance(e: &Env, from: &Address, spender: &Address) -> i128 {
    let v: Option<AllowanceValue> = e
        .storage()
        .temporary()
        .get(&DataKey::Allowance(from.clone(), spender.clone()));
    match v {
        Some(v) if v.live_until_ledger >= e.ledger().sequence() => v.amount,
        _ => 0,
    }
}

fn write_allowance(e: &Env, from: &Address, spender: &Address, amount: i128, live_until: u32) {
    let key = DataKey::Allowance(from.clone(), spender.clone());
    e.storage().temporary().set(
        &key,
        &AllowanceValue {
            amount,
            live_until_ledger: live_until,
        },
    );
    if amount > 0 {
        let live_for = live_until - e.ledger().sequence();
        e.storage().temporary().extend_ttl(&key, live_for, live_for);
    }
}

fn spend_allowance(e: &Env, from: &Address, spender: &Address, amount: i128) {
    let cur = read_allowance(e, from, spender);
    if cur < amount {
        panic_with_error!(e, Error::InsufficientAllowance);
    }
    if amount > 0 {
        let until = e
            .storage()
            .temporary()
            .get::<_, AllowanceValue>(&DataKey::Allowance(from.clone(), spender.clone()))
            .unwrap()
            .live_until_ledger;
        write_allowance(e, from, spender, cur - amount, until);
    }
}

#[contract]
pub struct MockUsdc;

#[contractimpl]
impl MockUsdc {
    pub fn __constructor(e: Env, admin: Address) {
        ttl::bump_instance(&e);
        roles::set_admin(&e, &admin);
    }

    /// Mints `amount` to `to`. `minter` must be the admin or a granted minter.
    pub fn mint(e: Env, minter: Address, to: Address, amount: i128) {
        ttl::bump_instance(&e);
        minter.require_auth();
        if minter != roles::admin(&e) && !roles::has(&e, MINTER, &minter) {
            panic_with_error!(&e, common::CommonError::NotAuthorized);
        }
        require_positive(&e, amount);
        receive_balance(&e, &to, amount);
        Mint { to, amount }.publish(&e);
    }

    pub fn set_minter(e: Env, admin: Address, minter: Address, allowed: bool) {
        ttl::bump_instance(&e);
        if allowed {
            roles::grant(&e, &admin, MINTER, &minter);
        } else {
            roles::revoke(&e, &admin, MINTER, &minter);
        }
        MinterSet { minter, allowed }.publish(&e);
    }

    pub fn is_minter(e: Env, who: Address) -> bool {
        ttl::bump_instance(&e);
        roles::has(&e, MINTER, &who)
    }

    pub fn admin(e: Env) -> Address {
        ttl::bump_instance(&e);
        roles::admin(&e)
    }
}

#[contractimpl]
impl TokenInterface for MockUsdc {
    fn allowance(e: Env, from: Address, spender: Address) -> i128 {
        ttl::bump_instance(&e);
        read_allowance(&e, &from, &spender)
    }

    fn approve(e: Env, from: Address, spender: Address, amount: i128, live_until_ledger: u32) {
        ttl::bump_instance(&e);
        from.require_auth();
        if amount < 0 {
            panic_with_error!(&e, Error::ZeroAmount);
        }
        if amount > 0 && live_until_ledger < e.ledger().sequence() {
            panic_with_error!(&e, Error::InvalidExpiration);
        }
        write_allowance(&e, &from, &spender, amount, live_until_ledger);
        Approve {
            from,
            spender,
            amount,
            live_until_ledger,
        }
        .publish(&e);
    }

    fn balance(e: Env, id: Address) -> i128 {
        ttl::bump_instance(&e);
        read_balance(&e, &id)
    }

    fn transfer(e: Env, from: Address, to: MuxedAddress, amount: i128) {
        ttl::bump_instance(&e);
        from.require_auth();
        require_positive(&e, amount);
        let to_addr = to.address();
        spend_balance(&e, &from, amount);
        receive_balance(&e, &to_addr, amount);
        Transfer {
            from,
            to: to_addr,
            amount,
            to_muxed_id: to.id(),
        }
        .publish(&e);
    }

    fn transfer_from(e: Env, spender: Address, from: Address, to: Address, amount: i128) {
        ttl::bump_instance(&e);
        spender.require_auth();
        require_positive(&e, amount);
        spend_allowance(&e, &from, &spender, amount);
        spend_balance(&e, &from, amount);
        receive_balance(&e, &to, amount);
        Transfer {
            from,
            to,
            amount,
            to_muxed_id: None,
        }
        .publish(&e);
    }

    fn burn(e: Env, from: Address, amount: i128) {
        ttl::bump_instance(&e);
        from.require_auth();
        require_positive(&e, amount);
        spend_balance(&e, &from, amount);
        Burn { from, amount }.publish(&e);
    }

    fn burn_from(e: Env, spender: Address, from: Address, amount: i128) {
        ttl::bump_instance(&e);
        spender.require_auth();
        require_positive(&e, amount);
        spend_allowance(&e, &from, &spender, amount);
        spend_balance(&e, &from, amount);
        Burn { from, amount }.publish(&e);
    }

    fn decimals(e: Env) -> u32 {
        ttl::bump_instance(&e);
        6
    }

    fn name(e: Env) -> String {
        ttl::bump_instance(&e);
        String::from_str(&e, "Mock USDC")
    }

    fn symbol(e: Env) -> String {
        ttl::bump_instance(&e);
        String::from_str(&e, "mUSDC")
    }
}
