//! Gregorian dates and ISO weeks. Day zero (0001-01-01) is a Monday.
//!
//! Bounds, the proof behind each `allow(clippy::arithmetic_side_effects)`
//! here: every year is 1..=10000 (parsed years are 1..=9999; a week or
//! quarter reaches at most one year on), so a day number lies in
//! 0..=3_652_500 and a step is at most a few hundred days. All of it is far
//! inside `i32` (2.1e9), so no sum, product or difference below can overflow.

use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Day(i32);

#[allow(clippy::arithmetic_side_effects)]
// Proof: year in 1..=10001, so n * 365 < 3.7e6.
fn january(year: i32) -> i32 {
    let n = year - 1;
    n * 365 + n / 4 - n / 100 + n / 400
}

#[allow(clippy::arithmetic_side_effects)]
// Proof: y in 1..=10000, so y + 1 and the difference of two januaries are small.
fn length(y: i32, m: i32) -> i32 {
    match m {
        2 if january(y + 1) - january(y) == 366 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn number(s: &str) -> Option<i32> {
    s.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| s.parse().ok())
        .flatten()
}

impl Day {
    // Validated dates span at most 3.7 million days from the calendar origin.
    #[allow(clippy::arithmetic_side_effects)]
    pub(crate) fn unix_day(self) -> i32 {
        self.0 - january(1970)
    }

    pub fn parse(input: &str) -> Result<Self, Error> {
        let bad = || Error::invalid("Use a Gregorian date in YYYY-MM-DD format.");
        let s = input.trim();
        let date = s.get(..10).ok_or_else(bad)?;
        let suffix = &s[10..];
        if !suffix.is_empty() {
            let midnight = suffix.strip_prefix(['T', ' ']).ok_or_else(bad)?;
            if !matches!(midnight, "00:00" | "00:00:00")
                && !midnight
                    .strip_prefix("00:00:00.")
                    .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b == b'0'))
            {
                return Err(bad());
            }
        }
        if !date.is_ascii() || &date[4..5] != "-" || &date[7..8] != "-" {
            return Err(bad());
        }
        let y = number(&date[..4]).ok_or_else(bad)?;
        let m = number(&date[5..7]).ok_or_else(bad)?;
        let d = number(&date[8..]).ok_or_else(bad)?;
        if y == 0 || !(1..=12).contains(&m) || !(1..=length(y, m)).contains(&d) {
            return Err(bad());
        }
        Ok(Self::ymd(y, m, d))
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: y in 1..=10000, m in 1..=12, d in 1..=31: under 3.7e6.
    pub fn ymd(y: i32, m: i32, d: i32) -> Self {
        Self(january(y) + (1..m).map(|month| length(y, month)).sum::<i32>() + d - 1)
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: a day under 3.7e6 plus a step of at most a few hundred days.
    pub fn plus(self, days: i32) -> Self {
        Self(self.0 + days)
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: remainder by the constant 7 is at most the day itself.
    pub fn monday(self) -> Self {
        Self(self.0 - self.0 % 7)
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: a day under 3.7e6 gives a year under 10_200; the loop only lowers it.
    fn year(self) -> i32 {
        let mut y = self.0 / 365 + 1;
        while january(y) > self.0 {
            y -= 1;
        }
        y
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: offset within one year (0..366), month in 1..=12.
    pub fn parts(self) -> (i32, i32, i32) {
        let y = self.year();
        let mut m = 1;
        let mut offset = self.0 - january(y);
        while offset >= length(y, m) {
            offset -= length(y, m);
            m += 1;
        }
        (y, m, offset + 1)
    }
    /// Whether the week starting on this Monday is a default year-end pause week: the ISO week
    /// holding 25 December or the one holding 1 January, the "two weeks over Christmas and New
    /// Year" of DR Art. 8(2) (fixing.md). Not the week holding 24 December when that is a Sunday.
    pub fn pause(self) -> bool {
        (0..7).any(|d| matches!(self.plus(d).parts(), (_, 12, 25) | (_, 1, 1)))
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (y, m, d) = self.parts();
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Day,
    Week,
    Quarter,
    Span,
}

/// A validated period. Parse once for reuse in a calculation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Period {
    pub(crate) kind: Kind,
    pub(crate) start: Day,
    pub(crate) end: Day,
    pub(crate) label: String,
}

impl Period {
    /// A run of days with a label of the caller's own (`"2026 week 1"`), for an
    /// AUCTION average over any days; `start` and `end` are ISO days, inclusive.
    pub fn span(start: &str, end: &str, label: &str) -> Result<Period, Error> {
        let (start, end) = (Day::parse(start)?, Day::parse(end)?);
        if end < start {
            return Err(Error::invalid("End the period on or after its first day."));
        }
        Ok(Self {
            kind: Kind::Span,
            start,
            end,
            label: label.to_string(),
        })
    }
    /// Canonical ISO day or week, quarter, half, month or year.
    pub fn label(&self) -> &str {
        &self.label
    }
    /// First calendar day, inclusive.
    pub fn start(&self) -> String {
        self.start.to_string()
    }
    /// Last calendar day, inclusive.
    pub fn end(&self) -> String {
        self.end.to_string()
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: day numbers under 3.7e6; the week number is under 54.
    pub(crate) fn week(day: Day) -> Self {
        let start = day.monday();
        // ISO years are those of the Thursday in each week.
        let y = start.plus(3).year();
        let first = Day::ymd(y, 1, 4).monday();
        let w = 1 + (start.0 - first.0) / 7;
        Self {
            kind: Kind::Week,
            start,
            end: start.plus(6),
            label: format!("{y:04}-W{w:02}"),
        }
    }
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: month in 1..=12, so q in 1..=4 and q * 3 in 3..=12.
    pub(crate) fn quarter(day: Day) -> Self {
        let (y, m, _) = day.parts();
        let q = (m - 1) / 3 + 1;
        Self {
            kind: Kind::Quarter,
            start: Day::ymd(y, q * 3 - 2, 1),
            end: Day::ymd(y, q * 3, length(y, q * 3)),
            label: format!("{y:04}Q{q}"),
        }
    }
    /// First possible publication Monday. Commission holidays can delay publication.
    pub fn earliest_publication(&self) -> Result<String, Error> {
        Ok(self.publication()?.to_string())
    }
    pub(crate) fn publication(&self) -> Result<Day, Error> {
        match self.kind {
            Kind::Week => Ok(self.end.plus(1)),
            Kind::Quarter => Ok(self.end.plus(1).monday().plus(7)),
            _ => Err(Error::invalid("Pass a quarter or week for publication.")),
        }
    }
}

impl std::str::FromStr for Period {
    type Err = Error;
    #[allow(clippy::arithmetic_side_effects)]
    // Proof: years 1..=9999, half 1..=2, week 1..=53: products under 400.
    fn from_str(raw: &str) -> Result<Self, Error> {
        let bad = || {
            Error::invalid("Use an ISO date, week, month, quarter, half or year, e.g. 2027-W05.")
        };
        let s = raw.trim();
        if s.len() >= 10 {
            let start = Day::parse(s)?;
            return Ok(Self {
                kind: Kind::Day,
                start,
                end: start,
                label: start.to_string(),
            });
        }
        if !s.is_ascii() || s.len() < 4 {
            return Err(bad());
        }
        let y = number(&s[..4])
            .filter(|y| (1..=9999).contains(y))
            .ok_or_else(bad)?;
        let rest = &s[4..];
        let token = rest.strip_prefix('-').unwrap_or(rest).to_ascii_uppercase();
        let (a, b, label) = match token.as_bytes() {
            [] if rest.is_empty() => (1, 12, format!("{y:04}")),
            [b'H', n @ (b'1' | b'2')] => {
                let last = 6 * i32::from(n - b'0');
                (last - 5, last, format!("{y:04}{token}"))
            }
            [b'Q', n @ b'1'..=b'4'] if y <= 9998 => {
                return Ok(Self::quarter(Day::ymd(y, 3 * i32::from(n - b'0'), 1)))
            }
            [b'W', ..] if y <= 9998 && (2..=3).contains(&token.len()) => {
                let w = number(&token[1..])
                    .filter(|w| (1..=53).contains(w))
                    .ok_or_else(bad)?;
                let day = Day::ymd(y, 1, 4).monday().plus((w - 1) * 7);
                if day.plus(3).year() != y {
                    return Err(bad());
                }
                return Ok(Self::week(day));
            }
            [_, _] if rest.starts_with('-') => {
                let m = number(&token)
                    .filter(|m| (1..=12).contains(m))
                    .ok_or_else(bad)?;
                (m, m, s.to_owned())
            }
            _ => return Err(bad()),
        };
        Ok(Self {
            kind: Kind::Span,
            start: Day::ymd(y, a, 1),
            end: Day::ymd(y, b, length(y, b)),
            label,
        })
    }
}
