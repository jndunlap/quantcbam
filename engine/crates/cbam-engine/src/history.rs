//! Immutable account histories. Disclosure controls visibility, event date
//! controls the order of the R1–R7 transitions. See Versions.tla and Prepared.tla.
use crate::{
    account::{expires, Account, Action, Settings, SPECIAL},
    Period,
};
use std::collections::BTreeMap;

/// One account event or a full replacement of an earlier observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// An observed action. The calendar supplies Advance automatically.
    Actual(Action),
    /// Expected net mass in kilograms and whole certificates.
    Forecast(u64, u64),
    /// Remove the previous version from the disclosure day onwards.
    Withdraw,
}

/// Dates are YYYYMMDD. IDs are local tokens, never hashes of client data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version {
    /// Separate declarant, including its threshold and lots.
    pub account: u64,
    /// Zero adds a new observation. Nonzero identifies a replaceable record.
    pub record: u64,
    /// Date of the underlying event.
    pub date: i32,
    /// First day on which this entire version was available.
    pub known_on: i32,
    /// The actual, forecast or withdrawal.
    pub event: Event,
}

/// Half-open disclosure interval. The end is absent on the newest version.
#[derive(Clone, Copy, Debug)]
pub struct Interval {
    /// The observation effective from version.known_on.
    pub version: Version,
    /// First day of its replacement, including a withdrawal.
    pub until: Option<i32>,
}

/// Versions in input order, indexed by account for replay.
#[derive(Clone, Default)]
pub struct History(BTreeMap<u64, Vec<Interval>>);

fn validate(day: i32) -> Result<(), String> {
    let text = format!("{:04}-{:02}-{:02}", day / 10000, day / 100 % 100, day % 100);
    if day < 10000101 || euets_fixing::snapshot_day(&text).is_err() {
        return Err(format!(
            "Invalid date {day}. Use YYYYMMDD in years 1000 through 9999."
        ));
    }
    Ok(())
}

fn period(day: i32) -> Result<(u32, Period), String> {
    if day < 20260101 {
        return Err("Certificate accounts start in 2026.".into());
    }
    let year = u32::try_from(day / 10000).map_err(|_| "Invalid year")?;
    let p = match day / 100 % 100 {
        1..=3 => Period::Q1,
        4..=6 => Period::Q2,
        7..=9 => Period::Q3,
        10 => Period::Q4a,
        _ => Period::Q4b,
    };
    Ok((year, p))
}

impl History {
    /// Index all replacement boundaries independently of input order.
    /// Same-day versions of the same record are ambiguous and refused.
    pub fn new(rows: impl IntoIterator<Item = Version>) -> Result<Self, String> {
        let mut groups = BTreeMap::<u64, Vec<Interval>>::new();
        for (i, r) in rows.into_iter().enumerate() {
            validate(r.known_on)?;
            validate(r.date)?;
            match r.event {
                Event::Withdraw if r.record == 0 => {
                    return Err(format!("Row {i}: withdrawal requires a record ID."))
                }
                Event::Forecast(..) if r.known_on >= r.date => {
                    return Err(format!(
                        "Row {i}: forecasts must be known before the import."
                    ))
                }
                Event::Actual(Action::Advance) => {
                    return Err(format!("Row {i}: period advances are automatic."))
                }
                _ => {}
            }
            groups.entry(r.account).or_default().push(Interval {
                version: r,
                until: None,
            });
        }
        for intervals in groups.values_mut() {
            let mut ordered: Vec<_> = intervals
                .iter_mut()
                .filter(|x| x.version.record != 0)
                .collect();
            ordered.sort_unstable_by_key(|x| (x.version.record, x.version.known_on));
            let mut next = None;
            for entry in ordered.into_iter().rev() {
                let v = entry.version;
                if let Some((key, day)) = next {
                    if key == v.record {
                        if day == v.known_on {
                            return Err(format!("Conflicting versions of record {key} on {day}. Supply one version per account and disclosure day."));
                        }
                        entry.until = Some(day);
                    }
                }
                next = Some((v.record, v.known_on));
            }
        }
        Ok(Self(groups))
    }

    /// Register an account even when it has no events. Existing entries
    /// stay intact, and statements for other unknown IDs still fail.
    pub fn with_account(mut self, id: u64) -> Self {
        self.0.entry(id).or_default();
        self
    }

    /// The intervals used for a prepared daily index, including withdrawals.
    pub fn intervals(&self, account: u64) -> &[Interval] {
        self.0.get(&account).map_or(&[], Vec::as_slice)
    }

    /// Latest disclosed non-withdrawn records. Test event eligibility only
    /// after selection, so a future replacement never resurrects an old row.
    pub fn visible(&self, account: u64, cutoff: i32) -> impl Iterator<Item = &Version> {
        self.intervals(account)
            .iter()
            .filter(move |v| {
                v.version.known_on <= cutoff
                    && v.until.is_none_or(|end| cutoff < end)
                    && v.version.event != Event::Withdraw
            })
            .map(|v| &v.version)
    }

    /// Replay actual events through the cutoff using the model's default
    /// choices. An invalid transition refuses this statement, never its prefix.
    pub fn statement(&self, account: u64, cutoff: i32) -> Result<Account, String> {
        validate(cutoff)?;
        let end = period(cutoff)?;
        if !self.0.contains_key(&account) {
            return Err("Unknown account ID.".into());
        }
        let mut events: Vec<_> = self
            .visible(account, cutoff)
            .filter_map(|v| match v.event {
                Event::Actual(a) if v.date <= cutoff => Some((v.date, a)),
                _ => None,
            })
            .collect();
        events.sort_by_key(|(d, a)| {
            (
                *d,
                !matches!(a, Action::Import { .. } | Action::ImportBases { .. }),
            )
        });
        Statement::initial().apply(events, end).map(|s| s.account)
    }

    /// Index one account for repeated queries. Going back in time or
    /// crossing a retrospective disclosure replays from the beginning.
    pub fn into_replay(self, account: u64) -> Result<Replay, String> {
        let rows = self.0.get(&account).ok_or("Unknown account ID.")?;
        let mut timeline = Vec::new();
        let mut resets = Vec::new();
        for entry in rows {
            let v = entry.version;
            if let Event::Actual(action) = v.event {
                timeline.push((v.date, action, v.known_on, entry.until));
                if v.known_on > v.date {
                    resets.push(v.known_on);
                }
                if let Some(end) = entry.until.filter(|end| *end > v.date) {
                    resets.push(end);
                }
            }
        }
        timeline.sort_by_key(|(d, a, ..)| {
            (
                *d,
                !matches!(a, Action::Import { .. } | Action::ImportBases { .. }),
            )
        });
        resets.sort_unstable();
        Ok(Replay {
            history: self,
            timeline,
            resets,
            last: None,
        })
    }
}

/// A snapshot of the machine and the ordinary share of its mixed 2027 purchases.
#[derive(Clone, Debug)]
pub struct Statement {
    account: Account,
    ordinary_2027: u64,
}

/// A single checkpoint. History and appended snapshots never share mutable events.
pub struct Replay {
    history: History,
    timeline: Vec<(i32, Action, i32, Option<i32>)>,
    resets: Vec<i32>,
    last: Option<(i32, Statement)>,
}

impl Replay {
    /// Source versions, for building an independent replacement or extension.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Advance only through newly eligible events. Commit a checkpoint only on success.
    pub fn statement(&mut self, day: i32) -> Result<&Statement, String> {
        validate(day)?;
        let end = period(day)?;
        let prior = self.last.as_ref().filter(|(prev, _)| {
            *prev <= day
                && self.resets.partition_point(|d| d <= prev)
                    == self.resets.partition_point(|d| *d <= day)
        });
        let (start, state) = prior.cloned().unwrap_or_else(|| (0, Statement::initial()));
        let from = self.timeline.partition_point(|r| r.0 <= start);
        let events = self.timeline[from..]
            .iter()
            .take_while(|r| r.0 <= day)
            .filter(|r| r.2 <= day && r.3.is_none_or(|end| day < end))
            .map(|r| (r.0, r.1));
        let next = state.apply(events, end)?;
        Ok(&self.last.insert((day, next)).1)
    }
}

impl Statement {
    fn initial() -> Self {
        Self {
            account: Account::new(),
            ordinary_2027: 0,
        }
    }

    /// The checked R1–R7 machine at this cutoff.
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// D4 headroom after purchase clipping and expiry, before today's R6 guards.
    pub fn remaining_cap(&self, vintage: u32) -> u64 {
        let state = &self.account;
        if vintage == SPECIAL {
            return state
                .lots()
                .filter(|((y, _), _)| *y == SPECIAL)
                .map(|(_, n)| n)
                .sum();
        }
        let november = if state.period == Period::Q4b {
            state.year
        } else {
            state.year.saturating_sub(1)
        };
        if expires(vintage, november) {
            return 0;
        }
        let record = state.of(vintage);
        let purchases = if vintage == 2027 {
            self.ordinary_2027
        } else {
            record.bought
        };
        let returned = record.repurchased.saturating_sub(record.special_returned);
        state
            .repurchase_cap(&Settings::default(), vintage)
            .min(purchases)
            .saturating_sub(returned)
    }

    fn apply(
        mut self,
        events: impl IntoIterator<Item = (i32, Action)>,
        end: (u32, Period),
    ) -> Result<Self, String> {
        let mut state = self.account;
        let settings = Settings::default();
        let advance = |s: &mut Account, target| -> Result<(), String> {
            while (s.year, s.period) < target {
                *s = s
                    .step(&settings, Action::Advance)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        };
        for (date, action) in events {
            advance(&mut state, period(date)?)?;
            if matches!(action, Action::Buy { .. }) && date < 20270201 {
                return Err(format!("Buy on {date}: sales open on 2027-02-01."));
            }
            state = state
                .step(&settings, action)
                .map_err(|e| format!("Event on {date}: {e}"))?;
            if let Action::Buy {
                n, for_2026: false, ..
            } = action
            {
                if state.year == 2027 {
                    self.ordinary_2027 = self
                        .ordinary_2027
                        .checked_add(n)
                        .ok_or("Purchase overflow")?;
                }
            }
        }
        advance(&mut state, end)?;
        state.check(&settings).map_err(|e| e.to_string())?;
        self.account = state;
        Ok(self)
    }
}
