//! Sector examples covering units, indirect emissions and invalid inputs.

use euets_rules::json::{canonical, parse, Value};
use euets_rules::{cbam_goods_json, cost_json, declaration_json, rule_sources_json};

fn answer(text: &str) -> Value {
    parse(&cost_json(text)).unwrap()
}

fn result(text: &str) -> Value {
    let v = answer(text);
    assert!(v.get("error").is_none(), "{}", canonical(&v));
    v.get("result").unwrap().clone()
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no {k} in {}", canonical(v)))
}

fn error(text: &str) -> (String, String) {
    let v = answer(text);
    let e = v
        .get("error")
        .unwrap_or_else(|| panic!("no error: {}", canonical(&v)));
    (field(e, "kind").to_string(), field(e, "param").to_string())
}

fn terms(r: &Value) -> Vec<String> {
    match r.get("terms") {
        Some(Value::Arr(ts)) => ts.iter().map(|t| field(t, "name").to_string()).collect(),
        _ => panic!("no terms"),
    }
}

fn term<'a>(r: &'a Value, name: &str) -> &'a Value {
    match r.get("terms") {
        Some(Value::Arr(ts)) => ts.iter().find(|t| field(t, "name") == name).unwrap(),
        _ => panic!("no terms"),
    }
}

/// Grey Portland cement (2523 29 00) from China, 2027, EUR 80.
/// Annex I, China: total 1,420. Mark-up 2027 for cement 20 %: E = 1.704.
/// Point 5.3, 2523 29 00, Column B: 0,666. CBAM factor 2027 95 %: SEFA 0.6327.
/// 1.704 - 0.6327 = 1.0713 certificates; x 80 = 85.704, EUR 85.70.
#[test]
fn cement_by_hand() {
    let r = result(r#"{"cn":"2523 29 00","origin":"CN","year":2027,"price":"80"}"#);
    assert_eq!(field(term(&r, "default_value_total"), "value"), "1.420000");
    assert_eq!(field(&r, "embedded_emissions"), "1.70400000");
    assert_eq!(field(&r, "benchmark"), "0.666000");
    assert_eq!(field(&r, "certificates_per_tonne"), "1.071300");
    assert_eq!(field(&r, "eur_per_tonne"), "85.70");
    assert_eq!(field(&r, "sector"), "cement");
    let notes = canonical(r.get("notes").unwrap());
    assert!(notes.contains("indirect emissions count"), "{notes}");
}

/// Urea (3102 10 19) from Egypt, 2026, EUR 80. Annex I, Egypt: 1,390; mark-up
/// for fertilisers 1 %: E = 1.4039. Column B 0,902 x 0.975 = 0.87945.
/// 0.52445 certificates; x 80 = 41.956, EUR 41.96.
#[test]
fn fertiliser_by_hand() {
    let r = result(r#"{"cn":"3102 10 19","origin":"EG","year":2026,"price":"80"}"#);
    assert_eq!(field(term(&r, "default_value_total"), "value"), "1.390000");
    assert_eq!(field(term(&r, "markup"), "value"), "1%");
    assert_eq!(field(&r, "benchmark"), "0.902000");
    assert_eq!(field(&r, "certificates_per_tonne"), "0.524450");
    assert_eq!(field(&r, "eur_per_tonne"), "41.96");
}

/// Hydrogen (2804 10 00) from Saudi Arabia, 2026, EUR 80: Annex I 13,450 x
/// 1.10 = 14.795; Column B 5,089 x 0.975 = 4.961775; 9.833225 x 80 = 786.658.
#[test]
fn hydrogen_by_hand() {
    let r = result(r#"{"cn":"28041000","origin":"SA","year":2026,"price":"80"}"#);
    assert_eq!(field(&r, "embedded_emissions"), "14.79500000");
    assert_eq!(field(&r, "eur_per_tonne"), "786.66");
    let notes = canonical(r.get("notes").unwrap());
    assert!(
        !notes.contains("indirect"),
        "hydrogen is in Annex II: {notes}"
    );
}

/// Electricity per MWh: no mark-up, no CBAM factor, benchmark or CSCF; the
/// free allocation adjustment is zero by rule. Serbia's Annex III value,
/// 1,041 tCO2/MWh, given by the caller: 1.041 x 80 = EUR 83.28 a MWh.
#[test]
fn electricity_per_mwh() {
    let r = result(
        r#"{"cn":"2716.00.00","origin":"RS","year":2031,"price":"80","emissions":"1.041","emissions_basis":"default"}"#,
    );
    assert_eq!(field(&r, "unit"), "MWh");
    assert_eq!(field(&r, "sector"), "electricity");
    assert_eq!(field(&r, "basis"), "default");
    assert_eq!(field(&r, "eur_per_tonne"), "83.28");
    assert_eq!(r.get("cbam_factor"), Some(&Value::Null));
    assert_eq!(r.get("benchmark_route"), Some(&Value::Null));
    assert_eq!(
        terms(&r),
        [
            "embedded_emissions",
            "free_allocation_adjustment",
            "certificates_per_tonne",
            "price",
            "eur_per_tonne"
        ]
    );
    // Dotted, spaced or plain, and with sector named: the same good.
    for cn in ["27160000", "27 16 00 00", "2716 00 00"] {
        let again = result(&format!(
            r#"{{"cn":"{cn}","origin":"RS","year":2031,"price":"80","emissions":"1.041","emissions_basis":"default","sector":"electricity"}}"#
        ));
        assert_eq!(field(&again, "eur_per_tonne"), "83.28");
    }
    // Actual emissions only up to 550 g CO2/kWh (point 5(c) of Annex IV).
    let ok =
        result(r#"{"cn":"27160000","origin":"RS","year":2026,"price":"80","emissions":"0.55"}"#);
    assert_eq!(field(&ok, "eur_per_tonne"), "44.00");
    assert_eq!(
        error(r#"{"cn":"27160000","origin":"RS","year":2026,"price":"80","emissions":"0.551"}"#),
        ("NotAllowed".into(), "emissions".into())
    );
    assert_eq!(
        error(r#"{"cn":"27160000","origin":"RS","year":2026,"price":"80"}"#),
        ("MissingArgument".into(), "emissions".into())
    );
    for extra in [
        r#""route":"C""#,
        r#""benchmark":"0.1""#,
        r#""indirect_emissions":"0.1""#,
    ] {
        assert_eq!(
            error(&format!(
                r#"{{"cn":"27160000","origin":"RS","year":2026,"price":"80","emissions":"0.4",{extra}}}"#
            ))
            .0,
            "NotAllowed"
        );
    }
}

/// Equations 64 and 65 of 2025/2547: emissions per tonne of clinker or of
/// nitrogen times the content. Monoammonium phosphate (3105 40 00) from
/// Morocco: 5 tCO2e/t N x 0.11 t N/t = 0.55 tCO2e/t; Column B 0,173 x 0.975
/// = 0.168675; 0.381325 x 80 = 30.506, EUR 30.51.
#[test]
fn functional_units() {
    let r = result(
        r#"{"cn":"31054000","origin":"MA","year":2026,"price":"80","emissions":"5","emissions_per":"nitrogen","nitrogen":"0.11"}"#,
    );
    assert_eq!(field(&r, "eur_per_tonne"), "30.51");
    assert_eq!(
        terms(&r)[..3],
        [
            "emissions_per_functional_unit",
            "nitrogen_content",
            "embedded_emissions"
        ]
    );
    let r = result(
        r#"{"cn":"25239000 90","origin":"TR","year":2026,"price":"80","emissions":"0.9","emissions_per":"clinker","clinker":"0.8","indirect_emissions":"0.05"}"#,
    );
    // (0.9 + 0.05) x 0.8 = 0.76; route (A) from Annex I: Column B 0,666 x 0.975.
    assert_eq!(field(&r, "embedded_emissions"), "0.760000000000");
    assert_eq!(field(&r, "benchmark_route"), "A");
    assert_eq!(
        terms(&r)[..4],
        [
            "direct_emissions",
            "indirect_emissions",
            "clinker_content",
            "embedded_emissions"
        ]
    );
    // Refusals: a content out of range, missing, or for the wrong good.
    for (req, want) in [
        (
            r#""emissions":"5","emissions_per":"nitrogen","nitrogen":"0.9""#,
            ("OutOfRange", "nitrogen"),
        ),
        (
            r#""emissions":"5","emissions_per":"nitrogen","nitrogen":"0""#,
            ("OutOfRange", "nitrogen"),
        ),
        (
            r#""emissions":"5","emissions_per":"nitrogen","nitrogen":"-0.1""#,
            ("OutOfRange", "nitrogen"),
        ),
        (
            r#""emissions":"5","emissions_per":"nitrogen""#,
            ("MissingArgument", "nitrogen"),
        ),
        (
            r#""emissions":"5","emissions_per":"nitrogen","nitrogen":null"#,
            ("MissingArgument", "nitrogen"),
        ),
        (
            r#""emissions":"5","nitrogen":"0.2""#,
            ("NotAllowed", "nitrogen"),
        ),
        (
            r#""emissions_per":"nitrogen","nitrogen":"0.2""#,
            ("NotAllowed", "emissions_per"),
        ),
        (
            r#""emissions":"5","emissions_per":"clinker","clinker":"0.5""#,
            ("NotAllowed", "emissions_per"),
        ),
        (
            r#""emissions":"5","emissions_per":"carbon""#,
            ("UnknownChoice", "emissions_per"),
        ),
    ] {
        let text = format!(r#"{{"cn":"31054000","origin":"MA","year":2026,"price":"80",{req}}}"#);
        assert_eq!(
            error(&text),
            (want.0.to_string(), want.1.to_string()),
            "{text}"
        );
    }
    assert_eq!(
        error(
            r#"{"cn":"2523 10 00 90","origin":"TR","year":2026,"price":"80","emissions":"0.9","emissions_per":"clinker","clinker":"0.7"}"#
        ),
        ("OutOfRange".into(), "clinker".into())
    );
    assert_eq!(
        error(
            r#"{"cn":"2523 29 00","origin":"TR","year":2026,"price":"80","emissions":"0.9","emissions_per":"clinker","clinker":"1.2"}"#
        ),
        ("OutOfRange".into(), "clinker".into())
    );
}

/// Indirect emissions are counted only for goods not in Annex II; for the
/// goods of Annex II they are refused, never kept and left out.
#[test]
fn indirect_emissions_scope() {
    for cn in ["72085120", "76011010", "28041000"] {
        assert_eq!(
            error(&format!(
                r#"{{"cn":"{cn}","origin":"TR","year":2026,"price":"80","emissions":"1","indirect_emissions":"0.1"}}"#
            )),
            ("NotAllowed".into(), "indirect_emissions".into())
        );
    }
    // 2601 12 00 (agglomerated iron ore) is iron and steel but not in Annex II.
    let r = result(
        r#"{"cn":"26011200","origin":"TR","year":2026,"price":"80","emissions":"0.2","indirect_emissions":"0.03"}"#,
    );
    assert_eq!(field(&r, "embedded_emissions"), "0.230000");
    // On default values, Annex I's total is direct + indirect only for those
    // goods; for every good of Annex II it equals the direct emissions.
    let listing = euets_rules::data::listing();
    let mut checked = 0;
    for line in listing.lines().filter_map(|l| l.strip_prefix("dv ")) {
        let f: Vec<&str> = line.split(' ').collect();
        let (cn, sector, direct, total) = (f[1], f[2], f[3], f[5]);
        let annex2 = matches!(sector, "iron_and_steel" | "aluminium" | "hydrogen")
            && !cn.starts_with("260112");
        if annex2 && direct.contains('.') && total.contains('.') {
            assert_eq!(direct, total, "{line}");
            checked += 1;
        }
    }
    assert!(checked > 6000, "{checked}");
}

/// The defects listed for another engine, each refused here by name.
#[test]
fn invalid_sector_inputs() {
    let line = |extra: &str| {
        format!(
            r#"{{"lines":[{{"cn":"72139110","origin":"TR","year":2026,"price":"80",{extra}}}]}}"#
        )
    };
    let kind = |text: &str| -> (String, String) {
        let v = parse(&declaration_json(text)).unwrap();
        let e = v
            .get("error")
            .unwrap_or_else(|| panic!("no error: {}", canonical(&v)));
        (field(e, "kind").to_string(), field(e, "param").to_string())
    };
    // Zero and negative mass.
    assert_eq!(
        kind(&line(r#""tonnes":"0""#)),
        ("OutOfRange".into(), "tonnes".into())
    );
    assert_eq!(
        kind(&line(r#""tonnes":"-5""#)),
        ("OutOfRange".into(), "tonnes".into())
    );
    // Electricity in MWh, goods in tonnes.
    let mwh = r#"{"lines":[{"cn":"2716.00.00","origin":"RS","year":2026,"price":"80","emissions":"0.4","mwh":"0"}]}"#;
    assert_eq!(kind(mwh), ("OutOfRange".into(), "mwh".into()));
    let mixed = r#"{"lines":[{"cn":"2716.00.00","origin":"RS","year":2026,"price":"80","emissions":"0.4","tonnes":"5"}]}"#;
    assert_eq!(kind(mixed), ("NotAllowed".into(), "tonnes".into()));
    // A negative price.
    assert_eq!(
        error(r#"{"cn":"72139110","origin":"TR","year":2026,"price":"-80"}"#),
        ("OutOfRange".into(), "price".into())
    );
    // A route the calculation would not use.
    assert_eq!(
        error(
            r#"{"cn":"72139110","origin":"TR","year":2026,"price":"80","emissions":"2","benchmark":"1","route":"C"}"#
        ),
        ("NotAllowed".into(), "route".into())
    );
    assert_eq!(
        error(r#"{"cn":"72139110","origin":"TR","year":2026,"price":"80","route":"C"}"#),
        ("NotAllowed".into(), "route".into())
    );
    // Years outside 2026 to 2034.
    for y in [2025, 2035, 9999] {
        assert_eq!(
            error(&format!(
                r#"{{"cn":"72139110","origin":"TR","year":{y},"price":"80"}}"#
            ))
            .0,
            "YearOutOfRange"
        );
    }
    // A sector that is not the code's, either way.
    assert_eq!(
        error(r#"{"cn":"72139110","origin":"TR","year":2026,"price":"80","sector":"electricity"}"#),
        ("NotAllowed".into(), "sector".into())
    );
    assert_eq!(
        error(
            r#"{"cn":"2716 00 00","origin":"TR","year":2026,"price":"80","emissions":"0.4","sector":"iron_and_steel"}"#
        ),
        ("NotAllowed".into(), "sector".into())
    );
    // 2507 00 80 only as calcined clay.
    assert_eq!(
        error(r#"{"cn":"2507 00 80","origin":"TR","year":2026,"price":"80","emissions":"0.2"}"#),
        ("UnknownCode".into(), "cn".into())
    );
}

/// The README example of OpenCBAM: 100 t of steel wire rod (7213 91 10) from
/// Türkiye, 2026, at EUR 80: 254.100 tCO2e embedded, 121.110 certificates,
/// EUR 9,688.80.
#[test]
fn opencbam_readme_example() {
    let v = parse(&declaration_json(
        r#"{"lines":[{"tonnes":100,"cn":"72139110","origin":"TR","year":2026,"price":80}]}"#,
    ))
    .unwrap();
    assert_eq!(field(&v, "eur"), "9688.80");
    assert_eq!(field(&v, "certificates"), "121.110000");
    let Some(Value::Arr(lines)) = v.get("lines") else {
        panic!("no lines")
    };
    let r = lines[0].get("result").unwrap();
    assert_eq!(field(r, "embedded_emissions"), "2.54100000"); // x 100 t = 254.100
}

#[test]
fn coverage_lists_every_sector() {
    let goods = parse(&cbam_goods_json()).unwrap();
    let Some(Value::Arr(sectors)) = goods.get("sectors") else {
        panic!()
    };
    let names: Vec<&str> = sectors.iter().map(|s| field(s, "sector")).collect();
    assert_eq!(
        names,
        [
            "cement",
            "electricity",
            "fertilisers",
            "iron_and_steel",
            "aluminium",
            "hydrogen"
        ]
    );
    let sources = canonical(&parse(&rule_sources_json()).unwrap());
    for s in ["cement", "fertilisers", "hydrogen"] {
        assert!(sources.contains(&format!("\"{s}\"")), "{s}");
    }
    assert!(sources.contains("not_covered"));
}

/// The rule data of every sector replaced cbam-rules-2026.12.17, whose
/// tables are not carried: a receipt made under it names the version it needs.
#[test]
fn superseded_receipt_version() {
    let v = answer(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#);
    let receipt = canonical(v.get("receipt").unwrap());
    assert!(receipt.contains("cbam-rules-2026.12.18"));
    let old = receipt.replace("cbam-rules-2026.12.18", "cbam-rules-2026.12.17");
    let report = parse(&euets_rules::verify_json(&old)).unwrap();
    assert_eq!(report.get("ok"), Some(&Value::Bool(false)));
    assert_eq!(
        field(&report, "needs_rule_version"),
        "cbam-rules-2026.12.17"
    );
}
