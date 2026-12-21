//! Hand calculations, table-wide checks, batch parity and receipt verification.

use euets_rules::cost::{cost, CostInput};
use euets_rules::dec::Dec;
use euets_rules::json::{canonical, parse, Value};
use euets_rules::{
    cost_batch_json, cost_json, exporter_sheet_json, rule_sources_json, verify_json,
};

fn result(text: &str) -> Value {
    let v = parse(&cost_json(text)).unwrap();
    assert!(v.get("error").is_none(), "{}", canonical(&v));
    v.get("result").unwrap().clone()
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("no {k}"))
}

fn error_kind(text: &str) -> String {
    let v = parse(&cost_json(text)).unwrap();
    field(v.get("error").expect("an error"), "kind").to_string()
}

/// Hot-rolled coil (CN 7208 51 20) from Türkiye, 2026, at the Commission's
/// 2026 Q1 price of EUR 75.36.
///
/// 1. Annex I (2025/2621 as replaced by 2026/1740), table Türkiye, row 7208:
///    total emissions 2,428 tCO2e/t; production route (C), BF/BOF.
/// 2. Mark-up for iron and steel in 2026: 10 %. E = 2.428 x 1.10 = 2.6708.
/// 3. Point 5.3 of 2025/2620, CN 7208 51 20, Column B, (C): 1,370.
/// 4. CBAM factor 2026: 97,5 %. CSCF 2026: 100 % (2026/1862).
///    SEFA = 0.975 x 1 x 1.370 = 1.33575.
/// 5. Certificates = 2.6708 - 1.33575 = 1.33505 a tonne.
/// 6. Cost = 1.33505 x 75.36 = 100.609368, so EUR 100.61 a tonne.
#[test]
fn turkiye_hot_rolled_coil_2026() {
    let r = result(r#"{"cn":"7208 51 20","origin":"TR","year":2026,"price":"75.36"}"#);
    assert_eq!(field(&r, "origin_table"), "TR");
    assert_eq!(field(&r, "basis"), "default");
    assert_eq!(field(&r, "embedded_emissions"), "2.67080000");
    assert_eq!(field(&r, "benchmark"), "1.370000");
    assert_eq!(field(&r, "benchmark_route"), "C");
    assert_eq!(field(&r, "cbam_factor"), "0.9750");
    assert_eq!(field(&r, "cscf"), "1.0000");
    assert_eq!(
        Dec::parse(field(&r, "free_allocation_adjustment"), 20).unwrap(),
        Dec::parse("1.33575", 6).unwrap()
    );
    assert_eq!(field(&r, "certificates_per_tonne"), "1.335050");
    assert_eq!(field(&r, "eur_per_tonne"), "100.61");
}

/// The same coil in 2027 at an illustrative EUR 80.00:
/// E = 2.428 x 1.20 = 2.9136; SEFA = 0.95 x 1.370 = 1.3015;
/// certificates = 1.6121; cost = 1.6121 x 80 = 128.968, so EUR 128.97.
#[test]
fn turkiye_hot_rolled_coil_2027() {
    let r = result(r#"{"cn":"72085120","origin":"tr","year":2027,"price":80}"#);
    assert_eq!(field(&r, "embedded_emissions"), "2.91360000");
    assert_eq!(field(&r, "certificates_per_tonne"), "1.612100");
    assert_eq!(field(&r, "eur_per_tonne"), "128.97");
}

/// Unwrought non-alloy aluminium slabs (CN 7601 10 10) from India, 2026, EUR 75.36.
///
/// 1. Annex I, table India, row 7601: total 1,870 (direct only: Annex II of
///    Regulation 2023/956); route (K), primary aluminium.
/// 2. Mark-up 10 %: E = 1.870 x 1.10 = 2.057.
/// 3. Point 5.3, 7601 10 10, Column B, (K): 1,423.
/// 4. SEFA = 0.975 x 1 x 1.423 = 1.387425.
/// 5. Certificates = 2.057 - 1.387425 = 0.669575.
/// 6. Cost = 0.669575 x 75.36 = 50.459172, so EUR 50.46.
#[test]
fn india_primary_aluminium_2026() {
    let r = result(r#"{"cn":"7601 10 10","origin":"IN","year":2026,"price":"75.36"}"#);
    assert_eq!(field(&r, "embedded_emissions"), "2.05700000");
    assert_eq!(field(&r, "benchmark"), "1.423000");
    assert_eq!(field(&r, "benchmark_route"), "K");
    assert_eq!(field(&r, "certificates_per_tonne"), "0.669575");
    assert_eq!(field(&r, "eur_per_tonne"), "50.46");
}

/// China, same good: E = 3.000 x 1.10 = 3.3; certificates = 3.3 - 1.387425
/// = 1.912575; cost = 1.912575 x 75.36 = 144.131652, so EUR 144.13.
#[test]
fn china_primary_aluminium_2026() {
    let r = result(r#"{"cn":"76011010","origin":"CN","year":2026,"price":"75.36"}"#);
    assert_eq!(field(&r, "certificates_per_tonne"), "1.912575");
    assert_eq!(field(&r, "eur_per_tonne"), "144.13");
}

/// Actual emissions of 1.900 for the Turkish coil in 2026, route (C):
/// certificates = 1.9 - 1.33575 = 0.56425; cost = 0.56425 x 75.36 = 42.52188.
#[test]
fn actual_overrides_default() {
    let r =
        result(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36","emissions":"1.9"}"#);
    assert_eq!(field(&r, "basis"), "actual");
    assert_eq!(field(&r, "certificates_per_tonne"), "0.564250");
    assert_eq!(field(&r, "eur_per_tonne"), "42.52");
}

/// Article 7(1) of 2026/2498: an effective carbon price of EUR 12.50 a
/// tonne of good against a reference price of EUR 77.65 removes 12.50/77.65
/// certificates. Cost = (0.56425 - 12.5/77.65) x 75.36
/// = (0.56425 x 77.65 - 12.5) x 75.36 / 77.65 = 31.3140125 x 75.36 / 77.65
/// = 30.3905... so EUR 30.39.
#[test]
fn article_7_deduction() {
    let r = result(
        r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36","emissions":"1.9",
            "carbon_price_paid":{"kind":"effective","eur":"12.50","reference_price":"77.65"}}"#,
    );
    assert_eq!(field(&r, "carbon_price_reduction"), "0.160979");
    assert_eq!(field(&r, "eur_per_tonne"), "30.39");
    // A default carbon price applies to default values (Art. 9(4)); an effective one does not.
    assert_eq!(
        error_kind(
            r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36",
                "carbon_price_paid":{"kind":"effective","eur":"12.50","reference_price":"77.65"}}"#
        ),
        "NotAllowed"
    );
}

#[test]
fn annex_i_country_fallback() {
    // Not listed in Annex I: 'Other countries and territories' (7208: 4,049).
    let r = result(r#"{"cn":"72085120","origin":"AF","year":2026,"price":"75.36"}"#);
    assert_eq!(field(&r, "origin_table"), "XX");
    assert_eq!(field(&r, "embedded_emissions"), "4.45390000");
    // Listed, but the row shows '-' (Taiwan stainless after 2026/1740): the same fallback, noted.
    let r = result(r#"{"cn":"72191100","origin":"TW","year":2026,"price":"75.36"}"#);
    assert_eq!(field(&r, "origin_table"), "XX");
    let notes = canonical(r.get("notes").unwrap());
    assert!(notes.contains("shows no value"), "{notes}");
}

#[test]
fn refusals_name_the_input_and_the_fix() {
    // Electricity: its default values (Annex III to 2025/2621) are the caller's.
    assert_eq!(
        error_kind(r#"{"cn":"2716 00 00","origin":"TR","year":2026,"price":"75"}"#),
        "MissingArgument"
    );
    assert_eq!(
        error_kind(r#"{"cn":"7208","origin":"TR","year":2026,"price":"75"}"#),
        "InvalidCode"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"NO","year":2026,"price":"75"}"#),
        "OutsideCbam"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"Turkey","year":2026,"price":"75"}"#),
        "InvalidOrigin"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2035,"price":"75"}"#),
        "YearOutOfRange"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2031,"price":"75"}"#),
        "BenchmarkNotSet"
    );
    assert_eq!(
        error_kind(
            r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36","emissions":"0.1234567"}"#
        ),
        "TooPrecise"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"-1"}"#),
        "OutOfRange"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2026}"#),
        "MissingArgument"
    );
    let v = parse(&cost_json(
        r#"{"cn":"72085120","origin":"TR","year":2026,"prise":"75"}"#,
    ))
    .unwrap();
    let e = v.get("error").unwrap();
    assert_eq!(field(e, "kind"), "UnknownArgument");
    assert!(field(e, "hint").contains("price"));
}

#[test]
fn from_2034_there_is_no_adjustment() {
    let r = result(r#"{"cn":"72085120","origin":"TR","year":2034,"price":"100"}"#);
    assert_eq!(field(&r, "cbam_factor"), "0.0000");
    assert_eq!(field(&r, "certificates_per_tonne"), "3.156400");
    assert_eq!(field(&r, "eur_per_tonne"), "315.64");
}

#[test]
fn term_and_row_sources() {
    let sources = parse(&rule_sources_json()).unwrap();
    let known: Vec<String> = match sources.get("sources").unwrap() {
        Value::Arr(a) => a.iter().map(|s| field(s, "id").to_string()).collect(),
        _ => unreachable!(),
    };
    for s in match sources.get("sources").unwrap() {
        Value::Arr(a) => a.clone(),
        _ => unreachable!(),
    } {
        for k in ["act", "provision", "date", "url", "retrieved"] {
            assert!(!field(&s, k).is_empty(), "{k}");
        }
    }
    let r = result(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#);
    let Value::Arr(terms) = r.get("terms").unwrap() else {
        unreachable!()
    };
    for t in terms {
        let Value::Arr(ss) = t.get("sources").unwrap() else {
            unreachable!()
        };
        assert!(!ss.is_empty());
        for s in ss {
            let s = s.as_str().unwrap();
            assert!(s == "input" || known.iter().any(|k| k == s), "{s}");
        }
    }
    let Value::Arr(tables) = sources.get("tables").unwrap() else {
        unreachable!()
    };
    for t in tables {
        if let Some(src) = t.get("source") {
            assert!(known.iter().any(|k| k == src.as_str().unwrap()));
        }
        if let Some(Value::Arr(rows)) = t.get("rows") {
            for row in rows {
                assert!(known.iter().any(|k| k == field(row, "source")));
                assert!(!field(row, "row").is_empty());
            }
        }
    }
}

#[test]
fn cbam_factor_falls_every_year_and_ends_at_zero_in_2034() {
    let sources = parse(&rule_sources_json()).unwrap();
    let Value::Arr(tables) = sources.get("tables").unwrap() else {
        unreachable!()
    };
    let factor = tables
        .iter()
        .find(|t| field(t, "name") == "cbam_factor")
        .unwrap();
    let Value::Arr(rows) = factor.get("rows").unwrap() else {
        unreachable!()
    };
    let values: Vec<(i64, Dec)> = rows
        .iter()
        .map(|r| {
            let Value::Num(y) = r.get("year").unwrap() else {
                unreachable!()
            };
            (
                y.parse().unwrap(),
                Dec::parse(field(r, "value"), 4).unwrap(),
            )
        })
        .collect();
    assert_eq!(values.first().unwrap().0, 2026);
    assert_eq!(values.last().unwrap(), &(2034, Dec::new(0, 4)));
    for w in values.windows(2) {
        assert_eq!(w[1].0, w[0].0 + 1, "no gap");
        assert!(w[1].1 < w[0].1, "falls each year");
    }
    let expected = [
        "0.9750", "0.9500", "0.9000", "0.7750", "0.5150", "0.3900", "0.2650", "0.1400", "0.0000",
    ];
    let got: Vec<String> = values.iter().map(|v| v.1.to_string()).collect();
    assert_eq!(got, expected);
}

/// Over every benchmark row, a spread of origins and every computable year:
/// the cost is never negative, never falls when the price rises, and is
/// exactly certificates x price rounded; and only named refusals occur.
#[test]
fn properties_over_the_shipped_tables() {
    let sources = parse(&rule_sources_json()).unwrap();
    let _ = sources;
    let cns: Vec<String> = euets_rules::data::listing()
        .lines()
        .filter_map(|l| l.strip_prefix("bm "))
        .map(|l| l.split(' ').next().unwrap().to_string())
        .collect();
    assert!(cns.len() > 500);
    let origins = [
        "TR", "IN", "CN", "UA", "RU", "KR", "VN", "BR", "EG", "AF", "TW", "US", "ZA", "XK",
    ];
    let allowed = [
        "NoDefaultValue",
        "AmbiguousBenchmark",
        "CodeTooShort",
        "UnknownChoice",
    ];
    let (mut ok, mut refused) = (0, 0);
    for (i, cn) in cns.iter().enumerate() {
        for origin in origins.iter().skip(i % 3).step_by(2) {
            for year in [2026u16, 2027, 2028, 2030, 2034] {
                let mut last = None;
                for price in ["0", "1.00", "55.55", "75.36", "150.01"] {
                    let inp =
                        CostInput::new(cn.clone(), *origin, year, Dec::parse(price, 2).unwrap());
                    match cost(&inp) {
                        Ok(c) => {
                            ok += 1;
                            assert!(!c.eur_per_tonne.is_negative());
                            assert!(!c.certificates.is_negative());
                            if let Some(prev) = last {
                                assert!(c.eur_per_tonne >= prev, "{cn} {origin} {year}");
                            }
                            last = Some(c.eur_per_tonne);
                            let approx = c.certificates.times(inp.price);
                            let diff = approx.minus(c.eur_per_tonne);
                            // Certificates are shown to 6 decimals, so the cost agrees to within a cent.
                            assert!(
                                diff.round(2).mantissa().abs() <= 1,
                                "{cn} {origin} {year} {price}"
                            );
                        }
                        Err(e) => {
                            refused += 1;
                            // 2507 00 80 is in CBAM only as TARIC 2507 00 80 80.
                            let scope = cn == "25070080" && e.kind == "UnknownCode";
                            assert!(
                                allowed.contains(&e.kind) || scope,
                                "{cn} {origin} {year}: {e}"
                            );
                        }
                    }
                }
            }
        }
    }
    assert!(ok > 10 * refused, "ok {ok}, refused {refused}");
}

#[test]
fn bulk_equals_row_by_row() {
    let rows = [
        r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#,
        r#"{"cn":"72085120","origin":"IN","year":2027,"price":"80"}"#,
        r#"{"cn":"76011010","origin":"CN","year":2028,"price":"80"}"#,
        r#"{"cn":"99999999","origin":"CN","year":2028,"price":"80"}"#,
        r#"{"cn":"72142000","origin":"UA","year":2030,"price":"90.10","emissions":"1.2"}"#,
    ];
    let batch = parse(&cost_batch_json(&format!("[{}]", rows.join(",")))).unwrap();
    let Value::Arr(items) = batch else { panic!() };
    assert_eq!(items.len(), rows.len());
    for (row, item) in rows.iter().zip(items) {
        assert_eq!(canonical(&item), cost_json(row));
    }
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    let a = cost_json(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#);
    let b = cost_json(r#"{ "price": 75.36, "year": 2026, "origin": "tr", "cn": "7208.51.20" }"#);
    assert_eq!(a, b);
}

fn receipt() -> Value {
    let v = parse(&cost_json(
        r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#,
    ))
    .unwrap();
    v.get("receipt").unwrap().clone()
}

fn set(v: &mut Value, path: &[&str], new: Value) {
    let Value::Obj(m) = v else { panic!() };
    if path.len() == 1 {
        m.insert(path[0].to_string(), new);
    } else {
        set(m.get_mut(path[0]).unwrap(), &path[1..], new);
    }
}

fn mismatched(report: &str) -> Vec<String> {
    let r = parse(report).unwrap();
    let Value::Arr(ms) = r.get("mismatches").unwrap() else {
        panic!()
    };
    ms.iter().map(|m| field(m, "field").to_string()).collect()
}

#[test]
fn receipt_reports_tampered_fields() {
    let good = receipt();
    let report = parse(&verify_json(&canonical(&good))).unwrap();
    assert_eq!(
        report.get("ok"),
        Some(&Value::Bool(true)),
        "{}",
        canonical(&report)
    );

    let cases: Vec<(&[&str], Value, &str)> = vec![
        (&["inputs", "year"], Value::int(2027), "inputs"),
        (&["inputs", "price"], Value::str("75.37"), "inputs"),
        (&["inputs", "origin"], Value::str("IN"), "inputs"),
        (&["inputs_digest"], Value::str("00"), "inputs_digest"),
        (
            &["result", "eur_per_tonne"],
            Value::str("100.60"),
            "result.eur_per_tonne",
        ),
        (
            &["result", "certificates_per_tonne"],
            Value::str("1.0"),
            "result.certificates_per_tonne",
        ),
        (&["rules", "rows"], Value::Arr(vec![]), "rules.rows"),
        (&["rules", "digest"], Value::str("ab"), "rules.digest"),
        (
            &["engine", "version"],
            Value::str("9.9.9"),
            "engine.version",
        ),
        (&["engine", "build"], Value::str("other"), "engine.build"),
        (&["kind"], Value::str("cbam_exporter_row"), "kind"),
        (&["digest"], Value::str("00"), "digest"),
    ];
    for (path, new, name) in cases {
        let mut bad = good.clone();
        set(&mut bad, path, new);
        let report = verify_json(&canonical(&bad));
        assert!(report.contains("\"ok\":false"), "{path:?}: {report}");
        let names = mismatched(&report);
        assert!(names.iter().any(|n| n == name), "{path:?}: {names:?}");
    }

    let mut other = good.clone();
    set(
        &mut other,
        &["rules", "version"],
        Value::str("cbam-rules-2027.01.01"),
    );
    let report = parse(&verify_json(&canonical(&other))).unwrap();
    assert_eq!(
        field(&report, "needs_rule_version"),
        "cbam-rules-2027.01.01"
    );
}

#[test]
fn exporter_default_vs_actual() {
    let sheet = parse(&exporter_sheet_json(
        r#"{"cn":"72085120","origin":"TR","emissions":"1.9","prices":{"2026":"75.36","2027":"80","2031":"80"},"years":[2026,2027,2031]}"#,
    ))
    .unwrap();
    let Value::Arr(rows) = sheet.get("rows").unwrap() else {
        panic!()
    };
    assert_eq!(rows.len(), 3);
    let r2026 = rows[0].get("result").unwrap();
    // 100.61 on default values, 42.52 on actual emissions of 1.9.
    assert_eq!(field(r2026, "saving_eur_per_tonne"), "58.09");
    let receipt = rows[0].get("receipt").unwrap();
    assert!(verify_json(&canonical(receipt)).contains("\"ok\":true"));
    assert_eq!(
        field(rows[2].get("error").unwrap(), "kind"),
        "BenchmarkNotSet"
    );
}

#[test]
fn price_rounds_once() {
    let at = |price: &str| {
        result(&format!(
            r#"{{"cn":"72085120","origin":"TR","year":2026,"price":{price}}}"#
        ))
    };
    let base = at("\"75.36\"");
    // Trailing zeros and exponent notation, as text or as a JSON number: the same price, the same result.
    for same in [
        "\"75.360\"",
        "\"75.3600000\"",
        "\"7.536e1\"",
        "7.536e1",
        "75.36",
        "\"7536E-2\"",
    ] {
        let r = at(same);
        assert_eq!(
            field(&r, "eur_per_tonne"),
            field(&base, "eur_per_tonne"),
            "{same}"
        );
        assert_eq!(field(&r, "price"), "75.36", "{same}");
    }
    // An average or a forward with more decimals: rounded once, half away from zero, to the cent, and said.
    let r = at("\"80.1250\"");
    assert_eq!(field(&r, "price"), "80.13");
    let exact = Dec::parse(field(&r, "certificates_per_tonne"), 6).unwrap();
    let _ = exact;
    let rounded = at("\"80.13\"");
    assert_eq!(field(&r, "eur_per_tonne"), field(&rounded, "eur_per_tonne"));
    let notes = format!("{:?}", r.get("notes"));
    assert!(
        notes.contains("rounded once, half away from zero, to 80.13"),
        "{notes}"
    );
    assert!(format!("{:?}", base.get("notes"))
        .find("rounded once")
        .is_none());
    // Its receipt keeps the price as given, and rerunning it gives the same bytes.
    let answer = parse(&cost_json(
        r#"{"cn":"72085120","origin":"TR","year":2026,"price":"80.1250"}"#,
    ))
    .unwrap();
    let receipt = answer.get("receipt").unwrap();
    assert_eq!(field(receipt.get("inputs").unwrap(), "price"), "80.125"); // as given, in its one written form
    let report = parse(&euets_rules::verify_json(&euets_rules::json::canonical(
        receipt,
    )))
    .unwrap();
    assert_eq!(report.get("ok"), Some(&Value::Bool(true)), "{report:?}");
    // Still refused: more than twelve decimals, and nonsense.
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.1234567890123"}"#),
        "TooPrecise"
    );
    assert_eq!(
        error_kind(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75,36"}"#),
        "WrongType"
    );
}

#[test]
fn declaration_rounds_once() {
    let one = result(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#);
    let per_tonne = Dec::parse(field(&one, "eur_per_tonne"), 2).unwrap();
    let total = parse(&euets_rules::declaration_json(
        r#"{"lines":[{"tonnes":"10000","cn":"72085120","origin":"TR","year":2026,"price":"75.36"}]}"#,
    ))
    .unwrap();
    let eur = Dec::parse(field(&total, "eur"), 2).unwrap();
    let certificates = Dec::parse(field(&total, "certificates"), 6).unwrap();
    // Exact certificates per tonne x 10,000 x 75.36, rounded once; the certificates are exact here (no Art. 9 division).
    assert_eq!(
        eur,
        certificates.times(Dec::parse("75.36", 2).unwrap()).round(2)
    );
    assert_ne!(
        eur,
        per_tonne.times(Dec::parse("10000", 0).unwrap()),
        "the rounded per-tonne cost times the mass differs"
    );
    let whole = Dec::parse(field(&total, "certificates_whole"), 0).unwrap();
    assert!(whole >= certificates && whole.minus(certificates) < Dec::parse("1", 0).unwrap());
    // Two lines: the total is the sum of the exact lines, rounded once.
    let two = parse(&euets_rules::declaration_json(
        r#"{"lines":[{"tonnes":"10000","cn":"72085120","origin":"TR","year":2026,"price":"75.36"},
                     {"tonnes":"2500.5","cn":"76011010","origin":"CN","year":2026,"price":"75.36"}]}"#,
    ))
    .unwrap();
    let Some(Value::Arr(lines)) = two.get("lines") else {
        panic!("no lines")
    };
    assert_eq!(lines.len(), 2);
    assert!(lines.iter().all(|l| l.get("receipt").is_some()));
    // A bad line names itself.
    let bad = parse(&euets_rules::declaration_json(
        r#"{"lines":[{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}]}"#,
    ))
    .unwrap();
    assert_eq!(field(bad.get("error").unwrap(), "kind"), "MissingArgument");
}

#[test]
fn one_cent_reference_and_overflow() {
    // A one-cent denominator has mantissa 1, but its value is not 1 EUR.
    // With no payment and one tonne the declaration must equal the unit cost.
    let one = result(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#);
    let total = parse(&euets_rules::declaration_json(
        r#"{"lines":[{"tonnes":"1","cn":"72085120","origin":"TR","year":2026,"price":"75.36",
                     "carbon_price_paid":{"kind":"default","eur":"0","reference_price":"0.01"}}]}"#,
    ))
    .unwrap();
    assert_eq!(field(&total, "eur"), field(&one, "eur_per_tonne"));
    let huge = parse(&euets_rules::declaration_json(
        r#"{"lines":[{"tonnes":"1e29","cn":"72085120","origin":"TR","year":2026,"price":"75.36"}]}"#,
    )).unwrap();
    assert_eq!(field(huge.get("error").unwrap(), "kind"), "InvalidInput");
}
