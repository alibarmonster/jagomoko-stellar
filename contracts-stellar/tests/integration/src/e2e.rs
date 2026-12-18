//! One walk through the whole product over the real contracts, deployed exactly like the
//! testnet (`Config::demo()`): tips in USDC and XLM, a quest, a disputed battle settled by the
//! jury, a treasury spend that funds a clip bounty, and a treasury allocation into the yield
//! pool. Every user signs with an explicit `MockAuth` tree; nothing uses `mock_all_auths`.
use crate::setup::{
    allow, call, deploy_all, vote, Config, Deployed, CHALLENGE_WINDOW, USDC, VOTE_WINDOW,
};
use clip_board::{BountyCreated, BountyFunded, BountyWon, ClipSubmitted, ClipVoted};
use common::{
    resolver::{MarketResolved, OutcomeDisputed, OutcomeProposed},
    types::{Buckets, ProposalKind, ProposalStatus, Role, Verdict, XpKind},
};
use community_treasury::{ProposalCreated, ProposalFinalized, ProposalVoted};
use jury::{CaseOpened, CaseResolved, JurorEnlisted, JurorRewarded};
use practice_faucet::{Claimed, Error as FaucetError};
use prediction_battle::{BattleClaimed, BattleCreated, BattleJoined, BattleSettled};
use quest_escrow::{QuestBacked, QuestClaimed, QuestCreated, QuestSettled};
use soroban_sdk::{
    events::Event,
    testutils::{Address as _, Events, Ledger, MockAuthInvoke},
    token::TokenClient,
    Address, Env, IntoVal, String, Val, Vec,
};
use split_vault::{Deposited, TreasuryFunded, TreasuryInvested, TreasurySpent, TreasuryTargetSet};

const T0: u64 = 1_000_000;
/// 100 XLM in stroops, priced at 0.12 USD (14-decimal oracle price).
const XLM_TIP: i128 = 1_000_000_000;
const XLM_PRICE: i128 = 12_000_000_000_000;
const XLM_TIP_USD: i128 = 12 * USDC;

fn s(e: &Env, text: &str) -> String {
    String::from_str(e, text)
}

/// `who` authorizes exactly `contract.fn_name(args)` (and the calls in `subs` below it).
fn sign(
    d: &Deployed,
    who: &Address,
    contract: &Address,
    fn_name: &str,
    args: Vec<Val>,
    subs: &[MockAuthInvoke],
) {
    allow(&d.e, who, &call(contract, fn_name, args, subs));
}

/// `token.transfer(from, to, amount)`, the pull a contract does on `from`'s behalf.
fn pull<'a>(
    d: &'a Deployed,
    token: &'a Address,
    from: &'a Address,
    to: &'a Address,
    amount: i128,
) -> MockAuthInvoke<'a> {
    call(token, "transfer", (from, to, amount).into_val(&d.e), &[])
}

fn set_time(d: &Deployed, t: u64) {
    d.e.ledger().set_timestamp(t);
}

fn usdc_of(d: &Deployed, who: &Address) -> i128 {
    d.usdc.balance(who)
}

/// Total xp and voting weight of `who`.
fn weight(d: &Deployed, who: &Address) -> u64 {
    d.character.voting_weight(who)
}

fn mint_character(d: &Deployed, who: &Address, role: Role, name: &str) {
    let name = s(&d.e, name);
    sign(
        d,
        who,
        &d.character.address,
        "mint",
        (who, role, &name).into_val(&d.e),
        &[],
    );
    d.character.mint(who, &role, &name);
}

/// The vault holds exactly what its buckets and the strategy's shares add up to.
fn assert_vault_solvent(d: &Deployed, creator_id: u64) {
    let b = d.vault.buckets(&creator_id, &d.usdc.address);
    assert_eq!(
        usdc_of(d, &d.vault.address),
        b.creator + b.treasury + b.community
    );
    let x = d.vault.buckets(&creator_id, &d.xlm);
    assert_eq!(
        TokenClient::new(&d.e, &d.xlm).balance(&d.vault.address),
        x.creator + x.treasury + x.community
    );
}

fn tip_usdc(d: &Deployed, from: &Address, creator_id: u64, amount: i128, memo: &str) {
    let memo = s(&d.e, memo);
    let subs = [pull(d, &d.usdc.address, from, &d.vault.address, amount)];
    sign(
        d,
        from,
        &d.vault.address,
        "deposit",
        (from, creator_id, amount, &memo).into_val(&d.e),
        &subs,
    );
    d.vault.deposit(from, &creator_id, &amount, &memo);
}

fn tip_xlm(d: &Deployed, from: &Address, creator_id: u64, amount: i128, memo: &str) {
    let memo = s(&d.e, memo);
    let subs = [pull(d, &d.xlm, from, &d.vault.address, amount)];
    sign(
        d,
        from,
        &d.vault.address,
        "tip_xlm",
        (from, creator_id, amount, &memo).into_val(&d.e),
        &subs,
    );
    d.vault.tip_xlm(from, &creator_id, &amount, &memo);
}

fn back(d: &Deployed, who: &Address, quest_id: u64, amount: i128) {
    let subs = [pull(d, &d.usdc.address, who, &d.quest.address, amount)];
    sign(
        d,
        who,
        &d.quest.address,
        "back",
        (who, quest_id, amount).into_val(&d.e),
        &subs,
    );
    d.quest.back(who, &quest_id, &amount);
}

fn join(d: &Deployed, who: &Address, battle_id: u64, side: u32, amount: i128) {
    let subs = [pull(d, &d.usdc.address, who, &d.battle.address, amount)];
    sign(
        d,
        who,
        &d.battle.address,
        "join",
        (who, battle_id, side, amount).into_val(&d.e),
        &subs,
    );
    d.battle.join(who, &battle_id, &side, &amount);
}

fn propose_spend(d: &Deployed, who: &Address, creator_id: u64, to: &Address, amount: i128) -> u64 {
    let description = s(&d.e, "Fund the clip bounty");
    sign(
        d,
        who,
        &d.treasury.address,
        "propose",
        (who, creator_id, &d.usdc.address, to, amount, &description).into_val(&d.e),
        &[],
    );
    d.treasury
        .propose(who, &creator_id, &d.usdc.address, to, &amount, &description)
}

fn treasury_vote(d: &Deployed, who: &Address, id: u64, support: bool) {
    sign(
        d,
        who,
        &d.treasury.address,
        "vote",
        (who, id, support).into_val(&d.e),
        &[],
    );
    d.treasury.vote(who, &id, &support);
}

/// Anyone executes a proposal once voting ended; nobody signs (the treasury is the direct
/// invoker of the vault).
fn execute(d: &Deployed, id: u64) {
    d.e.set_auths(&[]);
    d.treasury.execute(&id);
}

#[test]
fn e2e_tip_quest_battle_jury_treasury_clip() {
    let e = Env::default();
    e.ledger().set_timestamp(T0);
    let d = deploy_all(&e, &Config::demo());
    let usdc = d.usdc.address.clone();

    // ---- wiring: what the testnet deploy script must have produced ----
    assert_eq!(d.vault.strategy(), Some(d.pool.address.clone()));
    assert_eq!(d.lst.pool(), Some(d.pool.address.clone()));
    assert_eq!(d.pool.lst_bps(), 3_000);
    for m in [&d.faucet.address, &d.yield_vault.address, &d.lst.address] {
        assert!(d.usdc.is_minter(m));
    }
    assert_eq!(d.jury.jurors_per_case(), 3);

    // ---- 1. creator and characters ----
    let owner = Address::generate(&e);
    let (fan, bard) = (Address::generate(&e), Address::generate(&e));
    let judges: std::vec::Vec<Address> = (0..3).map(|_| Address::generate(&e)).collect();
    let creator_id = d.register_creator(&owner, "alice");
    assert_eq!(creator_id, 1);
    mint_character(&d, &fan, Role::Knight, "fan");
    mint_character(&d, &bard, Role::Bard, "bard");
    assert_eq!(d.character.role_of(&fan), Role::Knight);
    assert_eq!(d.character.role_of(&bard), Role::Bard);

    // ---- 2. practice faucet: 100 mUSDC each, once an hour ----
    for who in [&fan, &bard] {
        sign(
            &d,
            who,
            &d.faucet.address,
            "claim",
            (who,).into_val(&e),
            &[],
        );
        assert_eq!(d.faucet.claim(who), 100 * USDC);
        assert_eq!(
            e.events().all().filter_by_contract(&d.faucet.address),
            [Claimed {
                to: who.clone(),
                amount: 100 * USDC,
            }
            .to_xdr(&e, &d.faucet.address)]
        );
        assert_eq!(usdc_of(&d, who), 100 * USDC);
    }
    sign(
        &d,
        &fan,
        &d.faucet.address,
        "claim",
        (&fan,).into_val(&e),
        &[],
    );
    assert_eq!(
        d.faucet.try_claim(&fan).err(),
        Some(Ok(FaucetError::Cooldown))
    );
    assert_eq!(usdc_of(&d, &fan), 100 * USDC);

    // ---- 3. tip in USDC: 90/5/5, 10 XP per dollar ----
    tip_usdc(&d, &fan, creator_id, 20 * USDC, "gm");
    assert_eq!(
        e.events().all().filter_by_contract(&d.vault.address),
        [Deposited {
            creator_id,
            from: fan.clone(),
            asset: usdc.clone(),
            amount: 20 * USDC,
            usd_value: 20 * USDC,
            creator_cut: 18 * USDC,
            treasury_cut: USDC,
            community_cut: USDC,
            memo: s(&e, "gm"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(usdc_of(&d, &fan), 80 * USDC);
    assert_eq!(d.character.xp_of(&fan), 200);

    // ---- 4. tip in XLM priced by the oracle: 100 XLM at 0.12 = 12 USD ----
    sign(
        &d,
        &d.admin,
        &d.xlm,
        "mint",
        (&fan, XLM_TIP).into_val(&e),
        &[],
    );
    d.xlm_admin.mint(&fan, &XLM_TIP);
    d.reflector.set_price(&XLM_PRICE, &T0);
    assert_eq!(d.vault.quote_xlm(&XLM_TIP), XLM_TIP_USD);
    tip_xlm(&d, &fan, creator_id, XLM_TIP, "xlm gm");
    assert_eq!(
        e.events().all().filter_by_contract(&d.vault.address),
        [Deposited {
            creator_id,
            from: fan.clone(),
            asset: d.xlm.clone(),
            amount: XLM_TIP,
            usd_value: XLM_TIP_USD,
            creator_cut: 900_000_000,
            treasury_cut: 50_000_000,
            community_cut: 50_000_000,
            memo: s(&e, "xlm gm"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(TokenClient::new(&e, &d.xlm).balance(&fan), 0);
    assert_eq!(
        TokenClient::new(&e, &d.xlm).balance(&d.vault.address),
        XLM_TIP
    );
    // 12 USD of XLM tip = 120 XP on top of the 200 from USDC
    assert_eq!(d.character.xp_of(&fan), 320);
    assert_vault_solvent(&d, creator_id);

    // ---- 5. the jury pool: the demo admin grants judges level 5 (1600 XP) ----
    for j in &judges {
        mint_character(&d, j, Role::Judge, "judge");
        assert!(!d.jury.is_eligible(j));
        sign(
            &d,
            &d.admin,
            &d.character.address,
            "grant_xp",
            (&d.admin, j, 1_600u64, XpKind::Tip).into_val(&e),
            &[],
        );
        assert_eq!(
            d.character.grant_xp(&d.admin, j, &1_600, &XpKind::Tip),
            1_600
        );
        assert_eq!(d.character.level_of(j), 5);
        sign(&d, j, &d.jury.address, "enlist", (j,).into_val(&e), &[]);
        d.jury.enlist(j);
        assert_eq!(
            e.events().all().filter_by_contract(&d.jury.address),
            [JurorEnlisted { juror: j.clone() }.to_xdr(&e, &d.jury.address)]
        );
        assert!(d.jury.is_eligible(j));
    }
    assert_eq!(d.jury.pool_size(), 3);

    // ---- 6. a quest that succeeds without a dispute ----
    let title = s(&e, "No-hit run");
    let deadline = T0 + 3_600;
    sign(
        &d,
        &owner,
        &d.quest.address,
        "create_quest",
        (&owner, creator_id, &title, deadline).into_val(&e),
        &[],
    );
    let quest_id = d.quest.create_quest(&owner, &creator_id, &title, &deadline);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [QuestCreated {
            quest_id,
            creator_id,
            title,
            goal_deadline: deadline,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    back(&d, &fan, quest_id, 50 * USDC);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [QuestBacked {
            quest_id,
            backer: fan.clone(),
            amount: 50 * USDC,
            new_pool: 50 * USDC,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    back(&d, &bard, quest_id, 30 * USDC);
    assert_eq!(d.usdc.balance(&d.quest.address), 80 * USDC);
    // the Knight's specialty is Back: 500 x 1.5; the Bard gets 300 plain
    assert_eq!(d.character.xp_of(&fan), 320 + 750);
    assert_eq!(d.character.xp_of(&bard), 300);

    let proof = s(&e, "https://clips.example/vod/1");
    sign(
        &d,
        &owner,
        &d.quest.address,
        "propose_outcome",
        (&owner, quest_id, true, &proof).into_val(&e),
        &[],
    );
    d.quest.propose_outcome(&owner, &quest_id, &true, &proof);
    assert_eq!(
        e.events().all().filter_by_contract(&d.quest.address),
        [OutcomeProposed {
            market_id: quest_id,
            verdict: Verdict::Yes as u32,
            proposer: owner.clone(),
            proof_uri: proof,
            challenge_deadline: T0 + CHALLENGE_WINDOW,
        }
        .to_xdr(&e, &d.quest.address)]
    );
    set_time(&d, T0 + CHALLENGE_WINDOW);
    e.set_auths(&[]);
    d.quest.finalize(&quest_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.quest.address),
        [
            MarketResolved {
                market_id: quest_id,
                verdict: Verdict::Yes as u32,
            }
            .to_xdr(&e, &d.quest.address),
            QuestSettled {
                quest_id,
                verdict: Verdict::Yes as u32,
                to_creator_vault: 80 * USDC,
                to_treasury: 0,
                refundable: 0,
            }
            .to_xdr(&e, &d.quest.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [Deposited {
            creator_id,
            from: d.quest.address.clone(),
            asset: usdc.clone(),
            amount: 80 * USDC,
            usd_value: 80 * USDC,
            creator_cut: 72 * USDC,
            treasury_cut: 4 * USDC,
            community_cut: 4 * USDC,
            memo: s(&e, "Quest complete: No-hit run"),
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(d.usdc.balance(&d.quest.address), 0);
    // a successful quest refunds nothing; backers only get the completion bonus
    for (who, xp_bonus) in [(&fan, 37u64), (&bard, 25)] {
        let before = d.character.xp_of(who);
        sign(
            &d,
            who,
            &d.quest.address,
            "claim",
            (who, quest_id).into_val(&e),
            &[],
        );
        assert_eq!(d.quest.claim(who, &quest_id), 0);
        assert_eq!(
            e.events().all().filter_by_contract(&d.quest.address),
            [QuestClaimed {
                quest_id,
                backer: who.clone(),
                refund: 0,
            }
            .to_xdr(&e, &d.quest.address)]
        );
        // 25 XP, x1.5 for the Knight (floored)
        assert_eq!(d.character.xp_of(who), before + xp_bonus);
    }
    assert_eq!(
        d.vault.buckets(&creator_id, &usdc),
        Buckets {
            creator: 18 * USDC + 72 * USDC,
            treasury: USDC + 4 * USDC,
            community: USDC + 4 * USDC,
        }
    );
    assert_vault_solvent(&d, creator_id);

    // ---- 7. a prediction battle, disputed and settled by the jury ----
    let close = T0 + 600;
    let (question, side_a, side_b) = (s(&e, "Win the match?"), s(&e, "Win"), s(&e, "Lose"));
    sign(
        &d,
        &owner,
        &d.battle.address,
        "create_battle",
        (
            &owner, creator_id, &question, &side_a, &side_b, close, false,
        )
            .into_val(&e),
        &[],
    );
    let battle_id = d.battle.create_battle(
        &owner,
        &creator_id,
        &question,
        &side_a,
        &side_b,
        &close,
        &false,
    );
    assert_eq!(
        e.events().all().filter_by_contract(&d.battle.address),
        [BattleCreated {
            battle_id,
            creator_id,
            question,
            side_a,
            side_b,
            close_time: close,
            points_mode: false,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    // the fan bets 30 on B, the bard 50 on A
    join(&d, &fan, battle_id, 1, 30 * USDC);
    assert_eq!(
        e.events().all().filter_by_contract(&d.battle.address),
        [BattleJoined {
            battle_id,
            player: fan.clone(),
            side: 1,
            amount: 30 * USDC,
            pool_a: 0,
            pool_b: 30 * USDC,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    join(&d, &bard, battle_id, 0, 50 * USDC);
    assert_eq!(d.usdc.balance(&d.battle.address), 80 * USDC);
    assert_eq!(usdc_of(&d, &fan), 0);
    assert_eq!(usdc_of(&d, &bard), 20 * USDC);

    set_time(&d, close);
    let proof = s(&e, "https://clips.example/vod/2");
    sign(
        &d,
        &owner,
        &d.battle.address,
        "propose_outcome",
        (&owner, battle_id, true, &proof).into_val(&e),
        &[],
    );
    d.battle.propose_outcome(&owner, &battle_id, &true, &proof);
    // the fan disputes the claim "side A won" just before the window closes
    let dispute_at = close + CHALLENGE_WINDOW - 1;
    set_time(&d, dispute_at);
    sign(
        &d,
        &fan,
        &d.battle.address,
        "dispute",
        (&fan, battle_id).into_val(&e),
        &[],
    );
    d.battle.dispute(&fan, &battle_id);
    let events = e.events().all();
    let case_id = d.battle.resolution_of(&battle_id).case_id;
    let case = d.jury.get_case(&case_id);
    assert_eq!(case.jurors.len(), 3);
    for j in &judges {
        assert!(case.jurors.contains(j));
    }
    assert_eq!(
        events.filter_by_contract(&d.battle.address),
        [OutcomeDisputed {
            market_id: battle_id,
            disputer: fan.clone(),
            case_id,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    assert_eq!(
        events.filter_by_contract(&d.jury.address),
        [CaseOpened {
            case_id,
            client: d.battle.address.clone(),
            market_id: battle_id,
            creator_id,
            jurors: case.jurors.clone(),
            deadline: dispute_at + VOTE_WINDOW,
        }
        .to_xdr(&e, &d.jury.address)]
    );

    // 2 No (side B wins), 1 Yes
    let seated: std::vec::Vec<Address> = case.jurors.iter().collect();
    vote(&d, &seated[0], case_id, Verdict::No);
    vote(&d, &seated[1], case_id, Verdict::No);
    vote(&d, &seated[2], case_id, Verdict::Yes);
    e.set_auths(&[]);
    d.jury.resolve(&case_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.jury.address),
        [
            JurorRewarded {
                case_id,
                juror: seated[0].clone(),
                fee: 500_000,
            }
            .to_xdr(&e, &d.jury.address),
            JurorRewarded {
                case_id,
                juror: seated[1].clone(),
                fee: 500_000,
            }
            .to_xdr(&e, &d.jury.address),
            CaseResolved {
                case_id,
                verdict: Verdict::No as u32,
                yes_votes: 1,
                no_votes: 2,
            }
            .to_xdr(&e, &d.jury.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.battle.address),
        [
            MarketResolved {
                market_id: battle_id,
                verdict: Verdict::No as u32,
            }
            .to_xdr(&e, &d.battle.address),
            BattleSettled {
                battle_id,
                verdict: Verdict::No as u32,
                refund_all: false,
                to_treasury: USDC,
                winnings: 49 * USDC,
            }
            .to_xdr(&e, &d.battle.address),
        ]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [
            // the two majority jurors are paid 0.5 USDC each from the community pool; the
            // battle's 2% cut (1 USDC of the 50 lost) lands in the treasury
            split_vault::CommunitySpent {
                creator_id,
                to: seated[0].clone(),
                amount: 500_000,
            }
            .to_xdr(&e, &d.vault.address),
            split_vault::CommunitySpent {
                creator_id,
                to: seated[1].clone(),
                amount: 500_000,
            }
            .to_xdr(&e, &d.vault.address),
            TreasuryFunded {
                creator_id,
                from: d.battle.address.clone(),
                amount: USDC,
                reason: s(&e, "Battle cut"),
            }
            .to_xdr(&e, &d.vault.address),
        ]
    );
    assert_eq!(usdc_of(&d, &seated[0]), 500_000);
    assert_eq!(usdc_of(&d, &seated[1]), 500_000);
    assert_eq!(usdc_of(&d, &seated[2]), 0);
    // majority 1600 + 100 x 1.5, minority 1600 - 50
    assert_eq!(d.character.xp_of(&seated[0]), 1_750);
    assert_eq!(d.character.xp_of(&seated[1]), 1_750);
    assert_eq!(d.character.xp_of(&seated[2]), 1_550);
    assert_eq!(
        d.vault.buckets(&creator_id, &usdc),
        Buckets {
            creator: 90 * USDC,
            treasury: 6 * USDC,
            community: 5 * USDC - USDC,
        }
    );

    // the fan wins 30 + 49 and 50 + 490 XP; the bard lost
    let fan_xp = d.character.xp_of(&fan);
    sign(
        &d,
        &fan,
        &d.battle.address,
        "claim",
        (&fan, battle_id).into_val(&e),
        &[],
    );
    assert_eq!(d.battle.claim(&fan, &battle_id), (79 * USDC, 540));
    assert_eq!(
        e.events().all().filter_by_contract(&d.battle.address),
        [BattleClaimed {
            battle_id,
            player: fan.clone(),
            payout: 79 * USDC,
            xp: 540,
        }
        .to_xdr(&e, &d.battle.address)]
    );
    assert_eq!(d.character.xp_of(&fan), fan_xp + 540);
    assert_eq!(usdc_of(&d, &fan), 79 * USDC);
    assert_eq!(d.usdc.balance(&d.battle.address), 0);
    sign(
        &d,
        &bard,
        &d.battle.address,
        "claim",
        (&bard, battle_id).into_val(&e),
        &[],
    );
    assert_eq!(
        d.battle.try_claim(&bard, &battle_id).err(),
        Some(Ok(prediction_battle::Error::NothingToClaim.into()))
    );
    assert_vault_solvent(&d, creator_id);

    // ---- 8. treasury spend: the community funds a clip bounty ----
    let treasury_usdc = d.vault.treasury_total(&creator_id, &usdc);
    assert_eq!(treasury_usdc, 6 * USDC);
    let reward = 4 * USDC;
    let t1 = dispute_at + 10;
    set_time(&d, t1);
    let spend_id = propose_spend(&d, &fan, creator_id, &d.clips.address, reward);
    assert_eq!(
        e.events().all().filter_by_contract(&d.treasury.address),
        [ProposalCreated {
            proposal_id: spend_id,
            creator_id,
            proposer: fan.clone(),
            kind: ProposalKind::Spend as u32,
            asset: usdc.clone(),
            recipient: Some(d.clips.address.clone()),
            amount: reward,
            description: s(&e, "Fund the clip bounty"),
            ends_at: t1 + 86_400,
        }
        .to_xdr(&e, &d.treasury.address)]
    );
    for who in [&fan, &bard] {
        let w = weight(&d, who);
        treasury_vote(&d, who, spend_id, true);
        assert_eq!(
            e.events().all().filter_by_contract(&d.treasury.address),
            [ProposalVoted {
                proposal_id: spend_id,
                voter: who.clone(),
                support: true,
                weight: w,
            }
            .to_xdr(&e, &d.treasury.address)]
        );
    }
    // voting is still open, so nobody can execute yet
    assert_eq!(
        d.treasury.try_execute(&spend_id).err(),
        Some(Ok(community_treasury::Error::VotingActive.into()))
    );
    set_time(&d, t1 + 86_400);
    execute(&d, spend_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.treasury.address),
        [ProposalFinalized {
            proposal_id: spend_id,
            status: ProposalStatus::Executed as u32,
        }
        .to_xdr(&e, &d.treasury.address)]
    );
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [TreasurySpent {
            creator_id,
            to: d.clips.address.clone(),
            asset: usdc.clone(),
            amount: reward,
        }
        .to_xdr(&e, &d.vault.address)]
    );
    assert_eq!(usdc_of(&d, &d.clips.address), reward);
    assert_eq!(d.vault.treasury_total(&creator_id, &usdc), 2 * USDC);
    assert_vault_solvent(&d, creator_id);

    // ---- 9. clip bounty funded by that proposal, won by the bard ----
    let t2 = t1 + 86_400;
    let (submit_end, vote_end) = (t2 + 3_600, t2 + 7_200);
    let bounty_title = s(&e, "Best clutch clip");
    sign(
        &d,
        &owner,
        &d.clips.address,
        "create_bounty",
        (
            &owner,
            creator_id,
            &bounty_title,
            0i128,
            submit_end,
            vote_end,
        )
            .into_val(&e),
        &[],
    );
    let bounty_id = d.clips.create_bounty(
        &owner,
        &creator_id,
        &bounty_title,
        &0,
        &submit_end,
        &vote_end,
    );
    assert_eq!(
        e.events().all().filter_by_contract(&d.clips.address),
        [BountyCreated {
            bounty_id,
            creator_id,
            by: owner.clone(),
            title: bounty_title,
            reward: 0,
            submit_end,
            vote_end,
        }
        .to_xdr(&e, &d.clips.address)]
    );
    sign(
        &d,
        &owner,
        &d.clips.address,
        "fund_from_proposal",
        (&owner, bounty_id, spend_id).into_val(&e),
        &[],
    );
    d.clips.fund_from_proposal(&owner, &bounty_id, &spend_id);
    assert_eq!(
        e.events().all().filter_by_contract(&d.clips.address),
        [BountyFunded {
            bounty_id,
            proposal_id: spend_id,
            amount: reward,
        }
        .to_xdr(&e, &d.clips.address)]
    );
    let url = s(&e, "https://clips.example/clip/1");
    sign(
        &d,
        &bard,
        &d.clips.address,
        "submit_clip",
        (&bard, bounty_id, &url).into_val(&e),
        &[],
    );
    let clip_id = d.clips.submit_clip(&bard, &bounty_id, &url);
    assert_eq!(
        e.events().all().filter_by_contract(&d.clips.address),
        [ClipSubmitted {
            clip_id,
            bounty_id,
            author: bard.clone(),
            url,
        }
        .to_xdr(&e, &d.clips.address)]
    );
    set_time(&d, submit_end);
    let fan_weight = weight(&d, &fan);
    sign(
        &d,
        &fan,
        &d.clips.address,
        "vote",
        (&fan, clip_id).into_val(&e),
        &[],
    );
    d.clips.vote(&fan, &clip_id);
    assert_eq!(
        e.events().all().filter_by_contract(&d.clips.address),
        [ClipVoted {
            clip_id,
            bounty_id,
            voter: fan.clone(),
            weight: fan_weight,
        }
        .to_xdr(&e, &d.clips.address)]
    );
    assert_eq!(d.clips.get_clip(&clip_id).weight, fan_weight);
    set_time(&d, vote_end);
    let bard_xp = d.character.xp_of(&bard);
    e.set_auths(&[]);
    d.clips.finalize(&bounty_id);
    assert_eq!(
        e.events().all().filter_by_contract(&d.clips.address),
        [BountyWon {
            bounty_id,
            clip_id,
            author: bard.clone(),
            amount: reward,
        }
        .to_xdr(&e, &d.clips.address)]
    );
    assert_eq!(usdc_of(&d, &bard), 20 * USDC + reward);
    assert_eq!(usdc_of(&d, &d.clips.address), 0);
    // Bard specialty is Clip: win 300 x 1.5 = 450 (no clip votes for the bard are pending)
    assert_eq!(d.character.xp_of(&bard), bard_xp + 450);

    // ---- 10. allocate 30% of the treasury to the yield pool ----
    let t3 = vote_end;
    let description = s(&e, "Put 30% to work");
    sign(
        &d,
        &fan,
        &d.treasury.address,
        "propose_allocation",
        (&fan, creator_id, 3_000u32, &description).into_val(&e),
        &[],
    );
    let alloc_id = d
        .treasury
        .propose_allocation(&fan, &creator_id, &3_000, &description);
    assert_eq!(
        e.events().all().filter_by_contract(&d.treasury.address),
        [ProposalCreated {
            proposal_id: alloc_id,
            creator_id,
            proposer: fan.clone(),
            kind: ProposalKind::Allocate as u32,
            asset: usdc.clone(),
            recipient: None,
            amount: 3_000,
            description,
            ends_at: t3 + 86_400,
        }
        .to_xdr(&e, &d.treasury.address)]
    );
    treasury_vote(&d, &fan, alloc_id, true);
    treasury_vote(&d, &bard, alloc_id, true);
    set_time(&d, t3 + 86_400);
    execute(&d, alloc_id);
    let events = e.events().all();
    assert_eq!(
        events.filter_by_contract(&d.treasury.address),
        [ProposalFinalized {
            proposal_id: alloc_id,
            status: ProposalStatus::Executed as u32,
        }
        .to_xdr(&e, &d.treasury.address)]
    );
    // 2 USDC treasury x 30% = 0.6 USDC moves into the pool, for as many pool shares
    let invested = 600_000;
    let shares = d.pool.balance(&d.vault.address);
    assert_eq!(
        events.filter_by_contract(&d.vault.address),
        [
            TreasuryTargetSet {
                creator_id,
                bps: 3_000,
            }
            .to_xdr(&e, &d.vault.address),
            TreasuryInvested {
                creator_id,
                assets: invested,
                shares,
            }
            .to_xdr(&e, &d.vault.address),
        ]
    );
    assert_eq!(d.vault.treasury_target_bps(&creator_id), 3_000);
    assert_eq!(
        d.vault.buckets(&creator_id, &usdc).treasury,
        2 * USDC - invested
    );
    // the pool put 30% of the deposit into liquid staking on arrival (0.2% instant fee on
    // that 180_000 leg), so what the treasury can redeem is a little under what went in
    let lst_fee = 360;
    assert_eq!(d.pool.lst_value(), 180_000 - lst_fee);
    assert_eq!(d.pool.stable_value(), 420_000);
    assert_eq!(d.pool.total_assets(), invested - lst_fee);
    assert_eq!(d.vault.invested_value(&creator_id), invested - lst_fee);
    assert_eq!(
        d.vault.treasury_total(&creator_id, &usdc),
        2 * USDC - lst_fee
    );
    assert_vault_solvent(&d, creator_id);

    // the pool is already at its 30% mix, so anyone's rebalance finds nothing to move
    e.set_auths(&[]);
    assert!(!d.pool.rebalance_mix());
}
