//! One account per immutable prepared handle. Version endpoints are
//! inverse entries in the same prefix index as ordinary observations.
use super::*;
use cbam_engine::{
    account::{Action, Settings},
    history::{Event, History, Version},
    Period as Phase,
};

/// An actual, forecast, account instruction or withdrawal.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ets_event {
    /// 0 withdraw, 1 import, 2 forecast, 3 authorise, 4 buy, 5 declare, 6 surrender, 7 repurchase.
    pub kind: i32,
    /// Event day YYYYMMDD.
    pub date: i32,
    /// Disclosure day YYYYMMDD.
    pub known_on: i32,
    /// Surrender import year.
    pub year: i32,
    /// Lot vintage. For purchases use 2026 for the special class, otherwise zero.
    pub vintage: i32,
    /// Must be zero.
    pub reserved: i32,
    /// Positive local record token or zero to add.
    pub record: i64,
    /// Local lot key.
    pub lot: i64,
    /// Net import kilograms.
    pub mass_kg: i64,
    /// Whole certificates.
    pub quantity: i64,
}
fn year(y: i32) -> Result<u32, Fail> {
    if !(2026..=9999).contains(&y) {
        return Err(Fail::invalid("expected a year from 2026 through 9999"));
    }
    u32::try_from(y).map_err(|_| Fail::invalid("invalid year"))
}
impl ets_event {
    fn version(&self) -> Result<Version, Fail> {
        if self.reserved != 0 {
            return Err(Fail::invalid("reserved must be zero"));
        }
        let key = whole(self.lot, "lot")?;
        let n = whole(self.quantity, "quantity")?;
        let mass_kg = whole(self.mass_kg, "mass_kg")?;
        let event = match self.kind {
            0 => Event::Withdraw,
            1 => Event::Actual(Action::Import {
                mass_kg,
                emissions: n,
            }),
            2 => Event::Forecast(mass_kg, n),
            3 => Event::Actual(Action::Authorise),
            4 if matches!(self.vintage, 0 | 2026) => Event::Actual(Action::Buy {
                key,
                n,
                for_2026: self.vintage == 2026,
            }),
            5 => Event::Actual(Action::Declare { verified: n }),
            6 => Event::Actual(Action::Surrender {
                year: year(self.year)?,
                bought: year(self.vintage)?,
                key,
                n,
            }),
            7 => Event::Actual(Action::Repurchase {
                bought: year(self.vintage)?,
                key,
                n,
            }),
            _ => {
                return Err(Fail::invalid(
                    "expected event kind 0 through 7 and purchase vintage 0 or 2026",
                ))
            }
        };
        Ok(Version {
            account: 1,
            record: whole(self.record, "record")?,
            date: self.date,
            known_on: self.known_on,
            event,
        })
    }
}

fn stamp(n: i32) -> Result<i32, Fail> {
    snapshot_day(&Ymd(n).text("date")?).map_err(fixing_fail)
}
fn indexed(parent: &Prepared, events: &[ets_event]) -> Result<Prepared, Fail> {
    if parent.versions.is_none() && (!parent.actual.is_empty() || !parent.plans.is_empty()) {
        return Err(Fail::invalid(
            "Start history with an empty market or another history.",
        ));
    }
    let mut rows: Vec<_> = match &parent.versions {
        Some(h) => h
            .lock()
            .map_err(|_| Fail::invalid("Account replay interrupted"))?
            .history()
            .intervals(1)
            .iter()
            .map(|x| x.version)
            .collect(),
        None => Vec::new(),
    };
    for (i, e) in events.iter().enumerate() {
        rows.push(e.version().map_err(|f| f.at("events", i, "event"))?);
    }
    // Each handle explicitly represents one account, even before its first action.
    let h = History::new(rows).map_err(Fail::invalid)?.with_account(1);
    let mut book = Prepared {
        market: parent.market.clone(),
        ..Prepared::default()
    };
    for x in h.intervals(1) {
        let v = x.version;
        let (mass, n, plan) = match v.event {
            Event::Actual(Action::Import { mass_kg, emissions }) => (mass_kg, emissions, false),
            Event::Forecast(m, n) => (m, n, true),
            _ => continue,
        };
        let date = stamp(v.date)?;
        let index = if plan {
            &mut book.plans
        } else {
            &mut book.actual
        };
        let y = v.date / 10000;
        let start = holding_calendar(y).map_err(fixing_fail)?[0];
        let bucket = match index.entry(start) {
            std::collections::btree_map::Entry::Occupied(o) => o.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => e.insert(Arc::new(Year::new(y)?)),
        };
        let yr = Arc::make_mut(bucket);
        let mut apply = |day, kg, qty| -> Result<(), Fail> {
            let known = stamp(day)?;
            yr.record(date, known, kg, qty, plan);
            if !plan {
                yr.late_report(date, known, kg, qty)?;
            }
            Ok(())
        };
        let count = |u| i64::try_from(u).map_err(|_| Fail::invalid("quantity exceeds i64"));
        let (kg, qty) = (count(mass)?, count(n)?);
        apply(v.known_on, kg, qty)?;
        // Only reverse forecasts still live at supersession. Inputs are nonnegative.
        if let Some(end) = x.until.filter(|d| !plan || *d < v.date) {
            apply(end, kg.saturating_neg(), qty.saturating_neg())?;
        }
    }
    for bucket in book.actual.values_mut().chain(book.plans.values_mut()) {
        Arc::make_mut(bucket).accumulate();
    }
    book.versions = Some(Arc::new(Mutex::new(
        h.into_replay(1).map_err(Fail::invalid)?,
    )));
    Ok(book)
}

/// Create or extend an account history. Free the returned handle once with ets_prepared_free.
/// # Safety
/// Supply count readable events and a disjoint writable handle slot. Unknown and released parent tokens are rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_history(
    parent: *const Prepared,
    events: *const ets_event,
    count: usize,
    out: *mut *mut Prepared,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: slice checks alignment and length of caller-owned event storage.
        let book = unsafe { indexed(lookup(parent)?.as_ref(), slice(events, count, "events")?)? };
        // SAFETY: checked disjoint writable slot, transferring one owned allocation.
        unsafe {
            out.write(register(book)?);
        }
        Ok(())
    })
}

/// Snapshot quantities in whole certificates, plus a request status.
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct ets_balance {
    /// All lots.
    pub held: u64,
    /// Prepared requirement including forecasts.
    pub required: u64,
    /// Required less held, floored at zero.
    pub shortfall: u64,
    /// Import year due.
    pub due: u64,
    /// Already surrendered against that obligation.
    pub surrendered: u64,
    /// Due less surrendered.
    pub outstanding: u64,
    /// Still held in selected vintage.
    pub vintage_held: u64,
    /// Remaining vintage allowance before timing checks.
    pub remaining_cap: u64,
    /// Permitted return today.
    pub eligible: u64,
    /// Cancellation total in the purchase year including special class.
    pub cancelled: u64,
    /// Repurchases in the purchase year including special class.
    pub repurchased: u64,
    /// 0 available, 1 closed, 2 no inventory, 3 cap exhausted, 4 prior surrender pending.
    pub reason: u64,
}
fn statement(book: &Prepared, day: i32, y: i32, v: i32) -> Result<ets_balance, Fail> {
    let (y, v) = (year(y)?, year(v)?);
    let mut replay = book
        .versions
        .as_ref()
        .ok_or_else(|| Fail::invalid("prepare account events first"))?
        .lock()
        .map_err(|_| Fail::invalid("Account replay interrupted"))?;
    let snapshot = replay.statement(day).map_err(Fail::invalid)?;
    let state = snapshot.account();
    let settings = Settings::default();
    let held = state.total_held();
    let required = whole(
        book.query(&ets_query {
            kind: 2,
            as_of: day,
            ..Default::default()
        })?
        .quantity,
        "required",
    )?;
    let due = state.due(y);
    let surrendered = state.of(y).surrendered;
    let lots = || state.lots().filter(|((year, _), n)| *year == v && *n > 0);
    let vintage_held = lots()
        .map(|(_, n)| n)
        .try_fold(0u64, u64::checked_add)
        .ok_or_else(|| Fail::invalid("lot total overflow"))?;
    let remaining_cap = snapshot.remaining_cap(v);
    let reason = if state.period == Phase::Q4b {
        1
    } else if let Some(((_, key), _)) = lots().next() {
        if remaining_cap == 0 {
            3
        } else if state
            .step(
                &settings,
                Action::Repurchase {
                    bought: v,
                    key,
                    n: 1,
                },
            )
            .is_err()
        {
            4
        } else {
            0
        }
    } else {
        2
    };
    let r = state.of(cbam_engine::account::purchased(v));
    Ok(ets_balance {
        held,
        required,
        shortfall: required.saturating_sub(held),
        due,
        surrendered,
        outstanding: due.saturating_sub(surrendered),
        vintage_held,
        remaining_cap,
        eligible: if reason == 0 {
            remaining_cap.min(vintage_held)
        } else {
            0
        },
        cancelled: r.cancelled,
        repurchased: r.repurchased,
        reason,
    })
}

/// Replay a prepared account through a YYYYMMDD day.
/// # Safety
/// Supply disjoint writable output. Unknown and released tokens are rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_statement(
    book: *const Prepared,
    day: i32,
    import_year: i32,
    vintage: i32,
    out: *mut ets_balance,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: the caller supplies a separate writable result.
        unsafe {
            put(
                out,
                statement(lookup(book)?.as_ref(), day, import_year, vintage)?,
                "out",
            )
        }
    })
}
/// Ordered once by sale identity and then disclosure. A future correction
/// cannot erase an older price before the correction was known.
struct Sale {
    day: i32,
    first: usize,
    latest_first_disclosure: i32,
    versions: BTreeMap<i32, usize>,
}

pub(super) struct Disclosures {
    sales: Vec<Sale>,
    complete: bool,
}

impl Disclosures {
    fn new(rows: &[[String; 5]], days: &[i32]) -> Result<Self, Fail> {
        if rows.len() != days.len() {
            return Err(Fail::invalid("one disclosure day per auction required"));
        }
        let mut groups = BTreeMap::new();
        let mut complete = true;
        for (i, (r, &day)) in rows.iter().zip(days).enumerate() {
            let date = Ymd::parse_iso(&r[0]).0;
            let known = if day == 0 { date } else { day };
            stamp(known)?;
            if known < date {
                return Err(Fail::invalid(
                    "auction known_on cannot precede the sale date",
                ));
            }
            let group = groups.entry((date, &r[1])).or_insert_with(BTreeMap::new);
            if group.insert(known, i).is_some() {
                return Err(Fail::invalid(
                    "duplicate auction date, platform and known_on",
                ));
            }
            // A scheduled or inconsistent row needs full validation, even
            // outside the target week. auction_text already checked amounts.
            complete &= (!r[2].is_empty() && matches!(r[4].as_str(), "" | "successful"))
                || (r[2].is_empty() && r[4] == "cancelled");
        }
        let mut latest = 0;
        let mut sales = Vec::with_capacity(groups.len());
        for ((day, _), versions) in groups {
            if let Some((&known, &first)) = versions.first_key_value() {
                latest = latest.max(known);
                sales.push(Sale {
                    day,
                    first,
                    latest_first_disclosure: latest,
                    versions,
                });
            }
        }
        Ok(Self { sales, complete })
    }

    /// An undisclosed sale remains scheduled. Preserve the sorted positions
    /// used by the full market diagnostics.
    pub(super) fn select(&self, rows: &[[String; 5]], cutoff: i32) -> Vec<[String; 5]> {
        self.sales
            .iter()
            .map(|sale| {
                if let Some((_, &i)) = sale.versions.range(..=cutoff).next_back() {
                    rows[i].clone()
                } else {
                    let r = &rows[sale.first];
                    [
                        r[0].clone(),
                        r[1].clone(),
                        String::new(),
                        "1".into(),
                        "scheduled".into(),
                    ]
                }
            })
            .collect()
    }

    pub(super) fn computed(
        &self,
        rows: &[[String; 5]],
        cutoff: i32,
        period: &Period,
        replay: bool,
    ) -> Option<ets_answer> {
        // Only a computed week is self-contained. A missing past outcome
        // anywhere, a carry, or an invalid row requires the full market.
        let past = self.sales.partition_point(|s| s.day <= cutoff);
        if !self.complete || self.sales[..past].last()?.latest_first_disclosure > cutoff {
            return None;
        }
        let start = Ymd::parse_iso(&period.start()).0;
        let end = Ymd::parse_iso(&period.end()).0;
        let from = self.sales.partition_point(|s| s.day < start);
        let mut week = Vec::new();
        for sale in self.sales[from..].iter().take_while(|s| s.day <= end) {
            let (_, &i) = sale.versions.range(..=cutoff).next_back()?;
            week.push(rows[i].clone());
        }
        let market = rules::Market::new("9999-12-31", &engine_rows(&week), &[], true).ok()?;
        computed_price(&market, period, replay)
    }
}

pub(crate) fn disclosed(
    rows: &[[String; 5]],
    days: &[i32],
    cutoff: i32,
) -> Result<Vec<[String; 5]>, Fail> {
    Ok(Disclosures::new(rows, days)?.select(rows, cutoff))
}

/// Add a parallel auction disclosure column, YYYYMMDD or zero for sale day.
/// # Safety
/// Supply count readable days and a disjoint writable handle slot. Unknown and released parent tokens are rejected.
#[no_mangle]
pub unsafe extern "C" fn ets_disclosures(
    parent: *const Prepared,
    known: *const i32,
    count: usize,
    out: *mut *mut Prepared,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: lifetime and readable storage per contract. slice checks alignment and sizes.
        let (mut book, days) = unsafe {
            (
                lookup(parent)?.as_ref().clone(),
                slice(known, count, "known_on")?,
            )
        };
        let market = &book.market;
        let disclosures = Disclosures::new(&market.auctions, days)?;
        book.market = Arc::new(Market {
            auctions: market.auctions.clone(),
            closed: market.closed.clone(),
            quiet: market.quiet.clone(),
            disclosures: Some(disclosures),
            ..Market::default()
        });
        // SAFETY: validated slot receives ownership, release once with ets_prepared_free.
        unsafe {
            out.write(register(book)?);
        }
        Ok(())
    })
}
