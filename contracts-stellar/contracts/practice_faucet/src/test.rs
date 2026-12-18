use crate::{PracticeFaucet, PracticeFaucetClient};
use mock_usdc::{MockUsdc, MockUsdcClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, Env,
};

fn setup() -> (Env, MockUsdcClient<'static>, PracticeFaucetClient<'static>) {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);
    let usdc_id = env.register(MockUsdc, (&admin,));
    let usdc = MockUsdcClient::new(&env, &usdc_id);
    let faucet_id = env.register(PracticeFaucet, (&usdc_id,));
    usdc.set_minter(&admin, &faucet_id, &true);
    env.ledger().with_mut(|l| l.timestamp = 1_000_000);
    (
        env.clone(),
        usdc,
        PracticeFaucetClient::new(&env, &faucet_id),
    )
}

#[test]
fn claim_mints_100() {
    let (env, usdc, faucet) = setup();
    let user = Address::generate(&env);
    assert_eq!(faucet.next_claim_at(&user), 0);
    assert_eq!(faucet.claim(&user), 100_000_000);
    assert_eq!(usdc.balance(&user), 100_000_000);
    assert_eq!(faucet.next_claim_at(&user), 1_000_000 + 3600);
    assert_eq!(usdc.balance(&faucet.address), 0);
}

#[test]
fn second_claim_within_hour_fails() {
    let (env, usdc, faucet) = setup();
    let user = Address::generate(&env);
    faucet.claim(&user);
    env.ledger().with_mut(|l| l.timestamp += 3599);
    assert_eq!(faucet.try_claim(&user), Err(Ok(crate::Error::Cooldown)));
    assert_eq!(usdc.balance(&user), 100_000_000);
}

#[test]
fn claim_after_hour_ok() {
    let (env, usdc, faucet) = setup();
    let user = Address::generate(&env);
    faucet.claim(&user);
    env.ledger().with_mut(|l| l.timestamp += 3600);
    faucet.claim(&user);
    assert_eq!(usdc.balance(&user), 200_000_000);
}
