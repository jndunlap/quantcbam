//! Opt-in reconciliation against local EEX exports. No auction rows are shipped.
use euets_fixing::{Auction, Index, Market, Options, Rule, Status};

fn auctions(csv: &str) -> Vec<Auction<'_>> {
    let mut lines = csv.trim_start_matches('\u{feff}').lines();
    assert!(
        lines.next() == Some("date,auction,status,clearing_price,volume"),
        "Expected the five-column EEX CSV export described in engine/reference/fixing.md"
    );
    lines
        .enumerate()
        .map(|(i, line)| {
            let mut fields = line.split(',');
            let mut field = || {
                fields
                    .next()
                    .filter(|x| !x.contains('"'))
                    .expect("Expected five unquoted CSV fields")
            };
            let row = Auction {
                date: field(),
                auction: field(),
                status: field(),
                clearing_price: field(),
                volume: field(),
                ..Default::default()
            };
            assert!(fields.next().is_none(), "Unexpected row at line {}", i + 2);
            row
        })
        .collect()
}

#[test]
fn check_export_shape_on_invented_data() {
    let rows = auctions("date,auction,status,clearing_price,volume\r\n2026-04-01,EU,successful,10.01,4\r\n2026-04-02,DE,cancelled,,2\r\n");
    let market = Market::new("2026-07-06", &rows, &[], true).unwrap();
    let result = market
        .fix(Index::Cbam, &"2026Q2".parse().unwrap(), Options::default())
        .unwrap();
    assert_eq!(result.computed, Some(1001));
    assert_eq!(result.evidence.excluded, [1]);
}

#[test]
#[ignore = "Supply a local EEX CSV in EUETS_EEX_AUCTIONS_2026"]
fn reproduce_published_2026_prices_from_auctions_alone() {
    let path = std::env::var_os("EUETS_EEX_AUCTIONS_2026")
        .expect("Set EUETS_EEX_AUCTIONS_2026 to a local CSV");
    let csv = std::fs::read_to_string(path).expect("Could not read the 2026 auction CSV");
    let rows = auctions(&csv);
    assert!(rows.iter().all(|r| r.date.starts_with("2026-")));
    // Independent published answers and aggregate controls in engine/reference/fixing.md.
    // No published prices go into Market. A missing sale must fail even if rounding hides it.
    for (period, cutoff, count, allowances, cents) in [
        ("2026Q1", "2026-04-07", 54, 119_928_500, 7536),
        ("2026Q2", "2026-07-06", 53, 123_871_000, 7528),
        ("2026Q3", "2026-10-05", 59, 123_869_500, 8232),
    ] {
        let market = Market::new(cutoff, &rows, &[], true).unwrap();
        let price = market
            .fix(Index::Cbam, &period.parse().unwrap(), Options::default())
            .unwrap();
        assert_eq!(price.rule, Some(Rule::Quarterly), "{period}");
        assert_eq!(price.status, Status::Computed, "{period}");
        assert_eq!(price.evidence.included.len(), count, "{period}");
        assert_eq!(price.evidence.volume, allowances, "{period}");
        assert_eq!(price.computed, Some(cents), "{period}");
    }
}

mod support;

#[test]
#[ignore = "Supply a local EEX CSV in EUETS_EEX_AUCTIONS_2013_2026"]
fn reconcile_historical_weeks_on_the_original_dates() {
    use euets_fixing::{Application, WorkingDays};
    let csv = std::fs::read_to_string(
        std::env::var_os("EUETS_EEX_AUCTIONS_2013_2026")
            .expect("Set EUETS_EEX_AUCTIONS_2013_2026 to the five-column export"),
    )
    .unwrap();
    let mut rows = auctions(&csv);
    rows.sort_by_key(|r| r.date);
    for y in 2013..=2026 {
        assert!(
            rows.iter().any(|r| r.date.starts_with(&y.to_string())),
            "Missing {y}"
        );
    }
    let calendar = WorkingDays::new(&[]).unwrap().as_if_weekly();
    let market = Market::new("2026-12-31", &rows, &[], true).unwrap();
    // Independently group by seven-day blocks from a known Monday. Compare
    // on the following Tuesday, with no holidays, using integer half-up cents.
    let days: Vec<_> = std::iter::successors(Some(String::from("2012-12-31")), |d| {
        Some(support::next_day(d))
    })
    .take_while(|s| s.as_str() <= "2027-01-10")
    .collect();
    let mut checked = 0;
    for week in days.windows(9).step_by(7) {
        let mut volume = 0_u128;
        let mut total = 0_u128;
        let start = rows.partition_point(|r| r.date < week[0].as_str());
        for row in rows[start..]
            .iter()
            .take_while(|r| r.date <= week[6].as_str())
        {
            if row.status == "cancelled" {
                continue;
            }
            let (whole, fraction) = row.clearing_price.split_once('.').unwrap();
            assert_eq!(fraction.len(), 2);
            let cents = 100 * whole.parse::<u128>().unwrap() + fraction.parse::<u128>().unwrap();
            let v = row.volume.parse::<u128>().unwrap();
            total += cents * v;
            volume += v;
        }
        if volume == 0 {
            continue;
        }
        let period = calendar
            .in_force_week(&week[8], Application::Strict)
            .unwrap();
        assert_eq!(period.start(), week[0]);
        let result = market.replay_week(&period).unwrap();
        assert_eq!(result.evidence.volume, volume);
        assert_eq!(
            u128::from(result.computed.unwrap()),
            (2 * total + volume) / (2 * volume),
            "{}",
            week[0]
        );
        checked += 1;
    }
    assert!(
        checked >= 693,
        "Expected at least the 693 priced weeks in the original replay"
    );
    println!("{checked} historical weeks matched independent auction averages");
}
