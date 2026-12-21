//! Three rule functions of the interface: the CBAM certificate price in force,
//! the 50 % holding at the next quarter end, and the last week to buy before it.

use euets_fixing::{Application, Auction, ErrorKind, HoldingBasis, Status, WorkingDays};
use euets_rules::json::Value;

use crate::ffi::*;
use crate::units::{fill, fixed_text, Micros, Ymd};

/// Status inferred: successful if `price_micros` > 0, else scheduled.
pub const ETS_AUCTION_INFER: i32 = 0;
/// The auction cleared at a price.
pub const ETS_AUCTION_SUCCESSFUL: i32 = 1;
/// The auction is scheduled, with no price yet.
pub const ETS_AUCTION_SCHEDULED: i32 = 2;
/// The auction was cancelled.
pub const ETS_AUCTION_CANCELLED: i32 = 3;

/// The price is the volume-weighted average of the week's auctions.
pub const ETS_PRICE_COMPUTED: i32 = 1;
/// The week had no auction: the last auction week's price is carried.
pub const ETS_PRICE_CARRIED: i32 = 3;
/// Carried from allowance auctions held before weekly CBAM pricing.
pub const ETS_PRICE_RECONSTRUCTED: i32 = 6;

/// One auction, as a desk's own systems hold it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_auction {
    /// Auction date, YYYYMMDD.
    pub date: i32,
    /// An `ETS_AUCTION_*` value.
    pub status: i32,
    /// Clearing price, micros (millionths of a euro), whole cents; 0 means no price.
    pub price_micros: i64,
    /// Volume, whole allowances (tonnes CO2e).
    pub volume_t: i64,
    /// Platform label, e.g. "EU", "DE", "PL", NUL-padded; same-day auctions need distinct labels.
    pub platform: [u8; 8],
}

/// The CBAM certificate price payable on a day.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_certificate_price {
    /// EUR per certificate, micros (millionths of a euro), whole cents.
    pub value_micros: i64,
    /// An `ETS_PRICE_*` value.
    pub status: i32,
    /// First day of the week priced, YYYYMMDD.
    pub week_start: i32,
    /// The week priced, e.g. "2027-W05", NUL-padded.
    pub week: [u8; 16],
    /// First day of the auction week the value comes from, YYYYMMDD: `week_start`
    /// itself when computed, an earlier week when carried.
    pub source_week_start: i32,
    /// Reserved, zero.
    pub reserved: i32,
    /// The auction week the value comes from, e.g. "2027-W04", NUL-padded.
    pub source_week: [u8; 16],
}

/// One import of CBAM goods.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_import {
    /// Import date, YYYYMMDD.
    pub date: i32,
    /// Reserved, zero.
    pub reserved: i32,
    /// Mass of the goods, kg.
    pub mass_kg: i64,
    /// Article 22(2) import certificates: embedded emissions after free allocation, whole certificates.
    pub certificates: i64,
}

fn code_of(kind: ErrorKind) -> ets_status {
    match kind {
        ErrorKind::InvalidInput => ETS_E_INVALID_INPUT,
        ErrorKind::MissingAuction => ETS_E_MISSING_AUCTION,
        ErrorKind::MissingFixing => ETS_E_MISSING_FIXING,
    }
}

pub(crate) fn fixing_fail(e: euets_fixing::Error) -> Fail {
    // The kind is the status code; the message is what to change, with the row if any.
    let text = match e.location {
        Some((table, row, column)) => format!("{} ({table} row {row}, {column})", e.message),
        None => e.message.clone(),
    };
    let mut fail = Fail::new(code_of(e.kind), text);
    if let Some((table, row, column)) = e.location {
        fail = fail
            .with("table", Value::str(table))
            .with("row", Value::int(i64::try_from(row).unwrap_or(i64::MAX)))
            .with("column", Value::str(column));
    }
    fail
}

/// An engine error about the kept auction rows, renumbered to the caller's array and, for
/// the two refusals a caller meets most, worded with the row's date.
fn row_fail(e: euets_fixing::Error, rows: &[[String; 5]], position: &[usize], day: &str) -> Fail {
    let Some(("auctions", kept, column)) = e.location else {
        return fixing_fail(e);
    };
    let (Some(row), Some(&caller)) = (rows.get(kept), position.get(kept)) else {
        return fixing_fail(e);
    };
    let (date, label) = (&row[0], &row[1]);
    let message = match (e.kind, column) {
        (ErrorKind::MissingAuction, "clearing_price") => format!(
            "auctions row {caller} ({date}) has no clearing price, but it was due before {day}: \
             give its clearing price, or mark it cancelled if it did not take place."
        ),
        (ErrorKind::InvalidInput, "date") if e.message.contains("duplicate") => format!(
            "auctions row {caller} has the same date ({date}) and platform ({label:?}) as another \
             row: remove the duplicate, or give same-day auctions distinct platform labels."
        ),
        _ => format!("{} (auctions row {caller}, {date}, {column})", e.message),
    };
    Fail::new(code_of(e.kind), message)
        .with("table", Value::str("auctions"))
        .with("row", Value::int(i64::try_from(caller).unwrap_or(i64::MAX)))
        .with("column", Value::str(c_column(column)))
}

/// The C struct's name for an engine column.
fn c_column(column: &str) -> &str {
    match column {
        "clearing_price" => "price_micros",
        "volume" => "volume_t",
        "auction" => "platform",
        other => other,
    }
}

/// The kept rows as the engine's auctions.
pub(crate) fn engine_rows(owned: &[[String; 5]]) -> Vec<Auction<'_>> {
    owned
        .iter()
        .map(|[date, label, price, volume, status]| Auction {
            date,
            auction: label,
            clearing_price: price,
            volume,
            status,
            currency: "",
        })
        .collect()
}

/// Whether auctions in the weeks before the caller's first would give a price on `day`:
/// then the history is short, not the day without a price.
fn more_data_would_help(
    day: &str,
    owned: &[[String; 5]],
    quiet: Option<&[&str]>,
    closed: &[&str],
) -> bool {
    let dates: Vec<&str> = owned.iter().map(|[date, ..]| date.as_str()).collect();
    let Ok(extra) = euets_fixing::earlier_weeks(&dates, day, quiet) else {
        return false;
    };
    if extra.is_empty() {
        return false;
    }
    let mut rows = engine_rows(owned);
    rows.extend(extra.iter().map(|date| Auction {
        date,
        auction: "trial",
        clearing_price: "1",
        volume: "1",
        status: "",
        currency: "",
    }));
    euets_fixing::Market::new(day, &rows, &[], true)
        .and_then(|market| {
            WorkingDays::new(closed).and_then(|days| {
                days.price_in_force(&market, Application::Strict, Default::default())
            })
        })
        .is_ok()
}

/// The auctions as the engine reads them: date, label, price, volume, status.
pub(crate) fn auction_text(rows: &[ets_auction]) -> Result<Vec<[String; 5]>, Fail> {
    let mut owned = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let date = Ymd(r.date)
            .text("date")
            .map_err(|f| f.at("auctions", i, "date"))?;
        let label = fixed_text(&r.platform, "platform")
            .map_err(|f| f.at("auctions", i, "platform"))?
            .to_string();
        if r.price_micros < 0 {
            return Err(
                Fail::invalid("price_micros must not be negative; use 0 for no price").at(
                    "auctions",
                    i,
                    "price_micros",
                ),
            );
        }
        if r.volume_t <= 0 {
            return Err(
                Fail::invalid("volume_t must be a positive whole number of allowances")
                    .at("auctions", i, "volume_t"),
            );
        }
        if r.price_micros % 10_000 != 0 {
            return Err(Fail::invalid(format!(
                "price_micros is in millionths of a euro and must be whole cents, a multiple of \
                 10,000 (80.00 EUR is 80000000); got {}",
                r.price_micros
            ))
            .at("auctions", i, "price_micros"));
        }
        let price = if r.price_micros == 0 {
            String::new()
        } else {
            Micros(r.price_micros).text()
        };
        let status = match r.status {
            ETS_AUCTION_INFER => "",
            ETS_AUCTION_SUCCESSFUL => "successful",
            ETS_AUCTION_SCHEDULED => "scheduled",
            ETS_AUCTION_CANCELLED => "cancelled",
            other => {
                return Err(Fail::invalid(format!(
                    "status must be one of ETS_AUCTION_INFER, _SUCCESSFUL, _SCHEDULED, _CANCELLED (0 to 3); got {other}"
                ))
                .at("auctions", i, "status"))
            }
        };
        owned.push([
            date,
            label,
            price,
            r.volume_t.to_string(),
            status.to_string(),
        ]);
    }
    Ok(owned)
}

/// A YYYYMMDD day for each entry, refused by `table` and row.
pub(crate) fn days(values: &[i32], table: &'static str) -> Result<Vec<String>, Fail> {
    values
        .iter()
        .enumerate()
        .map(|(i, &d)| Ymd(d).text("date").map_err(|f| f.at(table, i, "date")))
        .collect()
}

/// An ISO day the engine wrote, as YYYYMMDD.
fn ymd_of(iso: &str) -> Result<i32, Fail> {
    match Ymd::parse_iso(iso).0 {
        0 => Err(Fail::new(
            ETS_E_INTERNAL,
            format!("the engine returned the day {iso:?}"),
        )),
        n => Ok(n),
    }
}

/// A priced week ends the search for missing auctions. For strictly ordered,
/// successful rows the date alone proves uniqueness. Validate the whole input
/// but build a market only for the applicable week. Leave carries, incomplete
/// books and all errors to the general path, with its original row numbers.
fn direct_week(
    rows: &[ets_auction],
    day: &str,
    holidays: &[i32],
    quiet: Option<&[i32]>,
) -> Option<ets_certificate_price> {
    if rows.len() < 8 {
        return None;
    }
    let mut previous = 0;
    for r in rows {
        if r.date <= previous
            || r.volume_t <= 0
            || r.price_micros <= 0
            || r.price_micros % 10000 != 0
            || !matches!(r.status, ETS_AUCTION_INFER | ETS_AUCTION_SUCCESSFUL)
        {
            return None;
        }
        Ymd(r.date).parts("date").ok()?;
        fixed_text(&r.platform, "platform").ok()?;
        previous = r.date;
    }
    for &d in quiet.unwrap_or_default() {
        Ymd(d).parts("date").ok()?;
    }
    let closed = days(holidays, "holidays").ok()?;
    let calendar = WorkingDays::new(&closed.iter().map(String::as_str).collect::<Vec<_>>()).ok()?;
    let week = calendar.in_force_week(day, Application::Strict).ok()?;
    let (start, end) = (ymd_of(&week.start()).ok()?, ymd_of(&week.end()).ok()?);
    let lo = rows.partition_point(|r| r.date < start);
    let hi = rows.partition_point(|r| r.date <= end);
    let selected = auction_text(rows.get(lo..hi)?).ok()?;
    let market = euets_fixing::Market::new(day, &engine_rows(&selected), &[], true).ok()?;
    let fixing = market
        .fix(euets_fixing::Index::Cbam, &week, Default::default())
        .ok()?;
    if fixing.status != Status::Computed {
        return None;
    }
    encode_price(fixing).ok()
}

fn price_in_force(
    auctions: &[ets_auction],
    as_of: i32,
    holidays: &[i32],
    quiet: Option<&[i32]>,
) -> Result<ets_certificate_price, Fail> {
    let day = price_day(as_of, false)?;
    if let Some(price) = direct_week(auctions, &day, holidays, quiet) {
        return Ok(price);
    }
    let all = auction_text(auctions)?;
    let closed = days(holidays, "holidays")?;
    let closed: Vec<&str> = closed.iter().map(String::as_str).collect();
    let quiet = quiet.map(|q| days(q, "no_auction_weeks")).transpose()?;
    let quiet: Option<Vec<&str>> = quiet
        .as_ref()
        .map(|q| q.iter().map(String::as_str).collect());
    price_from_rows(
        &all,
        day,
        &closed,
        quiet.as_deref(),
        &WorkingDays::new(&closed).map_err(fixing_fail)?,
        false,
    )
}

pub(crate) fn price_day(as_of: i32, replay: bool) -> Result<String, Fail> {
    let day = Ymd(as_of).text("as_of")?;
    if as_of > 99_981_231 {
        return Err(Fail::invalid(format!(
            "as_of {day} is after 9998, the last year the price calendar covers: give a date \
             from {} to 9998.",
            if replay { 1000 } else { 2027 }
        )));
    }
    if !replay && as_of < 20270105 {
        // Before the first weekly price is on sale: a day to wait, whatever the auctions.
        return Err(
            match euets_fixing::no_price_message(&day, &[], 0, false, false) {
                Ok((reason, message)) => Fail::new(ETS_E_MISSING_FIXING, message)
                    .with("reason", Value::str(reason.name())),
                Err(e) => fixing_fail(e),
            },
        );
    }
    Ok(day)
}

pub(crate) fn price_from_rows(
    all: &[[String; 5]],
    day: String,
    closed: &[&str],
    quiet: Option<&[&str]>,
    calendar: &WorkingDays,
    replay: bool,
) -> Result<ets_certificate_price, Fail> {
    // Preserve original row numbers while filtering later outcomes.
    let mut owned = Vec::new();
    let mut position = Vec::new();
    for (i, row) in all.iter().enumerate() {
        let priced = !row[2].is_empty() || row[4] == "cancelled";
        if euets_fixing::bears_on_price(&row[0], priced, &day).map_err(fixing_fail)? {
            owned.push(row.clone());
            position.push(i);
        }
    }
    let priced: Vec<&str> = all
        .iter()
        .filter(|row| !row[2].is_empty())
        .map(|row| row[0].as_str())
        .collect();
    let later = all.iter().filter(|row| row[0] > day).count();
    // Why no price is on sale: tried with auctions in the weeks before the caller's first,
    // so a short history is never reported as a day to wait.
    let no_price = || {
        if replay {
            let (reason, message) = match calendar.in_force_week(&day, Application::Strict) {
                Ok(_) => (
                    "auctions_missing",
                    "Supply a completed auction week with a clearing price.",
                ),
                Err(e) if e.kind == ErrorKind::MissingFixing => {
                    ("holidays", "Check the Commission holidays.")
                }
                Err(e) => return fixing_fail(e),
            };
            return Fail::new(
                ETS_E_MISSING_FIXING,
                format!("No as-if weekly price applies on {day}. {message}"),
            )
            .with("reason", Value::str(reason));
        }
        let help = more_data_would_help(&day, &owned, quiet, closed);
        match euets_fixing::no_price_message(&day, &priced, later, !closed.is_empty(), help) {
            Ok((reason, message)) => {
                Fail::new(ETS_E_MISSING_FIXING, message).with("reason", Value::str(reason.name()))
            }
            Err(e) => fixing_fail(e),
        }
    };
    if owned.is_empty() {
        return Err(no_price());
    }
    let at_row = |e: euets_fixing::Error| match (e.kind, e.location) {
        (ErrorKind::MissingFixing, None) => no_price(),
        _ => row_fail(e, &owned, &position, &day),
    };
    let dates: Vec<&str> = owned.iter().map(|[date, ..]| date.as_str()).collect();
    let with_price: Vec<&str> = owned
        .iter()
        .filter(|row| !row[2].is_empty())
        .map(|row| row[0].as_str())
        .collect();
    if let Some(week) = calendar
        .missing_week(&dates, &with_price, &day, quiet)
        .map_err(at_row)?
    {
        return Err(at_row(week.missing_auction(quiet.is_none()))
            .with("week", Value::str(week.label()))
            .with("week_start", Value::str(week.start())));
    }
    let rows = engine_rows(&owned);
    // Gaps are checked above, against the caller's weeks without auctions.
    let market = euets_fixing::Market::new(&day, &rows, &[], true).map_err(at_row)?;
    let fixing = calendar
        .price_in_force(&market, Application::Strict, Default::default())
        .map_err(at_row)?;
    encode_price(fixing)
}

pub(crate) fn encode_price(fixing: euets_fixing::Fixing) -> Result<ets_certificate_price, Fail> {
    let status = match fixing.status {
        Status::Computed => ETS_PRICE_COMPUTED,
        Status::Carried => ETS_PRICE_CARRIED,
        Status::Reconstructed => ETS_PRICE_RECONSTRUCTED,
        other => {
            return Err(Fail::new(
                ETS_E_INTERNAL,
                format!("the price in force came back {}", other.name()),
            ))
        }
    };
    let value = fixing
        .value
        .and_then(Micros::from_e4)
        .ok_or_else(|| Fail::invalid("the price does not fit int64 micros"))?;
    let source = fixing.carried_from.as_ref().unwrap_or(&fixing.period);
    Ok(ets_certificate_price {
        value_micros: value.0,
        status,
        week_start: ymd_of(&fixing.period.start())?,
        week: fill(fixing.period.label(), "week")?,
        source_week_start: ymd_of(&source.start())?,
        reserved: 0,
        source_week: fill(source.label(), "source_week")?,
    })
}

/// Check every row, including those outside the requested period.
fn validate_import(i: usize, r: &ets_import) -> Result<(i32, i32, i32), Fail> {
    let at = |f: Fail, column| f.at("imports", i, column);
    let parts = Ymd(r.date).parts("date").map_err(|f| at(f, "date"))?;
    if r.reserved != 0 {
        return Err(at(Fail::invalid("reserved must be zero"), "reserved"));
    }
    if r.mass_kg < 0 {
        return Err(at(Fail::invalid("mass_kg must not be negative"), "mass_kg"));
    }
    if r.certificates < 0 {
        return Err(at(
            Fail::invalid("certificates must not be negative"),
            "certificates",
        ));
    }

    Ok(parts)
}

pub(crate) fn import_dates(imports: &[ets_import]) -> Result<Vec<String>, Fail> {
    imports
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (y, m, d) = validate_import(i, r)?;
            Ok(format!("{y:04}-{m:02}-{d:02}"))
        })
        .collect()
}

/// Dates are already YYYYMMDD. A single pass covers both the import year and,
/// for a lot bought the following year, its separate October repurchase cutoff.
pub(crate) fn totals(
    imports: &[ets_import],
    year: i32,
    through: i32,
    opens: i32,
    next: bool,
) -> Result<(HoldingBasis, HoldingBasis), Fail> {
    let mut current = HoldingBasis {
        year,
        mass: 0,
        base: 0,
        before: 0,
    };
    let mut following = HoldingBasis {
        year: year.saturating_add(1),
        ..current
    };
    let overflow =
        || Fail::invalid("The imports add up past 2^64; check the mass and import certificates.");
    for (i, r) in imports.iter().enumerate() {
        validate_import(i, r)?;
        let (y, md) = (r.date / 10000, r.date % 10000);
        let sums = if y == year && md <= through {
            &mut current
        } else if next && y == following.year && md <= 1031 {
            &mut following
        } else {
            continue;
        };
        sums.mass = sums
            .mass
            .checked_add(r.mass_kg.unsigned_abs())
            .ok_or_else(overflow)?;
        sums.base = sums
            .base
            .checked_add(r.certificates.unsigned_abs())
            .ok_or_else(overflow)?;
        if md < opens {
            sums.before = sums
                .before
                .checked_add(r.mass_kg.unsigned_abs())
                .ok_or_else(overflow)?;
        }
    }
    Ok((current, following))
}

fn required_holding(imports: &[ets_import], as_of: i32) -> Result<i64, Fail> {
    let (year, month, _) = Ymd(as_of).parts("as_of")?;
    let (opens, through) = match month {
        1..=3 => (101, 331),
        4..=6 => (401, 630),
        7..=9 => (701, 930),
        _ => (1001, 1231),
    };
    let (basis, _) = totals(imports, year, through, opens, false)?;
    let n = basis.quantity().map_err(fixing_fail)?;
    i64::try_from(n).map_err(|_| Fail::invalid("the holding does not fit int64"))
}

/// The CBAM certificate price payable on `as_of` (YYYYMMDD, from 2027): the weekly
/// price published in the week after its auctions, sold from the next Commission
/// working day. `holidays` are Commission holidays (YYYYMMDD); none is assumed.
/// `no_auction_weeks` names the weeks without auctions, each by any day in it; NULL
/// means the weeks holding 25 December and 1 January. Every other week from the first
/// auction to the week before `as_of` must have an auction row, or the call is refused.
///
/// # Safety
/// Each array pointer must be NULL with a count of 0, or point to that many initialised
/// elements that stay valid and unmodified for the call; `out` must be NULL or point to
/// writable memory for one result. A NULL array with a nonzero count, a misaligned
/// pointer and a NULL `out` are refused with a status, not undefined behaviour.
#[no_mangle]
pub unsafe extern "C" fn ets_price_in_force(
    auctions: *const ets_auction,
    auction_count: usize,
    as_of: i32,
    holidays: *const i32,
    holiday_count: usize,
    no_auction_weeks: *const i32,
    no_auction_week_count: usize,
    out: *mut ets_certificate_price,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Price, || {
        check_out(out, "out")?;
        // SAFETY: the caller passes `auction_count` auctions and `holiday_count` days.
        let rows = unsafe { slice(auctions, auction_count, "auctions") }?;
        // SAFETY: as above.
        let closed = unsafe { slice(holidays, holiday_count, "holidays") }?;
        let quiet = if no_auction_weeks.is_null() {
            if no_auction_week_count != 0 {
                return Err(Fail::new(
                    ETS_E_NULL_ARGUMENT,
                    "no_auction_weeks is NULL with a nonzero count",
                ));
            }
            None
        } else {
            // SAFETY: the caller passes `no_auction_week_count` days.
            Some(unsafe { slice(no_auction_weeks, no_auction_week_count, "no_auction_weeks") }?)
        };
        let price = price_in_force(rows, as_of, closed, quiet)?;
        // SAFETY: checked above.
        unsafe { put(out, price, "out") }?;
        Ok(())
    })
}

/// Whole certificates to hold at the end of the quarter holding `as_of` (YYYYMMDD):
/// half of the year's import certificates to that quarter end, rounded up. Zero before 2027,
/// at 50 tonnes a year or less, and in the quarter the threshold is crossed. Imports
/// dated after `as_of` within the quarter count as the caller's forecast.
///
/// # Safety
/// Each array pointer must be NULL with a count of 0, or point to that many initialised
/// elements that stay valid and unmodified for the call; `out` must be NULL or point to
/// writable memory for one result. A NULL array with a nonzero count, a misaligned
/// pointer and a NULL `out` are refused with a status, not undefined behaviour.
#[no_mangle]
pub unsafe extern "C" fn ets_required_holding(
    imports: *const ets_import,
    import_count: usize,
    as_of: i32,
    out: *mut i64,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Holding, || {
        check_out(out, "out")?;
        // SAFETY: the caller passes `import_count` imports.
        let rows = unsafe { slice(imports, import_count, "imports") }?;
        let n = required_holding(rows, as_of)?;
        // SAFETY: checked above.
        unsafe { put(out, n, "out") }?;
        Ok(())
    })
}

/// 1 if a decision taken once a week on `as_of` (YYYYMMDD) is the last that can buy
/// before the quarter-end holding check: every later weekly decision day up to the
/// quarter end is one of the `holidays` (YYYYMMDD). With no holidays, the quarter-end
/// day and the six days before it. 0 otherwise, and before 2027.
///
/// # Safety
/// Each array pointer must be NULL with a count of 0, or point to that many initialised
/// elements that stay valid and unmodified for the call; `out` must be NULL or point to
/// writable memory for one result. A NULL array with a nonzero count, a misaligned
/// pointer and a NULL `out` are refused with a status, not undefined behaviour.
#[no_mangle]
pub unsafe extern "C" fn ets_last_week_of_quarter(
    as_of: i32,
    holidays: *const i32,
    holiday_count: usize,
    out: *mut i32,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::LastWeek, || {
        check_out(out, "out")?;
        let day = Ymd(as_of).text("as_of")?;
        // SAFETY: the caller passes `holiday_count` days.
        let closed = unsafe { slice(holidays, holiday_count, "holidays") }?;
        let closed = days(closed, "holidays")?;
        let closed: Vec<&str> = closed.iter().map(String::as_str).collect();
        let last = euets_fixing::last_week_of_quarter(&day, &closed).map_err(fixing_fail)?;
        // SAFETY: checked above.
        unsafe { put(out, i32::from(last), "out") }?;
        Ok(())
    })
}
