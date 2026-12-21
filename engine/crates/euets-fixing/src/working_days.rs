//! The application interval is a different question from the fixing of a day.
use crate::{calendar::Day, Error, Fixing, Index, Market, Options, Period, Rule};
use std::collections::BTreeSet;

/// Commission weekdays excluding the supplied holidays. No built-in holiday feed.
pub struct WorkingDays {
    holidays: BTreeSet<Day>,
    pub(crate) replay: bool,
}

/// What to do when the whole designated publication week is closed.
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum ClosedWeek {
    /// Refuse to infer a date outside the specified week.
    #[default]
    Raise,
    /// Move to the first subsequent working day.
    RollForward,
}

/// Application interval under Article 21(2).
#[derive(Default, PartialEq, Eq, Clone, Copy)]
pub enum Application {
    /// End on the following week's first working day. Never extend beyond that week.
    #[default]
    Strict,
    /// Keep the old quote until the next one takes effect, even across a closure.
    UntilNext,
}

/// Scheduled dates of the weekly quote in force, in YYYY-MM-DD format.
#[derive(Debug, PartialEq, Eq)]
pub struct SaleDates {
    /// First Commission working day in the publication week (IR Art. 8).
    pub published_on: String,
    /// First payable day, absent if the quote expired before sales opened.
    pub on_sale_from: Option<String>,
    /// Last payable day inclusive, absent together with the first.
    pub on_sale_until: Option<String>,
    /// First day of the next applicable weekly quote, even if its value is unchanged.
    pub next_change: String,
}

impl WorkingDays {
    /// Supply all Commission holidays around the calculation and purchase.
    pub fn new(holidays: &[&str]) -> Result<Self, Error> {
        Ok(Self {
            replay: false,
            holidays: holidays
                .iter()
                .map(|d| Day::parse(d))
                .collect::<Result<_, _>>()?,
        })
    }

    /// Apply the weekly rule to whole historical weeks, without live opening
    /// dates. These are hypothetical prices and payment windows only.
    #[must_use]
    pub fn as_if_weekly(mut self) -> Self {
        self.replay = true;
        self
    }

    pub(crate) fn is_holiday(&self, day: Day) -> bool {
        self.holidays.contains(&day)
    }

    pub(crate) fn works(&self, day: Day) -> bool {
        day < day.monday().plus(5) && !self.holidays.contains(&day)
    }

    fn first(&self, monday: Day) -> Option<Day> {
        (0..5).map(|i| monday.plus(i)).find(|&d| self.works(d))
    }

    /// Scheduled publication day for an official period.
    pub fn publication_day(&self, period: &Period, closed: ClosedWeek) -> Result<String, Error> {
        use crate::calendar::Kind;
        if !(self.replay && period.kind == Kind::Week
            || matches!(
                (period.kind, Rule::for_period(period)),
                (Kind::Quarter, Some(Rule::Quarterly)) | (Kind::Week, Some(Rule::Weekly))
            ))
        {
            return Err(Error::invalid("Use a 2026 quarter or a weekly label."));
        }
        let mut monday = period.publication()?;
        while monday < Day::ymd(9999, 1, 1) {
            if let Some(day) = self.first(monday) {
                return Ok(day.to_string());
            }
            if closed == ClosedWeek::Raise {
                break;
            }
            monday = monday.plus(7);
        }
        Err(Error::missing(
            "No working day in the publication week. Check the holiday list.",
        ))
    }

    /// Auction week whose weekly price applies on a purchase day.
    pub fn in_force_week(&self, date: &str, reading: Application) -> Result<Period, Error> {
        self.interval(date, reading).map(|(week, ..)| week)
    }

    /// Scheduled publication and inclusive sale dates for the strict weekly price.
    /// Supply holidays through the end of the following week. Even for a carried
    /// value, these dates belong to the applicable week, not its auction source.
    pub fn sale_dates(&self, date: &str) -> Result<SaleDates, Error> {
        let (_, release, effective, end) = self.interval(date, Application::Strict)?;
        // Art. 20(1) opens sales partway through the Art. 21(2) calendar.
        let opening = Day::ymd(2027, 2, 1);
        let opening = if self.replay { effective } else { opening };
        let payable = end >= opening;
        Ok(SaleDates {
            next_change: self.next_change(release)?.to_string(),
            published_on: release.to_string(),
            on_sale_from: payable.then(|| effective.max(opening).to_string()),
            on_sale_until: payable.then(|| end.to_string()),
        })
    }

    // A closed week has no release. A Friday-only release followed by a
    // closed week can expire without ever becoming effective (OPEN 6).
    fn next_change(&self, release: Day) -> Result<Day, Error> {
        let mut monday = release.monday().plus(7);
        let last = Day::ymd(9999, 12, 31);
        while monday <= last {
            if let Some(next) = self.first(monday) {
                if let Some(start) = self.advance_until(next, 1, monday.plus(13).min(last)) {
                    return Ok(start);
                }
            }
            monday = monday.plus(7);
        }
        Err(Error::missing(
            "No next weekly price in the supported calendar.",
        ))
    }

    /// Advance by n Commission working days. Zero preserves even a closed date.
    pub fn working_day(&self, date: &str, n: u32) -> Result<String, Error> {
        self.advance_until(Day::parse(date)?, n, Day::ymd(9999, 12, 31))
            .map(|d| d.to_string())
            .ok_or_else(|| Error::invalid("n takes the working day past 9999-12-31."))
    }

    /// Signed Commission working-day offset, excluding the starting day.
    /// A zero offset preserves a weekend or holiday.
    pub fn offset(&self, date: &str, n: i64) -> Result<String, Error> {
        if let Ok(forward) = u32::try_from(n) {
            return self.working_day(date, forward);
        }
        let mut left = u32::try_from(n.unsigned_abs())
            .map_err(|_| Error::invalid("n must be between -4294967295 and 4294967295."))?;
        let mut day = Day::parse(date)?;
        let first = Day::ymd(1000, 1, 1);
        if i64::from(left) > i64::from(day.unix_day()).saturating_sub(i64::from(first.unix_day())) {
            return Err(Error::invalid("n takes the working day before 1000-01-01."));
        }
        while left > 0 {
            if day <= first {
                return Err(Error::invalid("n takes the working day before 1000-01-01."));
            }
            day = day.plus(-1);
            if !self.works(day) {
                continue;
            }
            left = left.saturating_sub(1);
        }
        Ok(day.to_string())
    }

    /// Last permitted fill for a placement, or no date before opening or in a gap.
    pub fn last_fill(&self, placed: &str) -> Result<Option<String>, Error> {
        if !self.order_valid(placed, placed)? {
            return Ok(None);
        }
        self.interval(placed, Application::Strict)
            .map(|(_, _, _, end)| Some(end.to_string()))
    }

    pub(crate) fn advance_until(&self, mut day: Day, mut n: u32, end: Day) -> Option<Day> {
        // Reject impossible offsets without walking to the calendar boundary.
        if i32::try_from(n).ok()? > end.unix_day().checked_sub(day.unix_day())? {
            return None;
        }
        while n != 0 {
            if day >= end {
                return None;
            }
            day = day.plus(1);
            if self.works(day) {
                n = n.checked_sub(1)?;
            }
        }
        Some(day)
    }

    /// C(2026) 8367 Art. 13(1). Both dates must be in the same strict sale
    /// window. This checks the calendar only, including the sales opening.
    pub fn order_valid(&self, placed_on: &str, fill_on: &str) -> Result<bool, Error> {
        let placed = Day::parse(placed_on)?;
        let fill = Day::parse(fill_on)?;
        if fill < placed {
            return Err(Error::invalid("fill_on must be on or after placed_on."));
        }
        if !self.replay && placed < Day::ymd(2027, 2, 1) {
            return Ok(false);
        }
        match self.interval(placed_on, Application::Strict) {
            Ok((_, _, _, end)) => Ok(fill <= end),
            Err(e) if e.kind == crate::ErrorKind::MissingFixing => Ok(false),
            Err(e) => Err(e),
        }
    }

    // The last element is the strict end, ignored by UntilNext.
    fn interval(&self, date: &str, reading: Application) -> Result<(Period, Day, Day, Day), Error> {
        let day = Day::parse(date)?;
        if self.replay && !(1000..=9998).contains(&day.parts().0) {
            return Err(Error::invalid("Use a replay date in 1000 through 9998."));
        }
        if !self.replay && !(2027..=9998).contains(&day.parts().0) {
            return Err(Error::invalid(
                "Use a weekly purchase date in 2027 through 9998.",
            ));
        }
        let mut monday = day.monday();
        let first = if self.replay {
            Day::ymd(999, 12, 1)
        } else {
            Day::ymd(2027, 1, 4)
        };
        while monday >= first {
            if let Some(release) = self.first(monday) {
                let mut effective = release.plus(1);
                while effective <= day && !self.works(effective) {
                    effective = effective.plus(1);
                }
                if effective <= day {
                    let end = self.first(monday.plus(7)).unwrap_or(monday.plus(13));
                    if reading == Application::UntilNext || day <= end {
                        return Ok((Period::week(monday.plus(-1)), release, effective, end));
                    }
                    break;
                }
            }
            if reading == Application::Strict && monday < day.monday() {
                break;
            }
            monday = monday.plus(-7);
        }
        Err(Error::missing("No price applies on this day. Check the Commission holidays or choose UntilNext explicitly."))
    }

    /// Weekly price applicable on the market's as-of day, assuming scheduled publication.
    /// In as-if mode only completed auction weeks are used and live options are ignored.
    pub fn price_in_force(
        &self,
        market: &Market,
        reading: Application,
        options: Options,
    ) -> Result<Fixing, Error> {
        let period = self.in_force_week(&market.as_of.to_string(), reading)?;
        if self.replay {
            market.replay_week(&period)
        } else {
            market.fix(Index::Cbam, &period, options)
        }
    }
}
