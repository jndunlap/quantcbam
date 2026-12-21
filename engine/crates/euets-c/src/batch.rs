//! One call for a series of queries over the same input tables.
//! Calendar strings and input rows are prepared once. No state survives a call.

use crate::cbam::*;
use crate::columns::prepared::Prepared;
use crate::ffi::*;
use crate::obligation::{ets_holding_split, ets_surrender_due};
use crate::units::Ymd;
use euets_fixing as rules;
use euets_rules::json::Value;

/// An import and the first day it was known. All dates are YYYYMMDD.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_observation {
    /// Mass and import certificates at the import date.
    pub row: ets_import,
    /// First date this observation was available.
    pub known_on: i32,
    /// 1 for a forecast, 0 for an actual import.
    pub forecast: i32,
}

/// Parameters of one calculation. Unused parameters are zero.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_query {
    /// 1 price, 2 holding, 3 last week, 4 surrender, 5 repurchase, 6 split, 7 working day, 8 order validity.
    /// 9 hypothetical weekly price, 10 hypothetical weekly order validity (same fields as 1 and 8).
    pub kind: i32,
    /// Snapshot date, YYYYMMDD. Zero for a complete annual surrender or split.
    pub as_of: i32,
    /// Import year, or purchase year for a cap.
    pub year: i32,
    /// Purchase date of a split lot or fill date of an order, YYYYMMDD.
    pub purchased_on: i32,
    /// Whole certificates purchased, or working days for kind 3 (lag) and 7 (offset).
    pub quantity: i64,
    /// Whole certificates already returned.
    pub repurchased: i64,
    /// Verified whole certificates or -1 for the estimate.
    pub declared: i64,
}

/// One answer. Only the requested result and its evidence are populated.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_answer {
    /// Payable certificate price and fixing weeks.
    pub price: ets_certificate_price,
    /// Annual surrender and deadline.
    pub due: ets_surrender_due,
    /// Allocation of one lot.
    pub split: ets_holding_split,
    /// Holding or repurchase count, or flag (0/1). Kind 7 returns YYYYMMDD.
    pub quantity: i64,
    /// Cumulative mass at the holding check in kg.
    pub mass_kg: u64,
    /// Mass before that quarter in kg.
    pub prior_kg: u64,
    /// Adjusted whole certificates through quarter end.
    pub certificates: u64,
    /// Threshold in kg used by the rule.
    pub threshold_kg: u64,
    /// Required share in percent.
    pub percentage: u64,
    /// First year of the quarterly check.
    pub first_year: i32,
    /// Reserved for alignment.
    pub reserved: i32,
}

#[derive(Default)]
struct Observations {
    dates: Vec<i32>,
    known: Vec<i32>,
    mass: Vec<i64>,
    certificates: Vec<i64>,
}

impl Observations {
    fn index(&self, book: Prepared, forecast: bool) -> Result<Prepared, Fail> {
        book.with_rows(
            &self.dates,
            Some(&self.known),
            &self.mass,
            &self.certificates,
            forecast,
        )
    }
}

/// The book an `ets_batch` call evaluates against: its tables checked and indexed once.
///
/// # Safety
/// As `ets_batch`, for the five input arrays.
#[allow(clippy::too_many_arguments)]
unsafe fn batch_book(
    observations: *const ets_observation,
    observation_count: usize,
    auctions: *const ets_auction,
    auction_count: usize,
    holidays: *const i32,
    holiday_count: usize,
    quiet: *const i32,
    quiet_count: usize,
) -> Result<Prepared, Fail> {
    // SAFETY: each pair is a caller-owned immutable array for this call.
    let (obs, market, closed, empty) = unsafe {
        (
            slice(observations, observation_count, "observations")?,
            slice(auctions, auction_count, "auctions")?,
            slice(holidays, holiday_count, "holidays")?,
            slice(quiet, quiet_count, "no_auction_weeks")?,
        )
    };
    let holidays = days(closed, "holidays")?;
    let quiet_days = days(empty, "no_auction_weeks")?;
    let inputs: Vec<_> = obs.iter().map(|o| o.row).collect();
    let dates = import_dates(&inputs)?;
    let mut actual = Observations::default();
    let mut plans = Observations::default();
    for (i, o) in obs.iter().enumerate() {
        let known = Ymd(o.known_on)
            .text("known_on")
            .map_err(|e| e.at("imports", i, "known_on"))?;
        if !matches!(o.forecast, 0 | 1) || (o.forecast == 1 && o.known_on >= o.row.date) {
            return Err(Fail::invalid(
                "forecast must be 0 or 1 and forecasts must be known before the import",
            )
            .at("imports", i, "forecast"));
        }
        let dst = if o.forecast == 1 {
            &mut plans
        } else {
            &mut actual
        };
        dst.dates
            .push(rules::snapshot_day(&dates[i]).map_err(fixing_fail)?);
        dst.known
            .push(rules::snapshot_day(&known).map_err(fixing_fail)?);
        dst.mass.push(o.row.mass_kg);
        dst.certificates.push(o.row.certificates);
    }
    let book = Prepared::with_market(
        auction_text(market)?,
        holidays,
        (!quiet.is_null()).then_some(quiet_days),
    );
    plans.index(actual.index(book, false)?, true)
}

/// Each query's answer, or, for a refused query, a zeroed answer and its status.
pub(crate) fn each_row(
    requests: &[ets_query],
    answer: impl Fn(&ets_query) -> Result<ets_answer, Fail>,
) -> (Vec<ets_answer>, Vec<ets_status>) {
    requests
        .iter()
        .map(|q| match answer(q) {
            Ok(a) => (a, ETS_OK),
            Err(e) => (ets_answer::default(), e.code),
        })
        .unzip()
}

/// Writes one answer and one status a query.
///
/// # Safety
/// `out` and `status` must be separate writable arrays of `answers.len()` elements, checked
/// for null and alignment, and not overlap the fresh vectors.
pub(crate) unsafe fn write_rows(
    answers: &[ets_answer],
    statuses: &[ets_status],
    out: *mut ets_answer,
    status: *mut ets_status,
) {
    // SAFETY: by this function's contract.
    unsafe {
        std::ptr::copy_nonoverlapping(answers.as_ptr(), out, answers.len());
        std::ptr::copy_nonoverlapping(statuses.as_ptr(), status, statuses.len());
    }
}

/// Checks that `count` answers and statuses can be allocated.
pub(crate) fn row_capacity(count: usize) -> Result<(), Fail> {
    if std::alloc::Layout::array::<ets_answer>(count).is_err() {
        return Err(Fail::invalid(
            "query_count exceeds the maximum result length",
        ));
    }
    Ok(())
}

/// Evaluate in input order. A failed query sets batch_index and leaves all output untouched.
/// NULL quiet days selects the default calendar. A non-null empty array disables it.
///
/// # Safety
/// Each nonempty input must be readable, initialized and immutable for its count.
/// For a nonempty batch, out must provide separate writable space for query_count answers.
/// Null nonempty arrays, excessive lengths and misalignment are rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_batch(
    queries: *const ets_query,
    query_count: usize,
    observations: *const ets_observation,
    observation_count: usize,
    auctions: *const ets_auction,
    auction_count: usize,
    holidays: *const i32,
    holiday_count: usize,
    quiet: *const i32,
    quiet_count: usize,
    out: *mut ets_answer,
) -> ets_status {
    guard(|| {
        if query_count == 0 {
            return Ok(());
        }
        check_out(out, "out")?;
        row_capacity(query_count)?;
        // SAFETY: the caller's queries are an immutable array for this call.
        let requests = unsafe { slice(queries, query_count, "queries")? };
        // SAFETY: the five input arrays, as ets_batch's contract gives them.
        let book = unsafe {
            batch_book(
                observations,
                observation_count,
                auctions,
                auction_count,
                holidays,
                holiday_count,
                quiet,
                quiet_count,
            )?
        };
        let answers = requests
            .iter()
            .enumerate()
            .map(|(i, q)| {
                book.query(q).map_err(|e| {
                    e.with(
                        "batch_index",
                        Value::int(i64::try_from(i).unwrap_or(i64::MAX)),
                    )
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        // SAFETY: out has checked alignment and capacity by contract. Fresh answers
        // cannot overlap it. Every field is Copy and the count fits a single allocation.
        unsafe {
            std::ptr::copy_nonoverlapping(answers.as_ptr(), out, answers.len());
        }
        Ok(())
    })
}

/// As `ets_batch`, but each query on its own: a refused query gets its status in `status`
/// and a zeroed answer, and the others are answered. The call fails as a whole, writing
/// nothing, only for a problem with the call or its tables (a null or misaligned array, a
/// bad auction, import or calendar row). A refused query's message and detail are those of
/// `ets_batch` on that query alone; they are not kept, so the last error is left as it was.
///
/// # Safety
/// As `ets_batch`, and for a nonempty batch `status` must provide separate writable space
/// for query_count statuses.
#[no_mangle]
pub unsafe extern "C" fn ets_batch_rows(
    queries: *const ets_query,
    query_count: usize,
    observations: *const ets_observation,
    observation_count: usize,
    auctions: *const ets_auction,
    auction_count: usize,
    holidays: *const i32,
    holiday_count: usize,
    quiet: *const i32,
    quiet_count: usize,
    out: *mut ets_answer,
    status: *mut ets_status,
) -> ets_status {
    guard(|| {
        if query_count == 0 {
            return Ok(());
        }
        check_out(out, "out")?;
        check_out(status, "status")?;
        row_capacity(query_count)?;
        // SAFETY: the caller's queries are an immutable array for this call.
        let requests = unsafe { slice(queries, query_count, "queries")? };
        // SAFETY: the five input arrays, as ets_batch's contract gives them.
        let book = unsafe {
            batch_book(
                observations,
                observation_count,
                auctions,
                auction_count,
                holidays,
                holiday_count,
                quiet,
                quiet_count,
            )?
        };
        let (answers, statuses) = each_row(requests, |q| book.query(q));
        // SAFETY: out and status are checked, separate and sized for query_count by contract.
        unsafe { write_rows(&answers, &statuses, out, status) };
        Ok(())
    })
}

pub(crate) fn holding_count(basis: &rules::HoldingBasis) -> Result<i64, Fail> {
    i64::try_from(basis.quantity().map_err(fixing_fail)?)
        .map_err(|_| Fail::invalid("certificate count exceeds int64"))
}

pub(crate) fn holding_answer(basis: rules::HoldingBasis) -> Result<ets_answer, Fail> {
    Ok(ets_answer {
        quantity: holding_count(&basis)?,
        mass_kg: basis.mass,
        prior_kg: basis.before,
        certificates: basis.base,
        threshold_kg: rules::THRESHOLD_KG,
        percentage: rules::HOLDING_SHARE_PCT,
        first_year: rules::HOLDING_FROM_YEAR,
        ..ets_answer::default()
    })
}
