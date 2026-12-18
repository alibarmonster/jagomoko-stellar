use crate::CommonError;
use soroban_sdk::{panic_with_error, Env};

/// Floor of the square root of `x`.
pub fn isqrt_u64(x: u64) -> u64 {
    if x < 2 {
        return x;
    }
    let mut lo: u64 = 1;
    let mut hi: u64 = u32::MAX as u64; // sqrt(u64::MAX) < 2^32
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if mid * mid <= x {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/// `floor(a * b / d)` or `None` when `d <= 0` or `a * b` overflows i128.
pub fn checked_mul_div_floor(a: i128, b: i128, d: i128) -> Option<i128> {
    if d <= 0 {
        return None;
    }
    a.checked_mul(b).map(|p| p.div_euclid(d))
}

/// `floor(a * b / d)`. Panics ("Overflow") when `d <= 0` or the product overflows i128.
/// A plain panic traps the host with no contract error code; contracts that want the typed
/// `CommonError::Overflow` (#2) should use [`mul_div_floor_or_err`].
pub fn mul_div_floor(a: i128, b: i128, d: i128) -> i128 {
    match checked_mul_div_floor(a, b, d) {
        Some(v) => v,
        None => panic!("Overflow"),
    }
}

/// Same as [`mul_div_floor`] but panics with `CommonError::Overflow`.
pub fn mul_div_floor_or_err(e: &Env, a: i128, b: i128, d: i128) -> i128 {
    match checked_mul_div_floor(a, b, d) {
        Some(v) => v,
        None => panic_with_error!(e, CommonError::Overflow),
    }
}

/// `ceil(a * b / d)` or `None` when `d <= 0` or `a * b` overflows i128.
pub fn checked_mul_div_ceil(a: i128, b: i128, d: i128) -> Option<i128> {
    if d <= 0 {
        return None;
    }
    a.checked_mul(b).map(|p| {
        let q = p.div_euclid(d);
        if p.rem_euclid(d) == 0 {
            q
        } else {
            q + 1
        }
    })
}

/// `ceil(a * b / d)`. Panics with `CommonError::Overflow` when `d <= 0` or the product overflows.
pub fn mul_div_ceil_or_err(e: &Env, a: i128, b: i128, d: i128) -> i128 {
    match checked_mul_div_ceil(a, b, d) {
        Some(v) => v,
        None => panic_with_error!(e, CommonError::Overflow),
    }
}

/// Virtual shares of an ERC-4626 vault with decimals offset 3 (`10^3`): an empty vault mints
/// 1000 shares per asset unit, which defeats the first-depositor inflation attack.
pub const VIRTUAL_SHARES: i128 = 1_000;

/// Shares for `assets`: `assets * (supply + 1000) / (total_assets + 1)`, floor or ceil.
pub fn to_shares(e: &Env, assets: i128, supply: i128, total_assets: i128, ceil: bool) -> i128 {
    let (b, d) = (supply + VIRTUAL_SHARES, total_assets + 1);
    if ceil {
        mul_div_ceil_or_err(e, assets, b, d)
    } else {
        mul_div_floor_or_err(e, assets, b, d)
    }
}

/// Assets for `shares`: `shares * (total_assets + 1) / (supply + 1000)`, floor or ceil.
pub fn to_assets(e: &Env, shares: i128, supply: i128, total_assets: i128, ceil: bool) -> i128 {
    let (b, d) = (total_assets + 1, supply + VIRTUAL_SHARES);
    if ceil {
        mul_div_ceil_or_err(e, shares, b, d)
    } else {
        mul_div_floor_or_err(e, shares, b, d)
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn isqrt_matches_floor_sqrt() {
        for x in [0u64, 1, 2, 3, 4, 8, 9, 10, 99, 100, 1 << 40, u64::MAX] {
            let r = isqrt_u64(x);
            assert!((r as u128) * (r as u128) <= x as u128);
            assert!(((r + 1) as u128) * ((r + 1) as u128) > x as u128);
        }
    }

    #[test]
    fn mul_div_floor_rounds_down() {
        assert_eq!(mul_div_floor(7, 3, 2), 10);
        assert_eq!(mul_div_floor(-7, 3, 2), -11);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #2)")]
    fn mul_div_overflow_panics_with_error() {
        mul_div_floor_or_err(&Env::default(), i128::MAX, 2, 1);
    }

    #[test]
    fn mul_div_ceil_rounds_up_only_with_remainder() {
        let e = Env::default();
        assert_eq!(mul_div_ceil_or_err(&e, 7, 3, 2), 11);
        assert_eq!(mul_div_ceil_or_err(&e, 6, 3, 2), 9);
        assert_eq!(mul_div_ceil_or_err(&e, 0, 3, 2), 0);
        assert_eq!(mul_div_ceil_or_err(&e, 1, 1, 1_000), 1);
        assert_eq!(checked_mul_div_ceil(1, 1, 0), None);
    }

    #[test]
    #[should_panic(expected = "Error(Contract, #2)")]
    fn mul_div_ceil_overflow_panics_with_error() {
        mul_div_ceil_or_err(&Env::default(), i128::MAX, 2, 1);
    }

    #[test]
    fn share_conversion_has_offset_3() {
        let e = Env::default();
        // empty vault: 1000 shares per unit, and back
        assert_eq!(to_shares(&e, 5, 0, 0, false), 5_000);
        assert_eq!(to_assets(&e, 5_000, 0, 0, false), 5);
        // 1_000_000 shares backing 1_000 assets + 10 yield
        assert_eq!(to_shares(&e, 100, 1_000_000, 1_010, false), 99_010);
        assert_eq!(to_shares(&e, 100, 1_000_000, 1_010, true), 99_011);
        assert_eq!(to_assets(&e, 99_011, 1_000_000, 1_010, false), 100);
        assert_eq!(to_assets(&e, 1, 1_000_000, 1_010, true), 1);
        assert_eq!(to_assets(&e, 1, 1_000_000, 1_010, false), 0);
    }

    #[test]
    #[should_panic(expected = "Overflow")]
    fn mul_div_overflow_panics() {
        mul_div_floor(i128::MAX, 2, 1);
    }
}
