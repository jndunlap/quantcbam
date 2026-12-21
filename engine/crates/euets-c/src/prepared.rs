//! Immutable daily indexes. Only affected years are copied by an append.
//! Import years, disclosure days and the market calendar are independent.
use super::*;
use crate::batch::{ets_query, holding_count};
use crate::cbam::{
    auction_text, days, encode_price, engine_rows, ets_auction, price_day, price_from_rows,
};
use crate::obligation::{encode_due, encode_split, whole};
use crate::units::Ymd;
use euets_fixing::{
    self as rules, snapshot_day, AnnualTotals, Application, Period, Status, WorkingDays,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[path = "history.rs"]
pub mod history;

#[derive(Default)]
struct Market {
    disclosures: Option<history::Disclosures>,
    auctions: Vec<[String; 5]>,
    closed: Vec<String>,
    quiet: Option<Vec<String>>,
    calendar: OnceLock<WorkingDays>,
    replay: OnceLock<WorkingDays>,
    history: OnceLock<Option<rules::Market>>,
    computed: Mutex<HashMap<(Period, bool), ets_answer>>,
}

fn refs(xs: &[String]) -> Vec<&str> {
    xs.iter().map(String::as_str).collect()
}

impl Market {
    fn calendar(&self, replay: bool) -> Result<&WorkingDays, Fail> {
        let slot = if replay { &self.replay } else { &self.calendar };
        if let Some(c) = slot.get() {
            return Ok(c);
        }
        let c = WorkingDays::new(&refs(&self.closed)).map_err(fixing_fail)?;
        Ok(slot.get_or_init(|| if replay { c.as_if_weekly() } else { c }))
    }

    fn query(&self, q: &ets_query) -> Result<ets_answer, Fail> {
        let replay = matches!(q.kind, 9 | 10 | 14);
        let calendar = self.calendar(replay)?;
        if matches!(q.kind, 3 | 7 | 8 | 10..=14) {
            let day = Ymd(q.as_of).text("as_of")?;
            let offset = |name| {
                u32::try_from(q.quantity).map_err(|_| {
                    Fail::invalid(format!(
                        "{name} must be a nonnegative count up to 4294967295"
                    ))
                })
            };
            let quantity = match q.kind {
                3 => i64::from(
                    calendar
                        .last_week_with_lag(&day, offset("fill_lag")?)
                        .map_err(fixing_fail)?,
                ),
                11 | 14 => calendar
                    .last_fill(&day)
                    .map_err(fixing_fail)?
                    .map_or(0, |d| i64::from(Ymd::parse_iso(&d).0)),
                12 | 13 => {
                    let (end, last) = calendar
                        .decision_dates(&day, offset("fill_lag")?)
                        .map_err(fixing_fail)?;
                    if q.kind == 13 {
                        i64::from(Ymd::parse_iso(&end).0)
                    } else {
                        last.map_or(0, |d| i64::from(Ymd::parse_iso(&d).0))
                    }
                }
                7 => {
                    let advanced = calendar.offset(&day, q.quantity).map_err(fixing_fail)?;
                    i64::from(Ymd::parse_iso(&advanced).0)
                }
                _ => i64::from(
                    calendar
                        .order_valid(&day, &Ymd(q.purchased_on).text("fill_on")?)
                        .map_err(fixing_fail)?,
                ),
            };
            return Ok(ets_answer {
                quantity,
                ..ets_answer::default()
            });
        }
        let day = price_day(q.as_of, replay)?;
        let selected;
        let rows = if let Some(index) = &self.disclosures {
            if let Ok(period) = calendar.in_force_week(&day, Application::Strict) {
                if let Some(answer) = index.computed(&self.auctions, q.as_of, &period, replay) {
                    return Ok(answer);
                }
            }
            selected = index.select(&self.auctions, q.as_of);
            &selected
        } else {
            if let Ok(period) = calendar.in_force_week(&day, Application::Strict) {
                if let Some(answer) = self.computed_week(period, replay) {
                    return Ok(answer);
                }
            }
            &self.auctions
        };
        // Carry, incomplete schedules and diagnostics need the precise as-of
        // filter, quiet weeks and original row numbers, including future rows.
        let quiet = self.quiet.as_deref().map(refs);
        Ok(ets_answer {
            price: price_from_rows(
                rows,
                day,
                &refs(&self.closed),
                quiet.as_deref(),
                calendar,
                replay,
            )?,
            ..ets_answer::default()
        })
    }

    fn computed_week(&self, period: Period, replay: bool) -> Option<ets_answer> {
        // A computed fixing uses only successful auctions in a finished week.
        // That week itself ends the gap search. Never reuse a carry or error.
        // Any bad row (even in the future) disables the shortcut for this book.
        let market = self
            .history
            .get_or_init(|| {
                rules::Market::new("9999-12-31", &engine_rows(&self.auctions), &[], true).ok()
            })
            .as_ref()?;
        // The same ISO week can have different bases at the 2027 split.
        let key = (period, replay);
        if let Some(answer) = self.computed.lock().ok()?.get(&key) {
            return Some(*answer);
        }
        let answer = computed_price(market, &key.0, replay)?;
        // Bounded by the number of successful auction weeks in the caller's data.
        self.computed.lock().ok()?.insert(key, answer);
        Some(answer)
    }
}

fn computed_price(market: &rules::Market, period: &Period, replay: bool) -> Option<ets_answer> {
    let fixing = if replay {
        market.replay_week(period)
    } else {
        market.fix(rules::Index::Cbam, period, Default::default())
    }
    .ok()?;
    if fixing.status != Status::Computed {
        return None;
    }
    let answer = ets_answer {
        price: encode_price(fixing).ok()?,
        ..ets_answer::default()
    };
    Some(answer)
}

/// A reusable import and auction context. Clones share unchanged years.
#[derive(Clone, Default)]
pub struct Prepared {
    versions: Option<Arc<Mutex<cbam_engine::history::Replay>>>,
    actual: BTreeMap<i32, Arc<Year>>,
    plans: BTreeMap<i32, Arc<Year>>,
    market: Arc<Market>,
}

// The C pointer is an opaque token, never an address to dereference. Checking a
// marker in a freed Box would itself be a use-after-free. Keep the magic tag in
// the low byte and never recycle a serial, even after the last owner releases it.
// Each call takes an Arc under the lock and does the actual work without it.
const HANDLE_TAG: usize = 0xb0;
struct Handles {
    next: usize,
    live: BTreeMap<usize, Arc<Prepared>>,
}

static HANDLES: Mutex<Handles> = Mutex::new(Handles {
    next: HANDLE_TAG,
    live: BTreeMap::new(),
});

fn handles() -> std::sync::MutexGuard<'static, Handles> {
    HANDLES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn register(book: Prepared) -> Result<*mut Prepared, Fail> {
    let mut books = handles();
    let id = books.next;
    books.next = id
        .checked_add(256)
        .ok_or_else(|| Fail::new(ETS_E_INTERNAL, "prepared handle space exhausted"))?;
    books.live.insert(id, Arc::new(book));
    Ok(std::ptr::null_mut::<u8>().wrapping_add(id).cast())
}

fn invalid_book() -> Fail {
    Fail::invalid("unknown or released prepared handle")
}

fn handle_id(book: *const Prepared) -> Result<usize, Fail> {
    if book.is_null() {
        return Err(Fail::new(
            ETS_E_NULL_ARGUMENT,
            "prepared handle is a null pointer",
        ));
    }
    let id = book as usize;
    if id & 0xff != HANDLE_TAG {
        return Err(invalid_book());
    }
    Ok(id)
}

fn lookup(book: *const Prepared) -> Result<Arc<Prepared>, Fail> {
    let id = handle_id(book)?;
    handles().live.get(&id).cloned().ok_or_else(invalid_book)
}

fn year_at(day: i32) -> Result<i32, Fail> {
    let (mut lo, mut hi) = (1000i32, 10000i32);
    while lo.saturating_add(1) < hi {
        let mid = lo.saturating_add(hi) / 2;
        if holding_calendar(mid).map_err(fixing_fail)?[0] <= day {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(lo)
}

fn extend(index: &mut BTreeMap<i32, Arc<Year>>, rows: Rows<'_>) -> Result<(), Fail> {
    if rows.dates.is_empty() {
        return Ok(());
    }
    let first = holding_calendar(1000).map_err(fixing_fail)?[0];
    let after = holding_calendar(9999).map_err(fixing_fail)?[4];
    let (first_day, last_day) = rows
        .dates
        .iter()
        .fold((i32::MAX, i32::MIN), |(lo, hi), &d| (lo.min(d), hi.max(d)));
    // Reuse the calendar for a new batch in an existing year.
    if let Some(previous) = find(index, first_day).filter(|y| last_day < y.starts[4]) {
        let mut delta = Year::new(previous.year)?;
        rows.add_to(std::slice::from_mut(&mut delta), first..after)?;
        delta.accumulate();
        delta.merge(previous)?;
        index.insert(delta.starts[0], Arc::new(delta));
        return Ok(());
    }
    let lo = year_at(first_day)?;
    let hi = if last_day < holding_calendar(lo).map_err(fixing_fail)?[4] {
        lo
    } else {
        year_at(last_day)?
    };
    // Never allocate thousands of empty years for two distant dates.
    let mut years = if hi.saturating_sub(lo) < 16 {
        (lo..=hi).map(Year::new).collect::<Result<Vec<_>, _>>()?
    } else {
        let mut seen = std::collections::BTreeSet::new();
        for &d in rows.dates {
            seen.insert(year_at(d)?);
        }
        seen.into_iter()
            .map(Year::new)
            .collect::<Result<Vec<_>, _>>()?
    };
    rows.add_to(&mut years, first..after)?;
    for mut year in years {
        year.accumulate();
        if let Some(previous) = index.get(&year.starts[0]) {
            year.merge(previous)?;
        }
        index.insert(year.starts[0], Arc::new(year));
    }
    Ok(())
}

fn find(index: &BTreeMap<i32, Arc<Year>>, day: i32) -> Option<&Year> {
    let (_, year) = index.range(..=day).next_back()?;
    (day < year.starts[4]).then_some(year)
}

#[inline]
fn daily_basis(year: &Year, plan: Option<&Year>, day: i32) -> Result<HoldingBasis, Fail> {
    let mut total = year.totals(day)?;
    if let Some(p) = plan {
        total.add(p.totals(day)?)?;
    }
    total.basis(year.year)
}

impl Prepared {
    pub(crate) fn with_market(
        auctions: Vec<[String; 5]>,
        closed: Vec<String>,
        quiet: Option<Vec<String>>,
    ) -> Self {
        Self {
            market: Arc::new(Market {
                auctions,
                closed,
                quiet,
                ..Market::default()
            }),
            ..Self::default()
        }
    }

    /// Append validated Date32 columns. Forecasts expire on their import day.
    /// Earlier snapshots are unchanged. A repeated row is an additional import.
    pub fn append(
        &self,
        dates: &[i32],
        known: Option<&[i32]>,
        mass: &[i64],
        certificates: &[i64],
        forecast: bool,
    ) -> Result<Self, Fail> {
        self.clone()
            .with_rows(dates, known, mass, certificates, forecast)
    }

    pub(crate) fn with_rows(
        mut self,
        dates: &[i32],
        known: Option<&[i32]>,
        mass: &[i64],
        certificates: &[i64],
        forecast: bool,
    ) -> Result<Self, Fail> {
        if self.versions.is_some() {
            return Err(Fail::invalid("append to an account with ets_history"));
        }
        let len = dates.len();
        if len != mass.len()
            || len != certificates.len()
            || known.is_some_and(|x| x.len() != len)
            || (forecast && len != 0 && known.is_none())
        {
            return Err(Fail::invalid(
                "columns must have equal lengths and forecasts need known_on",
            ));
        }
        let rows = Rows {
            dates,
            known: known.unwrap_or_default(),
            mass,
            certificates,
            forecast,
        };
        extend(
            if forecast {
                &mut self.plans
            } else {
                &mut self.actual
            },
            rows,
        )?;
        Ok(self)
    }

    // Both indexes are keyed by import year. Look up both once per year,
    // even when actual imports and forecasts start in different years.
    fn sources(&self, day: i32) -> Option<(&Year, Option<&Year>)> {
        match (find(&self.actual, day), find(&self.plans, day)) {
            (Some(actual), plan) => Some((actual, plan)),
            (None, plan) => plan.map(|p| (p, None)),
        }
    }

    fn basis(&self, day: i32) -> Result<HoldingBasis, Fail> {
        if let Some((year, plan)) = self.sources(day) {
            return daily_basis(year, plan, day);
        }
        Self::empty_basis(day)
    }

    fn empty_basis(day: i32) -> Result<HoldingBasis, Fail> {
        if !(holding_calendar(1000).map_err(fixing_fail)?[0]
            ..holding_calendar(9999).map_err(fixing_fail)?[4])
            .contains(&day)
        {
            return Err(Fail::invalid("as_of must be a date in 1000..9999"));
        }
        Totals::default().basis(year_at(day)?)
    }

    // D1, D2 and D4 distinguish imports through September from later imports.
    fn annual(&self, year: i32, cutoff: i32, october: bool) -> Result<AnnualTotals, Fail> {
        let start = holding_calendar(year).map_err(fixing_fail)?[0];
        let Some(y) = self.actual.get(&start) else {
            return Ok(AnnualTotals::default());
        };
        if cutoff < start {
            return Ok(AnnualTotals::default());
        }
        let (last, late) = if october {
            (y.starts[3].saturating_add(30), &y.after_october)
        } else {
            (y.starts[4].saturating_sub(1), &y.after_year)
        };
        let mut sums = y.totals(cutoff.min(last))?;
        if cutoff < y.starts[3] {
            sums.prior = sums.mass;
        }
        for (_, extra) in late.range(..=cutoff) {
            sums.add(*extra)?;
        }
        let count = |v| u64::try_from(v).map_err(|_| Fail::invalid("annual totals exceed 64 bits"));
        Ok(AnnualTotals {
            mass: count(sums.mass)?,
            base: count(sums.certificates)?,
            through_september: count(sums.prior)?,
        })
    }

    /// Evaluate one standard batch query. Query dates use YYYYMMDD. A refusal names the
    /// rule the query applies.
    pub fn query(&self, q: &ets_query) -> Result<ets_answer, Fail> {
        self.answer(q)
            .map_err(|fail| fail.cited(crate::cite::Rule::of_kind(q.kind)))
    }

    fn answer(&self, q: &ets_query) -> Result<ets_answer, Fail> {
        if matches!(q.kind, 1 | 3 | 7..=14) {
            return self.market.query(q);
        }
        let cutoff = match (q.kind, q.as_of) {
            (4, 0) => "9999-12-31".to_owned(),
            (6, 0) => format!("{:04}-10-31", q.year.saturating_add(1)),
            _ => Ymd(q.as_of).text("as_of")?,
        };
        let day = snapshot_day(&cutoff).map_err(fixing_fail)?;
        if q.kind == 2 {
            return holding_answer(self.basis(day)?);
        }
        if !(4..=6).contains(&q.kind) || !(1000..=9998).contains(&q.year) {
            return Err(Fail::invalid(
                "expected a query kind from 1 to 14 and a valid year for annual requests",
            ));
        }
        let totals = self.annual(q.year, day, false)?;
        let declared = || {
            if q.declared == -1 {
                Ok(None)
            } else {
                whole(q.declared, "declared").map(Some)
            }
        };
        let mut out = ets_answer::default();
        match q.kind {
            4 => {
                out.due = encode_due(
                    rules::surrender_from_totals(totals, q.year, declared()?)
                        .map_err(fixing_fail)?,
                )?
            }
            5 => {
                let cap = rules::cap_from_totals(
                    totals,
                    q.year,
                    whole(q.quantity, "quantity")?,
                    whole(q.repurchased, "repurchased")?,
                    &cutoff,
                )
                .map_err(fixing_fail)?;
                out.quantity = i64::try_from(cap)
                    .map_err(|_| Fail::invalid("certificate count exceeds int64"))?;
            }
            _ => {
                let bought = Ymd(q.purchased_on).text("purchased_on")?;
                let purchase = q.purchased_on / 10000;
                let cap = if purchase == q.year.saturating_add(1) {
                    self.annual(purchase, day, true)?
                } else {
                    totals
                };
                out.split = encode_split(
                    rules::split_from_totals_with_repurchases(
                        totals,
                        cap,
                        q.year,
                        whole(q.quantity, "quantity")?,
                        &bought,
                        declared()?,
                        whole(q.repurchased, "repurchased")?,
                    )
                    .map_err(|e| {
                        let mut fail = fixing_fail(e);
                        if let Some(reason) = fail.message.strip_prefix("bought must ") {
                            fail.message = format!("purchased_on must {reason}");
                        }
                        fail
                    })?,
                )?;
            }
        }
        Ok(out)
    }
}

/// Prepare or append immutable columns. Null parent creates a fresh market.
/// # Safety
/// Nonempty inputs are immutable arrays of the given lengths. Supply separate
/// writable pointer storage for out. Unknown and released parents are rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_prepare(
    parent: *const Prepared,
    dates: *const i32,
    known: *const i32,
    mass: *const i64,
    certificates: *const i64,
    count: usize,
    plan_dates: *const i32,
    plan_known: *const i32,
    plan_mass: *const i64,
    plan_certificates: *const i64,
    plan_count: usize,
    auctions: *const ets_auction,
    auction_count: usize,
    closed: *const i32,
    closed_count: usize,
    quiet: *const i32,
    quiet_count: usize,
    out: *mut *mut Prepared,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: the caller keeps all borrowed slices live through this call.
        let book = unsafe {
            let initial = if parent.is_null() {
                Prepared::with_market(
                    auction_text(slice(auctions, auction_count, "auctions")?)?,
                    days(slice(closed, closed_count, "holidays")?, "holidays")?,
                    if quiet.is_null() && quiet_count == 0 {
                        None
                    } else {
                        Some(days(
                            slice(quiet, quiet_count, "no_auction_weeks")?,
                            "no_auction_weeks",
                        )?)
                    },
                )
            } else {
                if auction_count != 0 || closed_count != 0 || quiet_count != 0 || !quiet.is_null() {
                    return Err(Fail::invalid(
                        "append keeps the original auction history and calendar",
                    ));
                }
                lookup(parent)?.as_ref().clone()
            };
            let actual = initial.with_rows(
                slice(dates, count, "date")?,
                if known.is_null() {
                    None
                } else {
                    Some(slice(known, count, "known_on")?)
                },
                slice(mass, count, "mass_kg")?,
                slice(certificates, count, "certificates")?,
                false,
            )?;
            if plan_count == 0 {
                actual
            } else {
                actual.with_rows(
                    slice(plan_dates, plan_count, "forecast.date")?,
                    Some(slice(plan_known, plan_count, "forecast.known_on")?),
                    slice(plan_mass, plan_count, "forecast.mass_kg")?,
                    slice(plan_certificates, plan_count, "forecast.certificates")?,
                    true,
                )?
            }
        };
        // SAFETY: validated writable slot, now handing one owned allocation to the caller.
        unsafe {
            out.write(register(book)?);
        }
        Ok(())
    })
}

/// Release a prepared snapshot. Null is a no-op. Unknown and released
/// tokens are rejected without reading through the caller's pointer.
/// # Safety
/// Pass only an opaque token, never a reference to the underlying storage.
#[no_mangle]
pub unsafe extern "C" fn ets_prepared_free(book: *mut Prepared) -> ets_status {
    guard(|| {
        if !book.is_null() {
            let id = handle_id(book)?;
            let released = handles().live.remove(&id).ok_or_else(invalid_book)?;
            drop(released);
        }
        Ok(())
    })
}

/// Evaluate prepared queries in order. Failures leave output untouched.
/// # Safety
/// Unknown and released tokens are rejected. The two arrays must be separate readable
/// queries and writable answers of length count.
#[no_mangle]
pub unsafe extern "C" fn ets_prepared_query(
    book: *const Prepared,
    queries: *const ets_query,
    count: usize,
    out: *mut ets_answer,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: the caller supplies the request array. Lookup retains the snapshot.
        let (book, requests) = unsafe { (lookup(book)?, slice(queries, count, "queries")?) };
        if std::alloc::Layout::array::<ets_answer>(count).is_err() {
            return Err(Fail::invalid("too many answers"));
        }
        if let [q] = requests {
            let answer = book.query(q).map_err(|e| indexed(e, 0))?;
            // SAFETY: a single query requires one writable, aligned output, checked above.
            return unsafe { put(out, answer, "out") };
        }
        let answers = requests
            .iter()
            .enumerate()
            .map(|(i, q)| book.query(q).map_err(|e| indexed(e, i)))
            .collect::<Result<Vec<_>, _>>()?;
        // SAFETY: fresh source, separate checked caller output sized for count answers.
        unsafe {
            std::ptr::copy_nonoverlapping(answers.as_ptr(), out, count);
        }
        Ok(())
    })
}

/// As `ets_prepared_query`, but each query on its own: a refused query gets its status in
/// `status` and a zeroed answer, and the others are answered. The call fails as a whole,
/// writing nothing, only for a problem with the call itself (a null or misaligned array, too
/// many queries). A refused query's message and detail are those of `ets_prepared_query` on
/// that query alone; they are not kept, so the last error is left as it was.
/// # Safety
/// As `ets_prepared_query`, and `status` must be separate writable storage for count statuses.
#[no_mangle]
pub unsafe extern "C" fn ets_prepared_query_rows(
    book: *const Prepared,
    queries: *const ets_query,
    count: usize,
    out: *mut ets_answer,
    status: *mut ets_status,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        check_out(status, "status")?;
        // SAFETY: the caller supplies the request array. Lookup retains the snapshot.
        let (book, requests) = unsafe { (lookup(book)?, slice(queries, count, "queries")?) };
        crate::batch::row_capacity(count)?;
        let (answers, statuses) = crate::batch::each_row(requests, |q| book.query(q));
        // SAFETY: out and status are checked, separate and sized for count by contract.
        unsafe { crate::batch::write_rows(&answers, &statuses, out, status) };
        Ok(())
    })
}

/// Return contiguous int64 holdings for signed days since 1970-01-01.
/// # Safety
/// Unknown and released tokens are rejected. Supply count immutable dates and separate
/// writable storage for count quantities.
#[no_mangle]
pub unsafe extern "C" fn ets_prepared_holding(
    book: *const Prepared,
    dates: *const i32,
    count: usize,
    out: *mut i64,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Holding, || {
        check_out(out, "out")?;
        // SAFETY: pointer validity and lifetimes are guaranteed for this call.
        let (book, days) = unsafe { (lookup(book)?, slice(dates, count, "dates")?) };
        if std::alloc::Layout::array::<i64>(count).is_err() {
            return Err(Fail::invalid("too many quantities"));
        }
        let mut sources: Option<(&Year, Option<&Year>)> = None;
        let mut quantities = Vec::with_capacity(count);
        for (i, &day) in days.iter().enumerate() {
            let pair = match sources {
                Some((year, plan)) if (year.starts[0]..year.starts[4]).contains(&day) => {
                    Some((year, plan))
                }
                _ => book.sources(day),
            };
            sources = pair;
            let basis = match pair {
                Some((year, plan)) => daily_basis(year, plan, day),
                None => Prepared::empty_basis(day),
            };
            quantities.push(
                basis
                    .and_then(|b| holding_count(&b))
                    .map_err(|e| indexed(e, i))?,
            );
        }
        // SAFETY: non-overlapping checked result array with count writable slots.
        unsafe {
            std::ptr::copy_nonoverlapping(quantities.as_ptr(), out, count);
        }
        Ok(())
    })
}

/// Weekly quote schedule. Separate from ets_certificate_price so 4.x callers
/// retain the same allocation size for both individual prices and arrays.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_sale_dates {
    /// Scheduled Commission publication, YYYYMMDD.
    pub published_on: i32,
    /// First date payable, YYYYMMDD or zero if the price expired before sales opened.
    pub on_sale_from: i32,
    /// Last date payable inclusive, YYYYMMDD or zero together with on_sale_from.
    pub on_sale_until: i32,
}

/// ABI 4.7 schedule with an explicit next change. The ABI 4.6
/// ets_sale_dates remains unchanged for clients allocating three dates.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_quote_timing {
    /// Scheduled commission publication (YYYYMMDD).
    pub published_on: i32,
    /// First sale day or zero before sales open (YYYYMMDD).
    pub on_sale_from: i32,
    /// Inclusive last day or zero together with on_sale_from (YYYYMMDD).
    pub on_sale_until: i32,
    /// Next applicable quote, even if carried (YYYYMMDD).
    pub next_change: i32,
}

impl From<ets_quote_timing> for ets_sale_dates {
    fn from(d: ets_quote_timing) -> Self {
        Self {
            published_on: d.published_on,
            on_sale_from: d.on_sale_from,
            on_sale_until: d.on_sale_until,
        }
    }
}

/// Resolve strict weekly dates for price requests using the same Commission
/// calendar as the quote. Does not require auctions. Output is atomic.
///
/// # Safety
/// Unknown and released book tokens are rejected. Null selects the holiday array. Queries and holidays
/// must be readable for their lengths, out separately writable for count results.
#[no_mangle]
pub unsafe extern "C" fn ets_price_windows(
    book: *const Prepared,
    queries: *const ets_query,
    count: usize,
    holidays: *const i32,
    holiday_count: usize,
    out: *mut ets_sale_dates,
) -> ets_status {
    // SAFETY: the caller supplies the buffers required by windows.
    unsafe { windows(book, queries, count, holidays, holiday_count, out) }
}

/// Resolve strict weekly dates and the next quote for price requests using the same Commission
/// calendar as the quote. Does not require auctions. Output is atomic.
///
/// # Safety
/// Unknown and released book tokens are rejected. Null selects the holiday array. Queries and holidays
/// must be readable for their lengths, out separately writable for count results.
#[no_mangle]
pub unsafe extern "C" fn ets_price_timing(
    book: *const Prepared,
    queries: *const ets_query,
    count: usize,
    holidays: *const i32,
    holiday_count: usize,
    out: *mut ets_quote_timing,
) -> ets_status {
    // SAFETY: the caller supplies the buffers required by windows.
    unsafe { windows(book, queries, count, holidays, holiday_count, out) }
}

// Safety: same contract as ets_price_windows. Only the output layout varies.
unsafe fn windows<T: From<ets_quote_timing> + Copy>(
    book: *const Prepared,
    queries: *const ets_query,
    count: usize,
    holidays: *const i32,
    holiday_count: usize,
    out: *mut T,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Price, || {
        if count == 0 {
            return Ok(());
        }
        check_out(out, "out")?;
        // SAFETY: the caller supplies count readable queries. Their layout is
        // larger than the corresponding results, so this bounds both sizes.
        let requests = unsafe { slice(queries, count, "queries")? };
        let supplied;
        let snapshot;
        let market = if book.is_null() {
            // SAFETY: the caller supplies holiday_count readable YYYYMMDD dates.
            let closed = days(
                unsafe { slice(holidays, holiday_count, "holidays")? },
                "holidays",
            )?;
            supplied = Market {
                closed,
                ..Default::default()
            };
            &supplied
        } else {
            if holiday_count != 0 {
                return Err(Fail::invalid(
                    "a prepared book already supplies the holidays",
                ));
            }
            snapshot = lookup(book)?;
            &snapshot.market
        };
        let resolve = |q: &ets_query| {
            if !matches!(q.kind, 1 | 9) {
                return Err(Fail::invalid("price windows require query kind 1 or 9"));
            }
            let replay = q.kind == 9;
            let d = market
                .calendar(replay)?
                .sale_dates(&price_day(q.as_of, replay)?)
                .map_err(fixing_fail)?;
            Ok(T::from(ets_quote_timing {
                next_change: Ymd::parse_iso(&d.next_change).0,
                published_on: Ymd::parse_iso(&d.published_on).0,
                on_sale_from: d.on_sale_from.as_deref().map_or(0, |s| Ymd::parse_iso(s).0),
                on_sale_until: d
                    .on_sale_until
                    .as_deref()
                    .map_or(0, |s| Ymd::parse_iso(s).0),
            }))
        };
        if let [q] = requests {
            let dates = resolve(q).map_err(|e| indexed(e, 0))?;
            // SAFETY: one writable result slot, checked above.
            return unsafe { put(out, dates, "out") };
        }
        let dates = requests
            .iter()
            .enumerate()
            .map(|(i, q)| resolve(q).map_err(|e| indexed(e, i)))
            .collect::<Result<Vec<_>, _>>()?;
        // SAFETY: the caller supplies count writable results separate from this Vec.
        unsafe {
            std::ptr::copy_nonoverlapping(dates.as_ptr(), out, count);
        }
        Ok(())
    })
}
