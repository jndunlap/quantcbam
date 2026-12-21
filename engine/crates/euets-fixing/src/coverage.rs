//! Whether the auctions a caller passes cover every week the price in force can depend on.
//!
//! Not a rule of the regulation: an input check. The fixing rule carries the last price
//! through a week without auctions (Art. 21(1)), so a week missing from the caller's data
//! would otherwise look like a week without auctions and give a stale price.

use crate::{
    calendar::Day,
    working_days::{Application, WorkingDays},
    Error, ErrorKind, Period,
};

/// The latest week the price on sale on `as_of` depends on that has no auction row (held,
/// scheduled or cancelled) and is not a week without auctions.
///
/// Those weeks are the one whose price is on sale that day (given the Commission
/// `holidays`), and back from it to the nearest week with a priced auction, through which a
/// carried price comes. Weeks after it, or before that priced week, cannot change the price,
/// so a gap there is not refused. No week before the caller's first auction is required,
/// and none when no price is on sale that day (the price itself then says why).
///
/// `priced_dates` are the dates of the rows with a clearing price; `auction_dates` all rows,
/// priced or cancelled.
///
/// `quiet` names the weeks without auctions, each by any day in it. `None` means the
/// default: the ISO weeks holding 25 December and 1 January, the "two weeks over
/// Christmas and New Year" in which no auctions are held (Delegated Regulation (EU)
/// 2023/2830 Art. 8(2)).
pub fn missing_week(
    auction_dates: &[&str],
    priced_dates: &[&str],
    as_of: &str,
    holidays: &[&str],
    quiet: Option<&[&str]>,
) -> Result<Option<Period>, Error> {
    WorkingDays::new(holidays)?.missing_week(auction_dates, priced_dates, as_of, quiet)
}

impl WorkingDays {
    /// Check auction coverage as in [missing_week], using this calendar's live or replay window.
    pub fn missing_week(
        &self,
        auction_dates: &[&str],
        priced_dates: &[&str],
        as_of: &str,
        quiet: Option<&[&str]>,
    ) -> Result<Option<Period>, Error> {
        let day = Day::parse(as_of)?;
        let mut weeks = Vec::with_capacity(auction_dates.len());
        for (i, d) in auction_dates.iter().enumerate() {
            let date = Day::parse(d).map_err(|e| e.at("auctions", i, "date"))?;
            if date <= day {
                weeks.push(date.monday());
            }
        }
        let mut priced = Vec::with_capacity(priced_dates.len());
        for (i, d) in priced_dates.iter().enumerate() {
            let date = Day::parse(d).map_err(|e| e.at("auctions", i, "date"))?;
            if date <= day {
                priced.push(date.monday());
            }
        }
        let quiet = match quiet {
            Some(days) => Some(
                days.iter()
                    .enumerate()
                    .map(|(i, d)| {
                        Day::parse(d)
                            .map(Day::monday)
                            .map_err(|e| e.at("no_auction_weeks", i, "date"))
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            None => None,
        };
        let Some(&first) = weeks.iter().min() else {
            return Ok(None);
        };
        // The week whose price is on sale; none (no price that day) needs no week.
        if !self.replay && day < Day::ymd(2027, 1, 5) {
            return Ok(None); // no weekly price is on sale yet
        }
        let on_sale = match self.in_force_week(as_of, Application::Strict) {
            Ok(week) => week.start.monday(),
            Err(e) if e.kind == ErrorKind::MissingFixing => return Ok(None),
            Err(e) => return Err(e),
        };
        // Walk back from it to the nearest week with a priced auction.
        let mut monday = on_sale;
        while monday >= first {
            let named = match &quiet {
                Some(list) => list.contains(&monday),
                None => monday.pause(),
            };
            if !named && !weeks.contains(&monday) {
                return Ok(Some(Period::week(monday)));
            }
            if priced.contains(&monday) {
                return Ok(None);
            }
            monday = monday.plus(-7);
        }
        Ok(None)
    }
}

/// The weeks before the caller's first auction, from five weeks before `as_of`'s week,
/// that are not weeks without auctions: a Tuesday in each, as text. Auctions in these
/// weeks are what "more data" could add, so trying them tells a short history from a day
/// that has no price whatever the data (holidays).
pub fn earlier_weeks(
    auction_dates: &[&str],
    as_of: &str,
    quiet: Option<&[&str]>,
) -> Result<Vec<String>, Error> {
    let day = Day::parse(as_of)?;
    let mut first = day.monday();
    for (i, d) in auction_dates.iter().enumerate() {
        let date = Day::parse(d).map_err(|e| e.at("auctions", i, "date"))?;
        if date <= day && date.monday() < first {
            first = date.monday();
        }
    }
    let quiet = quiet_mondays(quiet)?;
    let mut monday = day.monday().plus(-35);
    let mut out = Vec::new();
    while monday < first {
        let named = match &quiet {
            Some(list) => list.contains(&monday),
            None => monday.pause(),
        };
        if !named {
            out.push(monday.plus(1).to_string());
        }
        monday = monday.plus(7);
    }
    Ok(out)
}

fn quiet_mondays(quiet: Option<&[&str]>) -> Result<Option<Vec<Day>>, Error> {
    quiet
        .map(|days| {
            days.iter()
                .enumerate()
                .map(|(i, d)| {
                    Day::parse(d)
                        .map(Day::monday)
                        .map_err(|e| e.at("no_auction_weeks", i, "date"))
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()
}

/// Whether an auction row can bear on the price in force on `as_of`. The price on sale on
/// `as_of` comes from an earlier week, so a row dated after `as_of` cannot, nor can a row
/// without a price in the week of `as_of`: it may not have cleared yet.
pub fn bears_on_price(date: &str, priced_or_cancelled: bool, as_of: &str) -> Result<bool, Error> {
    let (date, day) = (Day::parse(date)?, Day::parse(as_of)?);
    Ok(date <= day && (priced_or_cancelled || date < day.monday()))
}

/// Why no price is on sale on a day, for a caller to tell apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPrice {
    /// Before 5 January 2027, when the first weekly price goes on sale. No input can help.
    BeforeWeeklyPricing,
    /// Commission holidays leave no working day to publish or sell a price: under the strict
    /// reading none applies. A real day with nothing on sale, as over New Year.
    Holidays,
    /// The auctions given start too late, or none has a price: the caller's data is short.
    AuctionsMissing,
}

impl NoPrice {
    /// The name the interface reports in `detail.reason`.
    pub fn name(self) -> &'static str {
        match self {
            NoPrice::BeforeWeeklyPricing => "before_weekly_pricing",
            NoPrice::Holidays => "holidays",
            NoPrice::AuctionsMissing => "auctions_missing",
        }
    }
}

/// Why no price is on sale on `as_of`, and what, if anything, the caller can do: the
/// reason and message of a `MissingFixing` at the interface. `priced` are the dates of the
/// auctions with a clearing price, `later` the number of rows dated after `as_of`
/// (ignored), `holidays` whether any Commission holidays were given, and
/// `more_data_would_help` whether auctions in the [`earlier_weeks`] give a price.
pub fn no_price_message(
    as_of: &str,
    priced: &[&str],
    later: usize,
    holidays: bool,
    more_data_would_help: bool,
) -> Result<(NoPrice, String), Error> {
    let day = Day::parse(as_of)?;
    let first_sale = Day::ymd(2027, 1, 5);
    let head = format!("No CBAM certificate price is on sale on {day}");
    if day < first_sale {
        return Ok((
            NoPrice::BeforeWeeklyPricing,
            format!(
            "{head}: the first weekly price, for the week of 28 December 2026, goes on sale on \
             {first_sale}. No auction can give an earlier one; 2026 certificates take a \
             quarterly price, which this does not compute (Implementing Regulation (EU) \
             2025/2548 Art. 5)."
        ),
        ));
    }
    let mut dates = Vec::with_capacity(priced.len());
    for (i, d) in priced.iter().enumerate() {
        let d = Day::parse(d).map_err(|e| e.at("auctions", i, "date"))?;
        if d <= day {
            dates.push(d);
        }
    }
    let monday = day.monday();
    let since = monday.plus(-14);
    let ignored = if later > 0 {
        format!(" {later} auction(s) dated after {day} were left out: no look-ahead.")
    } else {
        String::new()
    };
    let pass = format!("{ignored} Pass the auctions from {since} (a Monday) up to {day}.");
    if holidays && !more_data_would_help {
        return Ok((
            NoPrice::Holidays,
            format!(
                "{head}: the Commission holidays passed leave no working day between the end of \
                 one price's sale and the start of the next, so none applies (the strict reading \
                 of Art. 21(2)); earlier auctions would not change that. No certificate can be \
                 bought on {day}: wait for the next working day with a price."
            ),
        ));
    }
    Ok((
        NoPrice::AuctionsMissing,
        match dates.iter().copied().min() {
            None => {
                format!(
                    "{head}: no auction with a clearing price on or before {day} was given.{pass}"
                )
            }
            Some(first) => format!(
                "{head}: the auctions given start in {} ({first}), too late for the price on \
                 sale that day, which is an earlier week's volume-weighted auction average, \
                 published on the first working day of the next week and sold from the working \
                 day after.{pass}",
                Period::week(first).label()
            ),
        },
    ))
}

/// Said when no weeks without auctions were given: the default is the real calendar's.
const DEFAULT_QUIET_NOTE: &str = " No weeks without auctions were given, so they are taken to be \
    the weeks holding 25 December and 1 January, the real Christmas break: auctions shifted to \
    other dates, as in an as-if replay of history, need their own list.";

/// [`missing_week`] as a refusal: `MissingAuction` naming the week, or `Ok(())`.
pub fn require_every_week(
    auction_dates: &[&str],
    priced_dates: &[&str],
    as_of: &str,
    holidays: &[&str],
    quiet: Option<&[&str]>,
) -> Result<(), Error> {
    match missing_week(auction_dates, priced_dates, as_of, holidays, quiet)? {
        None => Ok(()),
        Some(week) => Err(week.missing_auction(quiet.is_none())),
    }
}

impl Period {
    /// Explain an uncovered auction week, identifying assumed quiet weeks when relevant.
    pub fn missing_auction(&self, default_quiet: bool) -> Error {
        Error::new(
            ErrorKind::MissingAuction,
            format!(
                "No auction is given for {} ({} to {}), and it is not named a week without \
                 auctions. Pass its auctions, mark cancelled ones as cancelled, or name the \
                 week as one without auctions.{}",
                self.label(),
                self.start(),
                self.end(),
                if default_quiet {
                    DEFAULT_QUIET_NOTE
                } else {
                    ""
                }
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_week_names_the_default_calendar_only_when_it_was_used() {
        // 2028-W51 has no auction and is not one of the default's Christmas weeks.
        let dates = ["2028-12-15"];
        let e = require_every_week(&dates, &dates, "2028-12-27", &[], None).unwrap_err();
        assert_eq!(e.kind, ErrorKind::MissingAuction);
        assert!(e.message.contains("2028-W51"), "{}", e.message);
        assert!(
            e.message.contains("25 December and 1 January"),
            "{}",
            e.message
        );
        assert!(e.message.contains("need their own list"), "{}", e.message);
        let given = ["2028-12-25"];
        let e = require_every_week(&dates, &dates, "2028-12-27", &[], Some(&given)).unwrap_err();
        assert!(!e.message.contains("25 December"), "{}", e.message);
    }

    #[test]
    fn a_week_missing_at_the_end_is_named() {
        // On 2027-03-23 the price is W11's: the week named is the one the price needs.
        let w = missing_week(&["2027-03-02"], &["2027-03-02"], "2027-03-23", &[], None).unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2027-W11")
        );
    }

    #[test]
    fn the_current_week_is_not_required() {
        assert!(
            missing_week(&["2027-03-09"], &["2027-03-09"], "2027-03-17", &[], None)
                .unwrap()
                .is_none()
        );
        assert!(
            missing_week(&["2027-03-09"], &["2027-03-09"], "2027-03-15", &[], None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn christmas_by_default_or_the_callers_own_weeks() {
        let dates = ["2027-12-21", "2028-01-11"];
        assert!(
            missing_week(&dates, &dates, "2028-01-12", &[], None)
                .unwrap()
                .is_some(),
            "W01 2028"
        );
        let quiet = ["2027-12-27", "2028-01-03"];
        assert!(
            missing_week(&dates, &dates, "2028-01-12", &[], Some(&quiet))
                .unwrap()
                .is_none()
        );
        let only_new_year = ["2028-01-03"];
        let w = missing_week(&dates, &dates, "2028-01-12", &[], Some(&only_new_year)).unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2027-W52")
        );
    }

    #[test]
    fn the_default_is_the_weeks_of_25_december_and_1_january() {
        // 24 December 2028 is a Sunday: 18 to 24 December is an ordinary auction week.
        let w = missing_week(&["2028-12-15"], &["2028-12-15"], "2028-12-27", &[], None).unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2028-W51")
        );
        // 2026: W52 holds 25 December and W53 1 January 2027; W01 held 1 January 2026.
        assert!(
            missing_week(&["2026-12-18"], &["2026-12-18"], "2027-01-05", &[], None)
                .unwrap()
                .is_none()
        );
        assert!(
            missing_week(&["2025-12-19"], &["2025-12-19"], "2026-01-06", &[], None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_gap_the_price_cannot_depend_on_is_not_refused() {
        // W10 is missing, but on 2027-03-23 the price is W11's, and W11 is priced.
        let rows = ["2027-03-02", "2027-03-16"];
        assert!(missing_week(&rows, &rows, "2027-03-23", &[], None)
            .unwrap()
            .is_none());
        // On Monday 2027-03-22 the price is still W10's: then it is refused.
        let w = missing_week(&rows, &rows, "2027-03-22", &[], None).unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2027-W10")
        );
        // A carry: W11 cancelled, so its price comes from before it; W10 is needed.
        let w = missing_week(&rows, &["2027-03-02"], "2027-03-23", &[], None).unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2027-W10")
        );
        // A gap before the carry's source week is never needed.
        let rows = ["2027-02-16", "2027-03-02", "2027-03-09", "2027-03-16"];
        assert!(missing_week(&rows, &rows[..3], "2027-03-23", &[], None)
            .unwrap()
            .is_none());
    }

    #[test]
    fn auctions_after_as_of_do_not_cover_a_week() {
        let w = missing_week(
            &["2027-03-02", "2027-03-10"],
            &["2027-03-02", "2027-03-10"],
            "2027-03-09",
            &[],
            None,
        )
        .unwrap();
        assert!(w.is_none(), "W10 is the current week of as_of");
        let w = missing_week(
            &["2027-03-02", "2027-03-17"],
            &["2027-03-02", "2027-03-17"],
            "2027-03-16",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(
            w.map(|p| p.label().to_string()).as_deref(),
            Some("2027-W10")
        );
    }

    #[test]
    fn errors_name_the_row() {
        let e =
            missing_week(&["2027-02-30"], &["2027-02-30"], "2027-03-02", &[], None).unwrap_err();
        assert_eq!(e.location, Some(("auctions", 0, "date")));
        let e = missing_week(
            &["2027-03-02"],
            &["2027-03-02"],
            "2027-03-09",
            &[],
            Some(&["x"]),
        )
        .unwrap_err();
        assert_eq!(e.location, Some(("no_auction_weeks", 0, "date")));
    }
}
