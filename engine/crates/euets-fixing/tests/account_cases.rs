//! The public functions against the account model (engine/tla/AccountCases.tla): every case
//! in tests/data/account_model_cases.json.gz is a reachable state of the machine, with the
//! imports so far by year and period and the machine's own answers, evaluated by Account.tla's
//! definitions. engine/tools/account_cases.py writes the file from the model; the check
//! (scripts/check-engine.sh) fails unless it is what the model gives. The helper below only
//! decodes gzip and JSON.
use euets_fixing::{holding_split, repurchase_cap, required_holding, surrender_due, Import};
use std::collections::BTreeMap;
use std::process::Command;

/// A day inside each of the model's periods (Q4a is October, Q4b November and December).
fn day(year: i32, period: &str) -> String {
    let md = match period {
        "Q1" => "02-15",
        "Q2" => "05-15",
        "Q3" => "08-15",
        "Q4a" => "10-15",
        "Q4b" => "12-15",
        p => panic!("unknown period {p}"),
    };
    format!("{year}-{md}")
}

struct Year {
    liable: bool,
    due: u64,
    declared: bool,
    verified: u64,
    cap: u64,
    bought: u64,
    returned: u64,
}

struct Case {
    year: i32,
    period: String,
    imports: Vec<(String, u64, u64)>,
    need: u64,
    years: BTreeMap<i32, Year>,
}

/// Each case as one tab-separated line: year, period, imports as date:mass:base joined by
/// commas, need, then for each year y:liable:due:declared:verified:cap:bought:returned.
fn cases() -> Vec<Case> {
    let script = r#"
import gzip, json, sys
for c in json.loads(gzip.decompress(open(sys.argv[1], "rb").read())):
    imports = ",".join(f"{y}:{p}:{m}:{h}" for y, p, m, h in c["imports"])
    years = "\t".join(f"{y}:{int(v['liable'])}:{v['due']}:{int(v['declared'])}:{v['verified']}:{v['cap']}:{v['bought']}:{v['returned']}"
                      for y, v in sorted(c["years"].items()))
    print(f"{c['year']}\t{c['period']}\t{imports}\t{c['need']}\t{years}")
"#;
    let out = Command::new("python3")
        .args(["-c", script, "tests/data/account_model_cases.json.gz"])
        .output()
        .expect("run python3 to decode the account cases");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let num = |s: &str| s.parse::<u64>().unwrap();
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split('\t').collect();
            let imports = f[2]
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| {
                    let p: Vec<&str> = s.split(':').collect();
                    (day(p[0].parse().unwrap(), p[1]), num(p[2]), num(p[3]))
                })
                .collect();
            let years = f[4..]
                .iter()
                .map(|s| {
                    let p: Vec<&str> = s.split(':').collect();
                    let year = Year {
                        liable: p[1] == "1",
                        due: num(p[2]),
                        declared: p[3] == "1",
                        verified: num(p[4]),
                        cap: num(p[5]),
                        bought: num(p[6]),
                        returned: num(p[7]),
                    };
                    (p[0].parse().unwrap(), year)
                })
                .collect();
            Case {
                year: f[0].parse().unwrap(),
                period: f[1].to_owned(),
                imports,
                need: num(f[3]),
                years,
            }
        })
        .collect()
}

#[test]
fn the_functions_give_the_account_models_answers() {
    let all = cases();
    assert!(all.len() > 40_000, "{} cases", all.len());
    let (mut caps, mut splits) = (0, 0);
    for c in &all {
        let imports: Vec<Import<'_>> = c
            .imports
            .iter()
            .map(|(date, mass_kg, certificates)| Import {
                date,
                mass_kg: *mass_kg,
                certificates: *certificates,
            })
            .collect();
        let today = day(c.year, &c.period);
        let at = || format!("{} {} with imports {:?}", c.year, c.period, c.imports);

        // D3, R7: what the check at the end of this quarter asks for.
        assert_eq!(
            required_holding(&imports, &today).unwrap(),
            c.need,
            "required_holding, {}",
            at()
        );

        for (&y, m) in &c.years {
            // D1, D2. Without a declaration the machine's Due is the assessment, which equals
            // the import certificates within these bounds (no HoldingLots): surrender_due's estimate.
            let declared = m.declared.then_some(m.verified);
            let s = surrender_due(&imports, y, declared).unwrap();
            assert_eq!(
                (s.liable, s.certificates),
                (m.liable, m.due),
                "surrender_due {y}, {}",
                at()
            );

            // D4, for an ordinary purchase year.
            if y >= 2027 {
                let got = repurchase_cap(&imports, y, m.bought, m.returned, &today).unwrap();
                assert_eq!(
                    got,
                    m.cap.min(m.bought).saturating_sub(m.returned),
                    "repurchase_cap {y}, {}",
                    at()
                );
                if m.liable {
                    // The cap itself, unbounded by what was bought.
                    assert_eq!(
                        repurchase_cap(&imports, y, 1_000, 0, &today).unwrap(),
                        m.cap,
                        "cap {y}, {}",
                        at()
                    );
                    caps += 1;
                }
            }
        }

        // Section 11, on the October after the import year: surrendered up to the machine's
        // Due, refundable up to its cap for the purchase year, the rest at risk.
        if c.period == "Q4a" && c.years.contains_key(&(c.year - 1)) && c.year > 2027 {
            let y = c.year - 1;
            let import_year = &c.years[&y];
            for purchase in [y, c.year] {
                let p = &c.years[&purchase];
                for n in 0..=4u64 {
                    let declared = import_year.declared.then_some(import_year.verified);
                    let h = holding_split(&imports, y, n, &day(purchase, "Q1"), declared).unwrap();
                    let surrendered = n.min(import_year.due);
                    let excess = n - surrendered;
                    // A year over without liability refunds all bought in it (Art. 23(2)); the
                    // machine's cap counts its own purchases, the split this lot's.
                    let refundable = if !p.liable && purchase < c.year {
                        excess
                    } else {
                        excess.min(p.cap)
                    };
                    assert_eq!(
                        (h.surrendered, h.refundable, h.at_risk),
                        (surrendered, refundable, excess - refundable),
                        "holding_split of {n} bought in {purchase} for {y}, {}",
                        at()
                    );
                    splits += 1;
                }
            }
        }
    }
    assert!(
        caps > 1_000 && splits > 1_000,
        "{caps} caps and {splits} splits compared"
    );
}
