//! Full deployment for the cross-contract tests: every jagomoko contract, wired exactly as the
//! testnet deploy script (Task 11) does it. See [`deploy_all`] for the wiring list.
use character::{Character, CharacterClient};
use clip_board::{ClipBoard, ClipBoardClient};
use common::{
    clients::OracleAsset,
    types::{Role, Split, Verdict},
};
use community_treasury::{CommunityTreasury, CommunityTreasuryClient};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use jury::{Jury, JuryClient};
use mock_lst_leg::{MockLstLeg, MockLstLegClient};
use mock_reflector::{MockReflector, MockReflectorClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use mock_yield_vault::{MockYieldVault, MockYieldVaultClient};
use pool_vault::{PoolVault, PoolVaultClient};
use practice_faucet::{PracticeFaucet, PracticeFaucetClient};
use prediction_battle::{PredictionBattle, PredictionBattleClient};
use quest_escrow::{QuestEscrow, QuestEscrowClient};
use soroban_sdk::{
    contractclient,
    testutils::{Address as _, MockAuth, MockAuthInvoke},
    token::StellarAssetClient,
    Address, Env, IntoVal, String, Symbol, Val, Vec,
};
use split_vault::{SplitVault, SplitVaultClient};

/// Challenge window and jury vote window in demo mode (StreamQuestDeployer, DEMO_MODE=true).
pub const CHALLENGE_WINDOW: u64 = 120;
pub const VOTE_WINDOW: u64 = 300;
/// One mUSDC (6 decimals).
pub const USDC: i128 = 1_000_000;

/// `grant_role(admin, role, who)`, shared by character, split_vault and jury.
#[contractclient(name = "RolesClient")]
pub trait Roles {
    fn grant_role(env: Env, admin: Address, role: Symbol, who: Address);
}

/// Deploy parameters (constructor arguments and the demo switch).
#[derive(Clone, Debug)]
pub struct Config {
    pub jury_min_level: u64,
    pub jurors_per_case: u32,
    pub vote_window: u64,
    pub juror_fee: i128,
    pub quest_challenge_window: u64,
    pub battle_challenge_window: u64,
    pub treasury_voting_period: u64,
    pub treasury_quorum: u64,
    pub yield_apr_bps: u32,
    pub lst_apr_bps: u32,
    pub lst_instant_fee_bps: u32,
    pub pool_lst_bps: u32,
    pub reflector_decimals: u32,
    /// Also grant XP_GRANTER to the admin, so the seed script can give demo judges enough XP.
    pub demo_xp_granter: bool,
}

impl Config {
    /// The values the testnet deploy uses (StreamQuestDeployer.sol and Deploy.s.sol with
    /// DEMO_MODE=true).
    pub fn demo() -> Self {
        Config {
            jury_min_level: 5,
            jurors_per_case: 3,
            vote_window: VOTE_WINDOW,
            juror_fee: 500_000,
            quest_challenge_window: CHALLENGE_WINDOW,
            battle_challenge_window: CHALLENGE_WINDOW,
            treasury_voting_period: 86_400,
            treasury_quorum: 10,
            yield_apr_bps: 800,
            lst_apr_bps: 1_000,
            lst_instant_fee_bps: 20,
            pool_lst_bps: 3_000,
            reflector_decimals: 14,
            demo_xp_granter: true,
        }
    }

    /// The demo values with an easy jury for the dispute tests: judges only need level 2 (one
    /// 10 USDC tip) and get no fee. No admin XP granter.
    pub fn quick_jury() -> Self {
        Config {
            jury_min_level: 2,
            juror_fee: 0,
            demo_xp_granter: false,
            ..Self::demo()
        }
    }
}

/// Every deployed contract, with the accounts the deploy uses.
pub struct Deployed {
    pub e: Env,
    pub admin: Address,
    pub usdc: MockUsdcClient<'static>,
    /// The native XLM Stellar Asset Contract (a test SAC here).
    pub xlm: Address,
    pub xlm_admin: StellarAssetClient<'static>,
    pub reflector: MockReflectorClient<'static>,
    pub registry: CreatorRegistryClient<'static>,
    pub character: CharacterClient<'static>,
    pub vault: SplitVaultClient<'static>,
    pub jury: JuryClient<'static>,
    pub quest: QuestEscrowClient<'static>,
    pub battle: PredictionBattleClient<'static>,
    pub treasury: CommunityTreasuryClient<'static>,
    pub clips: ClipBoardClient<'static>,
    pub faucet: PracticeFaucetClient<'static>,
    pub yield_vault: MockYieldVaultClient<'static>,
    pub lst: MockLstLegClient<'static>,
    pub pool: PoolVaultClient<'static>,
}

/// A call `contract.fn_name(args)` that an address authorizes, with the calls below it.
pub fn call<'a>(
    contract: &'a Address,
    fn_name: &'a str,
    args: Vec<Val>,
    sub_invokes: &'a [MockAuthInvoke<'a>],
) -> MockAuthInvoke<'a> {
    MockAuthInvoke {
        contract,
        fn_name,
        args,
        sub_invokes,
    }
}

/// Makes `who` authorize exactly the tree `invoke` for the next invocation (and nothing else).
pub fn allow(e: &Env, who: &Address, invoke: &MockAuthInvoke) {
    e.mock_auths(&[MockAuth {
        address: who,
        invoke,
    }]);
}

/// Registers every contract and wires them the way the testnet deploy script does. This list
/// is the contract Task 11's script mirrors; every grant is signed by `admin`:
///
/// 1. `XP_GRANTER` on character -> split_vault, quest_escrow, prediction_battle, jury,
///    community_treasury, clip_board.
/// 2. `CLIENT` on jury -> quest_escrow, prediction_battle.
/// 3. `TSPEND` on split_vault -> community_treasury.
/// 4. `CSPEND` on split_vault -> jury.
/// 5. mUSDC minter -> practice_faucet, mock_yield_vault, mock_lst_leg
///    (`mock_usdc.set_minter(admin, who, true)`).
/// 6. `mock_lst_leg.bind(admin, pool_vault)`.
/// 7. `split_vault.set_strategy(admin, Some(pool_vault))`; the pool's depositor is
///    split_vault and its stable leg is mock_yield_vault.
///
/// Demo extra: when `cfg.demo_xp_granter` is set, `XP_GRANTER` on character -> admin as well.
///
/// Constructor order: mock_usdc, XLM SAC, mock_reflector, creator_registry, character,
/// split_vault, jury, quest_escrow, prediction_battle, community_treasury, clip_board,
/// practice_faucet, mock_yield_vault, mock_lst_leg, pool_vault.
pub fn deploy_all(e: &Env, cfg: &Config) -> Deployed {
    let admin = Address::generate(e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let oracle_id = e.register(MockReflector, (cfg.reflector_decimals,));
    let reg_id = e.register(CreatorRegistry, ());
    let chr_id = e.register(Character, (&admin,));
    let vault_id = e.register(
        SplitVault,
        (
            &admin,
            &usdc_id,
            &xlm_id,
            &reg_id,
            &chr_id,
            &oracle_id,
            &OracleAsset::Other(Symbol::new(e, "XLM")),
        ),
    );
    let jury_id = e.register(
        Jury,
        (
            &admin,
            &chr_id,
            &vault_id,
            &cfg.jury_min_level,
            &cfg.jurors_per_case,
            &cfg.vote_window,
            &cfg.juror_fee,
        ),
    );
    let quest_id = e.register(
        QuestEscrow,
        (
            &usdc_id,
            &reg_id,
            &chr_id,
            &vault_id,
            &jury_id,
            &cfg.quest_challenge_window,
        ),
    );
    let battle_id = e.register(
        PredictionBattle,
        (
            &usdc_id,
            &reg_id,
            &chr_id,
            &vault_id,
            &jury_id,
            &cfg.battle_challenge_window,
        ),
    );
    let treasury_id = e.register(
        CommunityTreasury,
        (
            &reg_id,
            &chr_id,
            &vault_id,
            &cfg.treasury_voting_period,
            &cfg.treasury_quorum,
        ),
    );
    let clips_id = e.register(
        ClipBoard,
        (&usdc_id, &reg_id, &chr_id, &vault_id, &treasury_id),
    );
    let faucet_id = e.register(PracticeFaucet, (&usdc_id,));
    let yield_id = e.register(MockYieldVault, (&admin, &usdc_id, &cfg.yield_apr_bps));
    let lst_id = e.register(
        MockLstLeg,
        (&admin, &usdc_id, &cfg.lst_apr_bps, &cfg.lst_instant_fee_bps),
    );
    let pool_id = e.register(
        PoolVault,
        (
            &admin,
            &usdc_id,
            &yield_id,
            &lst_id,
            &vault_id,
            &cfg.pool_lst_bps,
        ),
    );

    let grant = |contract: &Address, role: &str, who: &Address| {
        let role = Symbol::new(e, role);
        allow(
            e,
            &admin,
            &call(
                contract,
                "grant_role",
                (&admin, &role, who).into_val(e),
                &[],
            ),
        );
        RolesClient::new(e, contract).grant_role(&admin, &role, who);
    };
    // 1. XP_GRANTER on character
    for who in [
        &vault_id,
        &quest_id,
        &battle_id,
        &jury_id,
        &treasury_id,
        &clips_id,
    ] {
        grant(&chr_id, "XP_GRANTER", who);
    }
    // 2. CLIENT on jury
    grant(&jury_id, "CLIENT", &quest_id);
    grant(&jury_id, "CLIENT", &battle_id);
    // 3. TSPEND and 4. CSPEND on split_vault
    grant(&vault_id, "TSPEND", &treasury_id);
    grant(&vault_id, "CSPEND", &jury_id);
    // 5. mUSDC minters
    for who in [&faucet_id, &yield_id, &lst_id] {
        allow(
            e,
            &admin,
            &call(&usdc_id, "set_minter", (&admin, who, true).into_val(e), &[]),
        );
        MockUsdcClient::new(e, &usdc_id).set_minter(&admin, who, &true);
    }
    // 6. bind the LST leg to the pool
    allow(
        e,
        &admin,
        &call(&lst_id, "bind", (&admin, &pool_id).into_val(e), &[]),
    );
    MockLstLegClient::new(e, &lst_id).bind(&admin, &pool_id);
    // 7. the pool is the vault's strategy
    let strategy = Some(pool_id.clone());
    allow(
        e,
        &admin,
        &call(
            &vault_id,
            "set_strategy",
            (&admin, &strategy).into_val(e),
            &[],
        ),
    );
    SplitVaultClient::new(e, &vault_id).set_strategy(&admin, &strategy);
    // demo extra
    if cfg.demo_xp_granter {
        grant(&chr_id, "XP_GRANTER", &admin);
    }

    Deployed {
        e: e.clone(),
        usdc: MockUsdcClient::new(e, &usdc_id),
        xlm_admin: StellarAssetClient::new(e, &xlm_id),
        xlm: xlm_id,
        reflector: MockReflectorClient::new(e, &oracle_id),
        registry: CreatorRegistryClient::new(e, &reg_id),
        character: CharacterClient::new(e, &chr_id),
        vault: SplitVaultClient::new(e, &vault_id),
        jury: JuryClient::new(e, &jury_id),
        quest: QuestEscrowClient::new(e, &quest_id),
        battle: PredictionBattleClient::new(e, &battle_id),
        treasury: CommunityTreasuryClient::new(e, &treasury_id),
        clips: ClipBoardClient::new(e, &clips_id),
        faucet: PracticeFaucetClient::new(e, &faucet_id),
        yield_vault: MockYieldVaultClient::new(e, &yield_id),
        lst: MockLstLegClient::new(e, &lst_id),
        pool: PoolVaultClient::new(e, &pool_id),
        admin,
    }
}

impl Deployed {
    pub fn mint_usdc(&self, to: &Address, amount: i128) {
        let e = &self.e;
        allow(
            e,
            &self.admin,
            &call(
                &self.usdc.address,
                "mint",
                (&self.admin, to, amount).into_val(e),
                &[],
            ),
        );
        self.usdc.mint(&self.admin, to, &amount);
    }

    /// Registers a creator owned by `owner` with split 90/5/5.
    pub fn register_creator(&self, owner: &Address, handle: &str) -> u64 {
        let e = &self.e;
        let handle = String::from_str(e, handle);
        let split = Split {
            creator_bps: 9000,
            treasury_bps: 500,
            community_bps: 500,
        };
        allow(
            e,
            owner,
            &call(
                &self.registry.address,
                "register",
                (owner, &handle, &split).into_val(e),
                &[],
            ),
        );
        self.registry.register(owner, &handle, &split)
    }

    /// `from` tips `creator_id` in USDC through the vault (authorizing the token pull).
    pub fn tip(&self, from: &Address, creator_id: u64, amount: i128) {
        let e = &self.e;
        let memo = String::from_str(e, "gm");
        let pull = [call(
            &self.usdc.address,
            "transfer",
            (from, &self.vault.address, amount).into_val(e),
            &[],
        )];
        allow(
            e,
            from,
            &call(
                &self.vault.address,
                "deposit",
                (from, creator_id, amount, &memo).into_val(e),
                &pull,
            ),
        );
        self.vault.deposit(from, &creator_id, &amount, &memo);
    }
}

/// Mints a Judge character for `who`, tips the creator 10 USDC (100 Tip XP -> level 2) and
/// enlists in the jury pool.
pub fn become_judge(d: &Deployed, who: &Address, creator_id: u64) {
    let e = &d.e;
    let name = String::from_str(e, "judge");
    allow(
        e,
        who,
        &call(
            &d.character.address,
            "mint",
            (who, Role::Judge, &name).into_val(e),
            &[],
        ),
    );
    d.character.mint(who, &Role::Judge, &name);
    d.mint_usdc(who, 10 * USDC);
    d.tip(who, creator_id, 10 * USDC);
    allow(
        e,
        who,
        &call(&d.jury.address, "enlist", (who,).into_val(e), &[]),
    );
    d.jury.enlist(who);
}

pub fn vote(d: &Deployed, juror: &Address, case_id: u64, verdict: Verdict) {
    let e = &d.e;
    allow(
        e,
        juror,
        &call(
            &d.jury.address,
            "vote",
            (juror, case_id, verdict).into_val(e),
            &[],
        ),
    );
    d.jury.vote(juror, &case_id, &verdict);
}
