//! `surrender_due` and `repurchase_cap` in euets-fixing, the functions the Python package
//! exposes, against the account machine whose rules the TLA+ model checks (D1, D2, D4).
//! Imports, purchases and a declaration are applied to an `Account` period by period, and at
//! every period both are asked the same question.

use cbam_engine::account::{Account, Action, Settings};
use cbam_engine::history::{Event, History, Version};
use cbam_engine::Period;
use euets_fixing::{
    holding_split, repurchase_cap, split_lots, surrender_due, Import, Lot, LotChoice,
};

fn day(year: u32, period: Period) -> String {
    let md = match period {
        Period::Q1 => "02-15",
        Period::Q2 => "05-15",
        Period::Q3 => "08-15",
        Period::Q4a => "10-15",
        Period::Q4b => "12-15",
    };
    format!("{year}-{md}")
}

fn step(a: &Account, action: Action) -> Account {
    a.step(&Settings::default(), action)
        .unwrap_or_else(|e| panic!("{action:?} refused in {} {:?}: {e:?}", a.year, a.period))
}

#[test]
fn surrender_due_and_repurchase_cap_agree_with_the_account_machine() {
    let x = Settings::default();
    let periods = [Period::Q1, Period::Q3, Period::Q4b];
    // 20,000 + 30,000 is exactly the threshold, which is not liable; 30,000 + 30,000 is.
    let masses = [0u64, 20_000, 30_000];
    let mut cases = 0;
    for year in [2027u32, 2028] {
        for pattern in 0..27usize {
            let mass_of = |k: usize| masses[pattern / 3usize.pow(k as u32) % 3];
            for holding in [1u64, 3] {
                for bought in [0u64, 2, 5] {
                    for declared in [None, Some(0), Some(4u64)] {
                        let mut a = step(&Account::new(), Action::Authorise);
                        let mut booked: Vec<(String, u64, u64)> = Vec::new();
                        let actual = |date, a| Version {
                            account: 1,
                            record: 0,
                            date,
                            known_on: date,
                            event: Event::Actual(a),
                        };
                        let date = |p| day(year, p).replace('-', "").parse::<i32>().unwrap();
                        let mut rows = vec![actual(20260101, Action::Authorise)];
                        if bought > 0 {
                            rows.push(actual(
                                date(Period::Q1),
                                Action::Buy {
                                    for_2026: false,
                                    key: 1,
                                    n: bought,
                                },
                            ));
                        }
                        for (k, p) in periods.iter().enumerate() {
                            if mass_of(k) > 0 {
                                rows.push(actual(
                                    date(*p),
                                    Action::Import {
                                        mass_kg: mass_of(k),
                                        emissions: holding,
                                    },
                                ));
                            }
                        }
                        let mut cursor = History::new(rows).unwrap().into_replay(1).unwrap();
                        while a.year < year {
                            a = step(&a, Action::Advance);
                        }
                        // Through the import year and the next one up to its deadline.
                        loop {
                            if a.year == year {
                                if let Some(k) = periods.iter().position(|p| *p == a.period) {
                                    let mass = mass_of(k);
                                    if mass > 0 {
                                        a = step(
                                            &a,
                                            Action::ImportBases {
                                                mass_kg: mass,
                                                emissions: holding,
                                                holding,
                                                assessment: holding,
                                            },
                                        );
                                        booked.push((day(a.year, a.period), mass, holding));
                                    }
                                }
                                if a.period == Period::Q1 && bought > 0 {
                                    a = step(
                                        &a,
                                        Action::Buy {
                                            for_2026: false,
                                            key: 1,
                                            n: bought,
                                        },
                                    );
                                }
                            }
                            let declares_now = a.year == year + 1 && a.period == Period::Q1;
                            if let (true, Some(v), true) = (declares_now, declared, a.liable(year))
                            {
                                a = step(&a, Action::Declare { verified: v });
                            }
                            let imports: Vec<Import<'_>> = booked
                                .iter()
                                .map(|(d, m, h)| Import {
                                    date: d,
                                    mass_kg: *m,
                                    certificates: *h,
                                })
                                .collect();
                            let as_of = day(a.year, a.period);
                            let given = if a.of(year).declared { declared } else { None };
                            let due = surrender_due(&imports, year as i32, given).unwrap();
                            let what = format!("{year} pattern {pattern} holding {holding} bought {bought} declared {declared:?} on {as_of}");
                            assert_eq!(due.liable, a.liable(year), "liable: {what}");
                            assert_eq!(due.certificates, a.due(year), "due: {what}");
                            assert_eq!(
                                due.deadline,
                                format!("{}-09-30", year + 1),
                                "deadline: {what}"
                            );
                            let cap =
                                repurchase_cap(&imports, year as i32, bought, 0, &as_of).unwrap();
                            assert_eq!(cap, a.repurchase_cap(&x, year).min(bought), "cap: {what}");
                            let snapshot = cursor
                                .statement(as_of.replace('-', "").parse().unwrap())
                                .unwrap();
                            assert_eq!(snapshot.remaining_cap(year), cap, "statement: {what}");
                            cases += 1;
                            if a.year == year + 1 && a.period == Period::Q3 {
                                break;
                            }
                            a = step(&a, Action::Advance);
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 7_776);
}

#[test]
fn repurchase_cap_less_what_was_sold_back() {
    let imports = [Import {
        date: "2027-03-01",
        mass_kg: 60_000,
        certificates: 9,
    }];
    // Liable: half of 9, rounded up, is 5; 2 already sold back leaves 3; never more than held.
    assert_eq!(
        repurchase_cap(&imports, 2027, 10, 2, "2028-10-15").unwrap(),
        3
    );
    assert_eq!(
        repurchase_cap(&imports, 2027, 4, 2, "2028-10-15").unwrap(),
        2
    );
    assert!(repurchase_cap(&imports, 2027, 1, 2, "2028-10-15").is_err());
    assert!(repurchase_cap(&imports, 2026, 1, 0, "2027-10-15").is_err());
}

/// account.md D4 and section 10: a year first liable in the fourth quarter has no holding
/// check that year (R7 grace, Art. 22(2a)), so nothing was obliged under Art. 22(2) and its
/// cap is zero (S5e lateCrossing), in the account machine as in `repurchase_cap`. A year
/// crossed in the third quarter keeps the year-end requirement.
#[test]
fn a_fourth_quarter_crosser_has_a_cap_of_zero() {
    let x = Settings::default();
    let mut a = step(&Account::new(), Action::Authorise);
    while a.year < 2027 {
        a = step(&a, Action::Advance);
    }
    let base = |mass_kg, holding| Action::ImportBases {
        mass_kg,
        emissions: holding,
        holding,
        assessment: holding,
    };
    a = step(&a, base(40_000, 6));
    while a.period != Period::Q4b {
        a = step(&a, Action::Advance);
    }
    a = step(&a, base(20_000, 4));
    a = step(&a, Action::Advance);
    assert!(
        !a.of(2027).holding_breach,
        "no check in the quarter of crossing"
    );
    assert!(a.of(2027).late_crossing);
    let imports = [
        Import {
            date: "2027-02-01",
            mass_kg: 40_000,
            certificates: 6,
        },
        Import {
            date: "2027-11-02",
            mass_kg: 20_000,
            certificates: 4,
        },
    ];
    let ends = ["2027-03-31", "2027-06-30", "2027-09-30", "2027-12-31"];
    for end in ends {
        assert_eq!(
            euets_fixing::required_holding(&imports, end).unwrap(),
            0,
            "{end}"
        );
    }
    assert_eq!(a.repurchase_cap(&x, 2027), 0);
    assert_eq!(
        repurchase_cap(&imports, 2027, 10, 0, "2028-10-15").unwrap(),
        0
    );
    // The same imports, the second on 30 September: crossed in Q3, checked in December.
    let earlier = [
        imports[0],
        Import {
            date: "2027-09-30",
            ..imports[1]
        },
    ];
    assert_eq!(
        euets_fixing::required_holding(&earlier, "2027-12-31").unwrap(),
        5
    );
    assert_eq!(
        repurchase_cap(&earlier, 2027, 10, 0, "2028-10-15").unwrap(),
        5
    );
}

/// account.md section 11 against the machine, over whole lifecycles: a lot is bought, the
/// year is declared, `holding_split`'s surrendered part is surrendered by the deadline, its
/// refundable part is sold back in October, and the machine is advanced past the
/// cancellation date. The machine must accept exactly those quantities (one more of either
/// is refused when the lot holds it) and cancel exactly the part at risk, on the day the
/// split names.
#[test]
fn holding_split_is_what_the_account_machine_lets_happen_to_a_lot() {
    let periods = [Period::Q1, Period::Q4b];
    let masses = [0u64, 30_000, 60_000];
    let mut cases = 0;
    for pattern in 0..9usize {
        // The import year's mass in Q1 and in December: none, below, at and above the
        // threshold, and a crossing in the fourth quarter.
        let mass_2027 = |k: usize| masses[pattern / 3usize.pow(k as u32) % 3];
        for mass_2028 in [0u64, 60_000] {
            for base in [3u64, 10] {
                for bought_in in [2027u32, 2028] {
                    for n in [0u64, 2, 5, 9, 14] {
                        for declared in [None, Some(4u64)] {
                            lifecycle(
                                &mass_2027, &periods, mass_2028, base, bought_in, n, declared,
                            );
                            cases += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 9 * 2 * 2 * 2 * 5 * 2);
}

fn base_2027(booked: &[(String, u64, u64)]) -> u64 {
    booked
        .iter()
        .filter(|(d, _, _)| d.starts_with("2027"))
        .map(|(_, _, h)| h)
        .sum()
}

fn lifecycle(
    mass_2027: &dyn Fn(usize) -> u64,
    periods: &[Period],
    mass_2028: u64,
    base: u64,
    bought_in: u32,
    n: u64,
    declared: Option<u64>,
) {
    let x = Settings::default();
    let what = format!("2027 {:?}, 2028 {mass_2028}, base {base}, {n} bought in {bought_in}, declared {declared:?}",
        [mass_2027(0), mass_2027(1)]);
    let mut a = step(&Account::new(), Action::Authorise);
    while a.year < 2027 {
        a = step(&a, Action::Advance);
    }
    let mut booked: Vec<(String, u64, u64)> = Vec::new();
    let mut import = |a: &Account, mass: u64| -> Account {
        booked.push((day(a.year, a.period), mass, base));
        step(
            a,
            Action::ImportBases {
                mass_kg: mass,
                emissions: base,
                holding: base,
                assessment: base,
            },
        )
    };
    let buy = |a: &Account| {
        step(
            a,
            Action::Buy {
                for_2026: false,
                key: 1,
                n,
            },
        )
    };
    // The import year, and the purchase in the first quarter of the year it is made.
    loop {
        if a.year == 2027 {
            if let Some(k) = periods.iter().position(|p| *p == a.period) {
                if mass_2027(k) > 0 {
                    a = import(&a, mass_2027(k));
                }
            }
        }
        if a.year == 2028 && a.period == Period::Q1 && mass_2028 > 0 {
            a = import(&a, mass_2028);
        }
        if a.year == bought_in && a.period == Period::Q1 && n > 0 {
            a = buy(&a);
        }
        if a.year == 2028 && a.period == Period::Q1 {
            // R5: the machine surrenders only for a declared year. Without a declaration,
            // holding_split estimates what is due from the import certificates: declare that.
            if a.liable(2027) {
                let verified = declared.unwrap_or(base_2027(&booked));
                a = step(&a, Action::Declare { verified });
            }
            break;
        }
        a = step(&a, Action::Advance);
    }
    // By the request date the account contains only imports through October.
    // A complete history also includes December, which cannot change that refund.
    booked.push(("2028-12-01".into(), 1, 30));
    let imports: Vec<Import<'_>> = booked
        .iter()
        .map(|(d, m, h)| Import {
            date: d,
            mass_kg: *m,
            certificates: *h,
        })
        .collect();
    let bought = format!("{bought_in}-02-15");
    let h = holding_split(
        &imports,
        2027,
        n,
        &bought,
        declared.filter(|_| a.liable(2027)),
    )
    .unwrap();
    assert_eq!(h.surrendered + h.refundable + h.at_risk, n, "{what}");
    let lot = (bought_in, 1u64);
    // H1: surrendered in the third quarter, before the deadline of 30 September 2028.
    while a.period != Period::Q3 {
        a = step(&a, Action::Advance);
    }
    let surrender = |k| Action::Surrender {
        year: 2027,
        bought: bought_in,
        key: 1,
        n: k,
    };
    if h.surrendered > 0 {
        a = a
            .step(&x, surrender(h.surrendered))
            .unwrap_or_else(|e| panic!("{what}: H1 {e:?}"));
    }
    if h.surrendered < n {
        assert!(
            a.step(&x, surrender(1)).is_err(),
            "{what}: more than H1 surrendered"
        );
    }
    assert_eq!(h.surrender_by, "2028-09-30");
    // H2: sold back in October, by 31 October 2028.
    a = step(&a, Action::Advance);
    assert_eq!(a.period, Period::Q4a);
    let sell = |k| Action::Repurchase {
        bought: bought_in,
        key: 1,
        n: k,
    };
    if h.refundable > 0 {
        a = a
            .step(&x, sell(h.refundable))
            .unwrap_or_else(|e| panic!("{what}: H2 {e:?}"));
    }
    if h.at_risk > 0 {
        assert!(
            a.step(&x, sell(1)).is_err(),
            "{what}: more than H2 sold back"
        );
    }
    assert_eq!(h.sell_back_by, "2028-10-31");
    // H3: what is left is cancelled on 1 November two years after purchase, and not before.
    assert_eq!(a.lot(lot), h.at_risk, "{what}");
    let cancelled_in = bought_in + 2;
    assert_eq!(h.cancelled_on, format!("{cancelled_in}-11-01"));
    assert_eq!(h.at_risk_until, format!("{cancelled_in}-09-30"));
    a = step(&a, Action::Advance);
    a = step(
        &a,
        Action::Import {
            mass_kg: 1,
            emissions: 30,
        },
    );
    while !(a.year == cancelled_in && a.period == Period::Q4a) {
        // Give the final September a real obligation, then branch the same
        // account: use the remaining lot or leave it to be cancelled in November.
        if h.at_risk > 0 && a.year + 1 == cancelled_in && a.period == Period::Q4b {
            a = step(
                &a,
                Action::Import {
                    mass_kg: 60_000,
                    emissions: h.at_risk,
                },
            );
        }
        if h.at_risk > 0 && a.year == cancelled_in && a.period == Period::Q3 {
            let declared = step(
                &a,
                Action::Declare {
                    verified: h.at_risk,
                },
            );
            let used = step(
                &declared,
                Action::Surrender {
                    year: a.year - 1,
                    bought: bought_in,
                    key: 1,
                    n: h.at_risk,
                },
            );
            assert_eq!(used.lot(lot), 0, "{what}");
            used.check(&x).unwrap();
        }
        a = step(&a, Action::Advance);
    }
    assert_eq!(
        a.lot(lot),
        h.at_risk,
        "{what}: still held in October {cancelled_in}"
    );
    a = step(&a, Action::Advance);
    assert_eq!(a.lot(lot), 0, "{what}");
    assert_eq!(a.of(bought_in).cancelled, h.at_risk, "{what}");
}

/// `split_lots` against the machine: three lots for 2027 (two bought in 2027 at different
/// prices, one in 2028), split under each choice. The machine must accept each lot's
/// surrendered and refundable parts, refuse one more sell-back from a purchase year whose
/// cap the split used up, and cancel exactly each lot's part at risk.
#[test]
fn split_lots_is_what_the_account_machine_lets_happen_to_several_lots() {
    let mut cases = 0;
    for mass_2027 in [30_000u64, 60_000] {
        for mass_2028 in [0u64, 60_000] {
            for base in [3u64, 10] {
                for ns in [[0u64, 0, 0], [4, 2, 1], [1, 6, 3], [9, 0, 5], [2, 2, 12]] {
                    for declared in [None, Some(4u64)] {
                        for choice in [LotChoice::Fifo, LotChoice::CheapestSurrendered] {
                            lots_lifecycle(mass_2027, mass_2028, base, ns, declared, choice);
                            cases += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(cases, 2 * 2 * 2 * 5 * 2 * 2);
}

fn lots_lifecycle(
    mass_2027: u64,
    mass_2028: u64,
    base: u64,
    ns: [u64; 3],
    declared: Option<u64>,
    choice: LotChoice,
) {
    let x = Settings::default();
    let what = format!("2027 {mass_2027}, 2028 {mass_2028}, base {base}, lots {ns:?}, declared {declared:?}, {choice:?}");
    // (purchase year, price key, price): key 2 is the cheaper 2027 lot.
    let lots = [(2027u32, 1u64, 80u64), (2027, 2, 70), (2028, 1, 75)];
    let mut a = step(&Account::new(), Action::Authorise);
    while a.year < 2027 {
        a = step(&a, Action::Advance);
    }
    let mut booked: Vec<(String, u64, u64)> = Vec::new();
    let imports_bases = |mass: u64| Action::ImportBases {
        mass_kg: mass,
        emissions: base,
        holding: base,
        assessment: base,
    };
    loop {
        if a.period == Period::Q1 {
            let mass = if a.year == 2027 { mass_2027 } else { mass_2028 };
            if mass > 0 {
                booked.push((day(a.year, a.period), mass, base));
                a = step(&a, imports_bases(mass));
            }
            for (k, &(y, key, _)) in lots.iter().enumerate() {
                if y == a.year && ns[k] > 0 {
                    a = step(
                        &a,
                        Action::Buy {
                            for_2026: false,
                            key,
                            n: ns[k],
                        },
                    );
                }
            }
        }
        if a.year == 2028 && a.period == Period::Q1 {
            if a.liable(2027) {
                let verified = declared.unwrap_or(base_2027(&booked));
                a = step(&a, Action::Declare { verified });
            }
            break;
        }
        a = step(&a, Action::Advance);
    }
    booked.push(("2028-12-01".into(), 1, 30));
    let imports: Vec<Import<'_>> = booked
        .iter()
        .map(|(d, m, h)| Import {
            date: d,
            mass_kg: *m,
            certificates: *h,
        })
        .collect();
    let days: Vec<String> = lots.iter().map(|(y, _, _)| format!("{y}-02-15")).collect();
    let given: Vec<Lot<'_>> = lots
        .iter()
        .zip(&days)
        .zip(ns)
        .map(|((&(_, _, price), d), n)| Lot {
            bought: d,
            quantity: n,
            price: Some(price),
        })
        .collect();
    let split = split_lots(
        &imports,
        2027,
        &given,
        declared.filter(|_| a.liable(2027)),
        choice,
    )
    .unwrap();
    for (k, h) in split.iter().enumerate() {
        assert_eq!(h.surrendered + h.refundable + h.at_risk, ns[k], "{what}");
    }
    // Surrender in the third quarter, sell back in October, lot by lot.
    while a.period != Period::Q3 {
        a = step(&a, Action::Advance);
    }
    for (k, h) in split.iter().enumerate() {
        let (bought, key, _) = lots[k];
        if h.surrendered > 0 {
            a = a
                .step(
                    &x,
                    Action::Surrender {
                        year: 2027,
                        bought,
                        key,
                        n: h.surrendered,
                    },
                )
                .unwrap_or_else(|e| panic!("{what}: lot {k} surrender {e:?}"));
        }
    }
    a = step(&a, Action::Advance);
    assert_eq!(a.period, Period::Q4a);
    for (k, h) in split.iter().enumerate() {
        let (bought, key, _) = lots[k];
        if h.refundable > 0 {
            a = a
                .step(
                    &x,
                    Action::Repurchase {
                        bought,
                        key,
                        n: h.refundable,
                    },
                )
                .unwrap_or_else(|e| panic!("{what}: lot {k} sell-back {e:?}"));
        }
    }
    // A purchase year with a lot still at risk has no cap left.
    for (k, h) in split.iter().enumerate() {
        let (bought, key, _) = lots[k];
        if h.at_risk > 0 {
            assert!(
                a.step(&x, Action::Repurchase { bought, key, n: 1 })
                    .is_err(),
                "{what}: lot {k} could sell back more"
            );
        }
        assert_eq!(a.lot((bought, key)), h.at_risk, "{what}: lot {k}");
        assert_eq!(h.cancelled_on, format!("{}-11-01", bought + 2));
    }
    // Each purchase year's lots are cancelled together on 1 November two years later.
    for cancelled_in in [2029u32, 2030] {
        while !(a.year == cancelled_in && a.period == Period::Q4b) {
            a = step(&a, Action::Advance);
        }
        for (k, _) in split.iter().enumerate() {
            let (bought, key, _) = lots[k];
            if bought + 2 == cancelled_in {
                assert_eq!(a.lot((bought, key)), 0, "{what}: lot {k}");
            }
        }
        let at_risk: u64 = split
            .iter()
            .zip(&lots)
            .filter(|(_, l)| l.0 + 2 == cancelled_in)
            .map(|(h, _)| h.at_risk)
            .sum();
        assert_eq!(a.of(cancelled_in - 2).cancelled, at_risk, "{what}");
    }
}
