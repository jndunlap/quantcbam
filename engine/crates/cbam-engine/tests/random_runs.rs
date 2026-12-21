//! Long random runs of the account machine at realistic sizes, with every property of the
//! reference checked after every applied rule. The seed is fixed, so a failure can be
//! reproduced.

use cbam_engine::account::{self, Action, Settings};

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }
}

fn settings(n: u64) -> Settings {
    Settings {
        carry_over_counts: n & 1 != 0,
        holding_before_surrender: n & 2 != 0,
        repurchase_before_surrender: n & 4 != 0,
        required_rounds_up: n & 8 != 0,
    }
}

#[test]
fn account_runs() {
    let mut random = Random(0x5EED_0001);
    let (mut applied, mut rejected) = (0u64, 0u64);
    for run in 0..2_000 {
        let x = settings(run);
        let mut s = account::Account::new();
        for _ in 0..600 {
            let lots: Vec<_> = s.lots().collect();
            let lot = (!lots.is_empty()).then(|| random.pick(&lots));
            let year = s.year;
            let action = match random.below(16) {
                0 => Action::Authorise,
                1 | 2 => Action::Import {
                    mass_kg: random.pick(&[0, 1_000, 30_000, 400_000]),
                    emissions: random.below(5_000),
                },
                3 | 4 => Action::Buy {
                    for_2026: random.below(4) == 0,
                    key: random.pick(&[1, 6_500, 8_000, 12_000]),
                    n: random.below(3_000),
                },
                5 | 6 => Action::Declare {
                    verified: random.below(12_000),
                },
                7 | 8 => match lot {
                    Some(((bought, key), held)) => Action::Surrender {
                        year: year - random.below(3).min(1) as u32,
                        bought,
                        key,
                        n: random.below(held + 2),
                    },
                    None => Action::Surrender {
                        year: year - 1,
                        bought: year,
                        key: 8_000,
                        n: 1,
                    },
                },
                9 => match lot {
                    Some(((bought, key), held)) => Action::Repurchase {
                        bought,
                        key,
                        n: random.below(held + 2),
                    },
                    None => Action::Repurchase {
                        bought: year,
                        key: 8_000,
                        n: 1,
                    },
                },
                _ => Action::Advance,
            };
            match s.step(&x, action) {
                Ok(t) => {
                    t.check(&x)
                        .unwrap_or_else(|p| panic!("run {run}: {p} after {action:?}"));
                    s.check_step(&x, &t)
                        .unwrap_or_else(|p| panic!("run {run}: {p} for {action:?}"));
                    s = t;
                    applied += 1;
                }
                Err(_) => rejected += 1,
            }
        }
    }
    // The runs must exercise both outcomes.
    assert!(
        applied > 300_000 && rejected > 100_000,
        "{applied} applied, {rejected} rejected"
    );
}

/// A refused step leaves the account as it was.
#[test]
fn account_rejection_is_atomic() {
    let x = Settings::default();
    let s = account::Account::new();
    let before = s.clone();
    assert!(s
        .step(
            &x,
            account::Action::Buy {
                for_2026: false,
                key: 1,
                n: 1
            }
        )
        .is_err());
    assert_eq!(s, before);
}
