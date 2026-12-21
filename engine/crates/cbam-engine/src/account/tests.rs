use super::*;

const P12: Result<(), Violation> = Err(Violation::P12HoldingCheckExact);

/// Applies the rules in order, checking P9 to P12 on each, and returns
/// the last state before and after.
fn play(x: &Settings, actions: &[Action]) -> (Account, Account) {
    let (mut before, mut s) = (Account::new(), Account::new());
    for &action in actions {
        let t = s
            .step(x, action)
            .unwrap_or_else(|r| panic!("{action:?} rejected: {}", r.0));
        s.check_step(x, &t)
            .unwrap_or_else(|p| panic!("{p} for {action:?}"));
        (before, s) = (s, t);
    }
    (before, s)
}

fn with(x1: bool, x2: bool, x4: bool) -> Settings {
    Settings {
        carry_over_counts: x1,
        holding_before_surrender: x2,
        repurchase_before_surrender: false,
        required_rounds_up: x4,
    }
}

use Action::*;
const BIG: u64 = 60_000; // kilograms: over the 50,000 threshold

/// By hand: in 2027 the declarant imports 3 certificates' worth and holds
/// 1 when Q1 ends. Half of 3 is 2 rounded up, and 1 rounded down. So the
/// check fails with X4 yes and passes with X4 no. P12 accepts each
/// outcome under its own setting and refuses it under the other.
#[test]
fn p12_follows_the_rounding_setting() {
    let to_2027 = [Authorise, Advance, Advance, Advance, Advance, Advance];
    let steps = [
        &to_2027[..],
        &[
            Import {
                mass_kg: BIG,
                emissions: 3,
            },
            Buy {
                for_2026: false,
                key: 1,
                n: 1,
            },
            Advance,
            Advance,
        ],
    ]
    .concat();
    let (up, down) = (with(true, false, true), with(true, false, false));
    let (before, after) = play(&up, &steps);
    assert_eq!(
        (before.year, before.period, after.period),
        (2027, Period::Q2, Period::Q3)
    );
    assert!(after.of(2027).holding_breach);
    assert_eq!(before.check_step(&down, &after), P12);
    let (before, after) = play(&down, &steps);
    assert!(!after.of(2027).holding_breach);
    assert_eq!(before.check_step(&up, &after), P12);
}

/// By hand: nothing is checked in 2026 (C5), nor under the threshold (D1),
/// nor when Q4a is left. In each case holding nothing is no breach.
#[test]
fn p12_no_check_no_breach() {
    let x = Settings::default();
    // 2026, over the threshold, nothing held, every period left.
    let (_, s) = play(
        &x,
        &[
            Authorise,
            Import {
                mass_kg: BIG,
                emissions: 4,
            },
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
        ],
    );
    assert_eq!((s.year, s.of(2026).holding_breach), (2027, false));
    // 2027, exactly at the threshold: not liable.
    let (_, s) = play(
        &x,
        &[
            Authorise,
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
            Import {
                mass_kg: 50_000,
                emissions: 4,
            },
            Advance,
        ],
    );
    assert!(!s.of(2027).holding_breach);
    // 2027, liable, enough held through Q3, sold back in Q4a, and Q4a left with nothing.
    // (Nothing is owed for 2026; declaring that is what lets the sell-back through.)
    let (before, s) = play(
        &x,
        &[
            Authorise,
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
            Import {
                mass_kg: BIG,
                emissions: 4,
            },
            Buy {
                for_2026: false,
                key: 1,
                n: 2,
            },
            Declare { verified: 0 },
            Advance,
            Advance,
            Advance,
            Repurchase {
                bought: 2027,
                key: 1,
                n: 2,
            },
            Advance,
        ],
    );
    assert_eq!(
        (
            before.period,
            s.period,
            s.total_held(),
            s.of(2027).holding_breach
        ),
        (Period::Q4a, Period::Q4b, 0, false)
    );
    // Leaving Q4b with nothing is checked, and fails.
    let after = s.step(&x, Advance).unwrap();
    assert_eq!(s.check_step(&x, &after), Ok(()));
    assert_eq!((after.year, after.of(2027).holding_breach), (2028, true));
}

/// By hand: 2 certificates bought in 2027 are carried into 2028, where 4
/// are imported for and 2 must be held. With X1 yes the 2 count and the
/// check passes. With X1 no only 2028's purchases count: 0, and it fails.
#[test]
fn p12_follows_the_carry_over_setting() {
    let steps = [
        Authorise,
        Advance,
        Advance,
        Advance,
        Advance,
        Advance,
        Import {
            mass_kg: BIG,
            emissions: 4,
        },
        Buy {
            for_2026: false,
            key: 1,
            n: 2,
        },
        Advance,
        Advance,
        Advance,
        Advance,
        Advance,
        Import {
            mass_kg: BIG,
            emissions: 4,
        },
        Advance,
        Advance,
    ];
    let (counts, not) = (with(true, false, true), with(false, false, true));
    let (before, after) = play(&counts, &steps);
    assert_eq!(
        (before.year, before.period, before.held(2027)),
        (2028, Period::Q2, 2)
    );
    assert!(!after.of(2028).holding_breach);
    assert_eq!(before.check_step(&not, &after), P12);
    let (before, after) = play(&not, &steps);
    assert!(after.of(2028).holding_breach && !after.of(2027).holding_breach);
    assert_eq!(before.check_step(&counts, &after), P12);
}

/// By hand: 2 are owed for 2026 and 4 imported for in 2027, so 2 must be
/// held. The declarant buys 2 and surrenders both in Q3. Leaving Q3 it
/// holds 0. With X2 no that fails. With X2 yes the 2 surrendered in the
/// period are added, and it passes.
#[test]
fn p12_surrender_order() {
    let steps = [
        Authorise,
        Import {
            mass_kg: BIG,
            emissions: 2,
        },
        Advance,
        Advance,
        Advance,
        Advance,
        Advance,
        Import {
            mass_kg: BIG,
            emissions: 4,
        },
        Buy {
            for_2026: false,
            key: 1,
            n: 2,
        },
        Declare { verified: 2 },
        Advance,
        Advance,
        Surrender {
            year: 2026,
            bought: 2027,
            key: 1,
            n: 2,
        },
        Advance,
    ];
    let (after_surrender, before_surrender) = (with(true, false, true), with(true, true, true));
    let (before, after) = play(&after_surrender, &steps);
    assert_eq!(
        (
            before.period,
            before.total_held(),
            before.surrendered_in_period
        ),
        (Period::Q3, 0, 2)
    );
    assert!(after.of(2027).holding_breach);
    assert_eq!(before.check_step(&before_surrender, &after), P12);
    let (before, after) = play(&before_surrender, &steps);
    assert!(!after.of(2027).holding_breach);
    assert_eq!(before.check_step(&after_surrender, &after), P12);
}

/// By hand, X1 no and X2 yes: 2027 imports 2 and buys 2 (vintage 2027).
/// 2028 imports 2 (1 required) and buys 1 (vintage 2028), so Q2 passes.
/// In Q3 a further import makes 2 required and the 2027 lot is surrendered
/// for 2027. X2 adds back only what X1 counts: nothing bought in 2027. So
/// 1 is counted against 2 and the check fails. Until this rule changed it
/// added back the 2 old certificates and passed.
#[test]
fn x2_adds_back_only_what_x1_counts() {
    let x = with(false, true, true);
    let to_q3_2028 = [
        Authorise,
        Advance,
        Advance,
        Advance,
        Advance,
        Advance,
        Import {
            mass_kg: BIG,
            emissions: 2,
        },
        Buy {
            for_2026: false,
            key: 1,
            n: 2,
        },
        Advance,
        Advance,
        Advance,
        Advance,
        Advance,
        Import {
            mass_kg: BIG,
            emissions: 2,
        },
        Buy {
            for_2026: false,
            key: 2,
            n: 1,
        },
        Declare { verified: 2 },
        Advance,
        Advance,
        Import {
            mass_kg: 0,
            emissions: 2,
        },
    ];
    let old = [
        &to_q3_2028[..],
        &[
            Surrender {
                year: 2027,
                bought: 2027,
                key: 1,
                n: 2,
            },
            Advance,
        ],
    ]
    .concat();
    let (before, after) = play(&x, &old);
    assert_eq!(
        (before.period, before.surrendered_in_period),
        (Period::Q3, 0)
    );
    assert!(after.of(2028).holding_breach);
    // The same with the 2028 certificate surrendered: it is added back.
    let own = [
        &to_q3_2028[..],
        &[
            Surrender {
                year: 2027,
                bought: 2028,
                key: 2,
                n: 1,
            },
            Surrender {
                year: 2027,
                bought: 2027,
                key: 1,
                n: 1,
            },
            Buy {
                for_2026: false,
                key: 2,
                n: 1,
            },
            Advance,
        ],
    ]
    .concat();
    let (before, after) = play(&x, &own);
    assert_eq!(before.surrendered_in_period, 1);
    assert!(!after.of(2028).holding_breach);
    // With X1 yes every certificate surrendered counts and is added back.
    let (before, _) = play(&with(true, true, true), &old);
    assert_eq!(before.surrendered_in_period, 2);
}

/// P12 pins grace to its meaning: set by the import that crosses the
/// threshold, cleared when a checked quarter ends. Grace kept past the
/// quarter end, or set again by an import in a year already liable, is refused.
#[test]
fn p12_pins_grace() {
    let x = Settings::default();
    let (before, crossed) = play(
        &x,
        &[
            Authorise,
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
            Import {
                mass_kg: BIG,
                emissions: 2,
            },
        ],
    );
    assert!(crossed.of(2027).grace);
    let mut wrong = crossed.clone();
    wrong.edit(2027).grace = false;
    assert_eq!(before.check_step(&x, &wrong), P12);
    // Never cleared.
    let next = crossed.step(&x, Advance).unwrap();
    assert!(!next.of(2027).grace);
    let mut wrong = next.clone();
    wrong.edit(2027).grace = true;
    assert_eq!(crossed.check_step(&x, &wrong), P12);
    // Re-armed by a later import in the liable year.
    let more = next
        .step(
            &x,
            Import {
                mass_kg: BIG,
                emissions: 2,
            },
        )
        .unwrap();
    assert_eq!(next.check_step(&x, &more), Ok(()));
    let mut wrong = more.clone();
    wrong.edit(2027).grace = true;
    assert_eq!(next.check_step(&x, &wrong), P12);
}

/// A breach may appear only where the check failed: not in a step that is
/// not Advance, not for another year, and never when the check passed.
#[test]
fn p12_rejects_spurious_breach() {
    let x = Settings::default();
    let (before, after) = play(
        &x,
        &[
            Authorise,
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
            Import {
                mass_kg: BIG,
                emissions: 4,
            },
            Buy {
                for_2026: false,
                key: 1,
                n: 2,
            },
        ],
    );
    // A purchase that sets the breach.
    let mut wrong = after.clone();
    wrong.edit(2027).holding_breach = true;
    assert_eq!(before.check_step(&x, &wrong), P12);
    // Leaving Q1 with enough held: no breach is right, and a breach is refused, for this year or another.
    let next = after.step(&x, Advance).unwrap();
    assert_eq!(after.check_step(&x, &next), Ok(()));
    for year in [2026, 2027, 2028] {
        let mut wrong = next.clone();
        wrong.edit(year).holding_breach = true;
        assert_eq!(after.check_step(&x, &wrong), P12, "{year}");
    }
    // Leaving Q2 with too little: the breach is required, and only for this year.
    let (before, short) = play(
        &x,
        &[
            Authorise,
            Advance,
            Advance,
            Advance,
            Advance,
            Advance,
            Import {
                mass_kg: BIG,
                emissions: 4,
            },
            Buy {
                for_2026: false,
                key: 1,
                n: 1,
            },
            Advance,
            Advance,
        ],
    );
    assert!(short.of(2027).holding_breach);
    let mut wrong = short.clone();
    wrong.edit(2027).holding_breach = false;
    assert_eq!(before.check_step(&x, &wrong), P12);
    let mut wrong = short.clone();
    wrong.edit(2026).holding_breach = true;
    assert_eq!(before.check_step(&x, &wrong), P12);
}
