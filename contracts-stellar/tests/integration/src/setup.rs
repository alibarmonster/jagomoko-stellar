//! Minimal deployment for the cross-contract tests: only what the quest and battle dispute
//! tests need. Task 10 extends this into a full `deploy_all`.
use character::{Character, CharacterClient};
use common::{
    clients::OracleAsset,
    types::{Role, Split, Verdict},
};
use creator_registry::{CreatorRegistry, CreatorRegistryClient};
use jury::{Jury, JuryClient};
use mock_reflector::MockReflector;
use mock_usdc::{MockUsdc, MockUsdcClient};
use prediction_battle::{PredictionBattle, PredictionBattleClient};
use quest_escrow::{QuestEscrow, QuestEscrowClient};
use soroban_sdk::{
    contractclient,
    testutils::{Address as _, MockAuth, MockAuthInvoke},
    Address, Env, IntoVal, String, Symbol, Val, Vec,
};
use split_vault::{SplitVault, SplitVaultClient};

/// Challenge window and jury vote window in demo mode (StreamQuestDeployer, DEMO_MODE=true).
pub const CHALLENGE_WINDOW: u64 = 120;
pub const VOTE_WINDOW: u64 = 300;
pub const JUROR_MIN_LEVEL: u64 = 2;
pub const JURORS_PER_CASE: u32 = 3;
pub const JUROR_FEE: i128 = 0;
/// One mUSDC (6 decimals).
pub const USDC: i128 = 1_000_000;

/// `grant_role(admin, role, who)`, shared by character, split_vault and jury.
#[contractclient(name = "RolesClient")]
pub trait Roles {
    fn grant_role(env: Env, admin: Address, role: Symbol, who: Address);
}

pub struct Deployed {
    pub e: Env,
    pub admin: Address,
    pub usdc: MockUsdcClient<'static>,
    pub registry: CreatorRegistryClient<'static>,
    pub character: CharacterClient<'static>,
    pub vault: SplitVaultClient<'static>,
    pub jury: JuryClient<'static>,
    pub quest: QuestEscrowClient<'static>,
    pub battle: PredictionBattleClient<'static>,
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

/// Registers the contracts and wires the roles: the quest and the battle hold XP_GRANTER on
/// character and CLIENT on jury; the vault and jury hold XP_GRANTER; the jury holds CSPEND on
/// the vault.
pub fn deploy(e: &Env) -> Deployed {
    let admin = Address::generate(e);
    let usdc_id = e.register(MockUsdc, (&admin,));
    let xlm_id = e
        .register_stellar_asset_contract_v2(admin.clone())
        .address();
    let oracle_id = e.register(MockReflector, (14u32,));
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
            &JUROR_MIN_LEVEL,
            &JURORS_PER_CASE,
            &VOTE_WINDOW,
            &JUROR_FEE,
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
            &CHALLENGE_WINDOW,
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
            &CHALLENGE_WINDOW,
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
    for who in [&vault_id, &jury_id, &quest_id, &battle_id] {
        grant(&chr_id, "XP_GRANTER", who);
    }
    grant(&vault_id, "CSPEND", &jury_id);
    grant(&jury_id, "CLIENT", &quest_id);
    grant(&jury_id, "CLIENT", &battle_id);

    Deployed {
        e: e.clone(),
        usdc: MockUsdcClient::new(e, &usdc_id),
        registry: CreatorRegistryClient::new(e, &reg_id),
        character: CharacterClient::new(e, &chr_id),
        vault: SplitVaultClient::new(e, &vault_id),
        jury: JuryClient::new(e, &jury_id),
        quest: QuestEscrowClient::new(e, &quest_id),
        battle: PredictionBattleClient::new(e, &battle_id),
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
