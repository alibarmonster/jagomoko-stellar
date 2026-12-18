//! Shared helpers for every jagomoko Soroban contract. This is an rlib, not a deployed contract.
#![no_std]

pub mod accrual;
pub mod auth;
pub mod clients;
pub mod math;
pub mod resolver;
pub mod roles;
pub mod shares;
pub mod ttl;
pub mod types;

use soroban_sdk::contracterror;

/// Errors raised by the helpers in this crate. Contracts that call them surface these codes as is,
/// so contract-specific error enums start at 10. Codes in use across `common`:
/// 1-2 `CommonError`, 3-5 [`resolver::ResolverError`].
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum CommonError {
    NotAuthorized = 1,
    Overflow = 2,
}
