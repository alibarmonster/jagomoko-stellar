//! Every tip lands here and is split into creator / treasury / community buckets.
//! Port of the deposit, split and payout half of `SplitVault.sol` (USDC flows).
//! Task 4b adds XLM tips (Reflector price), Task 4c the treasury strategy (`strategy.rs`).
#![no_std]

mod storage;
pub mod strategy;
pub mod usdc;
pub mod xlm;

use common::{
    clients::{CharacterClient, OracleAsset, RegistryClient, Vault4626Client},
    math::mul_div_floor_or_err,
    roles, ttl,
    types::{Buckets, XpKind, BPS},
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
    InvalidTarget = 18,
    NoStrategy = 19,
    StrategyInUse = 20,
    WrongAsset = 21,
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

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StrategySet {
    #[topic]
    pub strategy: Option<Address>,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasuryTargetSet {
    #[topic]
    pub creator_id: u64,
    pub bps: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasuryInvested {
    #[topic]
    pub creator_id: u64,
    pub assets: i128,
    pub shares: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TreasuryDivested {
    #[topic]
    pub creator_id: u64,
    pub assets: i128,
    pub shares: i128,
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

    /// Pays `amount` out of the treasury bucket of `asset`. Role `TSPEND`. For USDC a shortfall
    /// in the liquid part is divested from the strategy first.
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
        // A USDC spend larger than the liquid part pulls the shortfall out of the strategy
        // first, so an approved spend is never stranded.
        if b.treasury < amount && asset == storage::get_addr(&e, DataKey::Usdc) {
            if strategy::shares(&e, creator_id) == 0 {
                panic_with_error!(&e, Error::InsufficientBalance);
            }
            strategy::divest_assets(&e, creator_id, amount - b.treasury);
            b = storage::buckets(&e, creator_id, &asset);
        }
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

    // ---- treasury yield ----

    /// Admin picks the one strategy every treasury uses (`None` clears it). It can only change
    /// while nothing is invested (`StrategyInUse`) and must be over USDC (`WrongAsset`).
    pub fn set_strategy(e: Env, admin: Address, strategy: Option<Address>) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        if strategy::total_shares(&e) != 0 {
            panic_with_error!(&e, Error::StrategyInUse);
        }
        if let Some(s) = &strategy {
            if Vault4626Client::new(&e, s).asset() != storage::get_addr(&e, DataKey::Usdc) {
                panic_with_error!(&e, Error::WrongAsset);
            }
        }
        strategy::set_strategy(&e, &strategy);
        StrategySet { strategy }.publish(&e);
    }

    /// Role `TSPEND`. How much of the USDC treasury should be invested, at most
    /// `MAX_INVEST_BPS`; non-zero needs a strategy. Takes effect on `rebalance`.
    pub fn set_treasury_target(e: Env, caller: Address, creator_id: u64, bps: u32) {
        ttl::bump_instance(&e);
        roles::require_role(&e, tspend(&e), &caller);
        if bps > strategy::MAX_INVEST_BPS {
            panic_with_error!(&e, Error::InvalidTarget);
        }
        if bps != 0 && strategy::strategy(&e).is_none() {
            panic_with_error!(&e, Error::NoStrategy);
        }
        registry(&e).owner_of(&creator_id); // existence check, panics UnknownCreator
        strategy::set_target_bps(&e, creator_id, bps);
        TreasuryTargetSet { creator_id, bps }.publish(&e);
    }

    /// Moves the USDC treasury toward its target allocation. Anyone can call it. Drift under
    /// `MIN_REBALANCE_BPS` of the treasury is ignored, except that a target of zero always
    /// exits fully. Returns whether anything moved.
    pub fn rebalance(e: Env, creator_id: u64) -> bool {
        ttl::bump_instance(&e);
        strategy::require_strategy(&e);
        let usdc = storage::get_addr(&e, DataKey::Usdc);
        let invested = strategy::invested_value(&e, creator_id);
        let total = storage::buckets(&e, creator_id, &usdc).treasury + invested;
        let bps = strategy::target_bps(&e, creator_id);
        let target = mul_div_floor_or_err(&e, total, bps as i128, BPS as i128);
        let min_move =
            mul_div_floor_or_err(&e, total, strategy::MIN_REBALANCE_BPS as i128, BPS as i128);
        if target > invested {
            let delta = target - invested;
            if delta < min_move {
                return false;
            }
            strategy::invest(&e, creator_id, delta);
            return true;
        }
        if invested > target {
            if bps == 0 {
                strategy::divest_shares(&e, creator_id, strategy::shares(&e, creator_id));
                return true;
            }
            let excess = invested - target;
            if excess < min_move {
                return false;
            }
            strategy::divest_assets(&e, creator_id, excess);
            return true;
        }
        false
    }

    /// Admin only. Safety valve: pulls a treasury fully out of the strategy and sets its
    /// target to 0.
    pub fn exit_strategy(e: Env, admin: Address, creator_id: u64) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        strategy::set_target_bps(&e, creator_id, 0);
        TreasuryTargetSet { creator_id, bps: 0 }.publish(&e);
        strategy::divest_shares(&e, creator_id, strategy::shares(&e, creator_id));
    }

    /// What the invested part of a creator's USDC treasury would pay out right now.
    pub fn invested_value(e: Env, creator_id: u64) -> i128 {
        ttl::bump_instance(&e);
        strategy::invested_value(&e, creator_id)
    }

    /// Liquid + invested for USDC, liquid only for any other asset. This is the number the
    /// community actually has.
    pub fn treasury_total(e: Env, creator_id: u64, asset: Address) -> i128 {
        ttl::bump_instance(&e);
        let liquid = storage::buckets(&e, creator_id, &asset).treasury;
        if asset == storage::get_addr(&e, DataKey::Usdc) {
            liquid + strategy::invested_value(&e, creator_id)
        } else {
            liquid
        }
    }

    pub fn treasury_target_bps(e: Env, creator_id: u64) -> u32 {
        ttl::bump_instance(&e);
        strategy::target_bps(&e, creator_id)
    }

    pub fn strategy(e: Env) -> Option<Address> {
        ttl::bump_instance(&e);
        strategy::strategy(&e)
    }

    /// The USDC token this vault splits and invests.
    pub fn usdc(e: Env) -> Address {
        ttl::bump_instance(&e);
        storage::get_addr(&e, DataKey::Usdc)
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
