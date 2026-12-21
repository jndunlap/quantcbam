//! The helper only decodes gzip and JSON. All requests go to the Rust implementation.
use euets_fixing::{
    Auction, BoundaryWeek, CarrySource, Error, ErrorKind, Fixing, Index, Market, Options, Period,
    Published,
};
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// The model's name for a Rust refusal. Every message is named; an unknown one fails the test.
/// The model's "forward" (no fixing yet, the period is not over) is the refusal that asks
/// for a later as-of date; any other MissingFixing is an error of the model's own.
fn error(e: &Error) -> String {
    let m = |s: &str| e.message.contains(s);
    let (kind, why) = match e.kind {
        ErrorKind::InvalidInput if m("at least one auction") => ("InvalidInput", "empty"),
        ErrorKind::MissingAuction if m("history gaps") => ("MissingAuction", "gap"),
        ErrorKind::MissingAuction => ("MissingAuction", "unpriced"),
        ErrorKind::MissingFixing if m("quarter for 2026") || m("first full week of 2027") => {
            ("MissingFixing", "no_weekly_price")
        }
        ErrorKind::MissingFixing if m("All auctions cancelled") => {
            ("MissingFixing", "all_cancelled")
        }
        ErrorKind::MissingFixing if m("earlier week") => ("MissingFixing", "nothing_to_carry"),
        ErrorKind::MissingFixing if m("No eligible auctions. Check") => {
            ("MissingFixing", "no_auctions")
        }
        ErrorKind::MissingFixing if m("No eligible auctions so far") => ("forward", "not_fixed"),
        ErrorKind::MissingFixing if m("is incomplete") => ("forward", "not_final"),
        _ => panic!("a refusal the model does not name: {e}"),
    };
    format!("{kind}\t{why}")
}

fn result(f: Fixing, rows: &[Auction<'_>]) -> String {
    let e = &f.evidence;
    let used = e
        .included
        .iter()
        .map(|&i| format!("{}/{}", rows[i].date, rows[i].auction))
        .collect::<Vec<_>>()
        .join(",");
    let from = f.carried_from.as_ref().map_or("", Period::label);
    let value = f.value.unwrap();
    let scale = if f.index == Index::Cbam { 100 } else { 1 };
    assert_eq!(value % scale, 0);
    format!(
        "{}\t{}\t{}\t{}\t{used}\t{from}\t{}\t{}\t{}",
        f.status.name(),
        value / scale,
        e.weighted_cents,
        e.volume,
        f.published.map_or(-1, i128::from),
        f.computed.map_or(-1, i128::from),
        f.difference_cents()
            .map_or_else(|| "-".to_owned(), |v| v.to_string())
    )
}

#[test]
#[ignore = "scripts/check-fixing.sh runs this after validating the TLC archive"]
fn replay_tlc() {
    let mut child = Command::new("python3")
        .args(["-B", "../../tools/fixing_replay.py"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stream = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap);
    let mut periods: Vec<(Index, Period)> = vec![];
    let mut outcomes = vec![];
    let mut count = 0;
    let mut queries = 0;
    let mut options = Options::default();
    let mut gaps = false;
    while let Some(line) = stream.next() {
        let v = line.split('\t').collect::<Vec<_>>();
        match v[0] {
            "config" => {
                periods.clear();
                outcomes.clear();
                options = Options {
                    half_even: v[2] == "half_even",
                    reject_cancelled: v[3] == "raise",
                    boundary_week: match v[4] {
                        "split" => BoundaryWeek::Split,
                        "by_end" => BoundaryWeek::ByEnd,
                        "by_start" => BoundaryWeek::ByStart,
                        _ => panic!("{line}"),
                    },
                    carry_source: match v[5] {
                        "reconstruct" => CarrySource::Reconstruct,
                        "any_week" => CarrySource::AnyWeek,
                        "weekly_only" => CarrySource::WeeklyOnly,
                        _ => panic!("{line}"),
                    },
                    calendar_finality: v[6] == "calendar",
                    ..Options::default()
                };
                gaps = v[7] == "1";
            }
            "day" => {
                // Resolve the day using a sale on it so the answer exists. Under by_start a
                // day of 1 to 3 January 2027 resolves to the weekly version's 2026-W53, which
                // has no price: the refusal for that week is the only answer, and the only
                // week it can come from is 2026-W53.
                let row = Auction {
                    date: v[1],
                    clearing_price: "1",
                    volume: "1",
                    ..Default::default()
                };
                let market = Market::new("2099-01-01", &[row], &[], true).unwrap();
                let day = v[1].parse().unwrap();
                let label = match market.fix(Index::Cbam, &day, options) {
                    Ok(f) => f.period.label().to_owned(),
                    Err(e) => {
                        assert_eq!(options.boundary_week, BoundaryWeek::ByStart, "{line}: {e}");
                        assert_eq!(error(&e), "MissingFixing\tno_weekly_price", "{line}");
                        "2026-W53".to_owned()
                    }
                };
                assert_eq!(label, v[2], "{line}");
            }
            "cbam" | "auction" => {
                let index = if v[0] == "cbam" {
                    Index::Cbam
                } else {
                    Index::Auction
                };
                periods.extend(v[1..].iter().map(|p| (index, p.parse::<Period>().unwrap())));
            }
            "expected" => outcomes.push(v[1..].join("\t")),
            "market" => {
                let n = v[2].parse::<usize>().unwrap();
                let m = v[3].parse::<usize>().unwrap();
                let lines = stream.by_ref().take(n + m).collect::<Vec<_>>();
                let rows = lines[..n]
                    .iter()
                    .map(|line| {
                        let r = line.split('\t').collect::<Vec<_>>();
                        Auction {
                            date: r[0],
                            auction: r[1],
                            clearing_price: r[2],
                            volume: r[3],
                            status: r[4],
                            currency: "EUR",
                        }
                    })
                    .collect::<Vec<_>>();
                let pubs = lines[n..]
                    .iter()
                    .map(|line| {
                        let r = line.split('\t').collect::<Vec<_>>();
                        Published {
                            period: r[0],
                            price: r[1],
                            published_on: r[2],
                        }
                    })
                    .collect::<Vec<_>>();
                let market = Market::new(v[1], &rows, &pubs, gaps);
                assert_eq!(v.len() - 4, periods.len());
                for ((index, p), id) in periods.iter().zip(&v[4..]) {
                    let actual = match &market {
                        Err(e) => error(e),
                        Ok(snapshot) => match snapshot.fix(*index, p, options) {
                            Err(e) => error(&e),
                            Ok(f) => result(f, &rows),
                        },
                    };
                    assert_eq!(
                        actual,
                        outcomes[id.parse::<usize>().unwrap()],
                        "case {count}, {line}, {index:?} {p:?} {lines:?}"
                    );
                    queries += 1;
                }
                count += 1;
            }
            _ => panic!("bad test stream {line}"),
        }
    }
    assert!(child.wait().unwrap().success());
    assert_eq!(count, 249593);
    println!("{count} TLC markets matched Rust ({queries} fixing requests)");
}

#[test]
#[ignore = "requires python3"]
fn commission_holidays() {
    use euets_fixing::{Application, ClosedWeek, WorkingDays};
    let output = Command::new("python3")
        .args(["-B", "tests/holidays.py"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut calendar = WorkingDays::new(&[]).unwrap();
    let mut count = 0;
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let fields = line.split_whitespace().collect::<Vec<_>>();
        let got = match fields.as_slice() {
            ["calendar", holidays @ ..] => {
                calendar = WorkingDays::new(holidays).unwrap();
                continue;
            }
            ["publication", period, _] => {
                calendar.publication_day(&period.parse().unwrap(), ClosedWeek::Raise)
            }
            ["purchase", day, _] => calendar
                .in_force_week(day, Application::Strict)
                .map(|p| p.label().to_owned()),
            _ => panic!("{line}"),
        };
        match got {
            Ok(value) => assert_eq!(value, fields[2], "{line}"),
            Err(e) => assert_eq!(
                (e.kind, fields[2]),
                (ErrorKind::MissingFixing, "-"),
                "{line}"
            ),
        }
        count += 1;
    }
    assert_eq!(count, 256 * (5 + 21));
}

/// Split a field of a cases table: "-" is the empty list.
fn list(field: &str) -> Vec<&str> {
    if field == "-" {
        vec![]
    } else {
        field.split(',').collect()
    }
}

/// FixingInForce.tla, dumped by FixingInForceCases.cfg and FixingInForceCasesRoll.cfg: every
/// holiday set's publication days and the week in force on every day of the window, under
/// both choices of each OPEN 6 option, against WorkingDays. scripts/check-fixing.sh checks
/// that the tables are what TLC gives.
#[test]
fn replay_in_force() {
    use euets_fixing::{Application, ClosedWeek, WorkingDays};
    let mut count = 0;
    for name in [
        "FixingInForceCases",
        "FixingInForceCasesRoll",
        "FixingInForceCasesAsIf",
    ] {
        let text = std::fs::read_to_string(format!("tests/data/{name}.tsv")).unwrap();
        let mut lines = text.lines().filter(|l| !l.starts_with('#'));
        let mut header = || {
            let line = lines.next().unwrap();
            line.split('\t').map(str::to_owned).collect::<Vec<_>>()
        };
        let options = header();
        let closed = match options[1].as_str() {
            "raise" => ClosedWeek::Raise,
            "roll_forward" => ClosedWeek::RollForward,
            other => panic!("{other}"),
        };
        let reading = match options[2].as_str() {
            "strict" => Application::Strict,
            "until_next" => Application::UntilNext,
            other => panic!("{other}"),
        };
        let weeks = header()[1]
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let days = header()[1]
            .split(',')
            .map(str::to_owned)
            .collect::<Vec<_>>();
        for line in lines {
            let f = line.split('\t').collect::<Vec<_>>();
            let calendar = WorkingDays::new(&list(f[0])).unwrap();
            let calendar = if name.ends_with("AsIf") {
                calendar.as_if_weekly()
            } else {
                calendar
            };
            let want = |field: &str, i: usize| field.split(',').nth(i).unwrap().to_owned();
            let answer = |got: Result<String, euets_fixing::Error>| match got {
                Ok(v) => v,
                Err(e) => {
                    assert_eq!(e.kind, ErrorKind::MissingFixing, "{line}: {e}");
                    "-".to_owned()
                }
            };
            for (i, week) in weeks.iter().enumerate() {
                let got = calendar.publication_day(&week.parse().unwrap(), closed);
                assert_eq!(
                    answer(got),
                    want(f[1], i),
                    "{name} publication {week}: {line}"
                );
            }
            for (i, day) in days.iter().enumerate() {
                let got = calendar
                    .in_force_week(day, reading)
                    .map(|p| p.label().to_owned());
                assert_eq!(answer(got), want(f[2], i), "{name} purchase {day}: {line}");
                if reading == Application::Strict {
                    let dates = calendar.sale_dates(day).map(|x| {
                        format!(
                            "{}/{}/{}",
                            x.published_on,
                            x.on_sale_from.as_deref().unwrap_or("-"),
                            x.on_sale_until.as_deref().unwrap_or("-")
                        )
                    });
                    assert_eq!(answer(dates), want(f[3], i), "{name} dates {day}: {line}");
                }
            }
            count += 1;
        }
    }
    assert_eq!(count, 2 * 256 + 64);
    println!("{count} TLC holiday sets matched Rust (publication and price in force)");
}

/// FixingLastWeek.tla, dumped by FixingLastWeek.cfg: for every holiday set, the days on
/// which last_week_of_quarter is true, against the Rust on every day of the timeline.
#[test]
fn replay_last_week() {
    let text = std::fs::read_to_string("tests/data/FixingLastWeek.tsv").unwrap();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let span = lines.next().unwrap().split('\t').collect::<Vec<_>>();
    assert_eq!(span[0], "days");
    let mut days = vec![span[1].to_owned()];
    let mut date = span[1].to_owned();
    while date != span[2] {
        date = next_day(&date);
        days.push(date.clone());
    }
    let mut count = 0;
    for line in lines {
        let f = line.split('\t').collect::<Vec<_>>();
        let holidays = list(f[0]);
        let flagged = list(f[1]);
        for day in &days {
            let got = euets_fixing::last_week_of_quarter(day, &holidays).unwrap();
            assert_eq!(got, flagged.contains(&day.as_str()), "{day}: {line}");
        }
        count += 1;
    }
    assert_eq!((count, days.len()), (1024, 111));
    println!("{count} TLC holiday sets matched Rust (last week of the quarter)");
}

mod support;
use support::next_day;

#[test]
fn replay_payment_timing() {
    let mut count = 0;
    for line in include_str!("data/FixingTiming.tsv")
        .lines()
        .filter(|s| !s.starts_with('#'))
    {
        let mut fields = line.split('\t');
        let calendar = euets_fixing::WorkingDays::new(&list(fields.next().unwrap())).unwrap();
        for day in 15..=31 {
            let d = format!("2027-03-{day}");
            let mut answers = fields.next().unwrap().split(',');
            let change = match calendar.sale_dates(&d) {
                Ok(dates) => dates.next_change,
                Err(e) => {
                    assert_eq!(e.kind, ErrorKind::MissingFixing);
                    "-".into()
                }
            };
            assert_eq!(change, answers.next().unwrap(), "{d}: {line}");
            for n in 0..=2 {
                let fill = calendar.working_day(&d, n).unwrap();
                assert_eq!(fill, answers.next().unwrap(), "{d} + {n}");
                assert_eq!(
                    calendar.order_valid(&d, &fill).unwrap(),
                    answers.next().unwrap() == "1",
                    "{d} to {fill}"
                );
                assert_eq!(
                    calendar.placement(&d, n).unwrap().as_deref().unwrap_or("-"),
                    answers.next().unwrap(),
                    "{d} + {n} placed"
                );
                assert_eq!(
                    calendar.last_week_with_lag(&d, n).unwrap(),
                    answers.next().unwrap() == "1",
                    "{d} + {n}"
                );
                count += 1;
            }
            assert!(answers.next().is_none());
        }
        assert!(fields.next().is_none());
    }
    assert_eq!(count, 128 * 17 * 3);
}
