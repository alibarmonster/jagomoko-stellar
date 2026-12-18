//! Every tip lands here and is split into creator / treasury / community buckets.
//! Port of the deposit, split and payout half of `SplitVault.sol` (USDC flows).
//! Task 4b adds XLM tips (Reflector price), Task 4c the treasury strategy.
#![no_std]

mod storage;
pub mod usdc;
pub mod xlm;

use common::{
    clients::{CharacterClient, OracleAsset, RegistryClient},
    roles, ttl,
    types::{Buckets, XpKind},
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, panic_with_error, token::TokenClient,
    Address, Env, String, Symbol,
};
use storage::DataKey;

#[cfg(test)]
mod prop;
#[cfg(test)]
mod test;

/// Smallest tip in USD (6 decimals).
pub const MIN_USD: i128 = 1_000_000;
/// Largest tip in USD (6 decimals).
pub const MAX_USD: i128 = 100_000_000;

/// Codes start at 10 to stay clear of `common::CommonError`.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    ZeroAmount = 10,
    NotCreator = 11,
    InsufficientBalance = 12,
    PriceUnavailable = 13,
    PriceStale = 14,
    BadPrice = 15,
    TipTooSmall = 16,
    TipTooLarge = 17,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Deposited {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub from: Address,
    pub asset: Address,
    pub amount: i128,
    pub usd_value: i128,
    pub creator_cut: i128,
    pub treasury_cut: i128,
    pub community_cut: i128,
    pub memo: String,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasuryFunded {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub from: Address,
    pub amount: i128,
    pub reason: String,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreatorWithdrawn {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub to: Address,
    pub asset: Address,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasurySpent {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub to: Address,
    pub asset: Address,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommunitySpent {
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub to: Address,
    pub amount: i128,
}

fn tspend(e: &Env) -> Symbol {
    Symbol::new(e, "TSPEND")
}

fn cspend(e: &Env) -> Symbol {
    Symbol::new(e, "CSPEND")
}

fn registry(e: &Env) -> RegistryClient<'_> {
    RegistryClient::new(e, &storage::get_addr(e, DataKey::Registry))
}

fn require_positive(e: &Env, amount: i128) {
    if amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
}

/// Shared tail of every tip: credits the split buckets of `asset`, grants XP for `usd_value`
/// (6 decimals) to `from` and emits `Deposited`. The tokens must already be in the vault.
#[allow(clippy::too_many_arguments)]
fn credit_tip(
    e: &Env,
    from: Address,
    creator_id: u64,
    asset: Address,
    amount: i128,
    usd_value: i128,
    split: &common::types::Split,
    memo: String,
) {
    let (creator_cut, treasury_cut, community_cut) =
        usdc::credit_split(e, creator_id, &asset, amount, split);
    let xp = usdc::xp_for(e, usd_value);
    if xp > 0 {
        CharacterClient::new(e, &storage::get_addr(e, DataKey::Character)).grant_xp(
            &e.current_contract_address(),
            &from,
            &xp,
            &XpKind::Tip,
        );
    }
    Deposited {
        creator_id,
        from,
        asset,
        amount,
        usd_value,
        creator_cut,
        treasury_cut,
        community_cut,
        memo,
    }
    .publish(e);
}

#[contract]
pub struct SplitVault;

#[contractimpl]
impl SplitVault {
    #[allow(clippy::too_many_arguments)]
    pub fn __constructor(
        e: Env,
        admin: Address,
        usdc: Address,
        xlm: Address,
        registry: Address,
        character: Address,
        oracle: Address,
        oracle_asset: OracleAsset,
    ) {
        roles::set_admin(&e, &admin);
        let s = e.storage().instance();
        s.set(&DataKey::Usdc, &usdc);
        s.set(&DataKey::Xlm, &xlm);
        s.set(&DataKey::Registry, &registry);
        s.set(&DataKey::Character, &character);
        s.set(&DataKey::Oracle, &oracle);
        s.set(&DataKey::OracleAsset, &oracle_asset);
        ttl::bump_instance(&e);
    }

    pub fn grant_role(e: Env, admin: Address, role: Symbol, who: Address) {
        ttl::bump_instance(&e);
        roles::grant(&e, &admin, role, &who);
    }

    /// Tips a creator in USDC: pulls `amount` from `from` (a contract `from` must have called
    /// `common::auth::authorize_transfer` first) and splits it. XP goes to `from`.
    pub fn deposit(e: Env, from: Address, creator_id: u64, amount: i128, memo: String) {
        ttl::bump_instance(&e);
        from.require_auth();
        require_positive(&e, amount);
        let split = registry(&e).split_of(&creator_id);
        let usdc = storage::get_addr(&e, DataKey::Usdc);
        TokenClient::new(&e, &usdc).transfer(&from, e.current_contract_address(), &amount);
        credit_tip(&e, from, creator_id, usdc, amount, amount, &split, memo);
    }

    /// Tips a creator in XLM (`amount` in stroops), priced in USD by the Reflector oracle.
    /// The USD value must be within `[MIN_USD, MAX_USD]`. XP is computed from the USD value.
    pub fn tip_xlm(e: Env, from: Address, creator_id: u64, amount: i128, memo: String) {
        ttl::bump_instance(&e);
        from.require_auth();
        let usd = xlm::usd_value(&e, amount);
        if usd < MIN_USD {
            panic_with_error!(&e, Error::TipTooSmall);
        }
        if usd > MAX_USD {
            panic_with_error!(&e, Error::TipTooLarge);
        }
        let split = registry(&e).split_of(&creator_id);
        let xlm = storage::get_addr(&e, DataKey::Xlm);
        TokenClient::new(&e, &xlm).transfer(&from, e.current_contract_address(), &amount);
        credit_tip(&e, from, creator_id, xlm, amount, usd, &split, memo);
    }

    /// USD value (6 decimals) of `amount` stroops at the current oracle price. Applies the price
    /// checks but not the min/max tip limits.
    pub fn quote_xlm(e: Env, amount: i128) -> i128 {
        ttl::bump_instance(&e);
        xlm::usd_value(&e, amount)
    }

    /// Sends the whole amount to the creator's community treasury (e.g. failed quest cut).
    /// No XP. The creator must exist.
    pub fn fund_treasury(e: Env, from: Address, creator_id: u64, amount: i128, reason: String) {
        ttl::bump_instance(&e);
        from.require_auth();
        require_positive(&e, amount);
        registry(&e).owner_of(&creator_id); // existence check, panics UnknownCreator
        let usdc = storage::get_addr(&e, DataKey::Usdc);
        TokenClient::new(&e, &usdc).transfer(&from, e.current_contract_address(), &amount);
        usdc::credit_treasury(&e, creator_id, &usdc, amount);
        TreasuryFunded {
            creator_id,
            from,
            amount,
            reason,
        }
        .publish(&e);
    }

    /// Pays the whole creator bucket of `asset` to `to`. Only the creator's owner.
    pub fn withdraw_creator(
        e: Env,
        owner: Address,
        creator_id: u64,
        asset: Address,
        to: Address,
    ) -> i128 {
        ttl::bump_instance(&e);
        owner.require_auth();
        if registry(&e).owner_of(&creator_id) != owner {
            panic_with_error!(&e, Error::NotCreator);
        }
        let mut b = storage::buckets(&e, creator_id, &asset);
        let amount = b.creator;
        require_positive(&e, amount);
        b.creator = 0;
        storage::save(&e, creator_id, &asset, &b);
        TokenClient::new(&e, &asset).transfer(&e.current_contract_address(), &to, &amount);
        CreatorWithdrawn {
            creator_id,
            to,
            asset,
            amount,
        }
        .publish(&e);
        amount
    }

    /// Pays `amount` out of the liquid treasury bucket. Role `TSPEND`.
    pub fn spend_treasury(
        e: Env,
        caller: Address,
        creator_id: u64,
        asset: Address,
        to: Address,
        amount: i128,
    ) {
        ttl::bump_instance(&e);
        roles::require_role(&e, tspend(&e), &caller);
        require_positive(&e, amount);
        let mut b = storage::buckets(&e, creator_id, &asset);
        // Task 4c seam: when `b.treasury < amount`, pull the shortfall out of the strategy
        // here (divest into the liquid bucket) before this check.
        if b.treasury < amount {
            panic_with_error!(&e, Error::InsufficientBalance);
        }
        b.treasury -= amount;
        storage::save(&e, creator_id, &asset, &b);
        TokenClient::new(&e, &asset).transfer(&e.current_contract_address(), &to, &amount);
        TreasurySpent {
            creator_id,
            to,
            asset,
            amount,
        }
        .publish(&e);
    }

    /// Pays up to `amount` of USDC from the community pool; returns what was actually paid.
    /// Role `CSPEND`.
    pub fn spend_community(
        e: Env,
        caller: Address,
        creator_id: u64,
        to: Address,
        amount: i128,
    ) -> i128 {
        ttl::bump_instance(&e);
        roles::require_role(&e, cspend(&e), &caller);
        let usdc = storage::get_addr(&e, DataKey::Usdc);
        let mut b = storage::buckets(&e, creator_id, &usdc);
        let paid = amount.min(b.community);
        if paid <= 0 {
            return 0;
        }
        b.community -= paid;
        storage::save(&e, creator_id, &usdc, &b);
        TokenClient::new(&e, &usdc).transfer(&e.current_contract_address(), &to, &paid);
        CommunitySpent {
            creator_id,
            to,
            amount: paid,
        }
        .publish(&e);
        paid
    }

    pub fn buckets(e: Env, creator_id: u64, asset: Address) -> Buckets {
        ttl::bump_instance(&e);
        storage::buckets(&e, creator_id, &asset)
    }

    pub fn min_usd(e: Env) -> i128 {
        ttl::bump_instance(&e);
        MIN_USD
    }

    pub fn max_usd(e: Env) -> i128 {
        ttl::bump_instance(&e);
        MAX_USD
    }
}
