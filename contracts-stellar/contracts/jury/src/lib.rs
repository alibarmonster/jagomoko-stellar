//! Community jury for disputed outcomes. Port of `Jury.sol` with two-step selection, because
//! Soroban forbids re-entry (the EVM `openCase` called back `client.isParticipant`):
//! `open_case` returns eligible candidates, the client drops its own participants locally and
//! `seat`s at most `jurors_per_case` of them. Majority jurors earn XP plus a fee from the
//! creator's community pool, minority and absent jurors lose XP, tie / no votes => Invalid.
//! Selection is deterministic (start index = hash of case id, market id and client), so it is
//! predictable and footprint-stable between simulation and execution; production needs a VRF or
//! commit-reveal.
#![no_std]

use common::{
    clients::{CharacterClient, ClientCallbackClient, VaultClient},
    roles, ttl,
    types::{Case, Role, Verdict, XpKind},
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, xdr::ToXdr,
    Address, Bytes, Env, IntoVal, Symbol, TryFromVal, Val, Vec,
};

#[cfg(test)]
mod test;

pub const HONEST_XP: u64 = 100;
pub const DISHONEST_SLASH: u64 = 50;
pub const ABSENT_SLASH: u64 = 25;
/// `open_case` scans at most this many pool entries.
pub const MAX_SCAN: u32 = 64;
/// `open_case` returns at most `jurors_per_case * CANDIDATE_FACTOR` candidates.
pub const CANDIDATE_FACTOR: u32 = 3;

/// Codes start at 10 to stay clear of `common` (1-5).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotEligible = 10,
    AlreadyEnlisted = 11,
    NotEnlisted = 12,
    NotJuror = 13,
    AlreadyVoted = 14,
    VotingClosed = 15,
    BadVerdict = 16,
    TooEarly = 17,
    AlreadyResolved = 18,
    NotClient = 19,
    AlreadySeated = 20,
    NotCandidate = 21,
    DuplicateJuror = 22,
    TooManyJurors = 23,
    NotSeated = 24,
    UnknownCase = 25,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Character,
    Vault,
    MinLevel,
    JurorsPerCase,
    VoteWindow,
    JurorFee,
    CaseCount,
    PoolLen,
    /// 0-based slot -> juror.
    PoolAt(u32),
    /// juror -> 1-based slot.
    PoolIndex(Address),
    Case(u64),
    /// Present from `open_case` until `seat` (removed there), so it doubles as "not seated yet".
    Candidates(u64),
    IsJuror(u64, Address),
    Vote(u64, Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JurorEnlisted {
    #[topic]
    pub juror: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JurorLeft {
    #[topic]
    pub juror: Address,
}

/// Emitted by `seat` (the EVM emitted it from `openCase`).
#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaseOpened {
    #[topic]
    pub case_id: u64,
    #[topic]
    pub client: Address,
    #[topic]
    pub market_id: u64,
    pub creator_id: u64,
    pub jurors: Vec<Address>,
    pub deadline: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JuryVoted {
    #[topic]
    pub case_id: u64,
    #[topic]
    pub juror: Address,
    pub verdict: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CaseResolved {
    #[topic]
    pub case_id: u64,
    pub verdict: u32,
    pub yes_votes: u32,
    pub no_votes: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JurorRewarded {
    #[topic]
    pub case_id: u64,
    #[topic]
    pub juror: Address,
    /// USDC actually paid from the community pool (may be less than `juror_fee`, or 0).
    pub fee: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParamsSet {
    pub min_level: u64,
    pub jurors_per_case: u32,
    pub vote_window: u64,
    pub juror_fee: i128,
}

fn client_role(e: &Env) -> Symbol {
    Symbol::new(e, "CLIENT")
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

fn character(e: &Env) -> CharacterClient<'_> {
    CharacterClient::new(e, &inst::<Address>(e, &DataKey::Character))
}

fn load_case(e: &Env, case_id: u64) -> Case {
    read(e, &DataKey::Case(case_id)).unwrap_or_else(|| panic_with_error!(e, Error::UnknownCase))
}

fn deadline(e: &Env, c: &Case) -> u64 {
    c.opened_at
        .checked_add(inst::<u64>(e, &DataKey::VoteWindow))
        .unwrap_or_else(|| panic_with_error!(e, common::CommonError::Overflow))
}

fn eligible(e: &Env, chr: &CharacterClient, account: &Address) -> bool {
    chr.has_character(account)
        && chr.role_of(account) == Role::Judge
        && chr.level_of(account) >= inst::<u64>(e, &DataKey::MinLevel)
}

fn set_params(e: &Env, min_level: u64, jurors_per_case: u32, vote_window: u64, juror_fee: i128) {
    let s = e.storage().instance();
    s.set(&DataKey::MinLevel, &min_level);
    s.set(&DataKey::JurorsPerCase, &jurors_per_case);
    s.set(&DataKey::VoteWindow, &vote_window);
    s.set(&DataKey::JurorFee, &juror_fee);
    ParamsSet {
        min_level,
        jurors_per_case,
        vote_window,
        juror_fee,
    }
    .publish(e);
}

#[contract]
pub struct Jury;

#[contractimpl]
impl Jury {
    #[allow(clippy::too_many_arguments)]
    pub fn __constructor(
        e: Env,
        admin: Address,
        character: Address,
        vault: Address,
        min_level: u64,
        jurors_per_case: u32,
        vote_window: u64,
        juror_fee: i128,
    ) {
        roles::set_admin(&e, &admin);
        let s = e.storage().instance();
        s.set(&DataKey::Character, &character);
        s.set(&DataKey::Vault, &vault);
        s.set(&DataKey::CaseCount, &0u64);
        s.set(&DataKey::PoolLen, &0u32);
        set_params(&e, min_level, jurors_per_case, vote_window, juror_fee);
        ttl::bump_instance(&e);
    }

    pub fn set_params(
        e: Env,
        admin: Address,
        min_level: u64,
        jurors_per_case: u32,
        vote_window: u64,
        juror_fee: i128,
    ) {
        ttl::bump_instance(&e);
        roles::require_admin(&e, &admin);
        set_params(&e, min_level, jurors_per_case, vote_window, juror_fee);
    }

    /// Grants a role, e.g. `CLIENT` to quests and battles.
    pub fn grant_role(e: Env, admin: Address, role: Symbol, who: Address) {
        ttl::bump_instance(&e);
        roles::grant(&e, &admin, role, &who);
    }

    // ---- juror pool ----

    pub fn enlist(e: Env, juror: Address) {
        ttl::bump_instance(&e);
        juror.require_auth();
        if read::<u32>(&e, &DataKey::PoolIndex(juror.clone())).is_some() {
            panic_with_error!(&e, Error::AlreadyEnlisted);
        }
        if !eligible(&e, &character(&e), &juror) {
            panic_with_error!(&e, Error::NotEligible);
        }
        let len: u32 = inst(&e, &DataKey::PoolLen);
        write(&e, &DataKey::PoolAt(len), &juror);
        write(&e, &DataKey::PoolIndex(juror.clone()), &(len + 1));
        e.storage().instance().set(&DataKey::PoolLen, &(len + 1));
        JurorEnlisted { juror }.publish(&e);
    }

    /// Swap-and-pop: the last juror moves into the leaver's slot.
    pub fn leave(e: Env, juror: Address) {
        ttl::bump_instance(&e);
        juror.require_auth();
        let idx_key = DataKey::PoolIndex(juror.clone());
        let idx: u32 =
            read(&e, &idx_key).unwrap_or_else(|| panic_with_error!(&e, Error::NotEnlisted));
        let last_slot = inst::<u32>(&e, &DataKey::PoolLen) - 1;
        if idx - 1 != last_slot {
            let last: Address = read(&e, &DataKey::PoolAt(last_slot)).unwrap();
            write(&e, &DataKey::PoolAt(idx - 1), &last);
            write(&e, &DataKey::PoolIndex(last), &idx);
        }
        let p = e.storage().persistent();
        p.remove(&DataKey::PoolAt(last_slot));
        p.remove(&idx_key);
        e.storage().instance().set(&DataKey::PoolLen, &last_slot);
        JurorLeft { juror }.publish(&e);
    }

    // ---- cases ----

    /// Role `CLIENT`. Opens a case and returns up to `jurors_per_case * 3` currently eligible
    /// pool members, scanning at most 64 entries from a deterministic start index (wrapping): the first 8 bytes of
    /// `sha256(case_id ‖ market_id ‖ client xdr)` modulo the pool size. Deterministic means
    /// predictable (production needs a VRF or commit-reveal), but simulation and execution touch
    /// the same entries. Emits
    /// nothing: the client filters out its own participants and calls `seat`.
    pub fn open_case(
        e: Env,
        client: Address,
        market_id: u64,
        creator_id: u64,
    ) -> (u64, Vec<Address>) {
        ttl::bump_instance(&e);
        roles::require_role(&e, client_role(&e), &client);
        let case_id = inst::<u64>(&e, &DataKey::CaseCount) + 1;
        e.storage().instance().set(&DataKey::CaseCount, &case_id);

        let mut candidates = Vec::new(&e);
        let n: u32 = inst(&e, &DataKey::PoolLen);
        if n > 0 {
            let want = inst::<u32>(&e, &DataKey::JurorsPerCase).saturating_mul(CANDIDATE_FACTOR);
            let chr = character(&e);
            let mut seed = Bytes::from_array(&e, &case_id.to_be_bytes());
            seed.extend_from_array(&market_id.to_be_bytes());
            seed.append(&client.clone().to_xdr(&e));
            let h = e.crypto().sha256(&seed).to_array();
            let start = u64::from_be_bytes(h[..8].try_into().unwrap()) % n as u64;
            for i in 0..n.min(MAX_SCAN) {
                if candidates.len() >= want {
                    break;
                }
                let slot = ((start + i as u64) % n as u64) as u32;
                let candidate: Address = read(&e, &DataKey::PoolAt(slot)).unwrap();
                // re-check: XP may have been slashed since enlisting
                if eligible(&e, &chr, &candidate) {
                    candidates.push_back(candidate);
                }
            }
        }
        write(
            &e,
            &DataKey::Case(case_id),
            &Case {
                client,
                market_id,
                creator_id,
                opened_at: 0,
                resolved: false,
                verdict: Verdict::None,
                yes_votes: 0,
                no_votes: 0,
                jurors: Vec::new(&e),
            },
        );
        write(&e, &DataKey::Candidates(case_id), &candidates);
        (case_id, candidates)
    }

    /// Only the case's client, once. `jurors` must be distinct candidates of the case, at most
    /// `jurors_per_case` (an empty list is allowed: the case then resolves Invalid). Starts the
    /// vote window and emits `CaseOpened`.
    pub fn seat(e: Env, client: Address, case_id: u64, jurors: Vec<Address>) {
        ttl::bump_instance(&e);
        client.require_auth();
        let mut c = load_case(&e, case_id);
        if c.client != client {
            panic_with_error!(&e, Error::NotClient);
        }
        let cand_key = DataKey::Candidates(case_id);
        let candidates: Vec<Address> =
            read(&e, &cand_key).unwrap_or_else(|| panic_with_error!(&e, Error::AlreadySeated));
        if jurors.len() > inst::<u32>(&e, &DataKey::JurorsPerCase) {
            panic_with_error!(&e, Error::TooManyJurors);
        }
        for (i, juror) in jurors.iter().enumerate() {
            if !candidates.contains(&juror) {
                panic_with_error!(&e, Error::NotCandidate);
            }
            if jurors.first_index_of(&juror) != Some(i as u32) {
                panic_with_error!(&e, Error::DuplicateJuror);
            }
            write(&e, &DataKey::IsJuror(case_id, juror), &true);
        }
        e.storage().persistent().remove(&cand_key);
        c.opened_at = e.ledger().timestamp();
        c.jurors = jurors.clone();
        let deadline = deadline(&e, &c);
        write(&e, &DataKey::Case(case_id), &c);
        CaseOpened {
            case_id,
            client,
            market_id: c.market_id,
            creator_id: c.creator_id,
            jurors,
            deadline,
        }
        .publish(&e);
    }

    pub fn vote(e: Env, juror: Address, case_id: u64, verdict: Verdict) {
        ttl::bump_instance(&e);
        juror.require_auth();
        if verdict != Verdict::Yes && verdict != Verdict::No {
            panic_with_error!(&e, Error::BadVerdict);
        }
        if read::<bool>(&e, &DataKey::IsJuror(case_id, juror.clone())) != Some(true) {
            panic_with_error!(&e, Error::NotJuror);
        }
        let mut c = load_case(&e, case_id);
        if c.resolved || e.ledger().timestamp() >= deadline(&e, &c) {
            panic_with_error!(&e, Error::VotingClosed);
        }
        let vote_key = DataKey::Vote(case_id, juror.clone());
        if read::<Verdict>(&e, &vote_key).is_some() {
            panic_with_error!(&e, Error::AlreadyVoted);
        }
        write(&e, &vote_key, &verdict);
        if verdict == Verdict::Yes {
            c.yes_votes += 1;
        } else {
            c.no_votes += 1;
        }
        write(&e, &DataKey::Case(case_id), &c);
        JuryVoted {
            case_id,
            juror,
            verdict: verdict as u32,
        }
        .publish(&e);
    }

    /// Anyone, once every juror voted or the window closed. Majority: +100 XP and up to
    /// `juror_fee` from the creator's community pool; minority: -50 XP; absent: -25 XP (also on
    /// Invalid). Last, calls the client's `on_jury_verdict`.
    pub fn resolve(e: Env, case_id: u64) {
        ttl::bump_instance(&e);
        let mut c = load_case(&e, case_id);
        if c.resolved {
            panic_with_error!(&e, Error::AlreadyResolved);
        }
        if e.storage().persistent().has(&DataKey::Candidates(case_id)) {
            panic_with_error!(&e, Error::NotSeated);
        }
        let all_voted = c.yes_votes + c.no_votes == c.jurors.len();
        if !all_voted && e.ledger().timestamp() < deadline(&e, &c) {
            panic_with_error!(&e, Error::TooEarly);
        }
        let verdict = if c.yes_votes > c.no_votes {
            Verdict::Yes
        } else if c.no_votes > c.yes_votes {
            Verdict::No
        } else {
            Verdict::Invalid
        };
        c.resolved = true;
        c.verdict = verdict;
        write(&e, &DataKey::Case(case_id), &c);

        let me = e.current_contract_address();
        let chr = character(&e);
        let vault = VaultClient::new(&e, &inst::<Address>(&e, &DataKey::Vault));
        let fee: i128 = inst(&e, &DataKey::JurorFee);
        for juror in c.jurors.iter() {
            let v: Option<Verdict> = read(&e, &DataKey::Vote(case_id, juror.clone()));
            match v {
                None => chr.slash_xp(&me, &juror, &ABSENT_SLASH, &XpKind::Jury),
                Some(_) if verdict == Verdict::Invalid => {}
                Some(v) if v == verdict => {
                    chr.grant_xp(&me, &juror, &HONEST_XP, &XpKind::Jury);
                    let paid = if fee > 0 {
                        vault.spend_community(&me, &c.creator_id, &juror, &fee)
                    } else {
                        0
                    };
                    JurorRewarded {
                        case_id,
                        juror,
                        fee: paid,
                    }
                    .publish(&e);
                }
                Some(_) => chr.slash_xp(&me, &juror, &DISHONEST_SLASH, &XpKind::Jury),
            }
        }

        CaseResolved {
            case_id,
            verdict: verdict as u32,
            yes_votes: c.yes_votes,
            no_votes: c.no_votes,
        }
        .publish(&e);
        ClientCallbackClient::new(&e, &c.client).on_jury_verdict(&c.market_id, &verdict);
    }

    // ---- views ----

    /// Has a character, is a Judge and has at least `min_level`.
    pub fn is_eligible(e: Env, account: Address) -> bool {
        ttl::bump_instance(&e);
        eligible(&e, &character(&e), &account)
    }

    pub fn is_enlisted(e: Env, account: Address) -> bool {
        ttl::bump_instance(&e);
        read::<u32>(&e, &DataKey::PoolIndex(account)).is_some()
    }

    pub fn pool_size(e: Env) -> u32 {
        ttl::bump_instance(&e);
        inst(&e, &DataKey::PoolLen)
    }

    /// Panics with `UnknownCase` for an id that was never opened.
    pub fn get_case(e: Env, case_id: u64) -> Case {
        ttl::bump_instance(&e);
        load_case(&e, case_id)
    }

    /// `None` when `juror` did not vote (or is not a juror of the case).
    pub fn vote_of(e: Env, case_id: u64, juror: Address) -> Verdict {
        ttl::bump_instance(&e);
        read(&e, &DataKey::Vote(case_id, juror)).unwrap_or(Verdict::None)
    }

    pub fn jurors_per_case(e: Env) -> u32 {
        ttl::bump_instance(&e);
        inst(&e, &DataKey::JurorsPerCase)
    }
}
