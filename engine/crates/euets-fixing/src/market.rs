//! Parse once at the boundary. Future rows are validated before their results are discarded.

use crate::{
    calendar::{Day, Kind},
    units::{Allowances, Cents},
    Error, ErrorKind, Period, Rule,
};
use std::collections::{HashMap, HashSet};

/// One auction input. Leave optional text fields empty. Use a distinct label
/// for each auction on the same date. An empty price means scheduled.
#[derive(Default, Clone, Copy, Debug)]
pub struct Auction<'a> {
    /// ISO calendar day.
    pub date: &'a str,
    /// Platform or other auction identifier.
    pub auction: &'a str,
    /// Decimal EUR in whole cents, or empty for a cancelled or scheduled auction.
    pub clearing_price: &'a str,
    /// Whole positive allowances.
    pub volume: &'a str,
    /// Successful, scheduled or cancelled. Blank infers status from price.
    pub status: &'a str,
    /// EUR or blank.
    pub currency: &'a str,
}

/// Commission publication, overriding any calculated CBAM price as of its release.
#[derive(Default, Clone, Copy, Debug)]
pub struct Published<'a> {
    /// Quarter of 2026 or ISO week ending in 2027 or later.
    pub period: &'a str,
    /// Decimal EUR in whole cents.
    pub price: &'a str,
    /// Actual release date or empty to use the first possible Monday.
    pub published_on: &'a str,
}

/// Parse decimal text directly, including exact scientific notation. Extra
/// decimal places may contain only trailing zeroes. No exponent-sized allocation.
fn positive(text: &str, places: i64) -> Option<u64> {
    let text = text.trim();
    let text = text.strip_prefix('+').unwrap_or(text);
    let (digits, exp) = match text.split_once(['e', 'E']) {
        Some((v, e)) => (v, e.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let mut value = 0u64;
    let mut decimal = false;
    // Power of ten still to apply: the places asked for, the exponent, less
    // each decimal digit read. Checked: a text cannot move it past i64.
    let mut shift = places.checked_add(i64::from(exp))?;
    let mut zeroes = 0u32;
    for b in digits.bytes() {
        if b == b'.' && !decimal {
            decimal = true;
            continue;
        }
        if !b.is_ascii_digit() {
            return None;
        }
        if decimal {
            shift = shift.checked_sub(1)?;
        }
        if b == b'0' {
            if value != 0 {
                zeroes = zeroes.checked_add(1)?;
            }
            continue;
        }
        value = value
            .checked_mul(10u64.checked_pow(zeroes.checked_add(1)?)?)?
            .checked_add(u64::from(b.checked_sub(b'0')?))?;
        zeroes = 0;
    }
    if value == 0 {
        return None;
    }
    let power = u32::try_from(shift.checked_add(i64::from(zeroes))?).ok()?;
    value.checked_mul(10u64.checked_pow(power)?)
}

#[derive(Debug)]
pub(crate) struct Row {
    pub date: Day,
    pub index: usize,
    pub label: String,
    pub price: Option<Cents>,
    pub volume: Allowances,
    cancelled: bool,
}

fn auction(index: usize, a: Auction<'_>) -> Result<Row, Error> {
    let bad = |column, msg| Error::invalid(msg).at("auctions", index, column);
    if !a.currency.trim().is_empty() && !a.currency.trim().eq_ignore_ascii_case("EUR") {
        return Err(bad("currency", "Supply prices in EUR."));
    }
    let date = Day::parse(a.date).map_err(|e| e.at("auctions", index, "date"))?;
    let price = if a.clearing_price.trim().is_empty() {
        None
    } else {
        Some(positive(a.clearing_price, 2).map(Cents).ok_or_else(|| {
            bad(
                "clearing_price",
                "Supply a positive EUR price in whole cents.",
            )
        })?)
    };
    let volume = positive(a.volume, 0)
        .map(Allowances)
        .ok_or_else(|| bad("volume", "Supply a positive whole number of allowances."))?;
    let cancelled = match a.status.trim().to_ascii_lowercase().as_str() {
        "" => false,
        "successful" | "success" | "ok" if price.is_some() => false,
        "successful" | "success" | "ok" => {
            return Err(bad("clearing_price", "Add the successful auction's price."))
        }
        "planned" | "scheduled" if price.is_none() => false,
        "planned" | "scheduled" => {
            return Err(bad(
                "status",
                "Remove the scheduled price or mark the auction successful.",
            ))
        }
        "cancelled" | "canceled" => true,
        _ => return Err(bad("status", "Use successful, scheduled or cancelled.")),
    };
    Ok(Row {
        date,
        index,
        label: a.auction.trim().into(),
        price: if cancelled { None } else { price },
        volume,
        cancelled,
    })
}

/// Validated immutable market snapshot. Reuse it across requests and threads.
#[derive(Debug)]
pub struct Market {
    pub(crate) as_of: Day,
    pub(crate) past: Vec<Row>,
    calendar: Vec<Day>,
    last_success: Vec<usize>,
    pub(crate) published: HashMap<Period, Cents>,
    dropped: [usize; 2],
}

impl Market {
    /// Validate in original row order, sort and apply the as-of cutoff. Setting
    /// allow_gaps skips only the check for missing weeks between history rows.
    pub fn new(
        as_of: &str,
        auctions: &[Auction<'_>],
        published: &[Published<'_>],
        allow_gaps: bool,
    ) -> Result<Self, Error> {
        let as_of = Day::parse(as_of)?;
        if auctions.is_empty() && published.is_empty() {
            return Err(Error::invalid(
                "Supply at least one auction or published price.",
            ));
        }
        let mut rows = Vec::with_capacity(auctions.len());
        let mut seen = HashSet::new();
        for (i, a) in auctions.iter().enumerate() {
            let row = auction(i, *a)?;
            if !seen.insert((row.date, a.auction.trim())) {
                return Err(Error::invalid(
                    "Remove the duplicate or give same-day auctions distinct labels.",
                )
                .at("auctions", i, "date"));
            }
            rows.push(row);
        }
        let mut releases = HashMap::new();
        let mut withheld = 0usize;
        let mut periods = HashSet::new();
        let mut latest = HashMap::new();
        for (i, r) in published.iter().enumerate() {
            let at = |col, e: Error| e.at("published", i, col);
            let p: Period = r.period.parse().map_err(|e| at("period", e))?;
            if !matches!(
                (p.kind, Rule::for_period(&p)),
                (Kind::Week, Some(Rule::Weekly)) | (Kind::Quarter, Some(Rule::Quarterly))
            ) {
                return Err(at(
                    "period",
                    Error::invalid("Supply a 2026 quarter or a week ending from January 2027."),
                ));
            }
            let cents = positive(r.price, 2).map(Cents).ok_or_else(|| {
                at(
                    "price",
                    Error::invalid("Supply a positive price in whole euro cents."),
                )
            })?;
            let known = if r.published_on.trim().is_empty() {
                p.publication()?
            } else {
                Day::parse(r.published_on).map_err(|e| at("published_on", e))?
            };
            if known <= p.end {
                return Err(at(
                    "published_on",
                    Error::invalid("Give a release date after the period ends."),
                ));
            }
            if !periods.insert((p.clone(), known)) {
                return Err(at(
                    "published_on",
                    Error::invalid("Supply one publication per period and disclosure day."),
                ));
            }
            if known <= as_of {
                if latest.get(&p).is_none_or(|existing| *existing < known) {
                    latest.insert(p.clone(), known);
                    releases.insert(p, cents);
                }
            } else {
                // At most published.len(), a slice length: cannot overflow.
                withheld = withheld.saturating_add(1);
            }
        }
        rows.sort_unstable_by(|a, b| a.date.cmp(&b.date).then_with(|| a.label.cmp(&b.label)));
        let cutoff = rows.partition_point(|r| r.date <= as_of);
        let future = rows.get(cutoff..).unwrap_or_default();
        let outcomes = future
            .iter()
            .filter(|r| r.price.is_some() || r.cancelled)
            .count();
        let dropped = [outcomes, withheld];
        let calendar = rows.drain(cutoff..).map(|r| r.date).collect();
        let mut last_success = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            if r.price.is_some() {
                last_success.push(i);
            } else if !r.cancelled {
                return Err(Error::new(
                    ErrorKind::MissingAuction,
                    "Supply a clearing price or mark the auction cancelled.",
                )
                .at("auctions", r.index, "clearing_price"));
            }
        }
        if !allow_gaps {
            for pair in rows.windows(2) {
                let mut monday = pair[0].date.monday().plus(7);
                while monday < pair[1].date.monday() {
                    if !monday.pause() {
                        return Err(Error::new(
                            ErrorKind::MissingAuction,
                            format!(
                                "Supply auctions for {} or explicitly allow history gaps.",
                                Period::week(monday).label()
                            ),
                        )
                        .at("auctions", pair[1].index, "date"));
                    }
                    monday = monday.plus(7);
                }
            }
        }
        Ok(Self {
            as_of,
            past: rows,
            calendar,
            last_success,
            published: releases,
            dropped,
        })
    }

    /// Empty history for a futures-only pricing snapshot. No synthetic auction or fixing.
    pub fn empty_for_pricing(as_of: &str) -> Result<Self, Error> {
        Ok(Self {
            as_of: Day::parse(as_of)?,
            past: Vec::new(),
            calendar: Vec::new(),
            last_success: Vec::new(),
            published: HashMap::new(),
            dropped: [0, 0],
        })
    }

    /// Counts of future auction outcomes and publications withheld, respectively.
    pub fn dropped(&self) -> [usize; 2] {
        self.dropped
    }

    pub(crate) fn previous(&self, start: Day) -> Option<Day> {
        let n = self
            .last_success
            .partition_point(|&i| self.past[i].date < start);
        Some(self.past[self.last_success[n.checked_sub(1)?]].date)
    }
    pub(crate) fn rows(&self, p: &Period) -> &[Row] {
        let a = self.past.partition_point(|r| r.date < p.start);
        let b = self.past.partition_point(|r| r.date <= p.end);
        &self.past[a..b]
    }
    pub(crate) fn complete(&self, p: &Period, used: bool) -> bool {
        self.as_of >= p.end || (used && self.calendar.first().is_some_and(|&day| day > p.end))
    }
}
