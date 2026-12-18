use crate::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    contract, contractimpl,
    testutils::{Address as _, Ledger},
    token::TokenClient,
    Address, Env, MuxedAddress,
};

fn setup() -> (Env, Address, MockUsdcClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let id = env.register(MockUsdc, (&admin,));
    let client = MockUsdcClient::new(&env, &id);
    (env, admin, client)
}

#[test]
fn decimals_is_6() {
    let (env, _admin, c) = setup();
    assert_eq!(c.decimals(), 6);
    assert_eq!(c.name(), soroban_sdk::String::from_str(&env, "Mock USDC"));
    assert_eq!(c.symbol(), soroban_sdk::String::from_str(&env, "mUSDC"));
}

#[test]
fn mint_by_minter_only() {
    let (env, admin, c) = setup();
    let user = Address::generate(&env);
    let minter = Address::generate(&env);
    let stranger = Address::generate(&env);

    // admin can mint
    c.mint(&admin, &user, &5);
    assert_eq!(c.balance(&user), 5);

    // stranger cannot
    assert!(c.try_mint(&stranger, &user, &5).is_err());

    // admin grants, minter can mint; then revoke
    c.set_minter(&admin, &minter, &true);
    c.mint(&minter, &user, &7);
    assert_eq!(c.balance(&user), 12);
    c.set_minter(&admin, &minter, &false);
    assert!(c.try_mint(&minter, &user, &1).is_err());

    // only admin can set minters
    assert!(c.try_set_minter(&stranger, &stranger, &true).is_err());
}

#[test]
fn transfer_moves_balance() {
    let (env, admin, c) = setup();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    c.mint(&admin, &a, &100);
    c.transfer(&a, &b, &40);
    assert_eq!(c.balance(&a), 60);
    assert_eq!(c.balance(&b), 40);
    assert!(c.try_transfer(&a, &b, &1_000).is_err());
}

#[test]
fn transfer_rejects_non_positive() {
    let (env, admin, c) = setup();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    c.mint(&admin, &a, &100);
    assert!(c.try_transfer(&a, &b, &0).is_err());
    assert!(c.try_transfer(&a, &b, &-5).is_err());
    assert!(c.try_mint(&admin, &a, &0).is_err());
    assert_eq!(c.balance(&a), 100);
}

#[test]
fn allowance_and_transfer_from() {
    let (env, admin, c) = setup();
    let owner = Address::generate(&env);
    let spender = Address::generate(&env);
    let to = Address::generate(&env);
    c.mint(&admin, &owner, &100);
    let seq = env.ledger().sequence();
    c.approve(&owner, &spender, &30, &(seq + 10));
    assert_eq!(c.allowance(&owner, &spender), 30);
    c.transfer_from(&spender, &owner, &to, &20);
    assert_eq!(c.allowance(&owner, &spender), 10);
    assert_eq!(c.balance(&to), 20);
    assert!(c.try_transfer_from(&spender, &owner, &to, &11).is_err());
    c.burn_from(&spender, &owner, &10);
    assert_eq!(c.balance(&owner), 70);
    assert_eq!(c.allowance(&owner, &spender), 0);

    // expiry: allowance reads as 0 after live_until_ledger
    c.approve(&owner, &spender, &30, &(seq + 5));
    env.ledger().with_mut(|l| l.sequence_number += 6);
    assert_eq!(c.allowance(&owner, &spender), 0);
    assert!(c.try_transfer_from(&spender, &owner, &to, &1).is_err());
    // cannot approve with a past expiry unless amount is 0
    assert!(c.try_approve(&owner, &spender, &1, &(seq)).is_err());
    c.approve(&owner, &spender, &0, &(seq));
}

#[test]
fn burn_reduces_balance() {
    let (env, admin, c) = setup();
    let a = Address::generate(&env);
    c.mint(&admin, &a, &100);
    c.burn(&a, &40);
    assert_eq!(c.balance(&a), 60);
    assert!(c.try_burn(&a, &61).is_err());
}

#[test]
fn transfer_via_token_client_and_muxed() {
    let (env, admin, c) = setup();
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    c.mint(&admin, &a, &10);
    let t = TokenClient::new(&env, &c.address);
    t.transfer(&a, MuxedAddress::from(b.clone()), &3);
    assert_eq!(t.balance(&b), 3);
}

// ---- authorize_transfer helper -------------------------------------------------------------

/// Pulls `amount` from `holder` via `token.transfer(from=holder, ..)`. `holder` is a contract
/// that must have pre-authorized this exact sub-invocation.
#[contract]
struct Puller;

#[contractimpl]
impl Puller {
    pub fn pull(env: Env, token: Address, holder: Address, to: Address, amount: i128) {
        TokenClient::new(&env, &token).transfer(&holder, &to, &amount);
    }
}

#[contract]
struct Holder;

#[contractimpl]
impl Holder {
    pub fn pay_with_helper(env: Env, puller: Address, token: Address, to: Address, amount: i128) {
        common::auth::authorize_transfer(&env, &token, &to, amount);
        PullerClient::new(&env, &puller).pull(
            &token,
            &env.current_contract_address(),
            &to,
            &amount,
        );
    }
    pub fn pay_mismatched(env: Env, puller: Address, token: Address, to: Address, amount: i128) {
        common::auth::authorize_transfer(&env, &token, &to, amount);
        PullerClient::new(&env, &puller).pull(
            &token,
            &env.current_contract_address(),
            &to,
            &(amount + 1),
        );
    }
    pub fn pay_without_helper(
        env: Env,
        puller: Address,
        token: Address,
        to: Address,
        amount: i128,
    ) {
        PullerClient::new(&env, &puller).pull(
            &token,
            &env.current_contract_address(),
            &to,
            &amount,
        );
    }
}

fn auth_setup() -> (Env, Address, Address, Address, HolderClient<'static>) {
    let env = Env::default();
    let admin = Address::generate(&env);
    let usdc = env.register(MockUsdc, (&admin,));
    let puller = env.register(Puller, ());
    let holder_id = env.register(Holder, ());
    let holder = HolderClient::new(&env, &holder_id);
    let to = Address::generate(&env);
    // Mock auths only for the setup mint, then clear them: from here on the only authorization
    // available is what the contracts grant themselves via authorize_as_current_contract.
    env.mock_all_auths();
    MockUsdcClient::new(&env, &usdc).mint(&admin, &holder_id, &100);
    env.set_auths(&[]);
    (env, usdc, puller, to, holder)
}

#[test]
fn authorize_transfer_lets_contract_be_pulled_from() {
    let (env, usdc, puller, to, holder) = auth_setup();
    holder.pay_with_helper(&puller, &usdc, &to, &25);
    let t = MockUsdcClient::new(&env, &usdc);
    assert_eq!(t.balance(&to), 25);
    assert_eq!(t.balance(&holder.address), 75);
}

#[test]
fn pull_without_authorize_transfer_fails() {
    let (env, usdc, puller, to, holder) = auth_setup();
    assert!(holder
        .try_pay_without_helper(&puller, &usdc, &to, &25)
        .is_err());
    assert_eq!(MockUsdcClient::new(&env, &usdc).balance(&to), 0);
}

#[test]
fn authorize_transfer_is_exact_amount() {
    // The helper authorizes 25 but the puller pulls 26: must fail.
    let (env, usdc, puller, to, holder) = auth_setup();
    assert!(holder.try_pay_mismatched(&puller, &usdc, &to, &25).is_err());
    assert_eq!(MockUsdcClient::new(&env, &usdc).balance(&to), 0);
}
