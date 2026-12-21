//! Every step of the shared scenario files must be reproduced exactly:
//! whether the rule is applied or rejected, and the whole state afterwards.
//! The TLA+ models replay the same files (`scripts/check-engine.sh`).

#[path = "support/json.rs"]
#[allow(dead_code)]
mod json;
use cbam_engine::account;
use json::Value;

fn load(name: &str) -> Value {
    let path = format!("{}/../../scenarios/{name}", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn u(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or_else(|| panic!("{k} in {v}"))
}
fn y(v: &Value, k: &str) -> u32 {
    u(v, k) as u32
}

fn account_json(s: &account::Account) -> Value {
    let mut years = json!({});
    for (yr, r) in s.years() {
        years.insert(
            &yr.to_string(),
            json!({"holding":r.holding,"assessment":r.assessment,"grace":r.grace,"lateCrossing":r.late_crossing,"specialReturned":r.special_returned,"mass": r.mass, "emissions": r.emissions, "declared": r.declared, "verified": r.verified,
                   "surrendered": r.surrendered, "settled": r.settled, "shortfall": r.shortfall,
                   "flagged": r.flagged, "holdingBreach": r.holding_breach, "bought": r.bought,
                   "surrenderedFrom": r.surrendered_from, "repurchased": r.repurchased, "cancelled": r.cancelled}),
        );
    }
    let lots: Vec<Value> = s
        .lots()
        .map(|((b, k), n)| json!({"bought": b, "key": k, "held": n}))
        .collect();
    json!({"year": s.year, "period": s.period.as_str(), "authorised": s.authorised,
           "surrenderedInPeriod": s.surrendered_in_period, "years": years, "lots": lots})
}

/// The scenario files list a year once it has been touched, even if every
/// field is back at its starting value. The engine keeps only years that
/// differ. So starting-value years are dropped before comparing.
fn without_untouched(mut state: Value, blank: &Value) -> Value {
    state
        .get_mut("years")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .retain(|(_, r)| r != blank);
    state
}

#[test]
fn account_scenarios() {
    let file = load("account.json");
    let blank = account_json(
        &account::Account::new()
            .step(
                &Default::default(),
                account::Action::Import {
                    mass_kg: 0,
                    emissions: 0,
                },
            )
            .unwrap(),
    );
    assert!(blank["years"].as_object().unwrap().is_empty());
    let blank = json!({"holding":0,"assessment":0,"grace":false,"lateCrossing":false,"specialReturned":0,"mass": 0, "emissions": 0, "declared": false, "verified": 0, "surrendered": 0, "settled": false,
                       "shortfall": 0, "flagged": false, "holdingBreach": false, "bought": 0, "surrenderedFrom": 0,
                       "repurchased": 0, "cancelled": 0});
    let mut steps = 0;
    for sc in file["scenarios"].as_array().unwrap() {
        let name = sc["name"].as_str().unwrap();
        let b = |k: &str| sc["settings"][k].as_bool().unwrap();
        let x = account::Settings {
            carry_over_counts: b("CarryOverCounts"),
            holding_before_surrender: b("HoldingBeforeSurrender"),
            repurchase_before_surrender: b("RepurchaseBeforeSurrender"),
            required_rounds_up: b("RequiredRoundsUp"),
        };
        let mut s = account::Account::new();
        for (n, st) in sc["steps"].as_array().unwrap().iter().enumerate() {
            use account::Action::*;
            let action = match st["rule"].as_str().unwrap() {
                "Authorise" => Authorise,
                "Import" => Import {
                    mass_kg: u(st, "m"),
                    emissions: u(st, "e"),
                },
                "ImportBases" => ImportBases {
                    mass_kg: u(st, "m"),
                    emissions: u(st, "e"),
                    holding: u(st, "h"),
                    assessment: u(st, "a"),
                },
                "Buy" | "Buy2026" => Buy {
                    for_2026: st["rule"].as_str() == Some("Buy2026"),
                    key: u(st, "k"),
                    n: u(st, "n"),
                },
                "Declare" => Declare {
                    verified: u(st, "v"),
                },
                "Surrender" => Surrender {
                    year: y(st, "y"),
                    bought: y(st, "b"),
                    key: u(st, "k"),
                    n: u(st, "n"),
                },
                "Repurchase" => Repurchase {
                    bought: y(st, "b"),
                    key: u(st, "k"),
                    n: u(st, "n"),
                },
                "Advance" => Advance,
                other => panic!("unknown rule {other}"),
            };
            let at = format!("{name}, step {}: {action:?}", n + 1);
            match s.step(&x, action) {
                Ok(t) => {
                    assert_eq!(st["result"], "applied", "{at}");
                    t.check(&x).unwrap_or_else(|p| panic!("{at}: {p}"));
                    s.check_step(&x, &t).unwrap_or_else(|p| panic!("{at}: {p}"));
                    s = t;
                }
                Err(_) => assert_eq!(st["result"], "rejected", "{at}"),
            }
            assert_eq!(
                account_json(&s),
                without_untouched(st["state"].clone(), &blank),
                "{at}"
            );
            steps += 1;
        }
    }
    assert_eq!(steps, 274);
}
