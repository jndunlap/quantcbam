//! Hand-calculated cases for the dates, quantities and cutoffs callers rely on.
use euets_fixing::{holding_split, repurchase_cap, Import};

fn row(date: &str, mass_kg: u64, certificates: u64) -> Import<'_> {
    Import {
        date,
        mass_kg,
        certificates,
    }
}

#[test]
fn cap_uses_only_imports_through_the_request_day() {
    // Unsorted rows. 4 import certificates permit 2, then 7 permit 4. One was sold.
    let rows = [
        row("2028-12-31", 1, 30),
        row("2028-09-30", 60_000, 4),
        row("2028-10-31", 1, 3),
    ];
    for (day, cap) in [
        ("2028-10-30", 1),
        ("2028-10-31", 3),
        ("2028-11-01", 3),
        ("2029-01-01", 17),
    ] {
        assert_eq!(
            repurchase_cap(&rows, 2028, 18, 1, day).unwrap(),
            cap,
            "{day}"
        );
    }
    assert_eq!(repurchase_cap(&rows, 2028, 18, 0, "2028-09-29").unwrap(), 0);
}

#[test]
fn split_preserves_the_final_surrender_in_the_purchase_vintage() {
    let rows = [
        row("2027-02-01", 60_000, 10),
        row("2028-09-30", 60_000, 4),
        row("2028-12-31", 1, 30),
    ];
    for bought in ["2028-09-29", "2028-09-30"] {
        let h = holding_split(&rows, 2027, 18, bought, None).unwrap();
        assert_eq!((h.surrendered, h.refundable, h.at_risk), (10, 2, 6));
        assert_eq!(h.surrender_by, "2028-09-30");
        assert_eq!(h.sell_back_by, "2028-10-31");
        assert_eq!(h.at_risk_until, "2030-09-30");
        assert_eq!(h.cancelled_on, "2030-11-01");
        assert_eq!(
            h,
            holding_split(&rows[..2], 2027, 18, bought, None).unwrap()
        );
    }
    assert!(holding_split(&rows, 2027, 18, "2028-10-01", None).is_err());
}

#[test]
fn all_split_dates_fit_the_public_calendar() {
    let h = holding_split(&[], 9997, 1, "9997-01-01", None).unwrap();
    assert_eq!(h.cancelled_on, "9999-11-01");
    assert!(holding_split(&[], 9997, 1, "9998-01-01", None).is_err());
}

#[test]
fn quote_dates_and_the_opening_of_sales() {
    use euets_fixing::{ErrorKind, SaleDates, WorkingDays};
    let calendar = WorkingDays::new(&[]).unwrap();
    // W02 expires on 25 January. W03 covers 26 January to 1 February,
    // but only its last day is a sale day. W04 starts on Tuesday.
    let expired = calendar.sale_dates("2027-01-25").unwrap();
    assert_eq!(expired.published_on, "2027-01-18");
    assert_eq!((expired.on_sale_from, expired.on_sale_until), (None, None));
    let dates = |p: &str, f: &str, l: &str| SaleDates {
        published_on: p.into(),
        on_sale_from: Some(f.into()),
        on_sale_until: Some(l.into()),
        next_change: match l {
            "2027-02-01" => "2027-02-02",
            "2027-02-08" => "2027-02-09",
            "2027-02-15" | "2027-02-14" => "2027-02-16",
            "2027-02-16" => "2027-02-17",
            _ => unreachable!(),
        }
        .into(),
    };
    for d in ["2027-01-26", "2027-01-31", "2027-02-01"] {
        assert_eq!(
            calendar.sale_dates(d).unwrap(),
            dates("2027-01-25", "2027-02-01", "2027-02-01")
        );
    }
    for d in ["2027-02-02", "2027-02-07", "2027-02-08"] {
        assert_eq!(
            calendar.sale_dates(d).unwrap(),
            dates("2027-02-01", "2027-02-02", "2027-02-08")
        );
    }
    assert_eq!(
        calendar.sale_dates("2027-02-09").unwrap(),
        dates("2027-02-08", "2027-02-09", "2027-02-15")
    );
    // A Monday closure delays release. Wednesday is a gap. The next
    // Monday is closed too, so the new price ends on Tuesday.
    let c = WorkingDays::new(&["2027-02-08", "2027-02-10", "2027-02-15"]).unwrap();
    assert_eq!(
        c.sale_dates("2027-02-09").unwrap().on_sale_until.as_deref(),
        Some("2027-02-09")
    );
    assert_eq!(
        c.sale_dates("2027-02-10").unwrap_err().kind,
        ErrorKind::MissingFixing
    );
    assert_eq!(
        c.sale_dates("2027-02-11").unwrap(),
        dates("2027-02-09", "2027-02-11", "2027-02-16")
    );
    // OPEN 6: without a working day, stop on Sunday.
    let c = WorkingDays::new(&[
        "2027-02-08",
        "2027-02-09",
        "2027-02-10",
        "2027-02-11",
        "2027-02-12",
    ])
    .unwrap();
    assert_eq!(
        c.sale_dates("2027-02-14").unwrap(),
        dates("2027-02-01", "2027-02-02", "2027-02-14")
    );
    assert_eq!(
        c.sale_dates("2027-02-15").unwrap_err().kind,
        ErrorKind::MissingFixing
    );
}

#[test]
fn calendar_only_clearing_and_weekly_cutoffs() {
    use euets_fixing::WorkingDays;
    let calendar = WorkingDays::new(&["2027-03-16"]).unwrap();
    // Tuesday is closed after Monday publication. The old quote expired
    // Monday, so neither Tuesday nor Wednesday can fill Friday's order.
    assert_eq!(
        calendar.sale_dates("2027-03-12").unwrap().next_change,
        "2027-03-17"
    );
    assert_eq!(calendar.working_day("2027-03-12", 2).unwrap(), "2027-03-17");
    assert_eq!(calendar.working_day("2027-03-16", 0).unwrap(), "2027-03-16");
    assert!(calendar.order_valid("2027-03-12", "2027-03-15").unwrap());
    for d in ["2027-03-16", "2027-03-17", "2027-03-18"] {
        assert!(!calendar.order_valid("2027-03-12", d).unwrap());
    }
    assert!(!calendar.order_valid("2027-03-16", "2027-03-16").unwrap());
    assert!(!calendar.order_valid("2027-01-31", "2027-02-01").unwrap());
    assert!(calendar.order_valid("2027-02-01", "2027-02-01").unwrap());
    assert!(calendar.order_valid("2027-03-18", "2027-03-17").is_err());
    assert!(calendar.working_day("9999-12-31", 1).is_err());
    assert!(calendar.working_day("2027-01-01", u32::MAX).is_err());
    // With a two-day lag, Monday 29th's order paid Wednesday 31st would cross Tuesday's
    // new quote (Art. 13(1)), so it waits for Tuesday and clears 1 April: too late.
    // Monday 22nd's order, held to Tuesday 23rd, is.
    // Tuesday 30th misses too, moving Tuesday's decision to the previous week.
    for (day, last, placed) in [
        (22, true, Some("2027-03-23")),
        (23, true, Some("2027-03-23")),
        (29, false, Some("2027-03-30")),
        (30, false, Some("2027-03-30")),
        (31, false, Some("2027-03-31")),
    ] {
        let d = format!("2027-03-{day}");
        assert_eq!(calendar.last_week_with_lag(&d, 2).unwrap(), last, "{d}");
        assert_eq!(calendar.placement(&d, 2).unwrap().as_deref(), placed, "{d}");
    }
    assert_eq!(
        calendar
            .decision_dates("2027-03-22", 2)
            .unwrap()
            .1
            .as_deref(),
        Some("2027-03-22")
    );
    // A lag that can never clear leaves no placement and no last week.
    assert!(!calendar.last_week_with_lag("2027-03-23", u32::MAX).unwrap());
    assert_eq!(calendar.placement("2027-03-23", u32::MAX).unwrap(), None);
}

#[test]
fn replay_uses_whole_completed_weeks_without_the_live_cutoffs() {
    use euets_fixing::{Application, Auction, ErrorKind, Market, Status, WorkingDays};
    let calendar = WorkingDays::new(&[]).unwrap().as_if_weekly();
    let rows = [
        Auction {
            date: "2013-01-08",
            clearing_price: "10.01",
            volume: "2",
            ..Default::default()
        },
        Auction {
            date: "2013-01-10",
            clearing_price: "10.02",
            volume: "2",
            ..Default::default()
        },
        Auction {
            date: "2013-01-16",
            clearing_price: "99",
            volume: "1",
            ..Default::default()
        },
    ];
    let replay = |day| {
        let market = Market::new(day, &rows, &[], true).unwrap();
        calendar.price_in_force(&market, Application::Strict, Default::default())
    };
    // The first week is published Monday 14th, effective Tuesday 15th.
    // Later prices cannot seed the history or affect this week's rounding.
    for d in ["2013-01-10", "2013-01-14"] {
        assert_eq!(replay(d).unwrap_err().kind, ErrorKind::MissingFixing);
    }
    for d in ["2013-01-15", "2013-01-16", "2013-01-21"] {
        assert_eq!(replay(d).unwrap().computed, Some(1002));
    }
    assert_eq!(replay("2013-01-22").unwrap().computed, Some(9900));
    assert!(calendar.order_valid("2013-01-15", "2013-01-21").unwrap());
    assert!(!calendar.order_valid("2013-01-15", "2013-01-22").unwrap());
    let days = ["2013-01-08", "2013-01-16"];
    assert_eq!(
        calendar
            .missing_week(&days, &days, "2013-01-29", None)
            .unwrap()
            .unwrap()
            .label(),
        "2013-W04"
    );
    assert_eq!(replay("2013-01-29").unwrap().status, Status::Carried);
    let december = ["2013-12-18"];
    assert!(calendar
        .missing_week(&december, &december, "2014-01-07", None)
        .unwrap()
        .is_none());
}

#[test]
fn signed_offsets_and_last_decisions() {
    let cal = euets_fixing::WorkingDays::new(&["2027-03-29"]).unwrap();
    assert_eq!(cal.offset("2027-03-30", -1).unwrap(), "2027-03-26");
    assert_eq!(cal.offset("2027-03-26", 1).unwrap(), "2027-03-30");
    assert_eq!(cal.offset("2027-03-28", 0).unwrap(), "2027-03-28");
    assert!(cal.offset("1000-01-01", -1).is_err());
    assert!(cal.offset("2027-03-28", i64::MIN).is_err());
    assert_eq!(
        cal.last_fill("2027-03-26").unwrap().as_deref(),
        Some("2027-03-30")
    );
    assert_eq!(
        cal.decision_dates("2027-03-24", 0).unwrap().1.as_deref(),
        Some("2027-03-31")
    );
    assert_eq!(
        cal.decision_dates("2027-03-24", 1).unwrap().1.as_deref(),
        Some("2027-03-24")
    );
}
