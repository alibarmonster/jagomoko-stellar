//! Clip bounties: the Bard's game. An operator posts a bounty, Bards submit https links to their
//! clips, the community votes with sqrt(XP) weight and the heaviest visible clip takes the reward
//! (creator escrow + community treasury money). Port of `ClipBoard.sol`.
//! The board holds `XP_GRANTER` on `character`. Links are only emitted, never stored.
#![no_std]

use common::{
    auth::authorize_transfer,
    clients::{CharacterClient, RegistryClient, TreasuryClient, VaultClient},
    ttl,
    types::{ProposalKind, ProposalStatus, Role, XpKind},
    CommonError,
};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, panic_with_error,
    token::TokenClient, Address, Env, String, Vec,
};

#[cfg(test)]
mod test;

pub const SUBMIT_XP: u64 = 20;
pub const VOTE_XP: u64 = 5;
/// To a clip's author for each of its first `MAX_REWARDED_VOTES` votes.
pub const VOTE_RECEIVED_XP: u64 = 5;
pub const MAX_REWARDED_VOTES: u32 = 20;
/// To the winner, when the reward is worth at least one USD.
pub const WIN_XP: u64 = 300;
pub const MAX_CLIPS: u32 = 50;
pub const MAX_TITLE_BYTES: u32 = 80;
pub const MAX_URL_BYTES: u32 = 256;
/// Shortest submit or vote window, in seconds.
pub const MIN_WINDOW: u64 = 60;
/// Longest a bounty can run (30 days), from creation to the end of voting.
pub const MAX_DURATION: u64 = 2_592_000;
/// 1 USD in token units (mock USDC has 6 decimals).
pub const UNIT: i128 = 1_000_000;

/// Codes start at 10 to stay clear of `common` (1-5).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotOperator = 10,
    NotAllowed = 11,
    InvalidTitle = 12,
    BadWindow = 13,
    UnknownBounty = 14,
    UnknownClip = 15,
    BountyClosed = 16,
    SubmissionsClosed = 17,
    VotingClosed = 18,
    VotingActive = 19,
    NoCharacter = 20,
    NotBard = 21,
    AlreadySubmitted = 22,
    TooManyClips = 23,
    InvalidUrl = 24,
    ClipIsHidden = 25,
    OwnClip = 26,
    AlreadyVoted = 27,
    NoWeight = 28,
    ProposalUsed = 29,
    NotAPayout = 30,
    WrongCreator = 31,
    ZeroAmount = 32,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Token,
    Registry,
    Character,
    Vault,
    Treasury,
    BountyCount,
    ClipCount,
    Bounty(u64),
    Clip(u64),
    ClipsOf(u64),
    Submitted(u64, Address),
    Voted(u64, Address),
    Used(u64),
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bounty {
    pub creator_id: u64,
    /// Who escrowed the creator's part; it goes back to them if nobody wins.
    pub funder: Option<Address>,
    /// Submissions close, voting opens.
    pub submit_end: u64,
    pub vote_end: u64,
    pub escrow: i128,
    pub community_funds: i128,
    /// 0 = none.
    pub winning_clip: u64,
    pub finalized: bool,
    pub title: String,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Clip {
    pub bounty_id: u64,
    pub author: Address,
    /// Total sqrt(XP) of its voters.
    pub weight: u64,
    pub votes: u32,
    pub hidden: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyCreated {
    #[topic]
    pub bounty_id: u64,
    #[topic]
    pub creator_id: u64,
    #[topic]
    pub by: Address,
    pub title: String,
    pub reward: i128,
    pub submit_end: u64,
    pub vote_end: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyFunded {
    #[topic]
    pub bounty_id: u64,
    #[topic]
    pub proposal_id: u64,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProposalFundsReturned {
    #[topic]
    pub proposal_id: u64,
    #[topic]
    pub creator_id: u64,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClipSubmitted {
    #[topic]
    pub clip_id: u64,
    #[topic]
    pub bounty_id: u64,
    #[topic]
    pub author: Address,
    pub url: String,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClipVoted {
    #[topic]
    pub clip_id: u64,
    #[topic]
    pub bounty_id: u64,
    #[topic]
    pub voter: Address,
    pub weight: u64,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ClipHidden {
    #[topic]
    pub clip_id: u64,
    #[topic]
    pub bounty_id: u64,
    pub hidden: bool,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyWon {
    #[topic]
    pub bounty_id: u64,
    #[topic]
    pub clip_id: u64,
    #[topic]
    pub author: Address,
    pub amount: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BountyRefunded {
    #[topic]
    pub bounty_id: u64,
    pub to_funder: i128,
    pub to_treasury: i128,
}

fn addr(e: &Env, key: DataKey) -> Address {
    e.storage().instance().get(&key).unwrap()
}

fn registry(e: &Env) -> RegistryClient<'_> {
    RegistryClient::new(e, &addr(e, DataKey::Registry))
}

fn character(e: &Env) -> CharacterClient<'_> {
    CharacterClient::new(e, &addr(e, DataKey::Character))
}

fn grant_xp(e: &Env, player: &Address, amount: u64, kind: XpKind) {
    character(e).grant_xp(&e.current_contract_address(), player, &amount, &kind);
}

fn next_id(e: &Env, key: DataKey) -> u64 {
    let id = e.storage().instance().get::<_, u64>(&key).unwrap_or(0) + 1;
    e.storage().instance().set(&key, &id);
    id
}

fn load_bounty(e: &Env, id: u64) -> Bounty {
    ttl::read_persistent(e, &DataKey::Bounty(id))
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownBounty))
}

fn save_bounty(e: &Env, id: u64, b: &Bounty) {
    ttl::write_persistent(e, &DataKey::Bounty(id), b);
}

fn load_clip(e: &Env, id: u64) -> Clip {
    ttl::read_persistent(e, &DataKey::Clip(id))
        .unwrap_or_else(|| panic_with_error!(e, Error::UnknownClip))
}

fn save_clip(e: &Env, id: u64, c: &Clip) {
    ttl::write_persistent(e, &DataKey::Clip(id), c);
}

fn clips_of(e: &Env, bounty_id: u64) -> Vec<u64> {
    ttl::read_persistent(e, &DataKey::ClipsOf(bounty_id)).unwrap_or_else(|| Vec::new(e))
}

fn is_used(e: &Env, proposal_id: u64) -> bool {
    ttl::read_persistent::<_, bool>(e, &DataKey::Used(proposal_id)).unwrap_or(false)
}

fn is_https(url: &String) -> bool {
    let len = url.len();
    if len <= 8 || len > MAX_URL_BYTES {
        return false;
    }
    let mut buf = [0u8; MAX_URL_BYTES as usize];
    let s = &mut buf[..len as usize];
    url.copy_into_slice(s);
    s.starts_with(b"https://")
}

/// The unused, executed Spend proposal `proposal_id` that paid this contract.
fn payout(e: &Env, proposal_id: u64) -> common::types::Proposal {
    if is_used(e, proposal_id) {
        panic_with_error!(e, Error::ProposalUsed);
    }
    let p = TreasuryClient::new(e, &addr(e, DataKey::Treasury)).get_proposal(&proposal_id);
    if p.kind != ProposalKind::Spend
        || p.status != ProposalStatus::Executed
        || p.recipient != Some(e.current_contract_address())
        || p.asset != addr(e, DataKey::Token)
    {
        panic_with_error!(e, Error::NotAPayout);
    }
    p
}

fn to_treasury(e: &Env, creator_id: u64, amount: i128, reason: &str) {
    let me = e.current_contract_address();
    let vault_id = addr(e, DataKey::Vault);
    authorize_transfer(e, &addr(e, DataKey::Token), &vault_id, amount);
    VaultClient::new(e, &vault_id).fund_treasury(
        &me,
        &creator_id,
        &amount,
        &String::from_str(e, reason),
    );
}

#[contract]
pub struct ClipBoard;

#[contractimpl]
impl ClipBoard {
    pub fn __constructor(
        e: Env,
        token: Address,
        registry: Address,
        character: Address,
        vault: Address,
        treasury: Address,
    ) {
        let s = e.storage().instance();
        s.set(&DataKey::Token, &token);
        s.set(&DataKey::Registry, &registry);
        s.set(&DataKey::Character, &character);
        s.set(&DataKey::Vault, &vault);
        s.set(&DataKey::Treasury, &treasury);
    }

    /// Posts a bounty. `reward` (may be 0, to be funded by the community) is pulled from the
    /// caller and held here. Submissions run until `submit_end`, voting until `vote_end`.
    pub fn create_bounty(
        e: Env,
        caller: Address,
        creator_id: u64,
        title: String,
        reward: i128,
        submit_end: u64,
        vote_end: u64,
    ) -> u64 {
        ttl::bump_instance(&e);
        caller.require_auth();
        if reward < 0 {
            panic_with_error!(&e, Error::ZeroAmount);
        }
        if !registry(&e).is_operator(&creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        let len = title.len();
        if len == 0 || len > MAX_TITLE_BYTES {
            panic_with_error!(&e, Error::InvalidTitle);
        }
        let now = e.ledger().timestamp();
        if submit_end < now + MIN_WINDOW
            || vote_end < submit_end + MIN_WINDOW
            || vote_end > now + MAX_DURATION
        {
            panic_with_error!(&e, Error::BadWindow);
        }

        let id = next_id(&e, DataKey::BountyCount);
        let mut funder = None;
        if reward > 0 {
            funder = Some(caller.clone());
            TokenClient::new(&e, &addr(&e, DataKey::Token)).transfer(
                &caller,
                e.current_contract_address(),
                &reward,
            );
        }
        save_bounty(
            &e,
            id,
            &Bounty {
                creator_id,
                funder,
                submit_end,
                vote_end,
                escrow: reward,
                community_funds: 0,
                winning_clip: 0,
                finalized: false,
                title: title.clone(),
            },
        );
        BountyCreated {
            bounty_id: id,
            creator_id,
            by: caller,
            title,
            reward,
            submit_end,
            vote_end,
        }
        .publish(&e);
        id
    }

    /// Adds a passed treasury payout to a bounty's reward. The proposal must be an executed Spend
    /// of the bounty token that paid this contract, for the same creator, and not used before.
    /// Only the proposal's author or an operator may attach it.
    pub fn fund_from_proposal(e: Env, caller: Address, bounty_id: u64, proposal_id: u64) {
        ttl::bump_instance(&e);
        caller.require_auth();
        let mut b = load_bounty(&e, bounty_id);
        if b.finalized {
            panic_with_error!(&e, Error::BountyClosed);
        }
        let p = payout(&e, proposal_id);
        if p.creator_id != b.creator_id {
            panic_with_error!(&e, Error::WrongCreator);
        }
        if caller != p.proposer && !registry(&e).is_operator(&b.creator_id, &caller) {
            panic_with_error!(&e, Error::NotAllowed);
        }
        ttl::write_persistent(&e, &DataKey::Used(proposal_id), &true);
        b.community_funds += p.amount;
        save_bounty(&e, bounty_id, &b);
        BountyFunded {
            bounty_id,
            proposal_id,
            amount: p.amount,
        }
        .publish(&e);
    }

    /// Sends a treasury payout that no bounty used back to the community treasury.
    pub fn return_proposal_funds(e: Env, caller: Address, proposal_id: u64) {
        ttl::bump_instance(&e);
        caller.require_auth();
        let p = payout(&e, proposal_id);
        if !registry(&e).is_operator(&p.creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        ttl::write_persistent(&e, &DataKey::Used(proposal_id), &true);
        to_treasury(&e, p.creator_id, p.amount, "Unused clip bounty money");
        ProposalFundsReturned {
            proposal_id,
            creator_id: p.creator_id,
            amount: p.amount,
        }
        .publish(&e);
    }

    /// A Bard submits one clip per bounty, before submissions close. Only the link is kept (in
    /// the event).
    pub fn submit_clip(e: Env, author: Address, bounty_id: u64, url: String) -> u64 {
        ttl::bump_instance(&e);
        author.require_auth();
        let b = load_bounty(&e, bounty_id);
        if e.ledger().timestamp() >= b.submit_end {
            panic_with_error!(&e, Error::SubmissionsClosed);
        }
        let chr = character(&e);
        // role_of answers Knight for an address without a character, so check that first
        if !chr.has_character(&author) {
            panic_with_error!(&e, Error::NoCharacter);
        }
        if chr.role_of(&author) != Role::Bard {
            panic_with_error!(&e, Error::NotBard);
        }
        if registry(&e).is_operator(&b.creator_id, &author) {
            panic_with_error!(&e, Error::NotAllowed);
        }
        let sub_key = DataKey::Submitted(bounty_id, author.clone());
        if ttl::read_persistent::<_, bool>(&e, &sub_key).unwrap_or(false) {
            panic_with_error!(&e, Error::AlreadySubmitted);
        }
        let mut ids = clips_of(&e, bounty_id);
        if ids.len() >= MAX_CLIPS {
            panic_with_error!(&e, Error::TooManyClips);
        }
        if !is_https(&url) {
            panic_with_error!(&e, Error::InvalidUrl);
        }

        ttl::write_persistent(&e, &sub_key, &true);
        let id = next_id(&e, DataKey::ClipCount);
        save_clip(
            &e,
            id,
            &Clip {
                bounty_id,
                author: author.clone(),
                weight: 0,
                votes: 0,
                hidden: false,
            },
        );
        ids.push_back(id);
        ttl::write_persistent(&e, &DataKey::ClipsOf(bounty_id), &ids);
        grant_xp(&e, &author, SUBMIT_XP, XpKind::Clip);
        ClipSubmitted {
            clip_id: id,
            bounty_id,
            author,
            url,
        }
        .publish(&e);
        id
    }

    /// One vote per bounty, weighted by sqrt(XP), while voting is open. Not for your own clip, and
    /// not for the creator or their operators.
    pub fn vote(e: Env, voter: Address, clip_id: u64) {
        ttl::bump_instance(&e);
        voter.require_auth();
        let mut c = load_clip(&e, clip_id);
        let b = load_bounty(&e, c.bounty_id);
        let now = e.ledger().timestamp();
        if now < b.submit_end || now >= b.vote_end {
            panic_with_error!(&e, Error::VotingClosed);
        }
        if c.hidden {
            panic_with_error!(&e, Error::ClipIsHidden);
        }
        if c.author == voter {
            panic_with_error!(&e, Error::OwnClip);
        }
        if registry(&e).is_operator(&b.creator_id, &voter) {
            panic_with_error!(&e, Error::NotAllowed);
        }
        let voted_key = DataKey::Voted(c.bounty_id, voter.clone());
        if ttl::read_persistent::<_, u64>(&e, &voted_key).unwrap_or(0) != 0 {
            panic_with_error!(&e, Error::AlreadyVoted);
        }
        let weight = character(&e).voting_weight(&voter);
        if weight == 0 {
            panic_with_error!(&e, Error::NoWeight);
        }

        ttl::write_persistent(&e, &voted_key, &clip_id);
        c.weight = c
            .weight
            .checked_add(weight)
            .unwrap_or_else(|| panic_with_error!(&e, CommonError::Overflow));
        c.votes += 1;
        save_clip(&e, clip_id, &c);
        grant_xp(&e, &voter, VOTE_XP, XpKind::Governance);
        if c.votes <= MAX_REWARDED_VOTES {
            grant_xp(&e, &c.author, VOTE_RECEIVED_XP, XpKind::Clip);
        }
        ClipVoted {
            clip_id,
            bounty_id: c.bounty_id,
            voter,
            weight,
        }
        .publish(&e);
    }

    /// An operator hides spam (or shows it again) until voting ends. A hidden clip takes no votes
    /// and cannot win.
    pub fn hide(e: Env, caller: Address, clip_id: u64, hidden: bool) {
        ttl::bump_instance(&e);
        caller.require_auth();
        let mut c = load_clip(&e, clip_id);
        let b = load_bounty(&e, c.bounty_id);
        if !registry(&e).is_operator(&b.creator_id, &caller) {
            panic_with_error!(&e, Error::NotOperator);
        }
        if b.finalized || e.ledger().timestamp() >= b.vote_end {
            panic_with_error!(&e, Error::BountyClosed);
        }
        c.hidden = hidden;
        save_clip(&e, clip_id, &c);
        ClipHidden {
            clip_id,
            bounty_id: c.bounty_id,
            hidden,
        }
        .publish(&e);
    }

    /// After voting ends anyone can settle a bounty. The visible clip with the most weight wins
    /// (a tie goes to the clip submitted first) and takes the whole reward. With no votes at all,
    /// the creator's part goes back to the funder and the community's part to the treasury.
    pub fn finalize(e: Env, bounty_id: u64) {
        ttl::bump_instance(&e);
        let mut b = load_bounty(&e, bounty_id);
        if b.finalized {
            panic_with_error!(&e, Error::BountyClosed);
        }
        if e.ledger().timestamp() < b.vote_end {
            panic_with_error!(&e, Error::VotingActive);
        }
        b.finalized = true;

        let mut best = 0u64;
        let mut best_weight = 0u64;
        let mut best_author = None;
        for id in clips_of(&e, bounty_id).iter() {
            let c = load_clip(&e, id);
            if !c.hidden && c.weight > best_weight {
                best = id;
                best_weight = c.weight;
                best_author = Some(c.author);
            }
        }

        let token = TokenClient::new(&e, &addr(&e, DataKey::Token));
        let me = e.current_contract_address();
        let (escrow, community) = (b.escrow, b.community_funds);
        if let Some(author) = best_author {
            b.winning_clip = best;
            let amount = escrow + community;
            if amount > 0 {
                token.transfer(&me, &author, &amount);
            }
            if amount >= UNIT {
                grant_xp(&e, &author, WIN_XP, XpKind::Clip);
            }
            BountyWon {
                bounty_id,
                clip_id: best,
                author,
                amount,
            }
            .publish(&e);
        } else {
            if escrow > 0 {
                token.transfer(&me, b.funder.as_ref().unwrap(), &escrow);
            }
            if community > 0 {
                to_treasury(&e, b.creator_id, community, "Clip bounty without a winner");
            }
            BountyRefunded {
                bounty_id,
                to_funder: escrow,
                to_treasury: community,
            }
            .publish(&e);
        }
        save_bounty(&e, bounty_id, &b);
    }

    pub fn get_bounty(e: Env, bounty_id: u64) -> Bounty {
        ttl::bump_instance(&e);
        load_bounty(&e, bounty_id)
    }

    pub fn get_clip(e: Env, clip_id: u64) -> Clip {
        ttl::bump_instance(&e);
        load_clip(&e, clip_id)
    }

    pub fn clips_of(e: Env, bounty_id: u64) -> Vec<u64> {
        ttl::bump_instance(&e);
        clips_of(&e, bounty_id)
    }

    pub fn has_submitted(e: Env, bounty_id: u64, who: Address) -> bool {
        ttl::bump_instance(&e);
        ttl::read_persistent(&e, &DataKey::Submitted(bounty_id, who)).unwrap_or(false)
    }

    /// The clip `voter` voted for in `bounty_id` (0 = none).
    pub fn voted_clip(e: Env, bounty_id: u64, voter: Address) -> u64 {
        ttl::bump_instance(&e);
        ttl::read_persistent(&e, &DataKey::Voted(bounty_id, voter)).unwrap_or(0)
    }

    pub fn bounty_count(e: Env) -> u64 {
        ttl::bump_instance(&e);
        e.storage()
            .instance()
            .get(&DataKey::BountyCount)
            .unwrap_or(0)
    }

    pub fn clip_count(e: Env) -> u64 {
        ttl::bump_instance(&e);
        e.storage().instance().get(&DataKey::ClipCount).unwrap_or(0)
    }

    pub fn proposal_used(e: Env, proposal_id: u64) -> bool {
        ttl::bump_instance(&e);
        is_used(&e, proposal_id)
    }
}
