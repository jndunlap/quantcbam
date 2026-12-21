#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
// Arithmetic is checked or carries a one-line proof; no unwrap or expect
// outside tests; no `as` cast that can truncate, wrap or lose a sign.
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )
)]

mod calendar;
pub mod capi;
mod coverage;
mod holding;
mod market;
pub mod units;
mod working_days;
pub use calendar::Period;
use calendar::{Day, Kind};
pub use coverage::{
    bears_on_price, earlier_weeks, missing_week, no_price_message, require_every_week, NoPrice,
};
pub use holding::{
    cap_from_totals, holding_basis, holding_calendar, holding_split,
    holding_split_with_repurchases, last_week_of_quarter, repurchase_cap, required_holding,
    split_from_totals, split_from_totals_with_repurchases, split_lots, split_lots_from_totals,
    surrender_due, surrender_from_totals, AnnualTotals, HoldingBasis, HoldingSplit, Import, Lot,
    LotChoice, SurrenderDue, FIRST_IMPORT_YEAR, HOLDING_FROM_YEAR, HOLDING_SHARE_PCT, THRESHOLD_KG,
};
pub use market::{Auction, Market, Published};
use units::{rounded, too_large};
pub use units::{Allowances, Cents, EurE4};
pub use working_days::{Application, ClosedWeek, SaleDates, WorkingDays};

/// Stable error categories shared with the Python desk library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// A value or request is invalid.
    InvalidInput,
    /// A past auction has no outcome, or a history week is absent.
    MissingAuction,
    /// No observed fixing is available as of the given date.
    MissingFixing,
}

/// A refusal and, for table errors, the original zero-based input position.
#[derive(Debug)]
pub struct Error {
    /// Named category for programmatic matching.
    pub kind: ErrorKind,
    /// Input table, row number and column.
    pub location: Option<(&'static str, usize, &'static str)>,
    /// Guidance on how to resolve the issue.
    pub message: String,
}

impl Error {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            location: None,
            message: message.into(),
        }
    }
    fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::InvalidInput, message)
    }
    fn missing(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::MissingFixing, message)
    }
    fn at(mut self, table: &'static str, index: usize, column: &'static str) -> Self {
        self.location = Some((table, index, column));
        self
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}. ", self.kind)?;
        if let Some((table, i, col)) = self.location {
            write!(f, "{table} row {i}, {col}. ")?;
        }
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}

/// Which series to calculate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Index {
    /// Certificate fixing or average of official fixings.
    Cbam,
    /// Volume-weighted clearing price directly over the requested dates.
    Auction,
}

/// Rule and effective dates. The last day determines which CBAM version applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Implementing Regulation (EU) 2025/2548 Articles 1 and 4.
    Quarterly,
    /// Implementing Regulation (EU) 2025/2548 Articles 5 and 8.
    Weekly,
    /// Plain auction VWAP.
    Auction,
    /// Unweighted mean of rounded official observations, assigning weeks by Monday.
    Average,
    /// As above but including any overlapping week.
    Overlap,
}
impl Rule {
    /// Stable identifier used in fixing receipts.
    pub fn id(self) -> &'static str {
        match self {
            Self::Quarterly => "cbam-quarterly-2026",
            Self::Weekly => "cbam-weekly-2027",
            Self::Auction => "auction-vwap",
            Self::Average => "cbam-period-average(monday)",
            Self::Overlap => "cbam-period-average(any_day)",
        }
    }
    /// Inclusive start and optional end of the statutory versions.
    pub fn effective_dates(self) -> Option<(&'static str, Option<&'static str>)> {
        match self {
            Self::Quarterly => Some(("2026-01-01", Some("2026-12-31"))),
            Self::Weekly => Some(("2027-01-01", None)),
            _ => None,
        }
    }
    /// CBAM version covering the last day. Period eligibility is checked separately.
    pub fn for_period(p: &Period) -> Option<Self> {
        if p.end >= Day::ymd(2027, 1, 1) {
            Some(Self::Weekly)
        } else if p.end >= Day::ymd(2026, 1, 1) {
            Some(Self::Quarterly)
        } else {
            None
        }
    }
}

/// Treatment of ISO 2026-W53 at the rule change.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryWeek {
    /// Only the January days are eligible for a weekly calculation.
    #[default]
    Split,
    /// Count the entire ISO week under its last day's version.
    ByEnd,
    /// No weekly price until the first Monday of 2027.
    ByStart,
}

/// How to treat a previous auction week without an official weekly price.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarrySource {
    /// Reconstruct a raw allowance average and identify it as such.
    #[default]
    Reconstruct,
    /// Require auctions eligible for an official weekly price.
    WeeklyOnly,
    /// Legacy convention treating a December average as a weekly quote.
    AnyWeek,
}

/// Historical calculation options, with the same defaults as Python.
#[derive(Default, Debug, Clone, Copy)]
pub struct Options {
    /// Accept incomplete observations, with partial status.
    pub partial: bool,
    /// Return unavailable instead of raising MissingFixing.
    pub missing_return: bool,
    /// Round CBAM half-cent ties to even instead of up.
    pub half_even: bool,
    /// Reject an all-cancelled week instead of carrying the last auction week.
    pub reject_cancelled: bool,
    /// Assign a week to every overlapping strip rather than by Monday.
    pub any_day: bool,
    /// Infer early completion from a later schedule instead of waiting for period end.
    pub calendar_finality: bool,
    /// How to partition the first calendar week of 2027.
    pub boundary_week: BoundaryWeek,
    /// Which earlier auction weeks to use.
    pub carry_source: CarrySource,
}

/// Provenance of the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Final auction result or complete strip.
    Computed,
    /// Published value, or strip entirely made up of publications.
    Published,
    /// Last earlier auction week's price.
    Carried,
    /// A prior auction average from before weekly CBAM pricing.
    Reconstructed,
    /// Incomplete data explicitly requested.
    Partial,
    /// No price, requested with missing_return.
    Unavailable,
}
impl Status {
    /// Status spelling in the Python API.
    pub fn name(self) -> &'static str {
        match self {
            Self::Computed => "computed",
            Self::Published => "published",
            Self::Carried => "carried",
            Self::Reconstructed => "reconstructed",
            Self::Partial => "partial",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Exact pre-rounding evidence. Each row's weight is its volume divided by total volume.
#[derive(Debug, Default)]
pub struct Evidence {
    /// Successful auction indices in date and label order.
    pub included: Vec<usize>,
    /// Cancelled input indices of the requested period.
    pub excluded: Vec<usize>,
    /// Sum of clearing price in cents times volume in allowances (cent-allowances).
    pub weighted_cents: u128,
    /// Sum of successful volumes, in allowances.
    pub volume: u128,
}

/// Answer and receipt. The common monetary unit is one ten-thousandth of a euro.
#[derive(Debug)]
pub struct Fixing {
    /// Requested index.
    pub index: Index,
    /// Resolved period, e.g. a quarter for a CBAM day in 2026.
    pub period: Period,
    /// Observation cutoff, inclusive.
    pub as_of: String,
    /// Rounded EUR a tonne times 10,000 ([EurE4]). Absent only for unavailable.
    pub value: Option<u128>,
    /// How the value was obtained.
    pub status: Status,
    /// Version or averaging convention.
    pub rule: Option<Rule>,
    /// Official calculation in euro cents a tonne ([Cents]), even when
    /// superseded by a publication.
    pub computed: Option<u64>,
    /// Published price in euro cents a tonne ([Cents]), if used.
    pub published: Option<u64>,
    /// Source week of a carry.
    pub carried_from: Option<Period>,
    /// Original row positions and exact fraction.
    pub evidence: Evidence,
    /// Official fixings included in a strip, in chronological order.
    pub components: Vec<Fixing>,
    /// Explanation of an unavailable, partial, carried or averaged price.
    pub reason: Option<String>,
}

impl Fixing {
    /// Published minus calculated, in euro cents, if both are available.
    pub fn difference_cents(&self) -> Option<i128> {
        // Two u64 values differ by less than 2^64, well inside i128.
        i128::from(self.published?).checked_sub(i128::from(self.computed?))
    }

    /// [Fixing::value], typed.
    pub fn value_e4(&self) -> Option<EurE4> {
        self.value.map(EurE4)
    }

    /// [Fixing::computed], typed.
    pub fn computed_cents(&self) -> Option<Cents> {
        self.computed.map(Cents)
    }

    /// [Fixing::published], typed.
    pub fn published_cents(&self) -> Option<Cents> {
        self.published.map(Cents)
    }

    /// Whether the full requested period was observed.
    pub fn complete(&self) -> bool {
        !matches!(self.status, Status::Partial | Status::Unavailable)
    }

    fn empty(index: Index, period: &Period, as_of: Day) -> Self {
        Self {
            index,
            period: period.clone(),
            as_of: as_of.to_string(),
            value: None,
            status: Status::Unavailable,
            rule: None,
            computed: None,
            published: None,
            carried_from: None,
            evidence: Evidence::default(),
            components: vec![],
            reason: None,
        }
    }
}

impl Market {
    /// Fix a period using observed data. Incomplete markets never imply a forecast.
    pub fn fix(&self, index: Index, p: &Period, options: Options) -> Result<Fixing, Error> {
        match self.calculate(index, p, options) {
            Err(e) if options.missing_return && e.kind == ErrorKind::MissingFixing => {
                let mut result = Fixing::empty(index, p, self.as_of);
                result.reason = Some(e.message);
                Ok(result)
            }
            other => other,
        }
    }

    fn calculate(&self, index: Index, p: &Period, o: Options) -> Result<Fixing, Error> {
        if index == Index::Auction {
            return self.single(p, Rule::Auction, o);
        }
        let rule = Rule::for_period(p).ok_or_else(|| {
            Error::missing("CBAM starts in 2026. Use AUCTION for earlier periods.")
        })?;
        match (p.kind, rule) {
            (Kind::Day, Rule::Quarterly) => self.single(&Period::quarter(p.start), rule, o),
            (Kind::Day, _) => self.single(&Period::week(p.start), rule, o),
            (Kind::Week, Rule::Quarterly) => {
                Err(Error::missing("Use the calendar quarter for 2026 CBAM."))
            }
            (Kind::Week, _) | (Kind::Quarter, Rule::Quarterly) => self.single(p, rule, o),
            _ => self.strip(p, rule, o),
        }
    }

    fn evidence(&self, p: &Period) -> Result<Evidence, Error> {
        let mut e = Evidence::default();
        for row in self.rows(p) {
            if let Some(cents) = row.price {
                e.included.push(row.index);
                let refused = || {
                    Error::invalid("Reduce the input magnitudes. Weighted cents exceed u128.")
                        .at("auctions", row.index, "volume")
                };
                e.volume = e
                    .volume
                    .checked_add(u128::from(row.volume.0))
                    .ok_or_else(refused)?;
                e.weighted_cents = e
                    .weighted_cents
                    .checked_add(cents.times(row.volume))
                    .ok_or_else(refused)?;
            } else {
                e.excluded.push(row.index);
            }
        }
        Ok(e)
    }

    fn single(&self, p: &Period, rule: Rule, o: Options) -> Result<Fixing, Error> {
        self.observation(p, rule, o, false)
    }

    /// Hypothetical weekly fixing from completed auctions alone. No live
    /// publications, partial observations or split at the start of 2027.
    pub fn replay_week(&self, p: &Period) -> Result<Fixing, Error> {
        if p.kind != Kind::Week {
            return Err(Error::invalid("Use an ISO week for weekly replay."));
        }
        let options = Options {
            boundary_week: BoundaryWeek::ByEnd,
            carry_source: CarrySource::AnyWeek,
            ..Options::default()
        };
        self.observation(p, Rule::Weekly, options, true)
    }

    fn observation(
        &self,
        p: &Period,
        rule: Rule,
        o: Options,
        replay: bool,
    ) -> Result<Fixing, Error> {
        let plain = rule == Rule::Auction;
        let mut result = Fixing::empty(
            if plain { Index::Auction } else { Index::Cbam },
            p,
            self.as_of,
        );
        result.rule = Some(rule);
        let weekly = rule == Rule::Weekly;
        let first = Day::ymd(2027, 1, 1);
        if weekly && o.boundary_week == BoundaryWeek::ByStart && p.start < first {
            return Err(Error::missing(
                "Use the first full week of 2027 under by_start.",
            ));
        }
        if weekly && o.boundary_week == BoundaryWeek::Split {
            result.period.start = p.start.max(first);
        }
        let mut e = self.evidence(&result.period)?;
        let complete =
            self.as_of >= p.end || (o.calendar_finality && self.complete(p, e.volume != 0));
        let target = if plain || replay {
            None
        } else {
            self.published.get(p).map(|c| c.0)
        };
        let mut published = target;
        if published.is_none() && !complete && !(o.partial && e.volume != 0) {
            if e.volume == 0 {
                return Err(Error::missing(
                    "No eligible auctions so far. Supply a later as-of date.",
                ));
            }
            return Err(Error::missing(format!(
                "{} is incomplete. Supply a later as-of date or request a partial observation.",
                p.label()
            )));
        }
        let mut reconstructed = false;
        let cancelled = o.reject_cancelled && !e.excluded.is_empty();
        if weekly && complete && e.volume == 0 && !cancelled {
            if let Some(day) = self.previous(p.start) {
                let source = Period::week(day);
                let old = match o.boundary_week {
                    BoundaryWeek::ByEnd => source.end < first,
                    BoundaryWeek::ByStart => source.start < first,
                    BoundaryWeek::Split => day < first,
                };
                if !old || o.carry_source != CarrySource::WeeklyOnly {
                    reconstructed = old && o.carry_source == CarrySource::Reconstruct;
                    if !replay && !reconstructed && target.is_none() {
                        published = self.published.get(&source).map(|c| c.0);
                    }
                    let mut basis = source.clone();
                    if !old && o.boundary_week == BoundaryWeek::Split {
                        basis.start = basis.start.max(first);
                    }
                    let mut earlier = self.evidence(&basis)?;
                    earlier.excluded = e.excluded;
                    e = earlier;
                    result.reason = Some(if reconstructed {
                        format!(
                            "Reconstructed from allowance auctions in {}.",
                            source.label()
                        )
                    } else {
                        format!("Used the earlier auction week {}.", source.label())
                    });
                    result.carried_from = Some(source);
                }
            }
        }
        if e.volume == 0 && published.is_none() {
            return Err(Error::missing(if cancelled && weekly {
                "All auctions cancelled. Choose carry to use a previous week."
            } else if weekly {
                "Supply the last earlier week with successful auctions."
            } else {
                "No eligible auctions. Check the supplied results."
            }));
        }
        result.status = if target.is_some() {
            Status::Published
        } else if reconstructed {
            Status::Reconstructed
        } else if result.carried_from.is_some() {
            Status::Carried
        } else if complete {
            Status::Computed
        } else {
            Status::Partial
        };
        if result.status == Status::Partial {
            result.reason = Some("Only the auctions held so far enter this average.".into());
        }
        if plain {
            // Split whole cents first, then round the remainder once to a
            // hundredth of a cent, so a large total is never doubled.
            let (n, d) = (e.weighted_cents, e.volume);
            let whole = n.checked_div(d).ok_or_else(too_large)?;
            let rest = n.checked_rem(d).ok_or_else(too_large)?;
            let part = rounded(rest.checked_mul(100).ok_or_else(too_large)?, d, true)?;
            result.value = Some(
                whole
                    .checked_mul(100)
                    .and_then(|w| w.checked_add(part))
                    .ok_or_else(too_large)?,
            );
        } else {
            if e.volume != 0 && (complete || published.is_none()) {
                // A weighted average lies between the smallest and largest
                // u64 price, so it fits; the check only names the impossible.
                let cents = rounded(e.weighted_cents, e.volume, o.half_even)?;
                result.computed = Some(u64::try_from(cents).map_err(|_| too_large())?);
            }
            result.published = published;
            result.value = published.or(result.computed).map(|v| Cents(v).to_e4().0);
        }
        result.evidence = e;
        Ok(result)
    }

    fn strip(&self, p: &Period, rule: Rule, o: Options) -> Result<Fixing, Error> {
        let mut result = Fixing::empty(Index::Cbam, p, self.as_of);
        result.rule = Some(if o.any_day {
            Rule::Overlap
        } else {
            Rule::Average
        });
        let mut day = p.start;
        if rule == Rule::Weekly {
            day = day.monday();
            if day < p.start && !o.any_day {
                day = day.plus(7);
            }
        }
        let mut sum: u128 = 0;
        let mut partial = false;
        let mut published = true;
        while day <= p.end {
            let part = if rule == Rule::Weekly {
                Period::week(day)
            } else {
                Period::quarter(day)
            };
            if part.start < day || (rule == Rule::Quarterly && part.end > p.end) {
                return Err(Error::invalid(
                    "Select whole calendar quarters for a 2026 strip.",
                ));
            }
            match self.single(
                &part,
                rule,
                Options {
                    partial: false,
                    ..o
                },
            ) {
                Ok(f) => {
                    published &= f.status == Status::Published;
                    let value = f
                        .value
                        .ok_or_else(|| Error::missing("Supply missing strip observations."))?;
                    sum = sum.checked_add(value).ok_or_else(too_large)?;
                    result.components.push(f);
                }
                Err(e) if e.kind == ErrorKind::MissingFixing && o.partial => partial = true,
                Err(e) => return Err(e),
            }
            day = part.end.plus(1);
        }
        if result.components.is_empty() {
            return Err(Error::missing(
                "Supply at least one complete strip observation.",
            ));
        }
        result.status = if partial {
            Status::Partial
        } else if published {
            Status::Published
        } else {
            Status::Computed
        };
        result.reason =
            Some("Simple mean of official prices under the selected period convention.".into());
        let count = u128::try_from(result.components.len()).map_err(|_| too_large())?;
        result.value = Some(rounded(sum, count, true)?);
        Ok(result)
    }
}

/// Convert an ISO snapshot date to the Date32 representation used by the import index.
pub fn snapshot_day(iso: &str) -> Result<i32, Error> {
    Ok(Day::parse(iso)?.unix_day())
}
