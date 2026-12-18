extern crate std;

use super::*;
use character::{Character, CharacterClient};
use common::{clients::OracleAsset, types::Split};
use community_treasury::{CommunityTreasury, CommunityTreasuryClient};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use mock_reflector::{MockReflector, MockReflectorClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    events::Event,
    testutils::{storage::Persistent, Address as _, Events, Ledger},
    Symbol,
};
use split_vault::{SplitVault, SplitVaultClient};

const T0: u64 = 100_000;
const PERIOD: u64 = 1_000;
const QUORUM: u64 = 3;
const USDC: i128 = 1_000_000;

struct Ctx {
    e: Env,
    admin: Address,
    owner: Address,
    usdc: MockUsdcClient<'static>,
    chr: CharacterClient<'static>,
    reg: CreatorRegistryClient<'static>,
    v: SplitVaultClient<'static>,
    t: CommunityTreasuryClient<'static>,
    cb: ClipBoardClient<'static>,
    id: u64,
}

fn s(e: &Env, v: &str) -> String {
    String::from_str(e, v)
}

fn url(x: &Ctx) -> String {
    s(&x.e, "https://clips.example/a")
}

/// Real usdc, registry, character, split vault, treasury and clip board. The treasury holds
/// TSPEND on the vault; the vault, treasury, board and admin hold XP_GRANTER.
fn setup() -> Ctx {
    let e = Env::default();
    e.mock_all_auths();
    e.ledger().set_timestamp(T0);
    let admin = Address::generate(&e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let oracle_id = e.register(MockReflector, (14u32,));
    MockReflectorClient::new(&e, &oracle_id).set_price(&12_000_000_000_000, &T0);
    let reg_id = e.register(CreatorRegistry, ());
    let chr_id = e.register(Character, (&admin,));
    let v_id = e.register(
        SplitVault,
        (
            &admin,
            &usdc_id,
            &xlm_id,
            &reg_id,
            &chr_id,
            &oracle_id,
            &OracleAsset::Other(Symbol::new(&e, "XLM")),
        ),
    );
    let t_id = e.register(
        CommunityTreasury,
        (&reg_id, &chr_id, &v_id, &PERIOD, &QUORUM),
    );
    let cb_id = e.register(ClipBoard, (&usdc_id, &reg_id, &chr_id, &v_id, &t_id));
    let chr = CharacterClient::new(&e, &chr_id);
    let granter = Symbol::new(&e, "XP_GRANTER");
    for who in [&v_id, &t_id, &cb_id, &admin] {
        chr.grant_role(&admin, &granter, who);
    }
    let v = SplitVaultClient::new(&e, &v_id);
    v.grant_role(&admin, &Symbol::new(&e, "TSPEND"), &t_id);
    let reg = CreatorRegistryClient::new(&e, &reg_id);
    let owner = Address::generate(&e);
    let id = reg.register(
        &owner,
        &s(&e, "alice"),
        &Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        },
    );
    Ctx {
        usdc: MockUsdcClient::new(&e, &usdc_id),
        t: CommunityTreasuryClient::new(&e, &t_id),
        cb: ClipBoardClient::new(&e, &cb_id),
        v,
        chr,
        reg,
        e,
        admin,
        owner,
        id,
    }
}

fn now(x: &Ctx) -> u64 {
    x.e.ledger().timestamp()
}

fn set_time(x: &Ctx, t: u64) {
    x.e.ledger().set_timestamp(t);
}

/// A character of `role` holding exactly `xp` (sqrt(xp) voting weight; Tip XP is no specialty).
fn member(x: &Ctx, role: Role, xp: u64) -> Address {
    let a = Address::generate(&x.e);
    x.chr.mint(&a, &role, &s(&x.e, "m"));
    if xp > 0 {
        x.chr.grant_xp(&x.admin, &a, &xp, &XpKind::Tip);
    }
    a
}

fn bard(x: &Ctx) -> Address {
    member(x, Role::Bard, 0)
}

fn viewer(x: &Ctx, xp: u64) -> Address {
    member(x, Role::Knight, xp)
}

fn mint(x: &Ctx, to: &Address, amount: i128) {
    x.usdc.mint(&x.admin, to, &amount);
}

/// Bounty by the owner: submissions 100 s, voting a further 100 s from now.
fn bounty(x: &Ctx, reward: i128) -> u64 {
    if reward > 0 {
        mint(x, &x.owner, reward);
    }
    x.cb.create_bounty(
        &x.owner,
        &x.id,
        &s(&x.e, "best moment"),
        &reward,
        &(now(x) + 100),
        &(now(x) + 200),
    )
}

fn open_voting(x: &Ctx, b: u64) {
    set_time(x, x.cb.get_bounty(&b).submit_end);
}

fn after_voting(x: &Ctx, b: u64) {
    set_time(x, x.cb.get_bounty(&b).vote_end);
}

/// Treasury Spend of `amount` to the clip board, voted through and executed. Moves time forward.
fn paid_proposal(x: &Ctx, proposer: &Address, amount: i128) -> u64 {
    let from = Address::generate(&x.e);
    mint(x, &from, amount);
    x.v.fund_treasury(&from, &x.id, &amount, &s(&x.e, "seed"));
    let pid = x.t.propose(
        proposer,
        &x.id,
        &x.usdc.address,
        &x.cb.address,
        &amount,
        &s(&x.e, "fund clips"),
    );
    x.t.vote(&viewer(x, 16), &pid, &true);
    set_time(x, now(x) + PERIOD);
    x.t.execute(&pid);
    pid
}

fn bard_xp(x: &Ctx, a: &Address) -> u64 {
    x.chr.xp_of(a)
}

#[test]
fn only_bard_submits() {
    let x = setup();
    let b = bounty(&x, 0);
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.cb.try_submit_clip(&nobody, &b, &url(&x)).err(),
        Some(Ok(Error::NoCharacter.into()))
    );
    for role in [Role::Knight, Role::Seer, Role::Judge] {
        let a = member(&x, role, 0);
        assert_eq!(
            x.cb.try_submit_clip(&a, &b, &url(&x)).err(),
            Some(Ok(Error::NotBard.into()))
        );
    }
    // an operator who is a Bard cannot submit to their own bounty
    x.chr.mint(&x.owner, &Role::Bard, &s(&x.e, "owner"));
    assert_eq!(
        x.cb.try_submit_clip(&x.owner, &b, &url(&x)).err(),
        Some(Ok(Error::NotAllowed.into()))
    );
    let a = bard(&x);
    assert_eq!(x.cb.submit_clip(&a, &b, &url(&x)), 1);
    assert_eq!(
        x.cb.try_submit_clip(&a, &b, &url(&x)).err(),
        Some(Ok(Error::AlreadySubmitted.into()))
    );
}

#[test]
fn submit_unknown_bounty_and_closed_window() {
    let x = setup();
    let a = bard(&x);
    assert_eq!(
        x.cb.try_submit_clip(&a, &9, &url(&x)).err(),
        Some(Ok(Error::UnknownBounty.into()))
    );
    let b = bounty(&x, 0);
    open_voting(&x, b);
    assert_eq!(
        x.cb.try_submit_clip(&a, &b, &url(&x)).err(),
        Some(Ok(Error::SubmissionsClosed.into()))
    );
}

#[test]
fn non_https_rejected() {
    let x = setup();
    let b = bounty(&x, 0);
    let a = bard(&x);
    let long = std::format!("https://{}", "a".repeat(249)); // 257 bytes
    let edge = std::format!("https://{}", "a".repeat(248)); // 256 bytes
    for bad in [
        "http://clips.example/a",
        "ftp://clips.example/a",
        "HTTPS://clips.example/a",
        "https://", // nothing after the scheme
        "clips.example",
        "",
        long.as_str(),
    ] {
        assert_eq!(
            x.cb.try_submit_clip(&a, &b, &s(&x.e, bad)).err(),
            Some(Ok(Error::InvalidUrl.into())),
            "{bad}"
        );
    }
    x.cb.submit_clip(&a, &b, &s(&x.e, &edge));
}

#[test]
fn clip_51_rejected() {
    let x = setup();
    let b = bounty(&x, 0);
    for _ in 0..MAX_CLIPS {
        x.cb.submit_clip(&bard(&x), &b, &url(&x));
    }
    assert_eq!(x.cb.clips_of(&b).len(), 50);
    assert_eq!(
        x.cb.try_submit_clip(&bard(&x), &b, &url(&x)).err(),
        Some(Ok(Error::TooManyClips.into()))
    );
}

#[test]
fn submit_stores_grants_xp_and_emits() {
    let x = setup();
    let b = bounty(&x, 0);
    let a = bard(&x);
    let id = x.cb.submit_clip(&a, &b, &url(&x));
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [ClipSubmitted {
            clip_id: id,
            bounty_id: b,
            author: a.clone(),
            url: url(&x),
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(
        x.cb.get_clip(&id),
        Clip {
            bounty_id: b,
            author: a.clone(),
            weight: 0,
            votes: 0,
            hidden: false
        }
    );
    assert_eq!(x.cb.clips_of(&b), Vec::from_array(&x.e, [id]));
    assert!(x.cb.has_submitted(&b, &a));
    assert!(!x.cb.has_submitted(&b, &bard(&x)));
    // SUBMIT_XP 20 of kind Clip, with the Bard's 1.5x specialty bonus
    assert_eq!(bard_xp(&x, &a), 30);
    assert_eq!(x.cb.clip_count(), 1);
    x.e.as_contract(&x.cb.address, || {
        assert_eq!(
            x.e.storage().persistent().get_ttl(&DataKey::Clip(id)),
            ttl::EXTEND_TO
        );
    });
}

#[test]
fn create_bounty_validates_and_emits() {
    let x = setup();
    let title = s(&x.e, "best moment");
    let (se, ve) = (T0 + 100, T0 + 200);
    mint(&x, &x.owner, 5 * USDC);
    let stranger = Address::generate(&x.e);
    assert_eq!(
        x.cb.try_create_bounty(&stranger, &x.id, &title, &0, &se, &ve)
            .err(),
        Some(Ok(Error::NotOperator.into()))
    );
    assert_eq!(
        x.cb.try_create_bounty(&x.owner, &x.id, &title, &-1, &se, &ve)
            .err(),
        Some(Ok(Error::ZeroAmount.into()))
    );
    for bad in [s(&x.e, ""), s(&x.e, &"t".repeat(81))] {
        assert_eq!(
            x.cb.try_create_bounty(&x.owner, &x.id, &bad, &0, &se, &ve)
                .err(),
            Some(Ok(Error::InvalidTitle.into()))
        );
    }
    x.cb.create_bounty(&x.owner, &x.id, &s(&x.e, &"t".repeat(80)), &0, &se, &ve);
    for (a, b) in [
        (T0 + 59, T0 + 200),               // submit window too short
        (T0 + 100, T0 + 159),              // vote window too short
        (T0 + 100, T0 + MAX_DURATION + 1), // too long
        (T0 + 10, T0 + 5),                 // inverted
    ] {
        assert_eq!(
            x.cb.try_create_bounty(&x.owner, &x.id, &title, &0, &a, &b)
                .err(),
            Some(Ok(Error::BadWindow.into())),
            "{a} {b}"
        );
    }
    // boundaries are accepted
    x.cb.create_bounty(&x.owner, &x.id, &title, &0, &(T0 + 60), &(T0 + 120));
    x.cb.create_bounty(
        &x.owner,
        &x.id,
        &title,
        &0,
        &(T0 + 100),
        &(T0 + MAX_DURATION),
    );

    let before = x.cb.bounty_count();
    let id =
        x.cb.create_bounty(&x.owner, &x.id, &title, &(5 * USDC), &se, &ve);
    assert_eq!(id, before + 1);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [BountyCreated {
            bounty_id: id,
            creator_id: x.id,
            by: x.owner.clone(),
            title: title.clone(),
            reward: 5 * USDC,
            submit_end: se,
            vote_end: ve,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(
        x.cb.get_bounty(&id),
        Bounty {
            creator_id: x.id,
            funder: Some(x.owner.clone()),
            submit_end: se,
            vote_end: ve,
            escrow: 5 * USDC,
            community_funds: 0,
            winning_clip: 0,
            finalized: false,
            title,
        }
    );
    assert_eq!(x.usdc.balance(&x.cb.address), 5 * USDC);
    assert_eq!(x.usdc.balance(&x.owner), 0);
    // a zero reward moves nothing and has no funder
    let z = bounty(&x, 0);
    assert_eq!(x.cb.get_bounty(&z).funder, None);
    assert_eq!(x.usdc.balance(&x.cb.address), 5 * USDC);
}

#[test]
fn moderator_can_create_bounty() {
    let x = setup();
    let m = Address::generate(&x.e);
    x.reg.set_moderator(&x.owner, &x.id, &m, &true);
    mint(&x, &m, USDC);
    let b =
        x.cb.create_bounty(&x.owner, &x.id, &s(&x.e, "t"), &0, &(T0 + 100), &(T0 + 200));
    let b2 =
        x.cb.create_bounty(&m, &x.id, &s(&x.e, "t"), &USDC, &(T0 + 100), &(T0 + 200));
    assert_eq!(x.cb.get_bounty(&b2).funder, Some(m));
    assert_eq!(b2, b + 1);
}

#[test]
fn own_clip_vote_rejected() {
    let x = setup();
    let b = bounty(&x, 0);
    let a = member(&x, Role::Bard, 16);
    let c = x.cb.submit_clip(&a, &b, &url(&x));
    open_voting(&x, b);
    assert_eq!(x.cb.try_vote(&a, &c).err(), Some(Ok(Error::OwnClip.into())));
}

#[test]
fn vote_outside_window_rejected() {
    let x = setup();
    let b = bounty(&x, 0);
    let c = x.cb.submit_clip(&bard(&x), &b, &url(&x));
    let v = viewer(&x, 16);
    // still in the submit window
    assert_eq!(
        x.cb.try_vote(&v, &c).err(),
        Some(Ok(Error::VotingClosed.into()))
    );
    set_time(&x, x.cb.get_bounty(&b).submit_end - 1);
    assert_eq!(
        x.cb.try_vote(&v, &c).err(),
        Some(Ok(Error::VotingClosed.into()))
    );
    after_voting(&x, b);
    assert_eq!(
        x.cb.try_vote(&v, &c).err(),
        Some(Ok(Error::VotingClosed.into()))
    );
    assert_eq!(
        x.cb.try_vote(&v, &77).err(),
        Some(Ok(Error::UnknownClip.into()))
    );
}

#[test]
fn vote_weights_xp_and_events() {
    let x = setup();
    let b = bounty(&x, 0);
    let a = bard(&x);
    let c = x.cb.submit_clip(&a, &b, &url(&x));
    open_voting(&x, b);
    let v = viewer(&x, 16);
    let xp_before = bard_xp(&x, &a);
    x.cb.vote(&v, &c);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [ClipVoted {
            clip_id: c,
            bounty_id: b,
            voter: v.clone(),
            weight: 4,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(x.cb.voted_clip(&b, &v), c);
    assert_eq!(x.cb.get_clip(&c).weight, 4);
    assert_eq!(x.cb.get_clip(&c).votes, 1);
    // voter: VOTE_XP 5 Governance (no bonus); author: VOTE_RECEIVED_XP 5 Clip x1.5 = 7
    assert_eq!(x.chr.xp_of(&v), 16 + 5);
    assert_eq!(bard_xp(&x, &a), xp_before + 7);
    assert_eq!(
        x.cb.try_vote(&v, &c).err(),
        Some(Ok(Error::AlreadyVoted.into()))
    );
    // one vote per bounty, whichever clip
    let c2 = {
        // submissions are closed now; use a second bounty for a second clip instead
        let b2 = bounty(&x, 0);
        x.cb.submit_clip(&bard(&x), &b2, &url(&x))
    };
    assert_eq!(x.cb.voted_clip(&x.cb.get_clip(&c2).bounty_id, &v), 0);
    // no weight (0 XP) and no character
    let zero = viewer(&x, 0);
    assert_eq!(
        x.cb.try_vote(&zero, &c).err(),
        Some(Ok(Error::NoWeight.into()))
    );
    let nobody = Address::generate(&x.e);
    assert_eq!(
        x.cb.try_vote(&nobody, &c).err(),
        Some(Ok(Error::NoWeight.into()))
    );
    // the creator and operators cannot vote
    mint_character_for_owner(&x);
    assert_eq!(
        x.cb.try_vote(&x.owner, &c).err(),
        Some(Ok(Error::NotAllowed.into()))
    );
}

fn mint_character_for_owner(x: &Ctx) {
    x.chr.mint(&x.owner, &Role::Knight, &s(&x.e, "o"));
    x.chr.grant_xp(&x.admin, &x.owner, &16, &XpKind::Tip);
}

#[test]
fn author_vote_xp_stops_after_twenty_votes() {
    let x = setup();
    let b = bounty(&x, 0);
    let a = bard(&x);
    let c = x.cb.submit_clip(&a, &b, &url(&x));
    open_voting(&x, b);
    let base = bard_xp(&x, &a);
    for _ in 0..MAX_REWARDED_VOTES {
        x.cb.vote(&viewer(&x, 1), &c);
    }
    assert_eq!(bard_xp(&x, &a), base + 20 * 7);
    x.cb.vote(&viewer(&x, 1), &c);
    assert_eq!(x.cb.get_clip(&c).votes, 21);
    assert_eq!(bard_xp(&x, &a), base + 20 * 7);
}

#[test]
fn hide_permissions_event_and_vote_block() {
    let x = setup();
    let b = bounty(&x, 0);
    let c = x.cb.submit_clip(&bard(&x), &b, &url(&x));
    let stranger = viewer(&x, 16);
    assert_eq!(
        x.cb.try_hide(&stranger, &c, &true).err(),
        Some(Ok(Error::NotOperator.into()))
    );
    assert_eq!(
        x.cb.try_hide(&x.owner, &99, &true).err(),
        Some(Ok(Error::UnknownClip.into()))
    );
    x.cb.hide(&x.owner, &c, &true);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [ClipHidden {
            clip_id: c,
            bounty_id: b,
            hidden: true,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert!(x.cb.get_clip(&c).hidden);
    open_voting(&x, b);
    assert_eq!(
        x.cb.try_vote(&stranger, &c).err(),
        Some(Ok(Error::ClipIsHidden.into()))
    );
    x.cb.hide(&x.owner, &c, &false);
    x.cb.vote(&stranger, &c);
    after_voting(&x, b);
    assert_eq!(
        x.cb.try_hide(&x.owner, &c, &true).err(),
        Some(Ok(Error::BountyClosed.into()))
    );
}

#[test]
fn hidden_clip_cannot_win() {
    let x = setup();
    let b = bounty(&x, 4 * USDC);
    let (a1, a2) = (bard(&x), bard(&x));
    let c1 = x.cb.submit_clip(&a1, &b, &url(&x));
    let c2 = x.cb.submit_clip(&a2, &b, &url(&x));
    open_voting(&x, b);
    x.cb.vote(&viewer(&x, 100), &c1); // weight 10
    x.cb.vote(&viewer(&x, 4), &c2); // weight 2
    x.cb.hide(&x.owner, &c1, &true);
    after_voting(&x, b);
    x.cb.finalize(&b);
    assert_eq!(x.cb.get_bounty(&b).winning_clip, c2);
    assert_eq!(x.usdc.balance(&a2), 4 * USDC);
    assert_eq!(x.usdc.balance(&a1), 0);
}

#[test]
fn hidden_only_clip_means_no_winner() {
    let x = setup();
    let b = bounty(&x, 4 * USDC);
    let c = x.cb.submit_clip(&bard(&x), &b, &url(&x));
    open_voting(&x, b);
    x.cb.vote(&viewer(&x, 16), &c);
    x.cb.hide(&x.owner, &c, &true);
    after_voting(&x, b);
    x.cb.finalize(&b);
    assert_eq!(x.cb.get_bounty(&b).winning_clip, 0);
    assert_eq!(x.usdc.balance(&x.owner), 4 * USDC);
}

#[test]
fn winner_gets_escrow_plus_community() {
    let x = setup();
    let proposer = viewer(&x, 0);
    let pid = paid_proposal(&x, &proposer, 3 * USDC);
    assert_eq!(x.usdc.balance(&x.cb.address), 3 * USDC);
    let b = bounty(&x, 2 * USDC);
    x.cb.fund_from_proposal(&x.owner, &b, &pid);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [BountyFunded {
            bounty_id: b,
            proposal_id: pid,
            amount: 3 * USDC,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(x.cb.get_bounty(&b).community_funds, 3 * USDC);
    assert!(x.cb.proposal_used(&pid));
    let (a1, a2) = (bard(&x), bard(&x));
    let c1 = x.cb.submit_clip(&a1, &b, &url(&x));
    let c2 = x.cb.submit_clip(&a2, &b, &url(&x));
    open_voting(&x, b);
    x.cb.vote(&viewer(&x, 9), &c1);
    x.cb.vote(&viewer(&x, 16), &c2);
    after_voting(&x, b);
    let xp_before = bard_xp(&x, &a2);
    x.cb.finalize(&b);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [BountyWon {
            bounty_id: b,
            clip_id: c2,
            author: a2.clone(),
            amount: 5 * USDC,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(x.usdc.balance(&a2), 5 * USDC);
    assert_eq!(x.usdc.balance(&x.cb.address), 0);
    // WIN_XP 300 Clip x1.5
    assert_eq!(bard_xp(&x, &a2), xp_before + 450);
    let got = x.cb.get_bounty(&b);
    assert!(got.finalized);
    assert_eq!(got.winning_clip, c2);
    assert_eq!(
        x.cb.try_finalize(&b).err(),
        Some(Ok(Error::BountyClosed.into()))
    );
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &b, &pid).err(),
        Some(Ok(Error::BountyClosed.into()))
    );
}

#[test]
fn small_win_gets_no_xp_and_empty_win_pays_nothing() {
    let x = setup();
    let b = bounty(&x, USDC - 1);
    let a = bard(&x);
    let c = x.cb.submit_clip(&a, &b, &url(&x));
    open_voting(&x, b);
    x.cb.vote(&viewer(&x, 4), &c);
    after_voting(&x, b);
    let xp = bard_xp(&x, &a);
    x.cb.finalize(&b);
    assert_eq!(x.usdc.balance(&a), USDC - 1);
    assert_eq!(bard_xp(&x, &a), xp);

    // no money at all: still a winner, no transfer, no XP
    let b2 = bounty(&x, 0);
    let c2 = x.cb.submit_clip(&a, &b2, &url(&x));
    open_voting(&x, b2);
    x.cb.vote(&viewer(&x, 4), &c2);
    after_voting(&x, b2);
    let xp = bard_xp(&x, &a);
    x.cb.finalize(&b2);
    assert_eq!(x.cb.get_bounty(&b2).winning_clip, c2);
    assert_eq!(x.usdc.balance(&a), USDC - 1);
    assert_eq!(bard_xp(&x, &a), xp);
}

#[test]
fn tie_goes_to_first_clip() {
    let x = setup();
    let b = bounty(&x, USDC);
    let (a1, a2) = (bard(&x), bard(&x));
    let c1 = x.cb.submit_clip(&a1, &b, &url(&x));
    let c2 = x.cb.submit_clip(&a2, &b, &url(&x));
    open_voting(&x, b);
    x.cb.vote(&viewer(&x, 9), &c2);
    x.cb.vote(&viewer(&x, 9), &c1);
    after_voting(&x, b);
    x.cb.finalize(&b);
    assert_eq!(x.cb.get_bounty(&b).winning_clip, c1);
    assert_eq!(x.usdc.balance(&a1), USDC);
}

#[test]
fn finalize_before_vote_end_rejected() {
    let x = setup();
    let b = bounty(&x, 0);
    assert_eq!(
        x.cb.try_finalize(&b).err(),
        Some(Ok(Error::VotingActive.into()))
    );
    assert_eq!(
        x.cb.try_finalize(&5).err(),
        Some(Ok(Error::UnknownBounty.into()))
    );
    set_time(&x, x.cb.get_bounty(&b).vote_end - 1);
    assert_eq!(
        x.cb.try_finalize(&b).err(),
        Some(Ok(Error::VotingActive.into()))
    );
}

#[test]
fn no_winner_refunds_funder_and_treasury() {
    let x = setup();
    let proposer = viewer(&x, 0);
    let pid = paid_proposal(&x, &proposer, 3 * USDC);
    let treasury_before = x.v.treasury_total(&x.id, &x.usdc.address);
    // funder is a moderator, not the owner: the refund goes to whoever escrowed
    let m = Address::generate(&x.e);
    x.reg.set_moderator(&x.owner, &x.id, &m, &true);
    mint(&x, &m, 2 * USDC);
    let b = x.cb.create_bounty(
        &m,
        &x.id,
        &s(&x.e, "t"),
        &(2 * USDC),
        &(now(&x) + 100),
        &(now(&x) + 200),
    );
    x.cb.fund_from_proposal(&proposer, &b, &pid);
    // a clip with no votes does not win
    x.cb.submit_clip(&bard(&x), &b, &url(&x));
    after_voting(&x, b);
    x.cb.finalize(&b);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [BountyRefunded {
            bounty_id: b,
            to_funder: 2 * USDC,
            to_treasury: 3 * USDC,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(x.usdc.balance(&m), 2 * USDC);
    assert_eq!(x.usdc.balance(&x.cb.address), 0);
    assert_eq!(
        x.v.treasury_total(&x.id, &x.usdc.address),
        treasury_before + 3 * USDC
    );
    assert_eq!(x.cb.get_bounty(&b).winning_clip, 0);
}

#[test]
fn proposal_reuse_rejected() {
    let x = setup();
    let proposer = viewer(&x, 0);
    let pid = paid_proposal(&x, &proposer, 3 * USDC);
    let b1 = bounty(&x, 0);
    let b2 = bounty(&x, 0);
    x.cb.fund_from_proposal(&x.owner, &b1, &pid);
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &b2, &pid).err(),
        Some(Ok(Error::ProposalUsed.into()))
    );
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &b1, &pid).err(),
        Some(Ok(Error::ProposalUsed.into()))
    );
    assert_eq!(
        x.cb.try_return_proposal_funds(&x.owner, &pid).err(),
        Some(Ok(Error::ProposalUsed.into()))
    );
    // and the other way round
    let pid2 = paid_proposal(&x, &proposer, USDC);
    x.cb.return_proposal_funds(&x.owner, &pid2);
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &b2, &pid2).err(),
        Some(Ok(Error::ProposalUsed.into()))
    );
    assert_eq!(
        x.cb.try_return_proposal_funds(&x.owner, &pid2).err(),
        Some(Ok(Error::ProposalUsed.into()))
    );
}

#[test]
fn fund_from_proposal_checks() {
    let x = setup();
    let proposer = viewer(&x, 0);
    let pid = paid_proposal(&x, &proposer, 3 * USDC);
    let b = bounty(&x, 0);
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &99, &pid).err(),
        Some(Ok(Error::UnknownBounty.into()))
    );
    // neither the proposer nor an operator
    let rando = viewer(&x, 4);
    assert_eq!(
        x.cb.try_fund_from_proposal(&rando, &b, &pid).err(),
        Some(Ok(Error::NotAllowed.into()))
    );
    // a second creator's bounty cannot take this creator's money
    let owner2 = Address::generate(&x.e);
    let id2 = x.reg.register(
        &owner2,
        &s(&x.e, "bob"),
        &Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        },
    );
    let b2 = x.cb.create_bounty(
        &owner2,
        &id2,
        &s(&x.e, "t"),
        &0,
        &(now(&x) + 100),
        &(now(&x) + 200),
    );
    assert_eq!(
        x.cb.try_fund_from_proposal(&owner2, &b2, &pid).err(),
        Some(Ok(Error::WrongCreator.into()))
    );
    // the proposer may attach it, an operator too
    x.cb.fund_from_proposal(&proposer, &b, &pid);
    assert_eq!(x.cb.get_bounty(&b).community_funds, 3 * USDC);
}

#[test]
fn not_a_payout_rejected() {
    let x = setup();
    let proposer = viewer(&x, 0);
    // an Active Spend to the board
    let from = Address::generate(&x.e);
    mint(&x, &from, 3 * USDC);
    x.v.fund_treasury(&from, &x.id, &(3 * USDC), &s(&x.e, "seed"));
    let active = x.t.propose(
        &proposer,
        &x.id,
        &x.usdc.address,
        &x.cb.address,
        &USDC,
        &s(&x.e, "later"),
    );
    // an executed Spend to somebody else
    let other = Address::generate(&x.e);
    let elsewhere = x.t.propose(
        &proposer,
        &x.id,
        &x.usdc.address,
        &other,
        &USDC,
        &s(&x.e, "elsewhere"),
    );
    x.t.vote(&viewer(&x, 16), &elsewhere, &true);
    set_time(&x, now(&x) + PERIOD);
    x.t.execute(&elsewhere);
    let b = bounty(&x, 0);
    for pid in [active, elsewhere] {
        assert_eq!(
            x.cb.try_fund_from_proposal(&x.owner, &b, &pid).err(),
            Some(Ok(Error::NotAPayout.into()))
        );
        assert_eq!(
            x.cb.try_return_proposal_funds(&x.owner, &pid).err(),
            Some(Ok(Error::NotAPayout.into()))
        );
    }
    // a defeated Spend to the board is no payout either
    let lost = x.t.propose(
        &proposer,
        &x.id,
        &x.usdc.address,
        &x.cb.address,
        &USDC,
        &s(&x.e, "lost"),
    );
    x.t.vote(&viewer(&x, 16), &lost, &false);
    set_time(&x, now(&x) + PERIOD);
    x.t.execute(&lost);
    assert_eq!(
        x.cb.try_fund_from_proposal(&x.owner, &b, &lost).err(),
        Some(Ok(Error::NotAPayout.into()))
    );
}

#[test]
fn return_proposal_funds_goes_back_to_treasury() {
    let x = setup();
    let proposer = viewer(&x, 0);
    let pid = paid_proposal(&x, &proposer, 3 * USDC);
    let treasury = x.v.treasury_total(&x.id, &x.usdc.address);
    assert_eq!(
        x.cb.try_return_proposal_funds(&proposer, &pid).err(),
        Some(Ok(Error::NotOperator.into()))
    );
    x.cb.return_proposal_funds(&x.owner, &pid);
    assert_eq!(
        x.e.events().all().filter_by_contract(&x.cb.address),
        [ProposalFundsReturned {
            proposal_id: pid,
            creator_id: x.id,
            amount: 3 * USDC,
        }
        .to_xdr(&x.e, &x.cb.address)]
    );
    assert_eq!(x.usdc.balance(&x.cb.address), 0);
    assert_eq!(
        x.v.treasury_total(&x.id, &x.usdc.address),
        treasury + 3 * USDC
    );
    assert!(x.cb.proposal_used(&pid));
}

#[test]
fn calls_require_caller_auth() {
    let x = setup();
    let b = bounty(&x, 0);
    let (a1, a2) = (bard(&x), bard(&x));
    let c = x.cb.submit_clip(&a1, &b, &url(&x));
    x.e.set_auths(&[]);
    assert!(x.cb.try_hide(&x.owner, &c, &true).is_err());
    assert!(x.cb.try_submit_clip(&a2, &b, &url(&x)).is_err());
}
