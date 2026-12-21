//! Hand-calculated cases independent of Python and the differential generator.
use euets_fixing::{capi, Auction, ErrorKind, Market, Period, Published, Rule, Status};

fn sale<'a>(date: &'a str, price: &'a str, volume: &'a str) -> Auction<'a> {
    Auction {
        date,
        clearing_price: price,
        volume,
        ..Default::default()
    }
}

#[test]
fn weight_by_allowances_then_round_once() {
    // EUR 87.5075 exactly. Including the cancelled sale would swamp the answer.
    let rows = [
        sale("2026-03-13", "90.01", "3000"),
        Auction {
            status: "cancelled",
            ..sale("2026-02-01", "1.00", "1e8")
        },
        sale("2026-01-12", "8e1", "1000.0"),
    ];
    let market = Market::new("2026-04-07", &rows, &[], true).unwrap();
    let f = capi::fixing(&market, 0, b"2026-03-31", 0).unwrap();
    assert_eq!(f.rule, Some(Rule::Quarterly));
    assert_eq!(f.period.label(), "2026Q1");
    assert_eq!(f.value, Some(875100));
    assert_eq!(f.evidence.included, [2, 0]);
    assert_eq!(f.evidence.excluded, [1]);
    assert_eq!(f.evidence.weighted_cents, 35_003_000);
    assert_eq!(
        capi::fixing(&market, 1, b"2026Q1", 0).unwrap().value,
        Some(875075)
    );
}

#[test]
fn exact_ties_and_a_single_allowance_below_half() {
    let volume = "10000000000000000";
    let mut rows = [
        sale("2027-01-04", "90", volume),
        sale("2027-01-05", "90.01", volume),
    ];
    let market = Market::new("2027-01-10", &rows, &[], false).unwrap();
    let weekly = |market: &Market, flags| {
        capi::fixing(market, 0, b"2027-W01", flags)
            .unwrap()
            .computed
    };
    assert_eq!(weekly(&market, 0), Some(9001));
    assert_eq!(weekly(&market, 4), Some(9000));
    rows[1].volume = "9999999999999999";
    let market = Market::new("2027-01-10", &rows, &[], false).unwrap();
    assert_eq!(weekly(&market, 0), Some(9000));
}

#[test]
fn published_only_on_release_and_reconciled() {
    let period = "2026Q1".parse::<Period>().unwrap();
    assert_eq!(period.earliest_publication().unwrap(), "2026-04-06");
    let market = |day| {
        Market::new(
            day,
            &[sale("2026-02-01", "88", "5")],
            &[Published {
                period: "2026Q1",
                price: "88.05",
                published_on: "2026-04-07",
            }],
            false,
        )
        .unwrap()
    };
    let before = market("2026-04-06");
    assert_eq!(before.dropped(), [0, 1]);
    assert_eq!(
        capi::fixing(&before, 0, b"2026Q1", 0).unwrap().value,
        Some(880000)
    );
    let f = capi::fixing(&market("2026-04-07"), 0, b"2026Q1", 0).unwrap();
    assert_eq!(f.status, Status::Published);
    assert_eq!((f.published, f.computed), (Some(8805), Some(8800)));
}

#[test]
fn a_week_ending_in_january_can_supply_the_carry() {
    let market = Market::new(
        "2027-01-17",
        &[
            sale("2027-01-01", "87", "10"),
            Auction {
                status: "canceled",
                ..sale("2027-01-11", "", "1")
            },
        ],
        &[Published {
            period: "2026W53",
            price: "86.65",
            published_on: "",
        }],
        true,
    )
    .unwrap();
    let f = capi::fixing(&market, 0, b"2027-01-01", 0).unwrap();
    assert_eq!(f.period.label(), "2026-W53");
    assert_eq!(f.period.start(), "2027-01-01");
    assert_eq!(f.period.end(), "2027-01-03");
    assert_eq!(f.rule, Some(Rule::Weekly));
    let f = capi::fixing(&market, 0, b"2027-W02", 0).unwrap();
    assert_eq!(f.status, Status::Carried);
    assert_eq!(f.carried_from.unwrap().label(), "2026-W53");
    assert_eq!((f.computed, f.value), (Some(8700), Some(866500)));
    assert_eq!(f.evidence.excluded, [1]);
    for (index, flags) in [(0, 8), (1, 0)] {
        assert_eq!(
            capi::fixing(&market, index, b"2027-W02", flags)
                .unwrap_err()
                .kind,
            ErrorKind::MissingFixing
        );
    }
}

#[test]
fn cutoff_hides_prices_but_keeps_calendar_evidence() {
    let rows = [
        sale("2027-01-04", "79", "20"),
        sale("2027-01-05", "200", "100"),
        sale("2027-01-15", "90", "10"),
    ];
    let early = Market::new("2027-01-04", &rows, &[], false).unwrap();
    assert_eq!(early.dropped(), [2, 0]);
    let f = capi::fixing(&early, 0, b"2027-W01", 1).unwrap();
    assert_eq!((f.status, f.value), (Status::Partial, Some(790000)));
    let f = capi::fixing(&early, 0, b"2027-W01", 2).unwrap();
    assert_eq!((f.status, f.value), (Status::Unavailable, None));
    let late = Market::new("2027-01-05", &rows, &[], false).unwrap();
    assert_eq!(
        capi::fixing(&late, 0, b"2027-W01", 32).unwrap().status,
        Status::Computed
    );
}

#[test]
fn strip_uses_rounded_weekly_prices_even_when_volumes_differ() {
    let market = Market::new(
        "2027-01-31",
        &[
            sale("2027-01-04", "90", "1"),
            sale("2027-01-05", "90.01", "1"),
            sale("2027-01-11", "80", "200"),
        ],
        &[],
        false,
    )
    .unwrap();
    let strip = capi::fixing(&market, 0, b"2027-01", 0).unwrap();
    assert_eq!(strip.components.len(), 4);
    assert_eq!(strip.value, Some(825025)); // (90.01 + 80 + 80 + 80) / 4
    assert_eq!(
        capi::fixing(&market, 0, b"2027-01", 16).unwrap_err().kind,
        ErrorKind::MissingFixing
    );
}

#[test]
fn the_pause_is_the_weeks_of_25_december_and_1_january_only() {
    // 2028: 24 December is the Sunday of W51, which is not a pause week; W52 and 2029-W01 are.
    let rows = [sale("2028-12-15", "80", "1"), sale("2029-01-08", "80", "1")];
    let gap = Market::new("2029-01-15", &rows, &[], false).unwrap_err();
    assert_eq!(gap.kind, ErrorKind::MissingAuction);
    assert!(gap.message.contains("2028-W51"), "{}", gap.message);
    let rows = [sale("2028-12-22", "80", "1"), sale("2029-01-08", "80", "1")];
    Market::new("2029-01-15", &rows, &[], false).unwrap();
}

#[test]
fn missing_weeks_and_invalid_rows_are_distinct() {
    let mut rows = [sale("2027-01-04", "90", "1"), sale("2026-12-14", "80", "1")];
    Market::new("2027-02-01", &rows, &[], false).unwrap(); // year-end pause
    rows[1].date = "2027-01-18";
    let bad = Market::new("2027-02-01", &rows, &[], false).unwrap_err();
    assert_eq!(bad.kind, ErrorKind::MissingAuction);
    assert_eq!(bad.location, Some(("auctions", 1, "date")));
    for price in ["0", "-1", "1e2147483647", "NaN", "0.001"] {
        rows[1].clearing_price = price;
        let bad = Market::new("2027-01-01", &rows, &[], true).unwrap_err();
        assert_eq!(bad.kind, ErrorKind::InvalidInput);
        assert_eq!(bad.location, Some(("auctions", 1, "clearing_price")));
    }
}

#[test]
fn overflowing_accumulator_or_scalar_is_a_refusal() {
    let first = sale(
        "2027-01-04",
        "184467440737095516.15",
        "18446744073709551615",
    );
    let second = Auction {
        date: "2027-01-05",
        ..first
    };
    let market = Market::new("2027-01-10", &[first, second], &[], false).unwrap();
    let bad = capi::fixing(&market, 0, b"2027-W01", 0).unwrap_err();
    assert_eq!(bad.location, Some(("auctions", 1, "volume")));
    let f = capi::fixing(&market, 1, b"2027-01-04", 0).unwrap();
    let mut out = 42;
    assert!(capi::value(&f, &mut out).is_err());
    assert_eq!(out, 42);
    assert!(capi::receipt(&f).contains("1844674407370955161500"));
}

#[test]
fn malformed_pool_and_bad_flags() {
    let blank = capi::Field::default();
    assert!(capi::market(&[255], blank, &[], &[], 0).is_err());
    for offset in [1, u32::MAX] {
        let mut fields = [blank; 6];
        fields[3] = capi::Field { offset, length: 1 };
        let err = capi::market("€".as_bytes(), blank, &[fields], &[], 1).unwrap_err();
        assert_eq!(err.location, Some(("auctions", 0, "volume")));
    }
    let market = Market::new("2027-01-10", &[sale("2027-01-04", "80", "1")], &[], false).unwrap();
    for (index, flags) in [(0, 1024), (1, 8), (2, 0)] {
        assert!(capi::fixing(&market, index, b"2027-W01", flags).is_err());
    }
    assert!(capi::fixing(&market, 0, &[255], 0).is_err());
}

#[test]
fn most_recent_visible_publication_wins_even_if_input_is_reversed() {
    let releases = [
        Published {
            period: "2027-W14",
            price: "90.00",
            published_on: "2027-04-15",
        },
        Published {
            period: "2027-W14",
            price: "80.00",
            published_on: "2027-04-12",
        },
    ];
    for (day, cents) in [("2027-04-14", 8000), ("2027-04-15", 9000)] {
        let market = Market::new(day, &[], &releases, true).unwrap();
        let got = capi::fixing(&market, 0, b"2027-W14", 0).unwrap();
        assert_eq!(got.published, Some(cents));
    }
    assert!(Market::new("2027-04-16", &[], &[releases[0], releases[0]], true).is_err());
}

#[test]
fn market_validates_each_auction_and_release_before_observation() {
    let day = "2027-01-10";
    let a = sale("2027-01-04", "83", "20");
    let duplicate = Market::new(day, &[a, a], &[], false).err().unwrap();
    assert_eq!(duplicate.location, Some(("auctions", 1, "date")));
    let usd = Auction {
        currency: "USD",
        ..a
    };
    let currency = Market::new(day, &[usd], &[], false).err().unwrap();
    assert_eq!(currency.location, Some(("auctions", 0, "currency")));
    let pending = Auction {
        clearing_price: "",
        ..a
    };
    let missing = Market::new(day, &[pending], &[], false).err().unwrap();
    assert_eq!(missing.kind, ErrorKind::MissingAuction);
    let release = Published {
        period: "2027-W01",
        price: "81",
        published_on: day,
    };
    let early = Market::new(day, &[a], &[release], false).err().unwrap();
    assert_eq!(early.location, Some(("published", 0, "published_on")));
}

#[test]
fn weekly_only_never_carries_a_december_auction_into_the_first_full_week() {
    use euets_fixing::{CarrySource, Index, Options};
    let rows = [sale("2026-12-21", "83", "20")];
    let market = Market::new("2027-01-10", &rows, &[], false).unwrap();
    let period = "2027-W01".parse().unwrap();
    let opts = Options {
        carry_source: CarrySource::WeeklyOnly,
        ..Options::default()
    };
    assert_eq!(
        market.fix(Index::Cbam, &period, opts).unwrap_err().kind,
        ErrorKind::MissingFixing
    );
    assert_eq!(
        market
            .fix(Index::Cbam, &period, Options::default())
            .unwrap()
            .status,
        Status::Reconstructed
    );
}
