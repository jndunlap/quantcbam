#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::arithmetic_side_effects
    )
)]
//! Run with cargo run --example account.

use cbam_engine::account::{Account, Action, Settings};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rules = Settings::default();
    let mut account = Account::new();
    if let Err(why) = account.step(
        &rules,
        Action::Buy {
            for_2026: false,
            key: 8000,
            n: 10,
        },
    ) {
        println!("Buy before authorisation declined. {why}");
    }

    for action in [
        Action::Authorise,
        Action::Import {
            mass_kg: 60_000,
            emissions: 100,
        },
    ] {
        let next = account.step(&rules, action)?;
        next.check(&rules)?;
        account.check_step(&rules, &next)?;
        account = next;
    }
    assert_eq!(account.due(2026), 100);
    println!("Certificates due for 2026 so far: {}", account.due(2026));
    Ok(())
}
