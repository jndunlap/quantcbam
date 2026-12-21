//! Certificate lots and annual obligations. Rule IDs follow `engine/reference/account.md`.
//!
//! ```
#![doc = include_str!("../examples/account.rs")]
//! ```

use crate::units::{increase, OVERFLOW};
use crate::{Period, Reason, Rejected, Violation};
use std::collections::BTreeMap;

/// C1 Threshold for annual imported mass in kilograms.
pub const THRESHOLD_KG: u64 = 50_000;
/// C2 Required share of the Article 22(2) import certificates in percent.
pub const HOLDING_SHARE_PCT: u64 = 50;
/// C3 First import year.
pub const FIRST_IMPORT_YEAR: u32 = 2026;
/// C4 First year of certificate sales.
pub const SALES_OPEN_YEAR: u32 = 2027;
/// C5 First year with holding checks.
pub const HOLDING_FROM_YEAR: u32 = 2027;
/// C6 Ordinary cancellation lag in years, Article 24(1).
pub const EXPIRY_LAG: u32 = 2;

/// Vintage 2026 denotes the separate Article 24(2) class bought in 2027.
pub const SPECIAL: u32 = 2026;

/// Calendar year of purchase for a lot vintage.
pub fn purchased(vintage: u32) -> u32 {
    if vintage == SPECIAL {
        SALES_OPEN_YEAR
    } else {
        vintage
    }
}

// Two u32 years fit in u64.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
pub(crate) fn expires(vintage: u32, year: u32) -> bool {
    if vintage == SPECIAL {
        year >= 2027
    } else {
        u64::from(vintage) + u64::from(EXPIRY_LAG) <= u64::from(year)
    }
}

/// X1–X4 Rule choices fixed for the life of the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Settings {
    /// X1 Count earlier vintages towards the holding requirement.
    pub carry_over_counts: bool,
    /// X2 Include Q3 surrenders that X1 would count in the September holding check.
    pub holding_before_surrender: bool,
    /// X3 Legacy flag, ignored under Article 23(1).
    pub repurchase_before_surrender: bool,
    /// X4 Round fractional holding requirements up.
    pub required_rounds_up: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            carry_over_counts: true,
            holding_before_surrender: false,
            repurchase_before_surrender: false,
            required_rounds_up: true,
        }
    }
}

/// S4–S13 Imports and obligations of one calendar year.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct YearRecord {
    /// S4 Net mass imported in kilograms.
    pub mass: u64,
    /// S5 Estimated emissions for the year.
    pub emissions: u64,
    /// S5a Net cumulative import certificates for Article 22(2).
    pub holding: u64,
    /// S5b Authority quantity if the declaration is missing.
    pub assessment: u64,
    /// S5c True during the quarter in which liability first arose.
    pub grace: bool,
    /// S5e True if liability first arose in October to December: no holding check that year.
    pub late_crossing: bool,
    /// S5d Repurchases of the 2026 class within this year's total.
    pub special_returned: u64,
    /// S6 Whether the declaration has been submitted.
    pub declared: bool,
    /// S7 Verified emissions from the declaration.
    pub verified: u64,
    /// S8 Certificates surrendered against this year's liability.
    pub surrendered: u64,
    /// S9 Whether the surrender deadline has passed.
    pub settled: bool,
    /// S10 Certificates missing at the deadline.
    pub shortfall: u64,
    /// S11 Whether unauthorised imports exceeded C1.
    pub flagged: bool,
    /// S12 Whether any holding check failed.
    pub holding_breach: bool,
    /// S13a Certificates purchased this year.
    pub bought: u64,
    /// S13b Certificates of this vintage surrendered for any year.
    pub surrendered_from: u64,
    /// S13c Certificates of this vintage sold back.
    pub repurchased: u64,
    /// S13d Certificates of this vintage cancelled.
    pub cancelled: u64,
}

/// S14 Vintage and price key (2026 denotes the special class) identifying a lot.
pub type LotId = (u32, u64);

/// S1–S15 Certificate balances, declarations and compliance flags.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Account {
    /// S1 Current calendar year.
    pub year: u32,
    /// S2 Current period in the account calendar.
    pub period: Period,
    /// S3 Whether the importer has been authorised.
    pub authorised: bool,
    /// Only years that differ from the starting values are present.
    years: BTreeMap<u32, YearRecord>,
    /// Only lots holding at least one certificate are present.
    lots: BTreeMap<LotId, u64>,
    /// S15 Certificates surrendered since this period began from lots that D6
    /// counts: any lot under X1, otherwise only lots bought this year.
    pub surrendered_in_period: u64,
}

/// R1–R7 One certificate account instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    /// R1 Authorise the importer.
    Authorise,
    /// R2 Import with separate Article 22 import certificates and Article 19 assessment.
    ImportBases {
        /// Net imported kilograms.
        mass_kg: u64,
        /// Estimated net certificate obligation.
        emissions: u64,
        /// Unmarked defaults or qualifying prior surrender, net of free allocation.
        holding: u64,
        /// Authority quantity if no declaration is filed.
        assessment: u64,
    },
    /// R2 Import with both additional bases equal to the estimate.
    Import {
        /// R2 Net mass in kilograms.
        mass_kg: u64,
        /// R2 Estimated emissions.
        emissions: u64,
    },
    /// R3 Purchase a certificate lot.
    Buy {
        /// Purchase for 2026 emissions with special repurchase and expiry dates.
        for_2026: bool,
        /// R3 Price key of the lot.
        key: u64,
        /// R3 Number of certificates.
        n: u64,
    },
    /// R4 Declare verified emissions for the previous year.
    Declare {
        /// R4 Verified emissions.
        verified: u64,
    },
    /// R5 Surrender certificates against an obligation.
    Surrender {
        /// R5 Import year.
        year: u32,
        /// R5 Vintage (2026 denotes the special class).
        bought: u32,
        /// R5 Price key of the lot.
        key: u64,
        /// R5 Number of certificates.
        n: u64,
    },
    /// R6 Sell certificates back from a lot.
    Repurchase {
        /// R6 Vintage (2026 denotes the special class).
        bought: u32,
        /// R6 Price key of the lot.
        key: u64,
        /// R6 Number of certificates.
        n: u64,
    },
    /// R7 Apply period-end checks and advance the clock.
    Advance,
}

static NEW_YEAR: YearRecord = YearRecord {
    mass: 0,
    emissions: 0,
    holding: 0,
    assessment: 0,
    grace: false,
    late_crossing: false,
    special_returned: 0,
    declared: false,
    verified: 0,
    surrendered: 0,
    settled: false,
    shortfall: 0,
    flagged: false,
    holding_breach: false,
    bought: 0,
    surrendered_from: 0,
    repurchased: 0,
    cancelled: 0,
};

impl Default for Account {
    fn default() -> Self {
        Account::new()
    }
}

impl Account {
    /// S1–S15 Start an unauthorised account in Q1 of C3.
    pub fn new() -> Account {
        Account {
            year: FIRST_IMPORT_YEAR,
            period: Period::Q1,
            authorised: false,
            years: BTreeMap::new(),
            lots: BTreeMap::new(),
            surrendered_in_period: 0,
        }
    }

    /// S4–S13 Read a year, using the initial record for untouched years.
    pub fn of(&self, y: u32) -> &YearRecord {
        self.years.get(&y).unwrap_or(&NEW_YEAR)
    }

    /// S4–S13 Iterate over stored records in year order.
    pub fn years(&self) -> impl Iterator<Item = (u32, &YearRecord)> {
        self.years.iter().map(|(y, r)| (*y, r))
    }

    /// S14 Iterate over nonempty lots in vintage and price order.
    pub fn lots(&self) -> impl Iterator<Item = (LotId, u64)> + '_ {
        self.lots.iter().map(|(l, n)| (*l, *n))
    }

    /// S14 Certificates remaining in a lot, zero if absent.
    pub fn lot(&self, id: LotId) -> u64 {
        self.lots.get(&id).copied().unwrap_or(0)
    }

    /// D1 Liable when annual mass exceeds C1.
    pub fn liable(&self, y: u32) -> bool {
        self.of(y).mass > THRESHOLD_KG
    }

    /// D2 Certificates due using verified emissions once declared.
    pub fn due(&self, y: u32) -> u64 {
        let r = self.of(y);
        if !self.liable(y) {
            0
        } else if r.declared {
            r.verified
        } else {
            r.assessment
        }
    }

    /// D3 Required holdings under C2 and rounding choice X4.
    // u64 times a percentage fits u128.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn required(&self, x: &Settings, y: u32) -> u64 {
        let n = u128::from(self.of(y).holding) * u128::from(HOLDING_SHARE_PCT);
        // At most the holding itself, so it fits u64.
        u64::try_from(if x.required_rounds_up {
            n.div_ceil(100)
        } else {
            n / 100
        })
        .unwrap_or(u64::MAX)
    }

    /// D4 Assumed repurchase cap for a vintage (section 10): zero for a liable year crossed
    /// in October to December, which has no holding check.
    pub fn repurchase_cap(&self, x: &Settings, y: u32) -> u64 {
        if self.liable(y) {
            if self.of(y).late_crossing {
                0
            } else {
                self.required(x, y)
            }
        } else if y < self.year {
            self.of(y).bought
        } else {
            0
        }
    }

    /// R6 Maximum still available under the vintage cap before checking the window.
    // R6 caps ordinary returns and tracks the special subset.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn returnable(&self, x: &Settings, vintage: u32) -> u64 {
        if vintage == SPECIAL {
            return if self.year == 2027 {
                self.held(2027)
            } else {
                0
            };
        }
        let r = self.of(vintage);
        self.repurchase_cap(x, vintage) - (r.repurchased - r.special_returned)
    }

    /// D5 Certificates held from a purchase year.
    pub fn held(&self, bought: u32) -> u64 {
        self.lots
            .iter()
            .filter(|((b, _), _)| purchased(*b) == bought)
            .map(|(_, n)| n)
            .sum()
    }

    /// S14 Total certificates across all lots.
    pub fn total_held(&self) -> u64 {
        self.lots.values().sum()
    }

    /// D6 Holdings counted under X1.
    pub fn counted(&self, x: &Settings) -> u64 {
        if x.carry_over_counts {
            self.total_held()
        } else {
            self.held(self.year)
        }
    }

    // Only after 2026.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn previous_open(&self) -> Option<u32> {
        (self.year > FIRST_IMPORT_YEAR).then(|| self.year - 1)
    }

    fn edit(&mut self, y: u32) -> &mut YearRecord {
        self.years.entry(y).or_default()
    }

    // R5 and R6 require n <= held.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn take(&mut self, lot: LotId, n: u64) {
        // Both R5 and R6 check 1 <= n <= lot(id) immediately before
        // calling take. An absent lot would have a count of zero.
        let Some(held) = self.lots.get_mut(&lot) else {
            unreachable!("R5/R6 require a positive lot")
        };
        *held -= n;
        if *held == 0 {
            self.lots.remove(&lot);
        }
    }

    // Two u64 counts fit u128.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn holding_check(&mut self, x: &Settings, extra: u64) {
        let y = self.year;
        if y >= HOLDING_FROM_YEAR
            && self.liable(y)
            && !self.of(y).grace
            && u128::from(self.counted(x)) + u128::from(extra) < u128::from(self.required(x, y))
        {
            self.edit(y).holding_breach = true;
        }
    }

    /// R1–R7 Apply a rule to produce a new account or a rejection.
    // Lot counts and dispositions partition checked purchases. R5 caps surrender at due.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn step(&self, x: &Settings, action: Action) -> Result<Account, Rejected> {
        let mut s = self.clone();
        let y = s.year;
        match action {
            Action::Authorise => {
                if s.authorised {
                    return Err(Rejected(Reason::AlreadyAuthorised));
                }
                s.authorised = true;
            }
            Action::Import { mass_kg, emissions }
            | Action::ImportBases {
                mass_kg, emissions, ..
            } => {
                let (holding, assessment) = match action {
                    Action::ImportBases {
                        holding,
                        assessment,
                        ..
                    } => (holding, assessment),
                    _ => (emissions, emissions),
                };
                let mass = s.of(y).mass.checked_add(mass_kg).ok_or(OVERFLOW)?;
                let crossed = !s.liable(y) && mass > THRESHOLD_KG;
                let authorised = s.authorised;
                let late = crossed && matches!(s.period, Period::Q4a | Period::Q4b);
                let r = s.edit(y);
                r.grace |= crossed;
                r.late_crossing |= late;
                increase(&mut r.holding, holding)?;
                increase(&mut r.assessment, assessment)?;
                r.mass = mass;
                increase(&mut r.emissions, emissions)?;
                if r.mass > THRESHOLD_KG && !authorised {
                    r.flagged = true;
                }
            }
            Action::Buy { key, n, for_2026 } => {
                if for_2026 && (y != 2027 || s.period == Period::Q4b) {
                    return Err(Rejected(Reason::CannotBuy));
                }
                if !(n >= 1 && s.authorised && y >= SALES_OPEN_YEAR) {
                    return Err(Rejected(Reason::CannotBuy));
                }
                // Lots and all later dispositions are subsets of checked purchases.
                s.total_held().checked_add(n).ok_or(OVERFLOW)?;
                increase(&mut s.edit(y).bought, n)?;
                *s.lots
                    .entry((if for_2026 { SPECIAL } else { y }, key))
                    .or_insert(0) += n;
            }
            Action::Declare { verified } => {
                let Some(p) = s.previous_open() else {
                    return Err(Rejected(Reason::NoPreviousYear));
                };
                let in_time = matches!(s.period, Period::Q1 | Period::Q2 | Period::Q3);
                if !(s.authorised
                    && (in_time || verified == s.of(p).assessment)
                    && !s.of(p).declared)
                {
                    return Err(Rejected(Reason::CannotDeclare));
                }
                let r = s.edit(p);
                r.declared = true;
                r.verified = verified;
            }
            Action::Surrender {
                year: t,
                bought,
                key,
                n,
            } => {
                let r = s.of(t);
                if !(n >= 1
                    && t < y
                    && (r.declared || r.settled)
                    && n <= s.lot((bought, key))
                    && n <= s.due(t) - r.surrendered)
                {
                    return Err(Rejected(Reason::CannotSurrender));
                }
                s.take((bought, key), n);
                s.edit(t).surrendered += n;
                s.edit(purchased(bought)).surrendered_from += n;
                // S15 keeps only what D6 would have counted: X2 adds it back at the Q3 check.
                if x.carry_over_counts || purchased(bought) == y {
                    increase(&mut s.surrendered_in_period, n)?;
                }
            }
            Action::Repurchase { bought, key, n } => {
                let clear = s.previous_open().is_some_and(|p| {
                    !s.liable(p) || (s.of(p).declared && s.of(p).surrendered == s.due(p))
                });
                if !(n >= 1
                    && n <= s.lot((bought, key))
                    && n <= s.returnable(x, bought)
                    && s.period != Period::Q4b
                    && clear)
                {
                    return Err(Rejected(Reason::CannotRepurchase));
                }
                s.take((bought, key), n);
                let r = s.edit(purchased(bought));
                r.repurchased += n;
                if bought == SPECIAL {
                    r.special_returned += n;
                }
            }
            Action::Advance => {
                match s.period {
                    Period::Q1 | Period::Q2 | Period::Q4b => s.holding_check(x, 0),
                    Period::Q3 => {
                        let extra = if x.holding_before_surrender {
                            s.surrendered_in_period
                        } else {
                            0
                        };
                        s.holding_check(x, extra);
                        if let Some(p) = s.previous_open() {
                            let shortfall = s.due(p) - s.of(p).surrendered;
                            let r = s.edit(p);
                            r.settled = true;
                            r.shortfall = shortfall;
                        }
                    }
                    Period::Q4a => {
                        let expired: Vec<(LotId, u64)> =
                            s.lots().filter(|((b, _), _)| expires(*b, y)).collect();
                        for ((b, k), n) in expired {
                            s.lots.remove(&(b, k));
                            s.edit(purchased(b)).cancelled += n;
                        }
                    }
                }
                if s.period != Period::Q4a {
                    s.edit(y).grace = false;
                }
                s.surrendered_in_period = 0;
                let (next, turns) = s.period.next();
                s.period = next;
                if turns {
                    s.year = s.year.checked_add(1).ok_or(OVERFLOW)?;
                }
            }
        }
        s.years.retain(|_, r| *r != NEW_YEAR);
        Ok(s)
    }

    /// P1–P8 Check account invariants in the current state.
    // P1 partitions purchases. At most u32 years of u64 counts fit u128.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn check(&self, x: &Settings) -> Result<(), Violation> {
        let y = self.year;
        let mut surrendered = 0u128;
        let mut surrendered_from = 0u128;
        for (b, r) in self.years() {
            if r.bought != self.held(b) + r.surrendered_from + r.repurchased + r.cancelled {
                return Err(Violation::P1Conservation);
            }
            if b < y && r.surrendered > self.due(b) {
                return Err(Violation::P2SurrenderBounded);
            }
            if b >= y && (r.surrendered > 0 || r.declared || r.settled) {
                return Err(Violation::P2SurrenderBounded);
            }
            surrendered += u128::from(r.surrendered);
            surrendered_from += u128::from(r.surrendered_from);
            if r.repurchased - r.special_returned > self.repurchase_cap(x, b) {
                return Err(Violation::P3RepurchaseBounded);
            }
            if self.liable(b) && !self.authorised && !r.flagged {
                return Err(Violation::P5UnauthorisedIsFlagged);
            }
            if (r.bought > 0 || r.declared) && !self.authorised {
                return Err(Violation::P7OnlyAuthorisedAct);
            }
            if (b < SALES_OPEN_YEAR && r.bought != 0) || b > y {
                return Err(Violation::P8NothingEarly);
            }
        }
        if surrendered != surrendered_from {
            return Err(Violation::P2SurrenderBounded);
        }
        for ((b, _), n) in self.lots() {
            // A lot of a year with no record would break conservation.
            if n == 0 || self.of(purchased(b)).bought == 0 {
                return Err(Violation::P1Conservation);
            }
            let expired = if b == SPECIAL {
                y != 2027 || self.period == Period::Q4b
            } else {
                b > y
                    || b.checked_add(2).is_some_and(|end| end < y)
                    || (self.period == Period::Q4b && b.checked_add(2) == Some(y))
            };
            if expired {
                return Err(Violation::P4NothingSurvivesExpiry);
            }
        }
        for b in FIRST_IMPORT_YEAR..=y {
            let r = self.of(b);
            let passed = b.checked_add(1).is_some_and(|end| end < y)
                || (b.checked_add(1) == Some(y)
                    && matches!(self.period, Period::Q4a | Period::Q4b));
            let bounded = self.due(b) - r.surrendered.min(self.due(b)) <= r.shortfall
                && r.shortfall <= self.due(b);
            if r.settled != passed || (!r.settled && r.shortfall != 0) || (r.settled && !bounded) {
                return Err(Violation::P6ShortfallBounded);
            }
        }
        Ok(())
    }

    /// P9–P12 Check a transition from this account to the next.
    // R5 caps surrender at due. Two u64 counts fit u128.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    pub fn check_step(&self, x: &Settings, after: &Account) -> Result<(), Violation> {
        if (after.year, after.period) < (self.year, self.period)
            || (self.authorised && !after.authorised)
        {
            return Err(Violation::P10NothingGoesBack);
        }
        for (y, a) in self.years() {
            let b = after.of(y);
            if (a.flagged && !b.flagged) || (a.holding_breach && !b.holding_breach) {
                return Err(Violation::P9FlagsAreSticky);
            }
            if (a.declared && !b.declared)
                || (a.settled && !b.settled)
                || b.mass < a.mass
                || b.emissions < a.emissions
                || b.surrendered < a.surrendered
                || b.bought < a.bought
                || b.surrendered_from < a.surrendered_from
                || b.repurchased < a.repurchased
                || b.cancelled < a.cancelled
            {
                return Err(Violation::P10NothingGoesBack);
            }
            if a.settled && b.shortfall != a.shortfall {
                return Err(Violation::P11ShortfallExact);
            }
        }
        if self.period == Period::Q3 && after.period == Period::Q4a {
            if let Some(p) = self.previous_open() {
                if after.of(p).shortfall != self.due(p) - self.of(p).surrendered {
                    return Err(Violation::P11ShortfallExact);
                }
            }
        }
        // P12. The holding check is written out here a second time, from the
        // reference's words and figures and not through the functions and
        // constants the rule uses, so a slip in either one shows as a disagreement.
        let left = self.year;
        let leaving_checked = (after.year, after.period) != (left, self.period)
            && matches!(
                self.period,
                Period::Q1 | Period::Q2 | Period::Q3 | Period::Q4b
            );
        let fails = leaving_checked && {
            let record = self.of(left);
            let counted: u64 = self
                .lots()
                .filter(|((bought, _), _)| x.carry_over_counts || purchased(*bought) == left)
                .map(|(_, n)| n)
                .sum();
            let added = if self.period == Period::Q3 && x.holding_before_surrender {
                self.surrendered_in_period
            } else {
                0
            };
            let half = if x.required_rounds_up {
                record.holding.div_ceil(2)
            } else {
                record.holding / 2
            };
            left >= 2027
                && record.mass > 50_000
                && !record.grace
                && u128::from(counted) + u128::from(added) < u128::from(half)
        };
        let touched: std::collections::BTreeSet<u32> =
            self.years().chain(after.years()).map(|(y, _)| y).collect();
        for y in touched {
            if after.of(y).holding_breach != (self.of(y).holding_breach || (y == left && fails)) {
                return Err(Violation::P12HoldingCheckExact);
            }
            // Grace, pinned to its meaning: set by the import that crosses
            // 50,000 kg, cleared when a checked quarter of the year ends.
            let crosses = y == left && self.of(y).mass <= 50_000 && after.of(y).mass > 50_000;
            let grace = if crosses {
                true
            } else if y == left && leaving_checked {
                false
            } else {
                self.of(y).grace
            };
            if after.of(y).grace != grace {
                return Err(Violation::P12HoldingCheckExact);
            }
            // S5e, which D4 reads: set only by a crossing in October to December.
            let late = crosses && matches!(self.period, Period::Q4a | Period::Q4b);
            if after.of(y).late_crossing != (self.of(y).late_crossing || late) {
                return Err(Violation::P12HoldingCheckExact);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
