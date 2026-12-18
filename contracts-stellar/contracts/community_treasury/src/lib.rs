//! "Of the community, by the community, for the community." Characters propose treasury spends
//! (any asset the vault holds) or how much of the USDC treasury to invest; votes are weighted by
//! sqrt(XP). The creator keeps a veto during the MVP. Port of `CommunityTreasury.sol`.
//! The treasury holds `TSPEND` on `split_vault` and `XP_GRANTER` on `character`.
#![no_std]

use common::{
    clients::{CharacterClient, RegistryClient, VaultClient},
    ttl,
    types::{Proposal, ProposalKind, ProposalStatus, XpKind},
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error, Address,
    Env, String,
};

#[cfg(test)]
mod test;

pub const PROPOSE_XP: u64 = 10;
pub const VOTE_XP: u64 = 5;
/// Same cap as `split_vault::strategy::MAX_INVEST_BPS`.
pub const MAX_INVEST_BPS: u32 = 5_000;
/// Descriptions are 1..=280 bytes (they live in persistent storage).
pub const MAX_DESCRIPTION_LEN: u32 = 280;

/// Codes start at 10 to stay clear of `common` (1-5).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NoCharacter = 10,
    NoWeight = 11,
    ZeroAmount = 12,
    VotingEnded = 13,
    VotingActive = 14,
    AlreadyVoted = 15,
    NotActive = 16,
    NotCreator = 17,
    InvalidAllocation = 18,
    NoStrategy = 19,
    InvalidDescription = 20,
    UnknownProposal = 21,
}

#[contracttype]
#[derive(Clone)]
pub(crate) enum DataKey {
    Registry,
    Character,
    Vault,
    VotingPeriod,
    Quorum,
    Count,
    Proposal(u64),
    Voted(u64, Address),
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalCreated {
    #[topic]
    pub proposal_id: u64,
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub proposer: Address,
    pub kind: u32,
    pub asset: Address,
    pub recipient: Option<Address>,
    pub amount: i128,
    pub description: String,
    pub ends_at: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalVoted {
    #[topic]
    pub proposal_id: u64,
    #[topic]
    pub voter: Address,
    pub support: bool,
    pub weight: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalFinalized {
    #[topic]
    pub proposal_id: u64,
    pub status: u32,
}

fn addr(e: &Env, key: DataKey) -> Address {
    e.storage().instance().get(&key).unwrap()
}

fn load(e: &Env, id: u64) -> Proposal {
    ttl::read_persistent(e, &DataKey::Proposal(id))
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownProposal))
}

fn save(e: &Env, id: u64, p: &Proposal) {
    ttl::write_persistent(e, &DataKey::Proposal(id), p);
}

fn vault(e: &Env) -> VaultClient<'_> {
    VaultClient::new(e, &addr(e, DataKey::Vault))
}

fn character(e: &Env) -> CharacterClient<'_> {
    CharacterClient::new(e, &addr(e, DataKey::Character))
}

fn registry(e: &Env) -> RegistryClient<'_> {
    RegistryClient::new(e, &addr(e, DataKey::Registry))
}

fn grant_governance_xp(e: &Env, player: &Address, amount: u64) {
    character(e).grant_xp(
        &e.current_contract_address(),
        player,
        &amount,
        &XpKind::Governance,
    );
}

#[allow(clippy::too_many_arguments)]
fn create(
    e: &Env,
    proposer: Address,
    creator_id: u64,
    kind: ProposalKind,
    asset: Address,
    recipient: Option<Address>,
    amount: i128,
    description: String,
) -> u64 {
    proposer.require_auth();
    registry(e).owner_of(&creator_id); // existence check, panics UnknownCreator
    if !character(e).has_character(&proposer) {
        panic_with_error!(e, Error::NoCharacter);
    }
    if kind == ProposalKind::Spend && amount <= 0 {
        panic_with_error!(e, Error::ZeroAmount);
    }
    let len = description.len();
    if len == 0 || len > MAX_DESCRIPTION_LEN {
        panic_with_error!(e, Error::InvalidDescription);
    }
    let id: u64 = e.storage().instance().get(&DataKey::Count).unwrap_or(0) + 1;
    e.storage().instance().set(&DataKey::Count, &id);
    let period: u64 = e.storage().instance().get(&DataKey::VotingPeriod).unwrap();
    let ends_at = e.ledger().timestamp() + period;
    save(
        e,
        id,
        &Proposal {
            creator_id,
            proposer: proposer.clone(),
            asset: asset.clone(),
            recipient: recipient.clone(),
            amount,
            description: description.clone(),
            ends_at,
            for_weight: 0,
            against_weight: 0,
            status: ProposalStatus::Active,
            kind,
        },
    );
    grant_governance_xp(e, &proposer, PROPOSE_XP);
    ProposalCreated {
        proposal_id: id,
        creator_id,
        proposer,
        kind: kind as u32,
        asset,
        recipient,
        amount,
        description,
        ends_at,
    }
    .publish(e);
    id
}

#[contract]
pub struct CommunityTreasury;

#[contractimpl]
impl CommunityTreasury {
    /// `quorum` is the minimum total sqrt(XP) weight voting "for".
    pub fn __constructor(
        e: Env,
        registry: Address,
        character: Address,
        vault: Address,
        voting_period: u64,
        quorum: u64,
    ) {
        let s = e.storage().instance();
        s.set(&DataKey::Registry, &registry);
        s.set(&DataKey::Character, &character);
        s.set(&DataKey::Vault, &vault);
        s.set(&DataKey::VotingPeriod, &voting_period);
        s.set(&DataKey::Quorum, &quorum);
        ttl::bump_instance(&e);
    }

    /// Propose paying `amount` of `asset` out of the creator's treasury to `recipient`.
    pub fn propose(
        e: Env,
        proposer: Address,
        creator_id: u64,
        asset: Address,
        recipient: Address,
        amount: i128,
        description: String,
    ) -> u64 {
        ttl::bump_instance(&e);
        create(
            &e,
            proposer,
            creator_id,
            ProposalKind::Spend,
            asset,
            Some(recipient),
            amount,
            description,
        )
    }

    /// Propose investing `bps` of the USDC treasury in the vault strategy (0 = pull it all back).
    pub fn propose_allocation(
        e: Env,
        proposer: Address,
        creator_id: u64,
        bps: u32,
        description: String,
    ) -> u64 {
        ttl::bump_instance(&e);
        if bps > MAX_INVEST_BPS {
            panic_with_error!(&e, Error::InvalidAllocation);
        }
        let v = vault(&e);
        if v.strategy().is_none() {
            panic_with_error!(&e, Error::NoStrategy);
        }
        create(
            &e,
            proposer,
            creator_id,
            ProposalKind::Allocate,
            v.usdc(),
            None,
            bps as i128,
            description,
        )
    }

    pub fn vote(e: Env, voter: Address, id: u64, support: bool) {
        ttl::bump_instance(&e);
        voter.require_auth();
        let mut p = load(&e, id);
        if p.status != ProposalStatus::Active {
            panic_with_error!(&e, Error::NotActive);
        }
        if e.ledger().timestamp() >= p.ends_at {
            panic_with_error!(&e, Error::VotingEnded);
        }
        let key = DataKey::Voted(id, voter.clone());
        if ttl::read_persistent::<_, bool>(&e, &key).unwrap_or(false) {
            panic_with_error!(&e, Error::AlreadyVoted);
        }
        // XP is soulbound, so one address = one character = one weighted vote
        let weight = character(&e).voting_weight(&voter);
        if weight == 0 {
            panic_with_error!(&e, Error::NoWeight);
        }
        ttl::write_persistent(&e, &key, &true);
        if support {
            p.for_weight += weight;
        } else {
            p.against_weight += weight;
        }
        save(&e, id, &p);
        grant_governance_xp(&e, &voter, VOTE_XP);
        ProposalVoted {
            proposal_id: id,
            voter,
            support,
            weight,
        }
        .publish(&e);
    }

    /// After voting ends: carries the proposal out if it passed, else marks it defeated. Anyone
    /// can call it. A spend counts the invested part of the treasury too (the vault pulls the
    /// shortfall out of the strategy); if the strategy cannot pay out right now this reverts
    /// and can be retried later.
    pub fn execute(e: Env, id: u64) {
        ttl::bump_instance(&e);
        let mut p = load(&e, id);
        if p.status != ProposalStatus::Active {
            panic_with_error!(&e, Error::NotActive);
        }
        if e.ledger().timestamp() < p.ends_at {
            panic_with_error!(&e, Error::VotingActive);
        }
        let quorum: u64 = e.storage().instance().get(&DataKey::Quorum).unwrap();
        let v = vault(&e);
        let mut passed = p.for_weight > p.against_weight && p.for_weight >= quorum;
        if passed {
            passed = match p.kind {
                ProposalKind::Spend => v.treasury_total(&p.creator_id, &p.asset) >= p.amount,
                ProposalKind::Allocate => v.strategy().is_some(),
            };
        }
        p.status = if passed {
            ProposalStatus::Executed
        } else {
            ProposalStatus::Defeated
        };
        save(&e, id, &p);
        if passed {
            let me = e.current_contract_address();
            match p.kind {
                ProposalKind::Spend => {
                    let to = p.recipient.clone().unwrap();
                    v.spend_treasury(&me, &p.creator_id, &p.asset, &to, &p.amount);
                }
                ProposalKind::Allocate => {
                    v.set_treasury_target(&me, &p.creator_id, &(p.amount as u32));
                    // apply it now; if the strategy hiccups, anyone can call `rebalance` later
                    let _ = v.try_rebalance(&p.creator_id);
                }
            }
        }
        ProposalFinalized {
            proposal_id: id,
            status: p.status as u32,
        }
        .publish(&e);
    }

    /// The creator's safety valve while the proposal is still active.
    pub fn veto(e: Env, owner: Address, id: u64) {
        ttl::bump_instance(&e);
        owner.require_auth();
        let mut p = load(&e, id);
        if registry(&e).owner_of(&p.creator_id) != owner {
            panic_with_error!(&e, Error::NotCreator);
        }
        if p.status != ProposalStatus::Active {
            panic_with_error!(&e, Error::NotActive);
        }
        p.status = ProposalStatus::Vetoed;
        save(&e, id, &p);
        ProposalFinalized {
            proposal_id: id,
            status: ProposalStatus::Vetoed as u32,
        }
        .publish(&e);
    }

    pub fn get_proposal(e: Env, id: u64) -> Proposal {
        ttl::bump_instance(&e);
        load(&e, id)
    }

    pub fn has_voted(e: Env, id: u64, voter: Address) -> bool {
        ttl::bump_instance(&e);
        ttl::read_persistent(&e, &DataKey::Voted(id, voter)).unwrap_or(false)
    }

    pub fn proposal_count(e: Env) -> u64 {
        ttl::bump_instance(&e);
        e.storage().instance().get(&DataKey::Count).unwrap_or(0)
    }
}
