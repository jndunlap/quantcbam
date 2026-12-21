//! Reproduce the 2,929 Versions.tla states independently of the interval index.
use cbam_engine::{
    account::Action,
    history::{Event, History, Version},
};
fn row(account: u64, record: u64, known_on: i32, event: Event) -> Version {
    Version {
        account,
        record,
        date: known_on,
        known_on,
        event,
    }
}
#[test]
fn all_version_states() {
    fn visit(log: &mut Vec<Version>) -> usize {
        let indexed = History::new(log.iter().copied()).unwrap();
        for account in 1..=2 {
            for day in 20270101..=20270102 {
                let selected = indexed.visible(account, day).collect::<Vec<_>>();
                for key in 1..=2 {
                    let want = log
                        .iter()
                        .filter(|v| v.account == account && v.record == key && v.known_on <= day)
                        .max_by_key(|v| v.known_on)
                        .filter(|v| v.event != Event::Withdraw);
                    assert_eq!(selected.iter().copied().find(|v| v.record == key), want);
                }
            }
        }
        let mut count = 1;
        if log.len() < 3 {
            for a in 1..=2 {
                for key in 1..=2 {
                    for d in 20270101..=20270102 {
                        if log
                            .iter()
                            .any(|v| v.account == a && v.record == key && v.known_on == d)
                        {
                            continue;
                        }
                        for event in [Event::Actual(Action::Authorise), Event::Withdraw] {
                            log.push(row(a, key, d, event));
                            count += visit(log);
                            log.pop();
                        }
                    }
                }
            }
        }
        count
    }
    assert_eq!(visit(&mut vec![]), 2929);
}
#[test]
fn registered_empty_account_has_the_same_prefix_as_future_events() {
    let empty = History::default().with_account(1);
    let future = History::new([row(1, 1, 20270501, Event::Actual(Action::Authorise))])
        .unwrap()
        .with_account(1);
    for day in [20260101, 20261031, 20270430] {
        assert_eq!(
            empty.statement(1, day).unwrap(),
            future.statement(1, day).unwrap()
        );
    }
    assert!(future.statement(1, 20270501).unwrap().authorised);
    assert!(empty.statement(2, 20270430).is_err());
    assert!(empty.statement(1, 20251231).is_err());
}

#[test]
fn replay_matches_explicit_machine_steps() {
    use cbam_engine::account::{Account, Settings};
    let a = |day, event| row(1, 0, day, Event::Actual(event));
    let rows = [
        a(20260101, Action::Authorise),
        a(
            20260301,
            Action::Import {
                mass_kg: 60000,
                emissions: 10,
            },
        ),
        a(
            20270201,
            Action::Buy {
                key: 2,
                n: 12,
                for_2026: true,
            },
        ),
        a(20270301, Action::Declare { verified: 10 }),
        a(
            20270930,
            Action::Surrender {
                year: 2026,
                bought: 2026,
                key: 2,
                n: 10,
            },
        ),
        a(
            20271031,
            Action::Repurchase {
                bought: 2026,
                key: 2,
                n: 1,
            },
        ),
    ];
    let h = History::new(rows).unwrap();
    let mut direct = Account::new();
    let settings = Settings::default();
    for (i, r) in rows.iter().enumerate() {
        let advances = [0, 0, 5, 0, 2, 1][i];
        for _ in 0..advances {
            direct = direct.step(&settings, Action::Advance).unwrap();
        }
        if let Event::Actual(action) = r.event {
            direct = direct.step(&settings, action).unwrap();
        }
        assert_eq!(direct, h.statement(1, r.date).unwrap());
    }
    assert_eq!(
        h.statement(1, 20271101).unwrap(),
        direct.step(&settings, Action::Advance).unwrap()
    );
    assert_eq!(h.statement(1, 20271101).unwrap().total_held(), 0);
    let mut wrong = rows;
    wrong[2].date = 20270131;
    assert!(History::new(wrong).unwrap().statement(1, 20270201).is_err());
    assert!(History::new([row(1, 1, 20270101, Event::Withdraw); 2]).is_err());
}

#[test]
fn checkpoints_survive_replacements_withdrawals_and_failed_queries() {
    let purchase = |n| {
        Event::Actual(Action::Buy {
            key: 1,
            n,
            for_2026: false,
        })
    };
    let h = History::new([
        row(1, 0, 20260101, Event::Actual(Action::Authorise)),
        row(
            1,
            0,
            20270101,
            Event::Actual(Action::Import {
                mass_kg: 60000,
                emissions: 41,
            }),
        ),
        row(1, 1, 20270201, purchase(2)),
        row(
            1,
            2,
            20270201,
            Event::Actual(Action::Buy {
                key: 2,
                n: 50,
                for_2026: true,
            }),
        ),
        Version {
            date: 20270201,
            ..row(1, 1, 20270301, purchase(6))
        },
        Version {
            date: 20270202,
            ..row(1, 3, 20270315, purchase(0))
        },
        row(1, 3, 20270401, Event::Withdraw),
        row(1, 1, 20270501, Event::Withdraw),
        Version {
            date: 20270503,
            ..row(1, 4, 20270502, purchase(45))
        },
    ])
    .unwrap();
    let mut cursor = h.clone().into_replay(1).unwrap();
    for (d, cap) in [
        (20270201, 2),
        (20270301, 6),
        (20270315, 0),
        (20270401, 6),
        (20270501, 0),
        (20270502, 0),
        (20270503, 21),
        (20271031, 21),
        (20271101, 21),
        (20291031, 21),
        (20291101, 0),
        (20270301, 6),
        (20270301, 6),
        (20270201, 2),
        (20270501, 0),
    ] {
        let reference = h.statement(1, d);
        let result = cursor.statement(d);
        assert_eq!(
            result.as_ref().map(|x| x.account()),
            reference.as_ref(),
            "{d}"
        );
        if d == 20270315 {
            assert!(result.is_err());
            continue;
        }
        let s = result.unwrap();
        assert_eq!(s.remaining_cap(2027), cap, "{d}");
        assert_eq!(s.remaining_cap(2026), if d < 20271101 { 50 } else { 0 });
    }
}
