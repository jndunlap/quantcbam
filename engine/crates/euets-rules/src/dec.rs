//! Decimal arithmetic with an integer mantissa and a power-of-ten scale.

use std::cmp::Ordering;
use std::fmt;

/// `mantissa / 10^scale` with numeric equality (`1.50 == 1.5`).
/// Use `try_*` methods to handle overflow without panicking.
#[derive(Clone, Copy, Debug)]
pub struct Dec {
    mantissa: i128,
    scale: u32,
}

/// Why an exact decimal operation could not produce a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithmeticError {
    /// The result or an intermediate cannot be represented.
    Overflow,
    /// Division requires a positive denominator.
    Denominator,
}
use ArithmeticError::Overflow;

impl fmt::Display for ArithmeticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => f.write_str("decimal arithmetic exceeds 128 bits"),
            Self::Denominator => f.write_str("the denominator must be positive"),
        }
    }
}

impl std::error::Error for ArithmeticError {}

/// Round a signed ratio to the nearest integer, breaking ties away from zero.
/// The denominator must be positive. No doubling of the numerator is needed.
///
/// ```
/// assert_eq!(euets_rules::dec::round_ratio(-5, 2), Ok(-3));
/// ```
// Positive d. A nonzero remainder implies d >= 2 and leaves room for rounding.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
pub fn round_ratio(n: i128, d: i128) -> Result<i128, ArithmeticError> {
    if d <= 0 {
        return Err(ArithmeticError::Denominator);
    }
    let q = n / d;
    // |r| < d, so this comparison cannot overflow even for d = i128::MAX.
    let r = (n % d).abs();
    let q = if r >= d - r { q + n.signum() } else { q };
    Ok(q)
}

fn pow10(n: u32) -> Result<i128, ArithmeticError> {
    10i128.checked_pow(n).ok_or(Overflow)
}

// Preserve the documented panic-on-overflow contract of Dec arithmetic.
// Callers working with untrusted inputs use the fallible operations below.
fn exact(result: Result<Dec, ArithmeticError>) -> Dec {
    match result {
        Ok(value) => value,
        Err(e) => panic!("{e}"),
    }
}

impl Dec {
    /// `mantissa / 10^scale`.
    pub const fn new(mantissa: i128, scale: u32) -> Dec {
        Dec { mantissa, scale }
    }

    /// The whole mantissa.
    pub fn mantissa(self) -> i128 {
        self.mantissa
    }

    /// The number of decimals.
    pub fn scale(self) -> u32 {
        self.scale
    }

    /// Increase the scale exactly. Panics on overflow or a decrease in scale.
    pub fn widen(self, scale: u32) -> Dec {
        exact(self.try_widen(scale))
    }

    fn try_widen(self, scale: u32) -> Result<Dec, ArithmeticError> {
        let diff = scale.checked_sub(self.scale).ok_or(Overflow)?;
        Ok(Dec::new(
            self.mantissa.checked_mul(pow10(diff)?).ok_or(Overflow)?,
            scale,
        ))
    }

    /// Product. Panics on overflow.
    pub fn times(self, other: Dec) -> Dec {
        exact(self.try_times(other))
    }

    /// Checked product.
    ///
    /// ```
    /// use euets_rules::dec::{Dec, ArithmeticError::Overflow};
    /// assert_eq!(Dec::new(i128::MAX,0).try_times(Dec::new(2,0)), Err(Overflow));
    /// ```
    pub fn try_times(self, other: Dec) -> Result<Dec, ArithmeticError> {
        Ok(Dec::new(
            self.mantissa.checked_mul(other.mantissa).ok_or(Overflow)?,
            self.scale.checked_add(other.scale).ok_or(Overflow)?,
        ))
    }

    fn aligned(self, other: Dec) -> Result<(i128, i128, u32), ArithmeticError> {
        let scale = self.scale.max(other.scale);
        Ok((
            self.try_widen(scale)?.mantissa,
            other.try_widen(scale)?.mantissa,
            scale,
        ))
    }

    /// Difference. Panics on overflow.
    pub fn minus(self, other: Dec) -> Dec {
        exact(self.try_minus(other))
    }

    /// Checked difference, including scale alignment.
    pub fn try_minus(self, other: Dec) -> Result<Dec, ArithmeticError> {
        let (left, right, scale) = self.aligned(other)?;
        Ok(Dec::new(left.checked_sub(right).ok_or(Overflow)?, scale))
    }

    /// Sum. Panics on overflow.
    pub fn plus(self, other: Dec) -> Dec {
        exact(self.try_plus(other))
    }

    /// Checked sum, including scale alignment.
    pub fn try_plus(self, other: Dec) -> Result<Dec, ArithmeticError> {
        let (left, right, scale) = self.aligned(other)?;
        Ok(Dec::new(left.checked_add(right).ok_or(Overflow)?, scale))
    }

    /// The same number with zeros at the end of the fraction dropped, but
    /// with at least `min_scale` decimals: `80.1250` is `80.125`, `75.360`
    /// is `75.36`, `75` is `75.00` with `min_scale` 2. Exact.
    // Decrease the scale only above min_scale. Division by ten is exact here.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn trimmed(self, min_scale: u32) -> Dec {
        let (mut m, mut s) = (self.mantissa, self.scale);
        while s > min_scale && m % 10 == 0 {
            m /= 10;
            s -= 1;
        }
        Dec::new(m, s).widen(s.max(min_scale))
    }

    /// Rounded to `scale` decimals, half away from zero. Adds zeros if `scale` is larger.
    pub fn round(self, scale: u32) -> Dec {
        exact(self.try_round(scale))
    }

    /// Round half away from zero, reporting overflow when adding decimal places.
    pub fn try_round(self, scale: u32) -> Result<Dec, ArithmeticError> {
        Dec::try_div_round(self, Dec::new(1, 0), scale)
    }

    /// Round a quotient half away from zero. Panics on overflow or a nonpositive denominator.
    pub fn div_round(numerator: Dec, denominator: Dec, scale: u32) -> Dec {
        exact(Self::try_div_round(numerator, denominator, scale))
    }

    /// Rounded quotient with checked scaling. Requires a positive denominator.
    // Branch orders the scale difference.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn try_div_round(
        numerator: Dec,
        denominator: Dec,
        scale: u32,
    ) -> Result<Dec, ArithmeticError> {
        if denominator.mantissa <= 0 {
            return Err(ArithmeticError::Denominator);
        }
        // n/10^a / (d/10^b) = n * 10^(b + scale - a) / d, in units of 10^-scale.
        let up = denominator.scale.checked_add(scale).ok_or(Overflow)?;
        let (n, d) = if up >= numerator.scale {
            (
                numerator
                    .mantissa
                    .checked_mul(pow10(up - numerator.scale)?)
                    .ok_or(Overflow)?,
                denominator.mantissa,
            )
        } else {
            (
                numerator.mantissa,
                denominator
                    .mantissa
                    .checked_mul(pow10(numerator.scale - up)?)
                    .ok_or(Overflow)?,
            )
        };
        let q = round_ratio(n, d)?;
        Ok(Dec::new(q, scale))
    }

    /// This value, or zero if it is negative.
    pub fn floor_zero(self) -> Dec {
        if self.mantissa < 0 {
            Dec::new(0, self.scale)
        } else {
            self
        }
    }

    /// True if below zero.
    pub fn is_negative(self) -> bool {
        self.mantissa < 0
    }

    /// True if exactly zero.
    pub fn is_zero(self) -> bool {
        self.mantissa == 0
    }

    /// Parse up to 24 digits, with optional exponent and no spaces.
    /// Preserve scale up to `max_scale` and discard only excess trailing zeros.
    /// At scale two, `80.1000` becomes `80.10` and `80.101` is refused.
    // The exponent is in -30..=30, the mantissa has at most 24 digits,
    // and scale decreases only while positive. Expanding the mantissa is checked.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    // whole and frac hold at most 24 digits together and |exponent| <= 30, so the
    // scale is within -30..=54 and fits both i32 and, once non-negative, u32.
    #[cfg_attr(
        not(test),
        expect(
            clippy::cast_possible_truncation,
            clippy::cast_possible_wrap,
            clippy::cast_sign_loss
        )
    )]
    pub fn parse(text: &str, max_scale: u32) -> Result<Dec, String> {
        let (number, exponent) = match text.find(['e', 'E']) {
            Some(at) => {
                let e: i32 = text[at + 1..]
                    .parse()
                    .map_err(|_| format!("{text:?} is not a decimal number"))?;
                if e.unsigned_abs() > 30 {
                    return Err(format!("{text:?} is out of range"));
                }
                (&text[..at], e)
            }
            None => (text, 0),
        };
        let (neg, body) = match number.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, number),
        };
        let (whole, frac) = match body.split_once('.') {
            Some((w, f)) => (w, f),
            None => (body, ""),
        };
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || (body.contains('.') && !digits(frac)) {
            return Err(format!("{text:?} is not a decimal number"));
        }
        if whole.len() + frac.len() > 24 {
            return Err(format!("{text:?} has too many digits"));
        }
        let mut m: i128 = format!("{whole}{frac}")
            .parse()
            .map_err(|_| format!("{text:?} is not a number"))?;
        let mut scale = frac.len() as i32 - exponent;
        if scale < 0 {
            m = m
                .checked_mul(10i128.pow((-scale) as u32))
                .filter(|v| v.unsigned_abs() < 10u128.pow(30))
                .ok_or_else(|| format!("{text:?} is out of range"))?;
            scale = 0;
        }
        while scale as u32 > max_scale && m % 10 == 0 {
            m /= 10;
            scale -= 1;
        }
        if scale as u32 > max_scale {
            return Err(format!(
                "{text:?} has {scale} significant decimals; at most {max_scale} are allowed"
            ));
        }
        Ok(Dec::new(if neg { -m } else { m }, scale as u32))
    }
}

impl PartialEq for Dec {
    fn eq(&self, other: &Dec) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Dec {}

impl Ord for Dec {
    fn cmp(&self, other: &Dec) -> Ordering {
        let s = self.scale.max(other.scale);
        self.widen(s).mantissa.cmp(&other.widen(s).mantissa)
    }
}

impl PartialOrd for Dec {
    fn partial_cmp(&self, other: &Dec) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Fixed notation with exactly `scale` decimals: `2.670000`, `-0.5`, `75`.
impl fmt::Display for Dec {
    // Padding guarantees at least scale plus one digits.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let digits = self.mantissa.unsigned_abs().to_string();
        let s = self.scale as usize;
        let padded = if digits.len() <= s {
            format!("{}{}", "0".repeat(s + 1 - digits.len()), digits)
        } else {
            digits
        };
        let (w, d) = padded.split_at(padded.len() - s);
        if self.mantissa < 0 {
            f.write_str("-")?;
        }
        if s == 0 {
            f.write_str(w)
        } else {
            write!(f, "{w}.{d}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dec;

    #[test]
    fn fallible_arithmetic_handles_extremes() {
        use super::ArithmeticError::{Denominator, Overflow};
        let max = Dec::new(i128::MAX, 0);
        let one = Dec::new(1, 0);
        assert_eq!(max.try_plus(one), Err(Overflow));
        assert_eq!(Dec::new(i128::MIN, 0).try_minus(one), Err(Overflow));
        assert_eq!(max.try_times(max), Err(Overflow));
        assert_eq!(Dec::try_div_round(one, Dec::new(0, 0), 0), Err(Denominator));
        assert_eq!(Dec::try_div_round(one, max, 40), Err(Overflow));
        assert_eq!(
            Dec::try_div_round(Dec::new(i128::MAX - 1, 0), max, 0),
            Ok(one)
        );
    }

    #[test]
    fn display_and_parse_round_trip() {
        for t in ["0", "2.670000", "-0.5", "75.36", "0.000001", "1234567.000"] {
            assert_eq!(Dec::parse(t, 12).unwrap().to_string(), t);
        }
        for bad in [
            "1.",
            ".5",
            "",
            "-",
            "1,5",
            " 1",
            "1e",
            "1e3.5",
            "e3",
            "1e99",
            "1e-2147483648",
        ] {
            assert!(Dec::parse(bad, 6).is_err(), "{bad}");
        }
        assert!(Dec::parse("0.1234567", 6).is_err());
        // Trailing zeros beyond the allowed scale are the same number (money review, finding 5).
        assert_eq!(
            Dec::parse("75.360", 2).unwrap(),
            Dec::parse("75.36", 2).unwrap()
        );
        assert_eq!(Dec::parse("75.360", 2).unwrap().to_string(), "75.36");
        assert!(Dec::parse("75.365", 2).is_err());
    }

    #[test]
    fn trailing_zeros_beyond_scale() {
        // (text, max_scale, read as)
        for (text, scale, read) in [
            ("75.360", 2, "75.36"),
            ("80.1000", 2, "80.10"),
            ("7.536e1", 2, "75.36"),
            ("7536E-2", 2, "75.36"),
            ("1e3", 2, "1000"),
            ("1.0E-4", 6, "0.00010"), // within the scale: the decimals as written
            ("-2.50e0", 2, "-2.50"),
            ("80.10", 2, "80.10"), // valid before: kept as written
            ("80.1250", 12, "80.1250"),
        ] {
            assert_eq!(Dec::parse(text, scale).unwrap().to_string(), read, "{text}");
        }
        // More significant decimals than allowed: still refused, and the message says decimals.
        for text in ["75.361", "80.1250", "7.5361e1"] {
            assert!(
                Dec::parse(text, 2).unwrap_err().contains("decimals"),
                "{text}"
            );
        }
    }

    #[test]
    fn rounds_half_away_from_zero() {
        assert_eq!(Dec::new(125, 3).round(2).to_string(), "0.13");
        assert_eq!(Dec::new(124, 3).round(2).to_string(), "0.12");
        assert_eq!(Dec::new(-125, 3).round(2).to_string(), "-0.13");
        assert_eq!(Dec::new(5, 1).round(0).to_string(), "1");
        assert_eq!(Dec::new(5, 1).round(3).to_string(), "0.500");
    }

    #[test]
    fn division_rounds_once() {
        let one = Dec::new(1, 0);
        let three = Dec::new(3, 0);
        assert_eq!(Dec::div_round(one, three, 6).to_string(), "0.333333");
        assert_eq!(
            Dec::div_round(Dec::new(2, 0), three, 6).to_string(),
            "0.666667"
        );
        assert_eq!(
            Dec::div_round(Dec::new(1250, 2), Dec::new(7536, 2), 6).to_string(),
            "0.165870"
        );
        assert_eq!(
            Dec::div_round(Dec::new(123456789, 8), Dec::new(1, 0), 2).to_string(),
            "1.23"
        );
    }

    #[test]
    fn arithmetic_is_exact() {
        let a = Dec::parse("1.370", 6).unwrap();
        let f = Dec::parse("0.975", 6).unwrap();
        assert_eq!(a.times(f).to_string(), "1.335750");
        assert_eq!(
            Dec::parse("2.67", 6).unwrap().minus(a.times(f)).to_string(),
            "1.334250"
        );
        assert!(Dec::parse("0.1", 6).unwrap() < Dec::parse("0.10001", 6).unwrap());
    }
}
