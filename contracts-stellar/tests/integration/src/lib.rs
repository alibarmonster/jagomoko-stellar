//! Cross-contract tests over the real jagomoko contracts (native, testutils). Users are
//! authorized with explicit `MockAuth` trees, never `mock_all_auths`, so every
//! `require_auth`, contract-as-invoker auth and `common::auth::authorize_transfer` is enforced.
#![cfg(test)]
extern crate std;

mod battle_dispute;
mod e2e;
mod quest_dispute;
pub mod setup;
