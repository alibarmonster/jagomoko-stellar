//! Viewer-vs-viewer prediction battles ("does the streamer win this match?"). Port of
//! `PredictionBattle.sol`. Peer-to-peer pools with no house: winners split the losing pool pro
//! rata after a 2% cut to the creator's treasury. The creator and their moderators can never take
//! a side. Points mode is free to play (XP only). Outcomes go through the shared optimistic
//! resolver (`common::resolver`); disputes go to the jury.
#![no_std]

use common::{
    auth::authorize_transfer,
    clients::{CharacterClient, ClientCallback, RegistryClient, VaultClient},
    math::{mul_div_floor_or_err, usd_to_xp},
    resolver::{self, Resolution, ResolverError, Stage},
    ttl,
    types::{Verdict, XpKind, BPS},
    CommonError,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, Address, Env, IntoVal, String, TryFromVal, Val,
};

#[cfg(test)]
mod prop;
#[cfg(test)]
mod test;

/// 2% of the losing pool goes to the creator's treasury.
pub const TREASURY_CUT_BPS: u32 = 200;
pub const JOIN_XP: u64 = 5;
pub const WIN_XP: u64 = 50;
/// Extra XP per whole USDC of profit.
pub const XP_PER_USD_WON: i128 = 10;
/// Questions are 1..=200 bytes and side labels 1..=32 bytes (bounded persistent storage).
pub const MAX_QUESTION_LEN: u32 = 200;
pub const MAX_SIDE_LEN: u32 = 32;

/// Codes start at 10 to stay clear of `common` (1-5).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotOperator = 10,
    OperatorCannotPlay = 11,
    BadCloseTime = 12,
    BadSide = 13,
    BattleClosed = 14,
    BattleStillOpen = 15,
    SideLocked = 16,
    BadAmount = 17,
    NotResolved = 18,
    NothingToClaim = 19,
    UnknownBattle = 20,
    NotParticipant = 21,
    InvalidText = 22,
    ZeroAmount = 23,
}

/// Must not contain a `ResolverRes` variant (the resolver's private key in this storage).
#[contracttype]
#[derive(Clone)]
enum DataKey {
    Token,
    Registry,
    Character,
    Vault,
    Jury,
    Window,
    BattleCount,
    Battle(u64),
    Position(u64, Address),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Battle {
    pub creator_id: u64,
    pub question: String,
    pub side_a: String,
    pub side_b: String,
    pub close_time: u64,
    pub points_mode: bool,
    pub pool_a: i128,
    pub pool_b: i128,
    pub players_a: u32,
    pub players_b: u32,
    /// Losing pool after the treasury cut. Set on resolution.
    pub winnings: i128,
    /// Set on resolution: everyone gets their stake back.
    pub refund_all: bool,
}

/// `side`: 0 = side A, 1 = side B.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Position {
    pub joined: bool,
    pub side: u32,
    pub stake: i128,
    pub claimed: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BattleCreated {
    #[topic]
    pub battle_id: u64,
    #[topic]
    pub creator_id: u64,
    pub question: String,
    pub side_a: String,
    pub side_b: String,
    pub close_time: u64,
    pub points_mode: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BattleJoined {
    #[topic]
    pub battle_id: u64,
    #[topic]
    pub player: Address,
    pub side: u32,
    pub amount: i128,
    pub pool_a: i128,
    pub pool_b: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BattleSettled {
    #[topic]
    pub battle_id: u64,
    pub verdict: u32,
    pub refund_all: bool,
    pub to_treasury: i128,
    pub winnings: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BattleClaimed {
    #[topic]
    pub battle_id: u64,
    #[topic]
    pub player: Address,
    pub payout: i128,
    pub xp: u64,
}

fn inst<V: TryFromVal<Env, Val>>(e: &Env, key: &DataKey) -> V {
    e.storage().instance().get(key).unwrap()
}

/// Reads a persistent entry, extending its TTL on a hit.
fn read<V: TryFromVal<Env, Val>>(e: &Env, key: &DataKey) -> Option<V> {
    let v: Option<V> = e.storage().persistent().get(key);
    if v.is_some() {
        ttl::bump_persistent(e, key);
    }
    v
}

fn write<V: IntoVal<Env, Val>>(e: &Env, key: &DataKey, v: &V) {
    e.storage().persistent().set(key, v);
    ttl::bump_persistent(e, key);
}

fn load_battle(e: &Env, battle_id: u64) -> Battle {
    read(e, &DataKey::Battle(battle_id))
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownBattle))
}

fn position(e: &Env, battle_id: u64, player: &Address) -> Position {
    read(e, &DataKey::Position(battle_id, player.clone())).unwrap_or(Position {
        joined: false,
        side: 0,
        stake: 0,
        claimed: false,
    })
}

fn window(e: &Env) -> u64 {
    inst(e, &DataKey::Window)
}

fn is_operator(e: &Env, creator_id: u64, account: &Address) -> bool {
    RegistryClient::new(e, &inst(e, &DataKey::Registry)).is_operator(&creator_id, account)
}

/// Returns the XP actually granted (0 without a character).
fn grant_predict_xp(e: &Env, player: &Address, amount: u64) -> u64 {
    CharacterClient::new(e, &inst(e, &DataKey::Character)).grant_xp(
        &e.current_contract_address(),
        player,
        &amount,
        &XpKind::Predict,
    )
}

fn checked(e: &Env, v: Option<i128>) -> i128 {
    v.unwrap_or_else(|| panic_with_error!(e, CommonError::Overflow))
}

fn valid_text(s: &String, max: u32) -> bool {
    !s.is_empty() && s.len() <= max
}

/// Winning side index for a Yes / No verdict (Yes = side A won).
fn winner_of(verdict: Verdict) -> u32 {
    if verdict == Verdict::Yes {
        0
    } else {
        1
    }
}

/// Port of `_onResolved`. Invalid (or any verdict other than Yes / No) refunds everyone. Points
/// mode moves nothing. A pool with no counterparty refunds everyone. Otherwise 2% of the losing
/// pool funds the creator's treasury and the rest becomes the winners' `winnings`.
fn settle(e: &Env, battle_id: u64, verdict: Verdict) {
    let mut b = load_battle(e, battle_id);
    let mut to_treasury = 0;
    if verdict != Verdict::Yes && verdict != Verdict::No {
        b.refund_all = true;
    } else if !b.points_mode {
        let (winning, losing) = if winner_of(verdict) == 0 {
            (b.pool_a, b.pool_b)
        } else {
            (b.pool_b, b.pool_a)
        };
        if winning == 0 || losing == 0 {
            b.refund_all = true;
        } else {
            to_treasury = mul_div_floor_or_err(e, losing, TREASURY_CUT_BPS as i128, BPS as i128);
            b.winnings = losing - to_treasury;
        }
    }
    write(e, &DataKey::Battle(battle_id), &b);

    if to_treasury > 0 {
        let token: Address = inst(e, &DataKey::Token);
        let vault_id: Address = inst(e, &DataKey::Vault);
        authorize_transfer(e, &token, &vault_id, to_treasury);
        VaultClient::new(e, &vault_id).fund_treasury(
            &e.current_contract_address(),
            &b.creator_id,
            &to_treasury,
            &String::from_str(e, "Battle cut"),
        );
    }
    BattleSettled {
        battle_id,
        verdict: verdict as u32,
        refund_all: b.refund_all,
        to_treasury,
        winnings: b.winnings,
    }
    .publish(e);
}

#[contract]
pub struct PredictionBattle;

#[contractimpl]
impl PredictionBattle {
    pub fn __constructor(
        e: Env,
        token: Address,
        registry: Address,
        character: Address,
        vault: Address,
        jury: Address,
        challenge_window: u64,
    ) {
        let s = e.storage().instance();
        s.set(&DataKey::Token, &token);
        s.set(&DataKey::Registry, &registry);
        s.set(&DataKey::Character, &character);
        s.set(&DataKey::Vault, &vault);
        s.set(&DataKey::Jury, &jury);
        s.set(&DataKey::Window, &challenge_window);
        s.set(&DataKey::BattleCount, &0u64);
        ttl::bump_instance(&e);
    }

    /// Only an operator (owner or moderator) of `creator_id`. `question` is 1..=200 bytes, each
    /// side label 1..=32 bytes, and `close_time` must be in the future.
    #[allow(clippy::too_many_arguments)]
    pub fn create_battle(
        e: Env,
        caller: Address,
        creator_id: u64,
        question: String,
        side_a: String,
        side_b: String,
        close_time: u64,
        points_mode: bool,
    ) -> u64 {
        ttl::bump_instance(&e);
        caller.require_auth();
        if !is_operator(&e, creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        if !valid_text(&question, MAX_QUESTION_LEN)
            || !valid_text(&side_a, MAX_SIDE_LEN)
            || !valid_text(&side_b, MAX_SIDE_LEN)
        {
            panic_with_error!(&e, Error::InvalidText);
        }
        if close_time <= e.ledger().timestamp() {
            panic_with_error!(&e, Error::BadCloseTime);
        }
        let battle_id = inst::<u64>(&e, &DataKey::BattleCount) + 1;
        e.storage()
            .instance()
            .set(&DataKey::BattleCount, &battle_id);
        write(
            &e,
            &DataKey::Battle(battle_id),
            &Battle {
                creator_id,
                question: question.clone(),
                side_a: side_a.clone(),
                side_b: side_b.clone(),
                close_time,
                points_mode,
                pool_a: 0,
                pool_b: 0,
                players_a: 0,
                players_b: 0,
                winnings: 0,
                refund_all: false,
            },
        );
        BattleCreated {
            battle_id,
            creator_id,
            question,
            side_a,
            side_b,
            close_time,
            points_mode,
        }
        .publish(&e);
        battle_id
    }

    /// Takes side 0 (A) or 1 (B) until `close_time` or until an outcome is proposed. Operators
    /// of the creator can never play. Money mode: `amount > 0` USDC, top-ups allowed on the same
    /// side only. Points mode: `amount` must be 0 and a player joins once. The first join grants
    /// 5 XP (Predict).
    pub fn join(e: Env, player: Address, battle_id: u64, side: u32, amount: i128) {
        ttl::bump_instance(&e);
        player.require_auth();
        let mut b = load_battle(&e, battle_id);
        if side > 1 {
            panic_with_error!(&e, Error::BadSide);
        }
        if resolver::stage(&e, battle_id) != Stage::Open || e.ledger().timestamp() >= b.close_time {
            panic_with_error!(&e, Error::BattleClosed);
        }
        if is_operator(&e, b.creator_id, &player) {
            panic_with_error!(&e, Error::OperatorCannotPlay);
        }

        let mut p = position(&e, battle_id, &player);
        if b.points_mode {
            if amount != 0 || p.joined {
                panic_with_error!(&e, Error::BadAmount);
            }
        } else {
            if amount <= 0 {
                panic_with_error!(&e, Error::ZeroAmount);
            }
            if p.joined && p.side != side {
                panic_with_error!(&e, Error::SideLocked);
            }
            TokenClient::new(&e, &inst(&e, &DataKey::Token)).transfer(
                &player,
                e.current_contract_address(),
                &amount,
            );
        }

        let first = !p.joined;
        if first {
            p.joined = true;
            p.side = side;
            if side == 0 {
                b.players_a += 1;
            } else {
                b.players_b += 1;
            }
        }
        p.stake = checked(&e, p.stake.checked_add(amount));
        if side == 0 {
            b.pool_a = checked(&e, b.pool_a.checked_add(amount));
        } else {
            b.pool_b = checked(&e, b.pool_b.checked_add(amount));
        }
        write(&e, &DataKey::Position(battle_id, player.clone()), &p);
        write(&e, &DataKey::Battle(battle_id), &b);
        if first {
            grant_predict_xp(&e, &player, JOIN_XP);
        }
        BattleJoined {
            battle_id,
            player,
            side,
            amount,
            pool_a: b.pool_a,
            pool_b: b.pool_b,
        }
        .publish(&e);
    }

    /// Only an operator, only once `close_time` has passed: reports whether side A won, with a
    /// proof link.
    pub fn propose_outcome(
        e: Env,
        caller: Address,
        battle_id: u64,
        side_a_won: bool,
        proof_uri: String,
    ) {
        ttl::bump_instance(&e);
        caller.require_auth();
        let b = load_battle(&e, battle_id);
        if !is_operator(&e, b.creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        if e.ledger().timestamp() < b.close_time {
            panic_with_error!(&e, Error::BattleStillOpen);
        }
        let verdict = if side_a_won {
            Verdict::Yes
        } else {
            Verdict::No
        };
        resolver::propose(&e, battle_id, &caller, verdict, &proof_uri, window(&e));
    }

    /// A player disputes the proposal within the challenge window (`resolver::open_dispute`):
    /// opens a jury case, seats up to `jurors_per_case` candidates that did not join this battle,
    /// and records the case.
    pub fn dispute(e: Env, disputer: Address, battle_id: u64) {
        ttl::bump_instance(&e);
        disputer.require_auth();
        let b = load_battle(&e, battle_id);
        resolver::open_dispute(
            &e,
            &inst(&e, &DataKey::Jury),
            battle_id,
            b.creator_id,
            &disputer,
            window(&e),
            Error::NotParticipant,
            |a| position(&e, battle_id, a).joined,
        );
    }

    /// Anyone, once the challenge window has passed without a dispute: settles the proposal.
    pub fn finalize(e: Env, battle_id: u64) {
        ttl::bump_instance(&e);
        let verdict = resolver::finalize_check(&e, battle_id, window(&e));
        resolver::resolve(&e, battle_id, verdict);
        settle(&e, battle_id, verdict);
    }

    /// After resolution, once per player. On a refund the stake comes back (a points-mode refund
    /// owes nothing: `NothingToClaim`). Otherwise only the winning side claims: stake plus its
    /// pro-rata share of `winnings` in money mode, and `50 + 10 per whole USDC of profit` XP
    /// (Predict). Returns `(payout, xp)` with the XP actually granted.
    pub fn claim(e: Env, player: Address, battle_id: u64) -> (i128, u64) {
        ttl::bump_instance(&e);
        player.require_auth();
        let r = match resolver::get(&e, battle_id) {
            Some(r) if r.stage == Stage::Resolved => r,
            _ => panic_with_error!(&e, Error::NotResolved),
        };
        let mut p = position(&e, battle_id, &player);
        if !p.joined || p.claimed {
            panic_with_error!(&e, Error::NothingToClaim);
        }
        let b = load_battle(&e, battle_id);

        let mut payout = 0;
        let mut xp_amount = 0;
        if b.refund_all {
            payout = p.stake;
            if payout == 0 {
                panic_with_error!(&e, Error::NothingToClaim);
            }
        } else {
            let winner = winner_of(r.verdict);
            if p.side != winner {
                panic_with_error!(&e, Error::NothingToClaim);
            }
            let mut profit = 0;
            if !b.points_mode {
                let winning_pool = if winner == 0 { b.pool_a } else { b.pool_b };
                profit = mul_div_floor_or_err(&e, b.winnings, p.stake, winning_pool);
                payout = checked(&e, p.stake.checked_add(profit));
            }
            xp_amount = WIN_XP
                .checked_add(usd_to_xp(&e, profit, XP_PER_USD_WON))
                .unwrap_or_else(|| panic_with_error!(&e, CommonError::Overflow));
        }
        p.claimed = true;
        write(&e, &DataKey::Position(battle_id, player.clone()), &p);

        let xp = if xp_amount > 0 {
            grant_predict_xp(&e, &player, xp_amount)
        } else {
            0
        };
        if payout > 0 {
            TokenClient::new(&e, &inst(&e, &DataKey::Token)).transfer(
                &e.current_contract_address(),
                &player,
                &payout,
            );
        }
        BattleClaimed {
            battle_id,
            player,
            payout,
            xp,
        }
        .publish(&e);
        (payout, xp)
    }

    // ---- views ----

    /// Panics with `UnknownBattle` for an id that was never created.
    pub fn get_battle(e: Env, battle_id: u64) -> Battle {
        ttl::bump_instance(&e);
        load_battle(&e, battle_id)
    }

    /// An all-zero position (`joined = false`) when the player never joined.
    pub fn position_of(e: Env, battle_id: u64, player: Address) -> Position {
        ttl::bump_instance(&e);
        position(&e, battle_id, &player)
    }

    /// While nothing is proposed (stage Open) the other fields are placeholders: verdicts None,
    /// times and case 0, empty proof, and `proposer` = this contract. `UnknownBattle` for an id
    /// that was never created.
    pub fn resolution_of(e: Env, battle_id: u64) -> Resolution {
        ttl::bump_instance(&e);
        load_battle(&e, battle_id);
        resolver::get(&e, battle_id).unwrap_or_else(|| Resolution {
            stage: Stage::Open,
            proposed: Verdict::None,
            verdict: Verdict::None,
            proposed_at: 0,
            proposer: e.current_contract_address(),
            case_id: 0,
            proof_uri: String::from_str(&e, ""),
        })
    }
}

#[contractimpl]
impl ClientCallback for PredictionBattle {
    /// A participant is anyone who joined the battle (either mode).
    fn is_participant(e: Env, market_id: u64, account: Address) -> bool {
        ttl::bump_instance(&e);
        position(&e, market_id, &account).joined
    }

    /// Only the jury, only while the battle is Disputed: resolves with the verdict and settles.
    fn on_jury_verdict(e: Env, market_id: u64, verdict: Verdict) {
        ttl::bump_instance(&e);
        inst::<Address>(&e, &DataKey::Jury).require_auth();
        if resolver::stage(&e, market_id) != Stage::Disputed {
            panic_with_error!(&e, ResolverError::WrongStage);
        }
        resolver::resolve(&e, market_id, verdict);
        settle(&e, market_id, verdict);
    }
}
