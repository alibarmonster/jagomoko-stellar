//! Crowdfunded stream challenges ("beat the boss in < 1h"). Port of `QuestEscrow.sol`.
//! Success -> the pool flows through the creator's split vault. Fail -> 10% to the creator's
//! treasury, 90% refundable to backers pro rata. Invalid -> 100% refundable. Outcomes go through
//! the shared optimistic resolver (`common::resolver`); disputes go to the jury.
#![no_std]

use common::{
    auth::authorize_transfer,
    clients::{CharacterClient, ClientCallback, JuryClient, RegistryClient, VaultClient},
    math::mul_div_floor_or_err,
    resolver::{self, Resolution, ResolverError, Stage},
    ttl,
    types::{Verdict, XpKind, BPS},
    CommonError,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, Address, Env, IntoVal, String, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod prop;
#[cfg(test)]
mod test;

pub const FAIL_TREASURY_BPS: u32 = 1_000;
/// XP per whole USDC backed.
pub const XP_PER_USD: i128 = 10;
/// One USDC (6 decimals).
const UNIT: i128 = 1_000_000;
pub const COMPLETE_BONUS_XP: u64 = 25;
/// After `goal_deadline + STALE_GRACE` anyone may propose failure, so funds never get stuck.
pub const STALE_GRACE: u64 = 3_600;
/// Titles are 1..=80 bytes (the settlement memo is built in a fixed buffer).
pub const MAX_TITLE_LEN: u32 = 80;
const MEMO_PREFIX: &[u8] = b"Quest complete: ";

/// Codes start at 10 to stay clear of `common` (1-5).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotOperator = 10,
    BadDeadline = 11,
    QuestClosed = 12,
    ZeroAmount = 13,
    NotResolved = 14,
    NothingToClaim = 15,
    UnknownQuest = 16,
    NotParticipant = 17,
    InvalidTitle = 18,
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
    QuestCount,
    Quest(u64),
    Backed(u64, Address),
    Claimed(u64, Address),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Quest {
    pub creator_id: u64,
    pub title: String,
    pub goal_deadline: u64,
    pub pool: i128,
    /// Set on resolution.
    pub refundable: i128,
    pub backers: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuestCreated {
    #[topic]
    pub quest_id: u64,
    #[topic]
    pub creator_id: u64,
    pub title: String,
    pub goal_deadline: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuestBacked {
    #[topic]
    pub quest_id: u64,
    #[topic]
    pub backer: Address,
    pub amount: i128,
    pub new_pool: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuestSettled {
    #[topic]
    pub quest_id: u64,
    pub verdict: u32,
    pub to_creator_vault: i128,
    pub to_treasury: i128,
    pub refundable: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuestClaimed {
    #[topic]
    pub quest_id: u64,
    #[topic]
    pub backer: Address,
    pub refund: i128,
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

fn load_quest(e: &Env, quest_id: u64) -> Quest {
    read(e, &DataKey::Quest(quest_id)).unwrap_or_else(|| panic_with_error!(e, Error::UnknownQuest))
}

fn backed(e: &Env, quest_id: u64, account: &Address) -> i128 {
    read(e, &DataKey::Backed(quest_id, account.clone())).unwrap_or(0)
}

fn window(e: &Env) -> u64 {
    inst(e, &DataKey::Window)
}

fn is_operator(e: &Env, creator_id: u64, account: &Address) -> bool {
    RegistryClient::new(e, &inst(e, &DataKey::Registry)).is_operator(&creator_id, account)
}

fn grant_back_xp(e: &Env, player: &Address, amount: u64) {
    if amount > 0 {
        CharacterClient::new(e, &inst(e, &DataKey::Character)).grant_xp(
            &e.current_contract_address(),
            player,
            &amount,
            &XpKind::Back,
        );
    }
}

fn checked(e: &Env, v: Option<i128>) -> i128 {
    v.unwrap_or_else(|| panic_with_error!(e, CommonError::Overflow))
}

/// "Quest complete: <title>", built in a fixed buffer (titles are at most 80 bytes).
fn completion_memo(e: &Env, title: &String) -> String {
    let mut buf = [0u8; MEMO_PREFIX.len() + MAX_TITLE_LEN as usize];
    let start = MEMO_PREFIX.len();
    let end = start + title.len() as usize;
    buf[..start].copy_from_slice(MEMO_PREFIX);
    title.copy_into_slice(&mut buf[start..end]);
    String::from_bytes(e, &buf[..end])
}

/// Pays out a just-resolved quest. Yes: the whole pool is deposited into the creator's vault
/// split. No: 10% funds the creator's treasury, the rest is refundable. Otherwise (Invalid): the
/// whole pool is refundable.
fn settle(e: &Env, quest_id: u64, verdict: Verdict) {
    let mut q = load_quest(e, quest_id);
    let (to_vault, to_treasury) = match verdict {
        Verdict::Yes => (q.pool, 0),
        Verdict::No => (
            0,
            mul_div_floor_or_err(e, q.pool, FAIL_TREASURY_BPS as i128, BPS as i128),
        ),
        _ => (0, 0),
    };
    q.refundable = q.pool - to_vault - to_treasury;
    write(e, &DataKey::Quest(quest_id), &q);

    let token: Address = inst(e, &DataKey::Token);
    let vault_id: Address = inst(e, &DataKey::Vault);
    let vault = VaultClient::new(e, &vault_id);
    let me = e.current_contract_address();
    if to_vault > 0 {
        authorize_transfer(e, &token, &vault_id, to_vault);
        vault.deposit(&me, &q.creator_id, &to_vault, &completion_memo(e, &q.title));
    }
    if to_treasury > 0 {
        authorize_transfer(e, &token, &vault_id, to_treasury);
        vault.fund_treasury(
            &me,
            &q.creator_id,
            &to_treasury,
            &String::from_str(e, "Quest failed"),
        );
    }
    QuestSettled {
        quest_id,
        verdict: verdict as u32,
        to_creator_vault: to_vault,
        to_treasury,
        refundable: q.refundable,
    }
    .publish(e);
}

#[contract]
pub struct QuestEscrow;

#[contractimpl]
impl QuestEscrow {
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
        s.set(&DataKey::QuestCount, &0u64);
        ttl::bump_instance(&e);
    }

    /// Only an operator (owner or moderator) of `creator_id`. `title` is 1..=80 bytes and
    /// `goal_deadline` must be in the future.
    pub fn create_quest(
        e: Env,
        caller: Address,
        creator_id: u64,
        title: String,
        goal_deadline: u64,
    ) -> u64 {
        ttl::bump_instance(&e);
        caller.require_auth();
        if !is_operator(&e, creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        if title.is_empty() || title.len() > MAX_TITLE_LEN {
            panic_with_error!(&e, Error::InvalidTitle);
        }
        if goal_deadline <= e.ledger().timestamp() {
            panic_with_error!(&e, Error::BadDeadline);
        }
        let quest_id = inst::<u64>(&e, &DataKey::QuestCount) + 1;
        e.storage().instance().set(&DataKey::QuestCount, &quest_id);
        write(
            &e,
            &DataKey::Quest(quest_id),
            &Quest {
                creator_id,
                title: title.clone(),
                goal_deadline,
                pool: 0,
                refundable: 0,
                backers: 0,
            },
        );
        QuestCreated {
            quest_id,
            creator_id,
            title,
            goal_deadline,
        }
        .publish(&e);
        quest_id
    }

    /// Pledges USDC. Open until the goal deadline or until an outcome is proposed. Grants 10 XP
    /// per whole USDC (Back).
    pub fn back(e: Env, backer: Address, quest_id: u64, amount: i128) {
        ttl::bump_instance(&e);
        backer.require_auth();
        let mut q = load_quest(&e, quest_id);
        if amount <= 0 {
            panic_with_error!(&e, Error::ZeroAmount);
        }
        if resolver::stage(&e, quest_id) != Stage::Open || e.ledger().timestamp() >= q.goal_deadline
        {
            panic_with_error!(&e, Error::QuestClosed);
        }
        TokenClient::new(&e, &inst(&e, &DataKey::Token)).transfer(
            &backer,
            e.current_contract_address(),
            &amount,
        );
        let prev = backed(&e, quest_id, &backer);
        if prev == 0 {
            q.backers += 1;
        }
        write(
            &e,
            &DataKey::Backed(quest_id, backer.clone()),
            &checked(&e, prev.checked_add(amount)),
        );
        q.pool = checked(&e, q.pool.checked_add(amount));
        write(&e, &DataKey::Quest(quest_id), &q);

        let xp = mul_div_floor_or_err(&e, amount, XP_PER_USD, UNIT);
        let xp = u64::try_from(xp).unwrap_or_else(|_| panic_with_error!(&e, CommonError::Overflow));
        grant_back_xp(&e, &backer, xp);
        QuestBacked {
            quest_id,
            backer,
            amount,
            new_pool: q.pool,
        }
        .publish(&e);
    }

    /// An operator reports the outcome with a proof link (success or failure, any time). After
    /// `goal_deadline + STALE_GRACE` anyone may report failure.
    pub fn propose_outcome(
        e: Env,
        caller: Address,
        quest_id: u64,
        success: bool,
        proof_uri: String,
    ) {
        ttl::bump_instance(&e);
        caller.require_auth();
        let q = load_quest(&e, quest_id);
        if !is_operator(&e, q.creator_id, &caller) {
            let stale_at = q
                .goal_deadline
                .checked_add(STALE_GRACE)
                .unwrap_or_else(|| panic_with_error!(&e, CommonError::Overflow));
            if success || e.ledger().timestamp() < stale_at {
                panic_with_error!(&e, Error::NotOperator);
            }
        }
        let verdict = if success { Verdict::Yes } else { Verdict::No };
        resolver::propose(&e, quest_id, &caller, verdict, &proof_uri, window(&e));
    }

    /// A backer disputes the proposal within the challenge window. Opens a jury case, seats up
    /// to `jurors_per_case` candidates that did not back this quest, and records the case.
    pub fn dispute(e: Env, disputer: Address, quest_id: u64) {
        ttl::bump_instance(&e);
        disputer.require_auth();
        resolver::begin_dispute(&e, quest_id, window(&e));
        if backed(&e, quest_id, &disputer) == 0 {
            panic_with_error!(&e, Error::NotParticipant);
        }
        let q = load_quest(&e, quest_id);
        let jury = JuryClient::new(&e, &inst(&e, &DataKey::Jury));
        let me = e.current_contract_address();
        let (case_id, candidates) = jury.open_case(&me, &quest_id, &q.creator_id);
        let want = jury.jurors_per_case();
        let mut jurors = Vec::new(&e);
        for c in candidates.iter() {
            if jurors.len() >= want {
                break;
            }
            if backed(&e, quest_id, &c) == 0 {
                jurors.push_back(c);
            }
        }
        jury.seat(&me, &case_id, &jurors);
        resolver::set_case(&e, quest_id, &disputer, case_id);
    }

    /// Anyone, once the challenge window has passed without a dispute: settles the proposal.
    pub fn finalize(e: Env, quest_id: u64) {
        ttl::bump_instance(&e);
        let verdict = resolver::finalize_check(&e, quest_id, window(&e));
        resolver::resolve(&e, quest_id, verdict);
        settle(&e, quest_id, verdict);
    }

    /// After resolution, pays the backer's pro-rata share of `refundable` (0 on success) and, on
    /// success, grants the 25 XP completion bonus. Once per backer.
    pub fn claim(e: Env, backer: Address, quest_id: u64) -> i128 {
        ttl::bump_instance(&e);
        backer.require_auth();
        let r = match resolver::get(&e, quest_id) {
            Some(r) if r.stage == Stage::Resolved => r,
            _ => panic_with_error!(&e, Error::NotResolved),
        };
        let amount = backed(&e, quest_id, &backer);
        let claimed_key = DataKey::Claimed(quest_id, backer.clone());
        if amount == 0 || read::<bool>(&e, &claimed_key).unwrap_or(false) {
            panic_with_error!(&e, Error::NothingToClaim);
        }
        write(&e, &claimed_key, &true);

        let q = load_quest(&e, quest_id);
        let refund = mul_div_floor_or_err(&e, q.refundable, amount, q.pool);
        if refund > 0 {
            TokenClient::new(&e, &inst(&e, &DataKey::Token)).transfer(
                &e.current_contract_address(),
                &backer,
                &refund,
            );
        }
        if r.verdict == Verdict::Yes {
            grant_back_xp(&e, &backer, COMPLETE_BONUS_XP);
        }
        QuestClaimed {
            quest_id,
            backer,
            refund,
        }
        .publish(&e);
        refund
    }

    // ---- views ----

    /// Panics with `UnknownQuest` for an id that was never created.
    pub fn get_quest(e: Env, quest_id: u64) -> Quest {
        ttl::bump_instance(&e);
        load_quest(&e, quest_id)
    }

    /// While nothing is proposed (stage Open) the other fields are placeholders: verdicts None,
    /// times and case 0, empty proof, and `proposer` = this contract. `UnknownQuest` for an id
    /// that was never created.
    pub fn resolution_of(e: Env, quest_id: u64) -> Resolution {
        ttl::bump_instance(&e);
        load_quest(&e, quest_id);
        resolver::get(&e, quest_id).unwrap_or_else(|| Resolution {
            stage: Stage::Open,
            proposed: Verdict::None,
            verdict: Verdict::None,
            proposed_at: 0,
            proposer: e.current_contract_address(),
            case_id: 0,
            proof_uri: String::from_str(&e, ""),
        })
    }

    pub fn backed_of(e: Env, quest_id: u64, account: Address) -> i128 {
        ttl::bump_instance(&e);
        backed(&e, quest_id, &account)
    }
}

#[contractimpl]
impl ClientCallback for QuestEscrow {
    /// A participant is anyone who backed the quest.
    fn is_participant(e: Env, market_id: u64, account: Address) -> bool {
        ttl::bump_instance(&e);
        backed(&e, market_id, &account) > 0
    }

    /// Only the jury, only while the quest is Disputed: resolves with the verdict and settles.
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
