//! The 50 % holding rule and the last week to buy before a holding check.
//!
//! Regulation (EU) 2023/956 Art. 22(2) and 22(2a), as `engine/reference/account.md`
//! states them: D1 (liable above 50 tonnes a year), D3 (50 % of the import certificates,
//! half a certificate rounded up, X4's default), R7 (a check at each quarter end
//! from 2027, none at the end of the quarter in which the threshold is crossed).

use crate::{calendar::Day, Error};

/// Annual mass above which a declarant is liable (account C1), in kg.
pub const THRESHOLD_KG: u64 = 50_000;
/// Share of the year-to-date import certificates to hold at a quarter end (account C2), percent.
pub const HOLDING_SHARE_PCT: u64 = 50;
/// First year with holding checks (account C5).
pub const HOLDING_FROM_YEAR: i32 = 2027;

/// One import of CBAM goods.
#[derive(Clone, Copy, Debug, Default)]
pub struct Import<'a> {
    /// ISO calendar day of the import.
    pub date: &'a str,
    /// Mass of the goods, kg.
    pub mass_kg: u64,
    /// Article 22(2) import certificates: embedded emissions after any free allocation,
    /// whole certificates (tonnes CO2e).
    pub certificates: u64,
}

fn overflow() -> Error {
    Error::invalid("The imports add up past 2^64; check the mass and import certificates.")
}

// Proof: m is 1..=12, so (m - 1) / 3 * 3 + 1 is 1, 4, 7 or 10.
#[allow(clippy::arithmetic_side_effects)]
fn quarter_start(day: Day) -> Day {
    let (y, m, _) = day.parts();
    Day::ymd(y, (m - 1) / 3 * 3 + 1, 1)
}

// Proof: m is 1..=12, so (m + 2) / 3 * 3 is 3, 6, 9 or 12.
#[allow(clippy::arithmetic_side_effects)]
fn quarter_end(day: Day) -> Day {
    let (y, m, _) = day.parts();
    let last = (m + 2) / 3 * 3;
    Day::ymd(y, last, if matches!(last, 3 | 12) { 31 } else { 30 })
}

/// Whole certificates to hold at the end of the quarter holding `as_of`.
///
/// The imports since 1 January up to that quarter end count, including any dated after
/// `as_of`: they are the caller's forecast for the rest of the quarter. Zero before 2027,
/// when the year's mass is 50 tonnes or less, and in the quarter the threshold is crossed.
pub fn required_holding(imports: &[Import<'_>], as_of: &str) -> Result<u64, Error> {
    holding_basis(imports, as_of)?.quantity()
}

/// Unix day numbers for 1 January, 1 April, 1 July, 1 October and next 1 January.
/// The column reader uses these half-open boundaries for Arrow Date32 inputs.
pub fn holding_calendar(year: i32) -> Result<[i32; 5], Error> {
    if !(1000..=9999).contains(&year) {
        return Err(Error::invalid("year must be 1000 through 9999"));
    }
    let mut days = [0; 5];
    for (day, month) in days.iter_mut().zip([1, 4, 7, 10]) {
        *day = Day::ymd(year, month, 1).unix_day();
    }
    days[4] = Day::ymd(year.saturating_add(1), 1, 1).unix_day();
    Ok(days)
}

/// Inputs to the D3 quarterly check, shared by the calculation and its audit trail.
pub struct HoldingBasis {
    /// Calendar year being checked.
    pub year: i32,
    /// Year-to-date mass through quarter end, in kg.
    pub mass: u64,
    /// Mass through the preceding quarter, in kg.
    pub before: u64,
    /// Year-to-date whole certificates after adjustments.
    pub base: u64,
}

/// Apply the same calendar cutoffs as [required_holding] and retain the subtotals.
pub fn holding_basis(imports: &[Import<'_>], as_of: &str) -> Result<HoldingBasis, Error> {
    let day = Day::parse(as_of)?;
    let (year, _, _) = day.parts();
    let opens = quarter_start(day);
    let end = quarter_end(day);
    let january = Day::ymd(year, 1, 1);
    let (mut mass, mut before, mut base) = (0u64, 0u64, 0u64);
    for (i, import) in imports.iter().enumerate() {
        let date = Day::parse(import.date).map_err(|e| e.at("imports", i, "date"))?;
        if date < january || date > end {
            continue;
        }
        mass = mass.checked_add(import.mass_kg).ok_or_else(overflow)?;
        base = base.checked_add(import.certificates).ok_or_else(overflow)?;
        if date < opens {
            before = before.checked_add(import.mass_kg).ok_or_else(overflow)?;
        }
    }
    Ok(HoldingBasis {
        year,
        mass,
        before,
        base,
    })
}

impl HoldingBasis {
    /// D3 with the R7 grace quarter and upward rounding of half certificates.
    pub fn quantity(&self) -> Result<u64, Error> {
        let Self {
            year,
            mass,
            before,
            base,
        } = *self;
        holding_quantity(year, mass, before, base)
    }
}

fn holding_quantity(year: i32, mass: u64, before: u64, base: u64) -> Result<u64, Error> {
    if year < HOLDING_FROM_YEAR || mass <= THRESHOLD_KG || before <= THRESHOLD_KG {
        return Ok(0);
    }
    let share = u128::from(base)
        .checked_mul(u128::from(HOLDING_SHARE_PCT))
        .ok_or_else(overflow)?;
    u64::try_from(share.div_ceil(100)).map_err(|_| overflow())
}

/// First import year (account C3): 2026 imports are declared and surrendered in 2027.
pub const FIRST_IMPORT_YEAR: i32 = 2026;

/// Actual imports for one year visible at the snapshot. Exclude forecasts.
#[derive(Default, Clone, Copy)]
pub struct AnnualTotals {
    /// Total mass in kg.
    pub mass: u64,
    /// Whole import certificates after adjustments.
    pub base: u64,
    /// Of the total mass, kg imported by 30 September inclusive.
    pub through_september: u64,
}

// D1, D2 and D4 read cumulative imports. Keep the September subtotal separate
// so the first quarter of liability is independent of the order of the rows.
fn year_totals(imports: &[Import<'_>], year: i32, through: Day) -> Result<AnnualTotals, Error> {
    let first = Day::ymd(year, 1, 1);
    let last = through.min(Day::ymd(year, 12, 31));
    let september = Day::ymd(year, 9, 30);
    let mut totals = AnnualTotals::default();
    for (i, import) in imports.iter().enumerate() {
        let date = Day::parse(import.date).map_err(|e| e.at("imports", i, "date"))?;
        if date < first || date > last {
            continue;
        }
        totals.mass = totals
            .mass
            .checked_add(import.mass_kg)
            .ok_or_else(overflow)?;
        totals.base = totals
            .base
            .checked_add(import.certificates)
            .ok_or_else(overflow)?;
        if date <= september {
            totals.through_september = totals
                .through_september
                .checked_add(import.mass_kg)
                .ok_or_else(overflow)?;
        }
    }
    Ok(totals)
}

fn import_year(year: i32) -> Result<(), Error> {
    if (FIRST_IMPORT_YEAR..=9998).contains(&year) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "year must be an import year from {FIRST_IMPORT_YEAR}; got {year}."
        )))
    }
}

/// What a declarant must surrender for the imports of one year (account D1, D2; Art. 22(1)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurrenderDue {
    /// The year's mass is above the threshold (D1). Otherwise nothing is due.
    pub liable: bool,
    /// Whole certificates to surrender: the declared figure if given, else the year's
    /// import certificates as an estimate; 0 when not liable.
    pub certificates: u64,
    /// The figure is the declared one (`true`) or the estimate from the import certificates.
    pub declared: bool,
    /// The surrender deadline: 30 September of the next year, `YYYY-MM-DD`.
    pub deadline: String,
}

/// Certificates to surrender for the imports dated in `year`, and by when (account D2,
/// Art. 22(1)): by 30 September of the next year, the verified embedded emissions declared,
/// here `declared` when given. Without it, the year's import certificates stand in as an estimate:
/// the declared figure is what counts, and if no declaration is made the authority's
/// assessment does. The estimate tends to be low: a base on default values leaves out the
/// mark-up (Art. 22(2)(a)) that a declaration on default values includes. Nothing is due when
/// the year's mass is 50 tonnes or less (D1). The deadline is the date as written, weekend or not.
pub fn surrender_due(
    imports: &[Import<'_>],
    year: i32,
    declared: Option<u64>,
) -> Result<SurrenderDue, Error> {
    import_year(year)?;
    surrender_from_totals(
        year_totals(imports, year, Day::ymd(year, 12, 31))?,
        year,
        declared,
    )
}

/// D1 and D2 for indexed imports. Use the same snapshot as [`surrender_due`].
pub fn surrender_from_totals(
    totals: AnnualTotals,
    year: i32,
    declared: Option<u64>,
) -> Result<SurrenderDue, Error> {
    import_year(year)?;
    let AnnualTotals { mass, base, .. } = totals;
    let liable = mass > THRESHOLD_KG;
    let next = year.checked_add(1).ok_or_else(overflow)?;
    Ok(SurrenderDue {
        liable,
        certificates: if liable { declared.unwrap_or(base) } else { 0 },
        declared: liable && declared.is_some(),
        deadline: Day::ymd(next, 9, 30).to_string(),
    })
}

/// Ordinary lots expire on 1 November of the second year after purchase (Art. 24(1)).
fn cancellation_year(purchase_year: i32) -> Result<i32, Error> {
    purchase_year.checked_add(2).ok_or_else(overflow)
}

/// Remaining ordinary repurchase cap on `as_of` (account D4, Art. 23(2)).
///
/// Count purchase-year imports through that day. Above the threshold, use half the
/// import certificates rounded up, unless the first crossing was in the fourth quarter.
/// For an exempt year, the cap is zero until year end and all purchases thereafter.
/// Subtract prior returns and never exceed the purchases remaining. Zero from 1 November
/// of the second year after purchase, when the lot is cancelled (Art. 24(1)). R6 checks
/// for the request window and completed surrender belong to the account.
/// Exclude certificates bought in 2027 for 2026 imports (Art. 23(2a)).
pub fn repurchase_cap(
    imports: &[Import<'_>],
    year: i32,
    bought: u64,
    repurchased: u64,
    as_of: &str,
) -> Result<u64, Error> {
    cap_with(year, bought, repurchased, as_of, |today| {
        year_totals(imports, year, today)
    })
}

/// D4 for indexed imports through `as_of` in the purchase year.
pub fn cap_from_totals(
    totals: AnnualTotals,
    year: i32,
    bought: u64,
    repurchased: u64,
    as_of: &str,
) -> Result<u64, Error> {
    cap_with(year, bought, repurchased, as_of, |_| Ok(totals))
}

fn cap_with(
    year: i32,
    bought: u64,
    repurchased: u64,
    as_of: &str,
    totals: impl FnOnce(Day) -> Result<AnnualTotals, Error>,
) -> Result<u64, Error> {
    import_year(year)?;
    if year < HOLDING_FROM_YEAR {
        return Err(Error::invalid(
            "Certificates bought in 2027 for 2026 imports may be sold back only in 2027, up to \
             those held (Art. 23(2a)); there is no ordinary cap for 2026. Ask for 2027 or later.",
        ));
    }
    if repurchased > bought {
        return Err(Error::invalid(format!(
            "repurchased ({repurchased}) is more than bought ({bought})."
        )));
    }
    let today = Day::parse(as_of)?;
    let AnnualTotals {
        mass,
        base,
        through_september,
    } = totals(today)?;
    if through_september > mass {
        return Err(Error::invalid("September mass exceeds the annual mass."));
    }
    if today >= Day::ymd(cancellation_year(year)?, 11, 1) {
        return Ok(0);
    }
    // D4: a year first liable in October to December had no check in that year (R7 grace,
    // Art. 22(2a)), so nothing was obliged under Art. 22(2) during it.
    let crossed_in_q4 = mass > THRESHOLD_KG && through_september <= THRESHOLD_KG;
    let cap = if crossed_in_q4 {
        0
    } else if mass > THRESHOLD_KG {
        let share = u128::from(base)
            .checked_mul(u128::from(HOLDING_SHARE_PCT))
            .ok_or_else(overflow)?;
        u64::try_from(share.div_ceil(100)).map_err(|_| overflow())?
    } else if today.parts().0 > year {
        bought
    } else {
        0
    };
    // repurchased <= bought was checked, so neither subtraction can wrap.
    Ok(cap.min(bought).saturating_sub(repurchased))
}

/// A lot of certificates for one import year, split by what becomes of each part
/// (`engine/reference/account.md`, section 11).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoldingSplit {
    /// Surrendered for the year: at most what is due (D2).
    pub surrendered: u64,
    /// Of the rest, what may be sold back at the price paid (D4, Art. 23(3)).
    pub refundable: u64,
    /// The remainder: cancelled without compensation unless a later year's surrender uses it.
    pub at_risk: u64,
    /// The surrender deadline for the year, `YYYY-MM-DD`.
    pub surrender_by: String,
    /// The last day to ask for the sell-back, `YYYY-MM-DD` (Art. 23(1)).
    pub sell_back_by: String,
    /// The last surrender deadline before cancellation that can use the part at risk, `YYYY-MM-DD`.
    pub at_risk_until: String,
    /// The day the part at risk is cancelled (Art. 24(1)), `YYYY-MM-DD`.
    pub cancelled_on: String,
}

/// Without earlier sell-backs, `refundable` is an upper bound when other lots
/// share the purchase year. See [`holding_split_with_repurchases`]. Pass all outstanding
/// purchases together to [`split_lots`] to share the obligation and annual cap.
/// What becomes of `quantity` certificates bought on `bought` for the imports of `year`
/// (2027 or later): as many as are due are surrendered by 30 September of the next year;
/// of the rest, as many as the sell-back cap of the year of purchase allows on 31 October of
/// the next year are refundable at the price paid; the remainder is at risk of cancellation
/// on 1 November of the second year after purchase. `declared` is the verified figure for
/// `year`, if known; otherwise the estimate from import certificates of [`surrender_due`].
pub fn holding_split(
    imports: &[Import<'_>],
    year: i32,
    quantity: u64,
    bought: &str,
    declared: Option<u64>,
) -> Result<HoldingSplit, Error> {
    holding_split_with_repurchases(imports, year, quantity, bought, declared, 0)
}

/// As [`holding_split`] for a remaining lot of `quantity` certificates. Subtract
/// `repurchased` already sold back across its purchase year from the annual cap.
pub fn holding_split_with_repurchases(
    imports: &[Import<'_>],
    year: i32,
    quantity: u64,
    bought: &str,
    declared: Option<u64>,
    repurchased: u64,
) -> Result<HoldingSplit, Error> {
    one_lot(
        year,
        quantity,
        bought,
        repurchased,
        || surrender_due(imports, year, declared),
        |y, purchased, day| repurchase_cap(imports, y, purchased, repurchased, day),
    )
}

/// Split a lot using the import year and purchase year totals at one snapshot.
/// Limit purchase-year imports to 31 October of the year after `year`.
pub fn split_from_totals(
    imports: AnnualTotals,
    purchase: AnnualTotals,
    year: i32,
    quantity: u64,
    bought: &str,
    declared: Option<u64>,
) -> Result<HoldingSplit, Error> {
    split_from_totals_with_repurchases(imports, purchase, year, quantity, bought, declared, 0)
}

/// Indexed equivalent of [`holding_split_with_repurchases`]. The purchase
/// totals have the same October cutoff as [`split_from_totals`].
pub fn split_from_totals_with_repurchases(
    imports: AnnualTotals,
    purchase: AnnualTotals,
    year: i32,
    quantity: u64,
    bought: &str,
    declared: Option<u64>,
    repurchased: u64,
) -> Result<HoldingSplit, Error> {
    one_lot(
        year,
        quantity,
        bought,
        repurchased,
        || surrender_from_totals(imports, year, declared),
        |y, purchased, day| cap_from_totals(purchase, y, purchased, repurchased, day),
    )
}

// The window in which a lot for the imports of `year` can be bought: its purchase year and
// the year it is cancelled.
fn lot_window(year: i32, bought: &str) -> Result<(i32, i32), Error> {
    let next = year.checked_add(1).ok_or_else(overflow)?;
    let surrender_by = format!("{next:04}-09-30");
    let (y, m, d) = Day::parse(bought)?.parts();
    let first = (year, 1, 1).max((2027, 2, 1));
    if (y, m, d) < first || (y, m, d) > (next, 9, 30) {
        return Err(Error::invalid(format!(
            "bought must be from {year}-{:02}-{:02} to {surrender_by}, when certificates for the \
             imports of {year} can be bought and surrendered; got {bought}.",
            first.1, first.2
        )));
    }
    if y > 9997 {
        return Err(Error::invalid(format!(
            "bought must be in 9997 or earlier so cancellation fits YYYY-MM-DD; got {bought}."
        )));
    }
    // R7 cancels by purchase vintage. Its final September and November are in the same year.
    Ok((y, cancellation_year(y)?))
}

fn ordinary_year(year: i32, what: &str) -> Result<(), Error> {
    if year < HOLDING_FROM_YEAR {
        return Err(Error::invalid(format!(
            "Certificates for 2026 imports are the 2026 class, sold back only in 2027 \
             (Art. 23(2a)); {what} covers 2027 and later."
        )));
    }
    Ok(())
}

// A scalar request is a one-element portfolio. The same allocation code
// decides which certificates use up the obligation and each vintage's cap.
fn one_lot(
    year: i32,
    quantity: u64,
    bought: &str,
    repurchased: u64,
    due: impl FnOnce() -> Result<SurrenderDue, Error>,
    mut cap: impl FnMut(i32, u64, &str) -> Result<u64, Error>,
) -> Result<HoldingSplit, Error> {
    ordinary_year(year, "holding_split")?;
    let lot = Lot {
        bought,
        quantity,
        price: None,
    };
    // D4 limits both the annual allowance and the purchases still available.
    // Include earlier returns in the gross count so they only reduce the former.
    let remaining = |y, excess: u64, day: &str| {
        let purchased = excess.checked_add(repurchased).ok_or_else(overflow)?;
        cap(y, purchased, day)
    };
    let mut result =
        lots_with(year, &[lot], LotChoice::Fifo, due, remaining).map_err(|mut e| {
            // The scalar interface has no lots table.
            if e.location == Some(("lots", 0, "bought")) {
                e.location = None;
            }
            e
        })?;
    result
        .pop()
        .ok_or_else(|| Error::invalid("missing lot allocation"))
}

/// Which lots the certificates of a year are taken from. The regulation does not say how the
/// registry chooses (`engine/reference/account.md`, sections 10 and 11), so the caller names
/// a rule; none is assumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LotChoice {
    /// The oldest lots are surrendered first; of the rest, the oldest are sold back first.
    Fifo,
    /// The cheapest lots are surrendered first; of the rest, the dearest are sold back first.
    CheapestSurrendered,
}

/// One purchase of certificates for the imports of a year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lot<'a> {
    /// The day of purchase, `YYYY-MM-DD`.
    pub bought: &'a str,
    /// Certificates bought.
    pub quantity: u64,
    /// The price paid per certificate, in any one unit for all lots. Needed only to rank lots
    /// under [`LotChoice::CheapestSurrendered`]; the split itself is in certificates.
    pub price: Option<u64>,
}

/// What becomes of each of several lots bought for the imports of `year` (2027 or later):
/// [`holding_split`] across lots, sharing one obligation and one sell-back cap per purchase
/// year. Certificates are surrendered up to what is due in the order `choice` gives; of the
/// rest, each purchase year's cap on 31 October of the next year is refunded in that order
/// too; the remainder is at risk. One answer per lot, in the order given.
pub fn split_lots(
    imports: &[Import<'_>],
    year: i32,
    lots: &[Lot<'_>],
    declared: Option<u64>,
    choice: LotChoice,
) -> Result<Vec<HoldingSplit>, Error> {
    lots_with(
        year,
        lots,
        choice,
        || surrender_due(imports, year, declared),
        |y, excess, day| repurchase_cap(imports, y, excess, 0, day),
    )
}

/// [`split_lots`] from the import year's totals and those of the next year through
/// 31 October, the only two purchase years a lot can have.
pub fn split_lots_from_totals(
    imports: AnnualTotals,
    next: AnnualTotals,
    year: i32,
    lots: &[Lot<'_>],
    declared: Option<u64>,
    choice: LotChoice,
) -> Result<Vec<HoldingSplit>, Error> {
    lots_with(
        year,
        lots,
        choice,
        || surrender_from_totals(imports, year, declared),
        |y, excess, day| {
            let totals = if y == year { imports } else { next };
            cap_from_totals(totals, y, excess, 0, day)
        },
    )
}

// Hands out `budget` across `order`, never more than a lot's `room`.
fn hand_out(order: &[usize], room: &[u64], budget: u64) -> Vec<(usize, u64)> {
    let mut left = budget;
    order
        .iter()
        .map(|&i| {
            let take = room[i].min(left);
            // take <= left, so this cannot wrap.
            left = left.saturating_sub(take);
            (i, take)
        })
        .collect()
}

fn lots_with(
    year: i32,
    lots: &[Lot<'_>],
    choice: LotChoice,
    due: impl FnOnce() -> Result<SurrenderDue, Error>,
    mut cap: impl FnMut(i32, u64, &str) -> Result<u64, Error>,
) -> Result<Vec<HoldingSplit>, Error> {
    ordinary_year(year, "split_lots")?;
    let mut windows = Vec::with_capacity(lots.len());
    for (i, lot) in lots.iter().enumerate() {
        windows.push(lot_window(year, lot.bought).map_err(|e| e.at("lots", i, "bought"))?);
        if choice == LotChoice::CheapestSurrendered && lot.price.is_none() {
            return Err(Error::invalid(
                "price is needed for every lot when the cheapest are surrendered first.",
            )
            .at("lots", i, "price"));
        }
    }
    let day = |i: usize| Day::parse(lots[i].bought).map(|d| d.parts());
    let price = |i: usize| lots[i].price.unwrap_or(0);
    let mut keys = Vec::with_capacity(lots.len());
    for i in 0..lots.len() {
        keys.push((day(i)?, price(i)));
    }
    // Surrender: oldest first, or cheapest first (then oldest); the input order breaks ties.
    let mut order: Vec<usize> = (0..lots.len()).collect();
    match choice {
        LotChoice::Fifo => order.sort_by_key(|&i| (keys[i].0, i)),
        LotChoice::CheapestSurrendered => order.sort_by_key(|&i| (keys[i].1, keys[i].0, i)),
    }
    let quantity: Vec<u64> = lots.iter().map(|l| l.quantity).collect();
    let mut surrendered = vec![0u64; lots.len()];
    for (i, take) in hand_out(&order, &quantity, due()?.certificates) {
        surrendered[i] = take;
    }
    // surrendered[i] <= quantity[i], so this cannot wrap.
    let excess: Vec<u64> = (0..lots.len())
        .map(|i| quantity[i].saturating_sub(surrendered[i]))
        .collect();
    // Sell-back: oldest first, or dearest first (then oldest), within each purchase year.
    if choice == LotChoice::CheapestSurrendered {
        order.sort_by_key(|&i| (std::cmp::Reverse(keys[i].1), keys[i].0, i));
    }
    // Each purchase year's cap is taken on the last day to ask for the sell-back.
    let next = year.checked_add(1).ok_or_else(overflow)?;
    let request_by = format!("{next:04}-10-31");
    let mut refundable = vec![0u64; lots.len()];
    let mut purchase_years: Vec<i32> = windows.iter().map(|w| w.0).collect();
    purchase_years.sort_unstable();
    purchase_years.dedup();
    for p in purchase_years {
        let mine: Vec<usize> = order
            .iter()
            .copied()
            .filter(|&i| windows[i].0 == p)
            .collect();
        let total = mine
            .iter()
            .try_fold(0u64, |sum, &i| sum.checked_add(excess[i]))
            .ok_or_else(overflow)?;
        if total == 0 {
            continue;
        }
        for (i, take) in hand_out(&mine, &excess, cap(p, total, &request_by)?) {
            refundable[i] = take;
        }
    }
    Ok((0..lots.len())
        .map(|i| {
            let expiry_year = windows[i].1;
            HoldingSplit {
                surrendered: surrendered[i],
                refundable: refundable[i],
                at_risk: excess[i].saturating_sub(refundable[i]),
                surrender_by: format!("{next:04}-09-30"),
                sell_back_by: request_by.clone(),
                at_risk_until: format!("{expiry_year:04}-09-30"),
                cancelled_on: format!("{expiry_year:04}-11-01"),
            }
        })
        .collect())
}

/// Whether a decision taken once a week on `as_of` is the last that can still buy before
/// the quarter-end holding check: every later weekly decision day up to the quarter end
/// (`as_of` plus 7, 14, ... days) is a Commission holiday in `holidays`. With no holidays
/// that is the quarter-end day and the six days before it. False before 2027.
///
/// A convention for a weekly decision, not a rule of the regulation.
pub fn last_week_of_quarter(as_of: &str, holidays: &[&str]) -> Result<bool, Error> {
    let day = Day::parse(as_of)?;
    let closed = holidays
        .iter()
        .enumerate()
        .map(|(i, d)| Day::parse(d).map_err(|e| e.at("holidays", i, "date")))
        .collect::<Result<Vec<_>, _>>()?;
    last_week(day, |d| Ok(closed.contains(&d)))
}

impl crate::WorkingDays {
    /// Quarter end and the last feasible decision on this seven-day
    /// schedule, today or later. Matches last_week_with_lag including its
    /// convention that today's decision can already have been made.
    pub fn decision_dates(&self, date: &str, lag: u32) -> Result<(String, Option<String>), Error> {
        let day = Day::parse(date)?;
        let end = quarter_end(day);
        let mut last = None;
        if day.parts().0 >= HOLDING_FROM_YEAR {
            let mut at = day;
            while at <= end {
                if (at == day || !self.is_holiday(at)) && self.can_buy(at, lag, end)? {
                    last = Some(at.to_string());
                }
                at = at.plus(7);
            }
        }
        Ok((end.to_string(), last))
    }

    /// The day a decision taken on `date` places its order when payment clears `fill_lag`
    /// Commission working days later: `date` itself, or the first later working day whose
    /// fill falls in the same sale window, so that C(2026) 8367 Art. 13(1) does not cancel
    /// it ([Self::order_valid]). None when no such day comes by the end of `date`'s
    /// quarter. The fill may still be after the quarter end: then the decision is too
    /// late to buy for that check. A zero lag is the same-day convention: `date`, without
    /// the test.
    pub fn placement(&self, date: &str, fill_lag: u32) -> Result<Option<String>, Error> {
        let day = Day::parse(date)?;
        Ok(self
            .placed(day, fill_lag, quarter_end(day))?
            .map(|(placed, _)| placed.to_string()))
    }

    // The placement, by `end`, and fill of the order a decision on `day` makes.
    fn placed(&self, day: Day, lag: u32, end: Day) -> Result<Option<(Day, Day)>, Error> {
        if lag == 0 {
            return Ok(Some((day, day)));
        }
        let mut at = day;
        while at <= end {
            if at == day || self.works(at) {
                // A lag past the calendar's end can never clear.
                let Some(fill) = self.advance_until(at, lag, Day::ymd(9999, 12, 31)) else {
                    return Ok(None);
                };
                if self.order_valid(&at.to_string(), &fill.to_string())? {
                    return Ok(Some((at, fill)));
                }
            }
            at = at.plus(1);
        }
        Ok(None)
    }

    // Whether a decision on `day` can still buy before the check at `end`. Fills only get
    // later as the placement does, so the first valid placement is the one to test.
    fn can_buy(&self, day: Day, lag: u32, end: Day) -> Result<bool, Error> {
        Ok(self
            .placed(day, lag, end)?
            .is_some_and(|(_, fill)| fill <= end))
    }

    /// Weekly decision convention of [`last_week_of_quarter`] with pre-parsed holidays.
    pub fn last_week(&self, date: &str) -> Result<bool, Error> {
        self.last_week_with_lag(date, 0)
    }

    /// Last weekly decision whose order clears by quarter end, the order placed on its
    /// first valid day under C(2026) 8367 Art. 13(1) ([Self::placement]): true when this
    /// decision can still buy and no later open decision on the same weekday can.
    pub fn last_week_with_lag(&self, date: &str, fill_lag: u32) -> Result<bool, Error> {
        let day = Day::parse(date)?;
        let end = quarter_end(day);
        if day.parts().0 < HOLDING_FROM_YEAR || !self.can_buy(day, fill_lag, end)? {
            return Ok(false);
        }
        last_week(day, |d| {
            Ok(self.is_holiday(d) || !self.can_buy(d, fill_lag, end)?)
        })
    }
}

fn last_week(day: Day, closed: impl Fn(Day) -> Result<bool, Error>) -> Result<bool, Error> {
    if day.parts().0 < HOLDING_FROM_YEAR {
        return Ok(false);
    }
    let end = quarter_end(day);
    let mut next = day.plus(7);
    while next <= end {
        if !closed(next)? {
            return Ok(false);
        }
        next = next.plus(7);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(date: &str, mass_kg: u64, certificates: u64) -> Import<'_> {
        Import {
            date,
            mass_kg,
            certificates,
        }
    }

    #[test]
    fn half_the_base_rounded_up_after_the_crossing_quarter() {
        let year = [
            import("2027-02-01", 60_000, 101),
            import("2027-05-01", 10_000, 20),
        ];
        assert_eq!(
            required_holding(&year, "2027-03-15").unwrap(),
            0,
            "crossed in Q1"
        );
        assert_eq!(required_holding(&year, "2027-05-02").unwrap(), 61);
        assert_eq!(
            required_holding(&year, "2027-04-01").unwrap(),
            61,
            "May's import is forecast"
        );
        assert_eq!(
            required_holding(&year, "2028-01-10").unwrap(),
            0,
            "a new year"
        );
    }

    #[test]
    fn nothing_before_2027_or_under_the_threshold() {
        let small = [import("2027-01-05", 50_000, 400)];
        assert_eq!(required_holding(&small, "2027-06-30").unwrap(), 0);
        let early = [import("2026-01-05", 90_000, 400)];
        assert_eq!(required_holding(&early, "2026-06-30").unwrap(), 0);
    }

    #[test]
    fn a_bad_date_is_refused_by_row() {
        let e = required_holding(&[import("2027-13-01", 1, 1)], "2027-05-01").unwrap_err();
        assert_eq!(e.location, Some(("imports", 0, "date")));
    }

    #[test]
    fn a_lot_splits_into_surrendered_refundable_and_at_risk() {
        // 2027: 60 t and 10 import certificates, so 10 due and a cap of 5.
        let imports = [import("2027-02-01", 60_000, 10)];
        let h = holding_split(&imports, 2027, 18, "2027-03-01", None).unwrap();
        assert_eq!((h.surrendered, h.refundable, h.at_risk), (10, 5, 3));
        assert_eq!(
            (
                &*h.surrender_by,
                &*h.sell_back_by,
                &*h.at_risk_until,
                &*h.cancelled_on
            ),
            ("2028-09-30", "2028-10-31", "2029-09-30", "2029-11-01")
        );
        let h = holding_split(&imports, 2027, 18, "2027-03-01", Some(16)).unwrap();
        assert_eq!((h.refundable, h.at_risk), (2, 0));
    }

    #[test]
    fn a_later_purchase_has_a_later_last_surrender_and_cancellation() {
        let imports = [import("2027-02-01", 60_000, 10)];
        let h = holding_split(&imports, 2027, 14, "2028-06-01", None).unwrap();
        assert_eq!((h.refundable, h.at_risk), (0, 4));
        assert_eq!(h.surrender_by, "2028-09-30");
        assert_eq!(h.sell_back_by, "2028-10-31");
        assert_eq!(h.at_risk_until, "2030-09-30");
        assert_eq!(h.cancelled_on, "2030-11-01");
    }

    #[test]
    fn cancellation_ends_the_cap_for_liable_and_exempt_years() {
        for (mass, left) in [(60_000, 4), (50_000, 9)] {
            let imports = [import("2027-02-01", mass, 10)];
            let cap = |day| repurchase_cap(&imports, 2027, 10, 1, day).unwrap();
            assert_eq!(cap("2029-10-31"), left);
            assert_eq!(cap("2029-11-01"), 0);
            assert_eq!(cap("2031-01-01"), 0);
        }
    }

    #[test]
    fn a_split_outside_its_years_is_refused() {
        let imports = [import("2027-02-01", 60_000, 10)];
        for (year, day) in [
            (2026, "2026-03-01"),
            (2027, "2026-12-31"),
            (2027, "2028-10-01"),
            (2027, "2027-02-29"),
            (9997, "9998-01-01"),
        ] {
            assert!(
                holding_split(&imports, year, 1, day, None).is_err(),
                "{year} {day}"
            );
        }
    }

    // ---- Boundaries, worked by hand. Each threshold below, on and above it; each date the
    // day before, on and after it. engine/tools/break_primitives.py plants the mistakes these
    // catch.

    #[test]
    fn required_holding_grace_at_exactly_50_tonnes_before_the_quarter() {
        // Q1: exactly 50,000 kg, base 10. Q2: 1 kg more, base 0. The year first exceeds
        // 50,000 kg in Q2, so Q2 is the crossing quarter: grace, 0 (Art. 22(2a)). In Q3 the
        // mass before the quarter is 50,001 kg: half of 10 is 5.
        let imports = [import("2027-02-01", 50_000, 10), import("2027-05-01", 1, 0)];
        assert_eq!(required_holding(&imports, "2027-05-15").unwrap(), 0);
        assert_eq!(required_holding(&imports, "2027-08-15").unwrap(), 5);
        // Exactly 50,000 kg all year is never liable (Art. 2a(1)): 0 at every quarter end.
        for as_of in ["2027-03-31", "2027-06-30", "2027-09-30", "2027-12-31"] {
            assert_eq!(
                required_holding(&imports[..1], as_of).unwrap(),
                0,
                "{as_of}"
            );
        }
    }

    #[test]
    fn required_holding_counts_the_quarters_first_and_last_days() {
        let liable = import("2027-02-01", 60_000, 10);
        // An import on the quarter's last day is in it: base 10 + 4, half is 7. The day after
        // is in the next quarter and does not count yet.
        for (end, after) in [
            ("2027-06-30", "2027-07-01"),
            ("2027-09-30", "2027-10-01"),
            ("2027-12-31", "2028-01-01"),
        ] {
            let mid = format!("{}-15", &end[..7]);
            let on = [liable, import(end, 0, 4)];
            assert_eq!(required_holding(&on, &mid).unwrap(), 7, "{end}");
            let later = [liable, import(after, 0, 4)];
            assert_eq!(required_holding(&later, &mid).unwrap(), 5, "{after}");
        }
        // An import on 1 January is in the year: 60,000 kg in Q1, so Q2 holds half of 10.
        // One on 31 December of the year before is not.
        assert_eq!(
            required_holding(&[import("2027-01-01", 60_000, 10)], "2027-04-15").unwrap(),
            5
        );
        assert_eq!(
            required_holding(&[import("2026-12-31", 60_000, 10)], "2027-04-15").unwrap(),
            0
        );
        // An import on the quarter's first day is in that quarter, not before it: crossing on
        // 1 April is grace for Q2 (0), and Q3 holds half of 10.
        let april = [import("2027-04-01", 60_000, 10)];
        assert_eq!(required_holding(&april, "2027-05-15").unwrap(), 0);
        assert_eq!(required_holding(&april, "2027-07-01").unwrap(), 5);
        // And one on the last day before it is before it: crossing on 31 March, Q2 holds 5.
        assert_eq!(
            required_holding(&[import("2027-03-31", 60_000, 10)], "2027-04-01").unwrap(),
            5
        );
    }

    #[test]
    fn surrender_due_at_the_threshold_and_with_a_declaration() {
        // 50,000 kg is not liable, so nothing is due whatever is declared (D1, Art. 2a(1)).
        let at = [import("2027-03-01", 50_000, 10)];
        let s = surrender_due(&at, 2027, Some(7)).unwrap();
        assert_eq!((s.liable, s.certificates, s.declared), (false, 0, false));
        // 50,001 kg is liable: the base, 10, or the declared figure, even 0 (a verified
        // declaration of no embedded emissions owes nothing).
        let above = [import("2027-03-01", 50_001, 10)];
        assert_eq!(surrender_due(&above, 2027, None).unwrap().certificates, 10);
        let zero = surrender_due(&above, 2027, Some(0)).unwrap();
        assert_eq!(
            (zero.liable, zero.certificates, zero.declared),
            (true, 0, true)
        );
        assert_eq!(
            surrender_due(&above, 2027, Some(12)).unwrap().certificates,
            12
        );
    }

    #[test]
    fn surrender_due_counts_the_years_first_and_last_days_only() {
        // The year is 1 January to 31 December: both ends count, the days outside do not.
        for (date, liable) in [
            ("2026-12-31", false),
            ("2027-01-01", true),
            ("2027-12-31", true),
            ("2028-01-01", false),
        ] {
            let s = surrender_due(&[import(date, 60_000, 9)], 2027, None).unwrap();
            assert_eq!(
                (s.liable, s.certificates),
                (liable, if liable { 9 } else { 0 }),
                "{date}"
            );
        }
    }

    #[test]
    fn split_lots_follows_the_choice_and_shares_one_cap() {
        // Worked from account.md section 11. 2027: 60,000 kg, 10 import certificates, so 10
        // are due and the 2027 purchase year's cap is half of 10, 5. 2028 has no imports, so a
        // lot bought in 2028 has a cap of 0. Lots: A 12 at 80 and B 6 at 70 bought in 2027,
        // C 4 at 90 bought in 2028.
        let imports = [import("2027-02-01", 60_000, 10)];
        let lots = [
            Lot {
                bought: "2027-03-01",
                quantity: 12,
                price: Some(80),
            },
            Lot {
                bought: "2027-06-01",
                quantity: 6,
                price: Some(70),
            },
            Lot {
                bought: "2028-02-01",
                quantity: 4,
                price: Some(90),
            },
        ];
        let parts = |choice| {
            split_lots(&imports, 2027, &lots, None, choice)
                .unwrap()
                .iter()
                .map(|h| (h.surrendered, h.refundable, h.at_risk))
                .collect::<Vec<_>>()
        };
        // FIFO: A gives the 10 due; the 2027 cap of 5 goes to A's 2 over, then 3 of B; the
        // other 3 of B and all of C (cap 0) are at risk.
        assert_eq!(parts(LotChoice::Fifo), [(10, 2, 0), (0, 3, 3), (0, 0, 4)]);
        // Cheapest first: B's 6 and 4 of A are surrendered; the dearest 2027 lot, A, gets the
        // cap of 5, leaving 3 of A at risk; C as before.
        assert_eq!(
            parts(LotChoice::CheapestSurrendered),
            [(4, 5, 3), (6, 0, 0), (0, 0, 4)]
        );
        // Dates follow each lot's purchase year.
        let h = split_lots(&imports, 2027, &lots, None, LotChoice::Fifo).unwrap();
        assert_eq!(
            (&*h[0].cancelled_on, &*h[2].cancelled_on),
            ("2029-11-01", "2030-11-01")
        );
        assert_eq!(
            (&*h[2].surrender_by, &*h[2].sell_back_by),
            ("2028-09-30", "2028-10-31")
        );
    }

    #[test]
    fn split_lots_sells_back_the_dearest_and_takes_the_cap_on_31_october() {
        // 4 due and a 2027 cap of 2. Cheapest first: B's 4 are surrendered, leaving 5 of A
        // and 1 of B; the cap of 2 goes to the dearer, A, so 1 of B stays at risk.
        let imports = [import("2027-02-01", 60_000, 4)];
        let lots = [
            Lot {
                bought: "2027-03-01",
                quantity: 5,
                price: Some(80),
            },
            Lot {
                bought: "2027-04-01",
                quantity: 5,
                price: Some(70),
            },
        ];
        let h = split_lots(&imports, 2027, &lots, None, LotChoice::CheapestSurrendered).unwrap();
        let parts: Vec<_> = h
            .iter()
            .map(|h| (h.surrendered, h.refundable, h.at_risk))
            .collect();
        assert_eq!(parts, [(0, 2, 3), (4, 0, 1)]);
        // A 2028 lot's cap counts 2028's imports through 31 October, the request deadline:
        // 6 and then 10 import certificates make half of 16, 8, where through 30 September it
        // would be 3. Nothing is due for 2027.
        let imports = [
            import("2028-03-01", 60_000, 6),
            import("2028-10-15", 1_000, 10),
            import("2028-11-15", 1_000, 10),
        ];
        let lots = [Lot {
            bought: "2028-02-01",
            quantity: 20,
            price: None,
        }];
        let h = split_lots(&imports, 2027, &lots, None, LotChoice::Fifo).unwrap();
        assert_eq!(
            (h[0].surrendered, h[0].refundable, h[0].at_risk),
            (0, 8, 12)
        );
    }

    #[test]
    fn split_lots_breaks_ties_by_day_then_by_order_given() {
        let imports = [import("2027-02-01", 60_000, 10)];
        let same = |a: &'static str, b: &'static str| {
            [
                Lot {
                    bought: a,
                    quantity: 10,
                    price: Some(80),
                },
                Lot {
                    bought: b,
                    quantity: 10,
                    price: Some(80),
                },
            ]
        };
        for choice in [LotChoice::Fifo, LotChoice::CheapestSurrendered] {
            // The older lot first, then the one given first.
            let h = split_lots(
                &imports,
                2027,
                &same("2027-05-01", "2027-04-01"),
                None,
                choice,
            )
            .unwrap();
            assert_eq!((h[0].surrendered, h[1].surrendered), (0, 10), "{choice:?}");
            let h = split_lots(
                &imports,
                2027,
                &same("2027-04-01", "2027-04-01"),
                None,
                choice,
            )
            .unwrap();
            assert_eq!((h[0].surrendered, h[1].surrendered), (10, 0), "{choice:?}");
        }
    }

    #[test]
    fn one_lot_splits_as_holding_split_does() {
        for (mass, base) in [(0, 0), (30_000, 8), (60_000, 3), (60_000, 10)] {
            let imports = [
                import("2027-02-01", mass, base),
                import("2028-03-01", 60_000, 6),
            ];
            for bought in ["2027-02-01", "2027-12-31", "2028-01-01", "2028-09-30"] {
                for n in [0, 1, 3, 9, 20] {
                    for declared in [None, Some(4)] {
                        let one = holding_split(&imports, 2027, n, bought, declared).unwrap();
                        for choice in [LotChoice::Fifo, LotChoice::CheapestSurrendered] {
                            let lot = [Lot {
                                bought,
                                quantity: n,
                                price: Some(1),
                            }];
                            let many = split_lots(&imports, 2027, &lot, declared, choice).unwrap();
                            assert_eq!(
                                many,
                                std::slice::from_ref(&one),
                                "{mass} {base} {bought} {n}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn prior_returns_use_the_purchase_year_cap_once() {
        let rows = [import("2027-02-01", 60_000, 10)];
        let split = |quantity, returned| {
            holding_split_with_repurchases(&rows, 2027, quantity, "2027-03-01", None, returned)
                .unwrap()
        };
        assert_eq!(
            split(18, 0),
            holding_split(&rows, 2027, 18, "2027-03-01", None).unwrap()
        );
        for (qty, prior, refund) in [(18, 2, 3), (18, 5, 0), (18, 6, 0), (11, 3, 1), (10, 2, 0)] {
            let h = split(qty, prior);
            assert_eq!(
                (h.surrendered, h.refundable, h.at_risk),
                (10, refund, qty - 10 - refund)
            );
        }
        // The exempt purchase year must have ended by the October request.
        let exempt = holding_split_with_repurchases(&[], 2027, 2, "2027-02-01", None, 17).unwrap();
        assert_eq!(exempt.refundable, 2);
        let next = holding_split_with_repurchases(&rows, 2027, 12, "2028-02-01", None, 0).unwrap();
        assert_eq!(next.refundable, 0);
        let two_years = [rows[0], import("2028-03-01", 60_000, 4)];
        let later =
            holding_split_with_repurchases(&two_years, 2027, 12, "2028-02-01", None, 1).unwrap();
        assert_eq!(later.refundable, 1);
    }

    #[test]
    fn splitting_one_purchase_into_two_does_not_multiply_the_refund() {
        let imports = [import("2027-02-01", 60_000, 10)];
        let single = holding_split(&imports, 2027, 30, "2027-03-01", None).unwrap();
        let lot = Lot {
            bought: "2027-03-01",
            quantity: 15,
            price: Some(80),
        };
        for choice in [LotChoice::Fifo, LotChoice::CheapestSurrendered] {
            let parts = split_lots(&imports, 2027, &[lot, lot], None, choice).unwrap();
            assert_eq!(
                (single.surrendered, single.refundable, single.at_risk),
                (10, 5, 15)
            );
            assert_eq!(parts[0].refundable, 5);
            assert_eq!(parts[1].refundable, 0);
            assert_eq!(
                parts.iter().map(|h| h.surrendered).sum::<u64>(),
                single.surrendered
            );
            assert_eq!(parts.iter().map(|h| h.at_risk).sum::<u64>(), single.at_risk);
        }
    }

    #[test]
    fn split_lots_refuses_with_the_row_named() {
        let imports = [import("2027-02-01", 60_000, 10)];
        let lots = [
            Lot {
                bought: "2027-03-01",
                quantity: 1,
                price: Some(80),
            },
            Lot {
                bought: "2028-10-01",
                quantity: 1,
                price: Some(80),
            },
        ];
        let e = split_lots(&imports, 2027, &lots, None, LotChoice::Fifo).unwrap_err();
        assert_eq!(e.location, Some(("lots", 1, "bought")));
        let lots = [Lot {
            bought: "2027-03-01",
            quantity: 1,
            price: None,
        }];
        // FIFO needs no price; cheapest first does.
        assert!(split_lots(&imports, 2027, &lots, None, LotChoice::Fifo).is_ok());
        let e =
            split_lots(&imports, 2027, &lots, None, LotChoice::CheapestSurrendered).unwrap_err();
        assert_eq!(e.location, Some(("lots", 0, "price")));
        assert!(split_lots(&imports, 2026, &[], None, LotChoice::Fifo).is_err());
        assert_eq!(
            split_lots(&imports, 2027, &[], None, LotChoice::Fifo).unwrap(),
            []
        );
    }

    #[test]
    fn holding_split_accepts_both_ends_of_its_window() {
        // A lot for 2027 can be bought from 1 February 2027 to the deadline, 30 September 2028.
        let imports = [import("2027-02-01", 60_000, 10)];
        for (day, ok) in [
            ("2026-12-31", false),
            ("2027-01-01", false),
            ("2027-01-31", false),
            ("2027-02-01", true),
            ("2027-02-02", true),
            ("2028-09-30", true),
            ("2028-10-01", false),
        ] {
            assert_eq!(
                holding_split(&imports, 2027, 1, day, None).is_ok(),
                ok,
                "{day}"
            );
        }
        // Bought on the deadline: the 10 due are surrendered that day; 2028 has no imports, so
        // its cap is 0 and the 2 over are at risk until 30 September 2030, the last deadline
        // before they are cancelled on 1 November 2030.
        let h = holding_split(&imports, 2027, 12, "2028-09-30", None).unwrap();
        assert_eq!((h.surrendered, h.refundable, h.at_risk), (10, 0, 2));
        assert_eq!(
            (&*h.at_risk_until, &*h.cancelled_on),
            ("2030-09-30", "2030-11-01")
        );
    }

    #[test]
    fn answers_for_a_year_ignore_imports_of_other_years() {
        // No look-ahead, and no look-back: a later year's imports cannot change what is due or
        // refundable for an earlier one, nor the holding at a quarter end before them.
        let base = [import("2027-02-01", 60_000, 10), import("2027-11-01", 0, 3)];
        let mut more = base.to_vec();
        more.extend([
            import("2026-06-01", 90_000, 40),
            import("2028-02-01", 90_000, 40),
            import("2027-12-31", 0, 0),
        ]);
        assert_eq!(
            surrender_due(&base, 2027, None).unwrap(),
            surrender_due(&more, 2027, None).unwrap()
        );
        assert_eq!(
            repurchase_cap(&base, 2027, 20, 0, "2028-10-01").unwrap(),
            repurchase_cap(&more, 2027, 20, 0, "2028-10-01").unwrap()
        );
        for as_of in ["2027-03-31", "2027-06-30", "2027-09-30"] {
            assert_eq!(
                required_holding(&base, as_of).unwrap(),
                required_holding(&more, as_of).unwrap(),
                "{as_of}"
            );
        }
    }

    #[test]
    fn the_last_seven_days_of_each_quarter() {
        for (day, last) in [
            ("2027-03-24", false),
            ("2027-03-25", true),
            ("2027-03-31", true),
            ("2027-04-01", false),
            ("2027-06-24", true),
            ("2027-12-25", true),
            ("2026-12-31", false),
        ] {
            assert_eq!(last_week_of_quarter(day, &[]).unwrap(), last, "{day}");
        }
    }

    #[test]
    fn a_holiday_on_the_next_decision_day_brings_the_last_week_forward() {
        let christmas = ["2027-12-31"];
        assert!(!last_week_of_quarter("2027-12-24", &[]).unwrap());
        assert!(last_week_of_quarter("2027-12-24", &christmas).unwrap());
        assert!(!last_week_of_quarter("2027-12-17", &christmas).unwrap());
        let e = last_week_of_quarter("2027-12-24", &["2027-02-30"]).unwrap_err();
        assert_eq!(e.location, Some(("holidays", 0, "date")));
    }
}
