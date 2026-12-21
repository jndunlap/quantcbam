//! The interface's encodings, converted to and from the engine's text here
//! and nowhere else. Two types name what a bare C integer means; they are
//! internal (the `#[repr(C)]` structs keep their `i64` and `i32` fields, so the
//! binary layout Python reads does not change):
//!
//! * [Micros]: an exact amount in millionths of its unit. EUR for fields
//!   named `_micros` (EUR 75.36 is 75_360_000); tCO2e a tonne of good for
//!   fields named `_g_per_t` (one gram a tonne is a millionth of a tonne a
//!   tonne); certificates a tonne for fields named `_micro`.
//! * [Ymd]: a calendar day as the integer YYYYMMDD (20260407 is 7 April 2026).
//!
//! Conversions between scales are exact or refused: a value with a digit
//! past the sixth decimal, or one past `int64`, gives `None` (and the caller
//! a named error), never a rounded or wrapped number.

use crate::ffi::Fail;

/// An exact amount in millionths of its unit, as an `int64_t` field carries it.
/// See the module documentation for the unit of each field family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Micros(pub i64);

/// Millionths in one whole unit.
const PER_UNIT: u128 = 1_000_000;

impl Micros {
    /// Ten-thousandths of a euro (the fixing value) as micros: times 100.
    /// `None` past `int64`.
    pub fn from_e4(value: u128) -> Option<Micros> {
        i64::try_from(value).ok()?.checked_mul(100).map(Micros)
    }

    /// The shortest exact decimal text: 75_360_000 is "75.36", -1_500_000 is "-1.5".
    pub fn text(self) -> String {
        let a = u128::from(self.0.unsigned_abs());
        let sign = if self.0 < 0 { "-" } else { "" };
        // Division and remainder by a non-zero constant cannot overflow.
        let (whole, frac) = (a / PER_UNIT, a % PER_UNIT);
        if frac == 0 {
            format!("{sign}{whole}")
        } else {
            let f = format!("{frac:06}");
            format!("{sign}{whole}.{}", f.trim_end_matches('0'))
        }
    }
}

/// A calendar day as the boundary writes it: the integer YYYYMMDD.
/// Zero means "no date" where a field is optional.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ymd(pub i32);

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Ymd {
    /// "YYYY-MM-DD" for the engine, refusing anything that is not a
    /// Gregorian day from 1000-01-01 to 9999-12-31. `what` names the field.
    pub fn text(self, what: &str) -> Result<String, Fail> {
        let (y, m, day) = self.parts(what)?;
        Ok(format!("{y:04}-{m:02}-{day:02}"))
    }

    /// Validate an integer date without allocating a string for a numeric scan.
    pub fn parts(self, what: &str) -> Result<(i32, i32, i32), Fail> {
        let d = self.0;
        // Division and remainder by non-zero constants cannot overflow.
        let (y, m, day) = (d / 10000, d / 100 % 100, d % 100);
        if !(10000101..=99991231).contains(&d)
            || !(1..=12).contains(&m)
            || day < 1
            || day > days_in_month(y, m)
        {
            return Err(Fail::invalid(format!(
                "{what} must be a date written as the integer YYYYMMDD, such as 20270407; got {d}"
            )));
        }
        Ok((y, m, day))
    }

    /// "YYYY-MM-DD" (as the engine writes it) to YYYYMMDD; `Ymd(0)` if it is not one.
    pub fn parse_iso(text: &str) -> Ymd {
        let b = text.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return Ymd(0);
        }
        let digits = |s: &[u8]| -> Option<i32> {
            s.iter().try_fold(0i32, |n, &c| {
                if !c.is_ascii_digit() {
                    return None;
                }
                n.checked_mul(10)?
                    .checked_add(i32::from(c.checked_sub(b'0')?))
            })
        };
        let joined = || -> Option<i32> {
            let (y, m, d) = (digits(&b[..4])?, digits(&b[5..7])?, digits(&b[8..])?);
            y.checked_mul(10_000)?
                .checked_add(m.checked_mul(100)?)?
                .checked_add(d)
        };
        Ymd(joined().unwrap_or(0))
    }
}

/// `text` NUL-padded into a fixed array, refused (naming `what`) if it does not fit with a NUL.
pub fn fill<const N: usize>(text: &str, what: &str) -> Result<[u8; N], Fail> {
    let mut out = [0u8; N];
    let room = out
        .get_mut(..text.len())
        .filter(|_| text.len() < N)
        .ok_or_else(|| {
            Fail::new(
                crate::ffi::ETS_E_INTERNAL,
                format!("{what} {text:?} is longer than its {N}-byte field"),
            )
        })?;
    room.copy_from_slice(text.as_bytes());
    Ok(out)
}

/// Text in a fixed-size, NUL-padded char array (up to the first NUL).
pub fn fixed_text<'a>(bytes: &'a [u8], what: &str) -> Result<&'a str, Fail> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let used = bytes.get(..end).unwrap_or(bytes);
    std::str::from_utf8(used).map_err(|_| Fail::invalid(format!("{what} is not UTF-8")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_round_trip() {
        assert_eq!(Micros(75_360_000).text(), "75.36");
        assert_eq!(Micros(-1_500_000).text(), "-1.5");
        assert_eq!(Micros(0).text(), "0");
        assert_eq!(Micros(i64::MIN).text(), "-9223372036854.775808");
        assert_eq!(Micros(i64::MAX).text(), "9223372036854.775807");
        assert_eq!(Micros::from_e4(800_100), Some(Micros(80_010_000)));
        assert_eq!(Micros::from_e4(u128::from(u64::MAX)), None);
        assert_eq!(Ymd(20240229).text("d").unwrap(), "2024-02-29");
        assert!(Ymd(20230229).text("d").is_err());
        assert!(Ymd(20261345).text("d").is_err());
        assert!(Ymd(i32::MIN).text("d").is_err());
        assert_eq!(Ymd::parse_iso("2026-04-07"), Ymd(20260407));
        assert_eq!(Ymd::parse_iso("2026-4-07x"), Ymd(0));
        assert_eq!(Ymd::parse_iso("+026-04-07"), Ymd(0));
    }
}
