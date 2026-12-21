//! D3 on local column buffers. One scan of imports, then a prefix sum per queried year.
use crate::batch::{ets_answer, holding_answer};
use crate::cbam::fixing_fail;
use crate::ffi::*;
use euets_fixing::{holding_calendar, HoldingBasis};
use euets_rules::json::Value;
use std::collections::BTreeMap;

#[path = "prepared.rs"]
pub mod prepared;
mod workers;

#[derive(Default, Clone, Copy)]
struct Totals {
    mass: i128,
    certificates: i128,
    prior: i128,
}

#[derive(Clone)]
struct Year {
    year: i32,
    starts: [i32; 5],
    days: Vec<Totals>,
    // Actual reports that miss the annual or sell-back cutoff. Group by
    // reporting day so later annual snapshots can still include them.
    after_year: BTreeMap<i32, Totals>,
    after_october: BTreeMap<i32, Totals>,
}

impl Year {
    fn new(year: i32) -> Result<Self, Fail> {
        Ok(Self {
            year,
            starts: holding_calendar(year).map_err(fixing_fail)?,
            days: vec![Totals::default(); 366],
            after_year: BTreeMap::new(),
            after_october: BTreeMap::new(),
        })
    }

    fn offset(&self, day: i32) -> Option<usize> {
        if day >= self.starts[4] {
            return None;
        }
        usize::try_from(day.checked_sub(self.starts[0])?).ok()
    }

    // Each contribution is an i64. Even two events for every element in the
    // largest representable input slice (at most isize::MAX/8) fit i128.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    #[inline]
    fn record(&mut self, date: i32, known: i32, mass: i64, certificates: i64, forecast: bool) {
        if date < self.starts[0] || date >= self.starts[4] {
            return;
        }
        let visible = date.max(known);
        let (mass, certificates) = (i128::from(mass), i128::from(certificates));
        if forecast {
            let start = quarter(&self.starts, date).max(known);
            if let Some(i) = self.offset(start) {
                self.days[i].mass += mass;
                self.days[i].certificates += certificates;
            }
            if let Some(i) = self.offset(date) {
                self.days[i].mass -= mass;
                self.days[i].certificates -= certificates;
            }
        } else if let Some(i) = self.offset(visible) {
            let late = known > date && date < quarter(&self.starts, known);
            let row = &mut self.days[i];
            row.mass += mass;
            row.certificates += certificates;
            if late {
                row.prior += mass;
            }
        }
    }

    fn late_report(
        &mut self,
        date: i32,
        known: i32,
        kg: i64,
        certificates: i64,
    ) -> Result<(), Fail> {
        if date < self.starts[0] || date >= self.starts[4] {
            return Ok(());
        }
        let contribution = Totals {
            mass: i128::from(kg),
            certificates: i128::from(certificates),
            prior: if date < self.starts[3] {
                i128::from(kg)
            } else {
                0
            },
        };
        if known >= self.starts[4] {
            self.after_year
                .entry(known)
                .or_default()
                .add(contribution)?;
        }
        let november = self.starts[3].saturating_add(31);
        if known >= november && date < november {
            self.after_october
                .entry(known)
                .or_default()
                .add(contribution)?;
        }
        Ok(())
    }

    fn merge(&mut self, rhs: &Year) -> Result<(), Fail> {
        for (total, add) in self.days.iter_mut().zip(&rhs.days) {
            total.add(*add)?;
        }
        for (a, b) in [
            (&mut self.after_year, &rhs.after_year),
            (&mut self.after_october, &rhs.after_october),
        ] {
            for (&day, &value) in b {
                a.entry(day).or_default().add(value)?;
            }
        }
        Ok(())
    }

    fn accumulate(&mut self) {
        Self::prefix(&mut self.days, self.starts);
    }

    // As in record, a prefix contains at most two contributions per input row.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn prefix(days: &mut [Totals], starts: [i32; 5]) {
        let mut total = Totals::default();
        let mut day = starts[0];
        for row in days {
            // All forecasts from the previous quarter have expired by now.
            if starts[1..4].contains(&day) {
                total.prior = total.mass;
            }
            total.mass += row.mass;
            total.certificates += row.certificates;
            total.prior += row.prior;
            *row = total;
            day = day.saturating_add(1);
        }
    }
    fn totals(&self, day: i32) -> Result<Totals, Fail> {
        let row = self
            .offset(day)
            .and_then(|i| self.days.get(i))
            .ok_or_else(|| Fail::invalid("invalid query day"))?;
        Ok(*row)
    }
    fn answer(&self, day: i32) -> Result<ets_answer, Fail> {
        holding_answer(self.totals(day)?.basis(self.year)?)
    }
}

impl Totals {
    fn add(&mut self, other: Self) -> Result<(), Fail> {
        let overflow = || Fail::invalid("cumulative totals exceed 128 bits");
        self.mass = self.mass.checked_add(other.mass).ok_or_else(overflow)?;
        self.certificates = self
            .certificates
            .checked_add(other.certificates)
            .ok_or_else(overflow)?;
        self.prior = self.prior.checked_add(other.prior).ok_or_else(overflow)?;
        Ok(())
    }
    fn basis(self, year: i32) -> Result<HoldingBasis, Fail> {
        let row = self;
        let count = |v| {
            u64::try_from(v).map_err(|_| {
                Fail::invalid(
                    "The imports add up past 2^64; check the mass and import certificates.",
                )
            })
        };
        Ok(HoldingBasis {
            year,
            mass: count(row.mass)?,
            base: count(row.certificates)?,
            before: count(row.prior)?,
        })
    }
}

fn quarter(starts: &[i32; 5], day: i32) -> i32 {
    if day < starts[1] {
        starts[0]
    } else if day < starts[2] {
        starts[1]
    } else if day < starts[3] {
        starts[2]
    } else {
        starts[3]
    }
}

#[derive(Clone, Copy)]
struct Rows<'a> {
    dates: &'a [i32],
    known: &'a [i32],
    mass: &'a [i64],
    certificates: &'a [i64],
    forecast: bool,
}

impl Rows<'_> {
    fn part(&self, range: std::ops::Range<usize>) -> Rows<'_> {
        Rows {
            dates: &self.dates[range.clone()],
            known: if self.known.is_empty() {
                &[]
            } else {
                &self.known[range.clone()]
            },
            mass: &self.mass[range.clone()],
            certificates: &self.certificates[range],
            forecast: self.forecast,
        }
    }

    fn scan(
        &self,
        years: &mut [Year],
        valid: std::ops::Range<i32>,
        offset: usize,
    ) -> Result<(), Fail> {
        // Dispatch once per chunk, keeping the common case free of report-date
        // lookups, forecast branches and year searches.
        if years.len() == 1
            && self.known.is_empty()
            && self.dates.len() >= 512
            && self.dates[0] == self.dates[31]
        {
            return self.runs(&mut years[0], valid, offset);
        }
        match (years.len(), self.known.is_empty(), self.forecast) {
            (1, true, false) => self.apply::<true, false, false>(years, valid, offset),
            (1, false, false) => self.apply::<true, true, false>(years, valid, offset),
            (1, _, true) => self.apply::<true, true, true>(years, valid, offset),
            (_, _, true) => self.apply::<false, true, true>(years, valid, offset),
            (_, true, false) => self.apply::<false, false, false>(years, valid, offset),
            _ => self.apply::<false, true, false>(years, valid, offset),
        }
    }

    // Equal dates can be reduced in lanes. A full i64 sum need not fit,
    // so guard a block with a bitwise OR before using the vector reduction.
    // Up to 256 values below 2^55 sum to less than 2^63.
    fn runs(
        &self,
        year: &mut Year,
        valid: std::ops::Range<i32>,
        offset: usize,
    ) -> Result<(), Fail> {
        let mut start = 0;
        while start < self.dates.len() {
            let date = self.dates[start];
            let len = if self.dates[start..].get(..256) == Some(&[date; 256][..]) {
                256
            } else {
                self.dates[start..]
                    .iter()
                    .take(256)
                    .take_while(|&&d| d == date)
                    .count()
            };
            let end = start.saturating_add(len);
            if !valid.contains(&date) {
                return self
                    .part(start..self.dates.len())
                    .apply::<true, false, false>(
                        std::slice::from_mut(year),
                        valid,
                        offset.saturating_add(start),
                    );
            }
            let kg = &self.mass[start..end];
            let certificates = &self.certificates[start..end];
            let mask = kg.iter().fold(0, |a, b| a | b) | certificates.iter().fold(0, |a, b| a | b);
            if !(0..(1i64 << 55)).contains(&mask) {
                return self
                    .part(start..self.dates.len())
                    .apply::<true, false, false>(
                        std::slice::from_mut(year),
                        valid,
                        offset.saturating_add(start),
                    );
            }
            year.record(
                date,
                date,
                kg.iter().copied().fold(0, i64::wrapping_add),
                certificates.iter().copied().fold(0, i64::wrapping_add),
                false,
            );
            start = end;
        }
        Ok(())
    }

    fn apply<const SINGLE: bool, const KNOWN: bool, const PLAN: bool>(
        &self,
        years: &mut [Year],
        valid: std::ops::Range<i32>,
        offset: usize,
    ) -> Result<(), Fail> {
        for (i, ((&date, &kg), &certificates)) in self
            .dates
            .iter()
            .zip(self.mass)
            .zip(self.certificates)
            .enumerate()
        {
            let known = if KNOWN { self.known[i] } else { date };
            let error = |column, reason| {
                Fail::invalid(reason).at(
                    if PLAN { "forecast" } else { "imports" },
                    offset.saturating_add(i),
                    column,
                )
            };
            if !valid.contains(&date) {
                return Err(error("date", "date must be in 1000..9999"));
            }
            if KNOWN && !valid.contains(&known) {
                return Err(error("known_on", "known_on must be in 1000..9999"));
            }
            if PLAN && known >= date {
                return Err(error(
                    "known_on",
                    "a forecast must be known before its import date",
                ));
            }
            if kg < 0 {
                return Err(error("mass_kg", "mass_kg must be nonnegative"));
            }
            if certificates < 0 {
                return Err(error("certificates", "certificates must be nonnegative"));
            }
            let year = if SINGLE {
                &mut years[0]
            } else {
                let pos = years.partition_point(|year| year.starts[4] <= date);
                let Some(year) = years.get_mut(pos) else {
                    continue;
                };
                year
            };
            if KNOWN && !PLAN && known > date && known >= year.starts[3].saturating_add(31) {
                year.late_report(date, known, kg, certificates)?;
            }
            year.record(date, known, kg, certificates, PLAN);
        }
        Ok(())
    }

    fn add_to(&self, years: &mut [Year], valid: std::ops::Range<i32>) -> Result<(), Fail> {
        let n = self.dates.len();
        if n < 250_000 || years.len() != 1 {
            return self.scan(years, valid, 0);
        }
        workers::scan(self, &mut years[0], valid)
    }
}

fn indexed(error: Fail, i: usize) -> Fail {
    error.with(
        "batch_index",
        Value::int(i64::try_from(i).unwrap_or(i64::MAX)),
    )
}

fn calendar(queries: &[i32]) -> Result<(Vec<Year>, Vec<i32>), Fail> {
    let first = holding_calendar(1000).map_err(fixing_fail)?[0];
    let after = holding_calendar(9999).map_err(fixing_fail)?[4];
    let valid = |d| (first..after).contains(&d);
    let mut years: Vec<Year> = Vec::new();
    // At most 9,000 distinct years. Find year by binary search, once per query.
    let mut indices = Vec::with_capacity(queries.len());
    let mut seen = std::collections::BTreeSet::new();
    let mut previous = (0, 0..0);
    for (i, &date) in queries.iter().enumerate() {
        if !valid(date) {
            return Err(indexed(
                Fail::invalid("as_of must be a date in 1000..9999"),
                i,
            ));
        }
        if previous.1.contains(&date) {
            indices.push(previous.0);
            continue;
        }
        let mut low = 1000i32;
        let mut high = 10000i32;
        while low.saturating_add(1) < high {
            let mid = low.saturating_add(high) / 2;
            if holding_calendar(mid).map_err(fixing_fail)?[0] <= date {
                low = mid;
            } else {
                high = mid;
            }
        }
        let starts = holding_calendar(low).map_err(fixing_fail)?;
        previous = (low, starts[0]..starts[4]);
        seen.insert(low);
        indices.push(low);
    }
    for year in seen {
        years.push(Year::new(year)?);
    }
    Ok((years, indices))
}

fn evaluate(rows: [Rows<'_>; 2], queries: &[i32]) -> Result<Vec<ets_answer>, Fail> {
    let (mut years, indices) = calendar(queries)?;
    let first = holding_calendar(1000).map_err(fixing_fail)?[0];
    let after = holding_calendar(9999).map_err(fixing_fail)?[4];
    for table in rows {
        table.add_to(&mut years, first..after)?;
    }
    for year in &mut years {
        year.accumulate();
    }
    queries
        .iter()
        .zip(indices)
        .enumerate()
        .map(|(i, (&date, year))| {
            let pos = years
                .binary_search_by_key(&year, |y| y.year)
                .map_err(|_| Fail::new(ETS_E_INTERNAL, "missing query year"))?;
            years[pos].answer(date).map_err(|e| indexed(e, i))
        })
        .collect()
}

/// Evaluate holding snapshots. Dates are signed days since 1970-01-01 (Arrow Date32).
/// Supply separate actual and forecast columns. Null known_on means actuals
/// were known on import. Every forecast needs a strictly earlier report date.
///
/// # Safety
/// Inputs must be immutable initialized contiguous arrays for the indicated counts.
/// Out must be separate writable storage for query_count answers. Invalid lengths,
/// null required pointers and misalignment are refused before use.
#[no_mangle]
pub unsafe extern "C" fn ets_holding_columns(
    dates: *const i32,
    known_on: *const i32,
    mass_kg: *const i64,
    certificates: *const i64,
    row_count: usize,
    plan_dates: *const i32,
    plan_known: *const i32,
    plan_mass: *const i64,
    plan_certificates: *const i64,
    plan_count: usize,
    queries: *const i32,
    query_count: usize,
    out: *mut ets_answer,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Holding, || {
        if query_count == 0 {
            return Ok(());
        }
        check_out(out, "out")?;
        if std::alloc::Layout::array::<ets_answer>(query_count).is_err() {
            return Err(Fail::invalid(
                "query_count exceeds the maximum result length",
            ));
        }
        // SAFETY: caller provides stable input arrays for the duration of this call.
        let (rows, queries) = unsafe {
            (
                borrow_columns(
                    dates,
                    known_on,
                    mass_kg,
                    certificates,
                    row_count,
                    plan_dates,
                    plan_known,
                    plan_mass,
                    plan_certificates,
                    plan_count,
                )?,
                slice(queries, query_count, "queries")?,
            )
        };
        let answers = evaluate(rows, queries)?;
        // SAFETY: the fresh Vec cannot overlap caller storage. Layout and alignment
        // are checked above and the caller guarantees space for all answers.
        unsafe {
            std::ptr::copy_nonoverlapping(answers.as_ptr(), out, answers.len());
        }
        Ok(())
    })
}

// SAFETY: callers supply immutable columns of the respective lengths for 'a.
#[allow(clippy::too_many_arguments)]
unsafe fn borrow_columns<'a>(
    dates: *const i32,
    known_on: *const i32,
    mass_kg: *const i64,
    certificates: *const i64,
    row_count: usize,
    plan_dates: *const i32,
    plan_known: *const i32,
    plan_mass: *const i64,
    plan_certificates: *const i64,
    plan_count: usize,
) -> Result<[Rows<'a>; 2], Fail> {
    // SAFETY: the two exports require initialized, stable columns. slice checks
    // null, alignment and representable extent before creating any reference.
    unsafe {
        Ok([
            Rows {
                dates: slice(dates, row_count, "date")?,
                known: slice(
                    known_on,
                    if known_on.is_null() { 0 } else { row_count },
                    "known_on",
                )?,
                mass: slice(mass_kg, row_count, "mass_kg")?,
                certificates: slice(certificates, row_count, "certificates")?,
                forecast: false,
            },
            Rows {
                dates: slice(plan_dates, plan_count, "forecast.date")?,
                known: slice(plan_known, plan_count, "forecast.known_on")?,
                mass: slice(plan_mass, plan_count, "forecast.mass_kg")?,
                certificates: slice(plan_certificates, plan_count, "forecast.certificates")?,
                forecast: true,
            },
        ])
    }
}

fn boundaries(ends: &[usize], length: usize, table: &str) -> Result<(), Fail> {
    if ends.last().copied().unwrap_or(0) != length || ends.windows(2).any(|w| w[0] > w[1]) {
        return Err(Fail::invalid(format!(
            "{table} batch ends must be nondecreasing and finish at {length} rows"
        )));
    }
    Ok(())
}

// Record events once. Each report reads a prefix of the event log, so it
// neither consumes future disclosures nor changes a previously emitted row.
fn replay(
    tables: [Rows<'_>; 2],
    ends: [&[usize]; 2],
    queries: &[i32],
    output: &mut [i64],
) -> Result<(), Fail> {
    let (mut years, indices) = calendar(queries)?;
    let mut positions = vec![Vec::new(); years.len()];
    for (i, (&day, year)) in queries.iter().zip(indices).enumerate() {
        let pos = years
            .binary_search_by_key(&year, |y| y.year)
            .map_err(|_| Fail::new(ETS_E_INTERNAL, "missing query year"))?;
        let offset = years[pos]
            .offset(day)
            .ok_or_else(|| Fail::invalid("invalid query day"))?;
        positions[pos].push((i, offset));
    }
    let first = holding_calendar(1000).map_err(fixing_fail)?[0];
    let after = holding_calendar(9999).map_err(fixing_fail)?[4];
    let mut start = [0, 0];
    let mut days = vec![Totals::default(); 366];
    for step in 0..ends[0].len() {
        let update = |mut error: Fail| {
            error.message = format!("Update {step}: {}", error.message);
            error.with(
                "update_index",
                Value::int(i64::try_from(step).unwrap_or(i64::MAX)),
            )
        };
        for (j, table) in tables.iter().enumerate() {
            let end = ends[j][step];
            if end != start[j] {
                table
                    .part(start[j]..end)
                    .add_to(&mut years, first..after)
                    .map_err(update)?;
                start[j] = end;
            }
        }
        let row = &mut output[step.saturating_mul(queries.len())..];
        for (year, targets) in years.iter().zip(&positions) {
            days.copy_from_slice(&year.days);
            Year::prefix(&mut days, year.starts);
            for &(i, d) in targets {
                row[i] = days[d]
                    .basis(year.year)
                    .and_then(|b| crate::batch::holding_count(&b))
                    .map_err(|e| update(indexed(e, i)))?;
            }
        }
    }
    Ok(())
}

/// Return one cumulative holding report per batch, ordered by batch then date.
/// Each end is the exclusive row count through that batch. Equal ends are valid.
/// Dates use Date32, mass uses kg, and import certificates and results are whole counts.
///
/// # Safety
/// Supply immutable initialized input columns of the stated lengths, two arrays
/// of update_count ends, and separate writable output for update_count times
/// query_count i64 values. Output remains unchanged if any update is rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_holding_updates(
    dates: *const i32,
    known_on: *const i32,
    mass_kg: *const i64,
    certificates: *const i64,
    row_count: usize,
    plan_dates: *const i32,
    plan_known: *const i32,
    plan_mass: *const i64,
    plan_certificates: *const i64,
    plan_count: usize,
    actual_ends: *const usize,
    plan_ends: *const usize,
    update_count: usize,
    queries: *const i32,
    query_count: usize,
    out: *mut i64,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Holding, || {
        let len = update_count
            .checked_mul(query_count)
            .filter(|&n| std::alloc::Layout::array::<i64>(n).is_ok())
            .ok_or_else(|| Fail::invalid("too many holding results"))?;
        if len != 0 {
            check_out(out, "out")?;
        }
        // SAFETY: the caller guarantees the two immutable boundary arrays.
        let ends = unsafe {
            [
                slice(actual_ends, update_count, "actual_ends")?,
                slice(plan_ends, update_count, "plan_ends")?,
            ]
        };
        boundaries(ends[0], row_count, "imports")?;
        boundaries(ends[1], plan_count, "forecast")?;
        // SAFETY: the caller keeps the input columns and dates alive and immutable.
        let (rows, queries) = unsafe {
            (
                borrow_columns(
                    dates,
                    known_on,
                    mass_kg,
                    certificates,
                    row_count,
                    plan_dates,
                    plan_known,
                    plan_mass,
                    plan_certificates,
                    plan_count,
                )?,
                slice(queries, query_count, "queries")?,
            )
        };

        let mut results = vec![0; len];
        replay(rows, ends, queries, &mut results)?;
        if len != 0 {
            // SAFETY: layout and alignment checked, caller supplies len slots
            // distinct from the temporary vector. Publish only on success.
            unsafe {
                std::ptr::copy_nonoverlapping(results.as_ptr(), out, len);
            }
        }
        Ok(())
    })
}
