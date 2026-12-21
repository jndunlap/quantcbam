//! The quantities of a fixing, as types, and the one rounding rule of each.
//!
//! | Type | Unit | Where |
//! | --- | --- | --- |
//! | [Cents] | whole euro cents a tonne (an allowance or a certificate) | clearing prices, published prices, the computed CBAM price |
//! | [Allowances] | whole allowances (tonnes CO2e) | auction volumes |
//! | [EurE4] | ten-thousandths of a euro a tonne | [crate::Fixing::value]: averages and the AUCTION index |
//!
//! Every value of a fixing is non-negative, so there is no negative tie to
//! settle; the rules are written for the signed case anyway, as every other
//! euets crate rounds: half away from zero.
//!
//! * CBAM price of one period: the exact volume-weighted average rounded
//!   once to the cent, half up (half away from zero); half to even only on
//!   request (`Options::half_even`).
//! * AUCTION index and the average of several CBAM prices: rounded once to
//!   a ten-thousandth of a euro, half to even.
//!
//! Every sum and product is checked: a total past `u128` is refused as
//! `InvalidInput` ("Reduce the input magnitudes"), never wrapped or panicked on.
//! The public fields of [crate::Fixing] keep their plain integers (other
//! crates read them); the accessors such as [crate::Fixing::computed_cents]
//! give the same figures typed.

use crate::Error;

/// A price in whole euro cents a tonne. EUR 80.01 is `Cents(8001)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cents(pub u64);

/// A volume in whole allowances (one tonne of CO2e each).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Allowances(pub u64);

/// A price in ten-thousandths of a euro a tonne. EUR 87.5075 is `EurE4(875075)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EurE4(pub u128);

impl Cents {
    /// The same price in ten-thousandths of a euro (times 100; cannot overflow:
    /// `u64::MAX * 100 < u128::MAX`).
    pub fn to_e4(self) -> EurE4 {
        EurE4(u128::from(self.0).saturating_mul(100))
    }

    /// Price times volume, in cent-allowances. Cannot overflow: a product of
    /// two `u64` is below `u128::MAX`.
    pub fn times(self, v: Allowances) -> u128 {
        u128::from(self.0).saturating_mul(u128::from(v.0))
    }
}

/// The refusal for a sum or product past its integer type.
pub(crate) fn too_large() -> Error {
    Error::invalid("Reduce the input magnitudes. A total exceeds the exact integer range.")
}

/// `n / d` rounded once to a whole number: ties up (away from zero) or, with
/// `even`, to the even neighbour. `d` must be positive.
pub(crate) fn rounded(n: u128, d: u128, even: bool) -> Result<u128, Error> {
    let q = n.checked_div(d).ok_or_else(too_large)?;
    let r = n.checked_rem(d).ok_or_else(too_large)?;
    // r < d, so d - r cannot underflow; compare r with d - r instead of doubling r.
    let rest = d.checked_sub(r).ok_or_else(too_large)?;
    let up = r > rest || (r == rest && (!even || q % 2 == 1));
    q.checked_add(u128::from(up)).ok_or_else(too_large)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_rounding_per_quantity() {
        // 2.5 cents: half up gives 3, half even gives 2; 3.5 gives 4 both ways.
        assert_eq!(rounded(5, 2, false).unwrap(), 3);
        assert_eq!(rounded(5, 2, true).unwrap(), 2);
        assert_eq!(rounded(7, 2, true).unwrap(), 4);
        assert_eq!(rounded(u128::MAX, 1, false).unwrap(), u128::MAX);
        assert_eq!(rounded(u128::MAX, u128::MAX, true).unwrap(), 1);
        assert!(rounded(1, 0, true).is_err());
        assert_eq!(Cents(u64::MAX).to_e4(), EurE4(u128::from(u64::MAX) * 100));
        assert_eq!(
            Cents(u64::MAX).times(Allowances(u64::MAX)),
            u128::from(u64::MAX) * u128::from(u64::MAX)
        );
    }
}
