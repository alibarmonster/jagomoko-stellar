//! Simulated APR of the mock strategies (`mock_yield_vault`, `mock_lst_leg`). The calling
//! contract's whole balance of `token` earns `apr_bps` a year. The yield is minted to the
//! contract when it accrues (it must be a mUSDC minter), and until then it is counted virtually
//! through [`pending`]. The accrual clock lives in the calling contract's instance storage under
//! this module's own key.
use crate::{clients::MintClient, math::mul_div_floor_or_err, types::BPS};
use soroban_sdk::{contracttype, token::TokenClient, Address, Env};

/// Seconds in the 365-day year the APR is quoted over.
pub const YEAR_SECONDS: u64 = 31_536_000;
/// Demo knob: the highest APR a mock may be set to (10_000%).
pub const MAX_APR_BPS: u32 = 1_000_000;

#[contracttype]
#[derive(Clone)]
enum AccrualKey {
    AccrualLast,
}

/// `floor(principal * apr_bps * dt / (10_000 * YEAR_SECONDS))`. Typed `Overflow` (#2).
pub fn accrued(e: &Env, principal: i128, apr_bps: u32, dt: u64) -> i128 {
    mul_div_floor_or_err(
        e,
        principal,
        apr_bps as i128 * dt as i128,
        BPS as i128 * YEAR_SECONDS as i128,
    )
}

/// Starts the clock at the current ledger time (call it in the constructor).
pub fn start(e: &Env) {
    e.storage()
        .instance()
        .set(&AccrualKey::AccrualLast, &e.ledger().timestamp());
}

/// Yield on this contract's `token` balance since the last accrual, not minted yet.
pub fn pending(e: &Env, token: &Address, apr_bps: u32) -> i128 {
    let last: u64 = e
        .storage()
        .instance()
        .get(&AccrualKey::AccrualLast)
        .unwrap_or(0);
    let principal = TokenClient::new(e, token).balance(&e.current_contract_address());
    accrued(
        e,
        principal,
        apr_bps,
        e.ledger().timestamp().saturating_sub(last),
    )
}

/// Mints the pending yield to this contract and restarts the clock. Returns what was minted.
pub fn accrue(e: &Env, token: &Address, apr_bps: u32) -> i128 {
    let minted = pending(e, token, apr_bps);
    start(e);
    if minted > 0 {
        let me = e.current_contract_address();
        MintClient::new(e, token).mint(&me, &me, &minted);
    }
    minted
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{
        contract, contractimpl,
        testutils::{Address as _, Ledger},
    };

    /// Minimal token: `mint` credits, `balance` reads. No auth.
    #[contract]
    struct Tok;

    #[contractimpl]
    impl Tok {
        pub fn mint(e: Env, _minter: Address, to: Address, amount: i128) {
            let b: i128 = e.storage().persistent().get(&to).unwrap_or(0);
            e.storage().persistent().set(&to, &(b + amount));
        }
        pub fn balance(e: Env, id: Address) -> i128 {
            e.storage().persistent().get(&id).unwrap_or(0)
        }
    }

    #[contract]
    struct Holder;

    #[test]
    fn accrued_formula() {
        let e = Env::default();
        assert_eq!(accrued(&e, 1_000_000_000, 800, YEAR_SECONDS), 80_000_000);
        assert_eq!(
            accrued(&e, 1_000_000_000, 800, YEAR_SECONDS / 2),
            40_000_000
        );
        assert_eq!(accrued(&e, 1_000_000_000, 800, 0), 0);
        assert_eq!(accrued(&e, 1_000_000_000, 0, YEAR_SECONDS), 0);
        // floors: 1 unit at 10% a year earns nothing in a year
        assert_eq!(accrued(&e, 1, 1_000, YEAR_SECONDS), 0);
        assert_eq!(
            accrued(&e, 1_000_000, MAX_APR_BPS, YEAR_SECONDS),
            100_000_000
        );
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #2)")]
    fn accrued_overflow_is_typed() {
        accrued(&Env::default(), i128::MAX / 2, 1_000, YEAR_SECONDS);
    }

    #[test]
    fn pending_then_accrue_mints_and_restarts() {
        let e = Env::default();
        e.ledger().set_timestamp(1_000);
        let tok = e.register(Tok, ());
        let holder = e.register(Holder, ());
        TokClient::new(&e, &tok).mint(&Address::generate(&e), &holder, &1_000_000_000);
        e.as_contract(&holder, || start(&e));
        e.ledger().with_mut(|l| l.timestamp += YEAR_SECONDS);
        e.as_contract(&holder, || {
            assert_eq!(pending(&e, &tok, 800), 80_000_000);
            assert_eq!(accrue(&e, &tok, 800), 80_000_000);
            assert_eq!(pending(&e, &tok, 800), 0);
            assert_eq!(accrue(&e, &tok, 800), 0);
        });
        assert_eq!(TokClient::new(&e, &tok).balance(&holder), 1_080_000_000);
        // the grown balance compounds from here
        e.ledger().with_mut(|l| l.timestamp += YEAR_SECONDS);
        e.as_contract(&holder, || {
            assert_eq!(pending(&e, &tok, 800), 86_400_000);
        });
    }
}
