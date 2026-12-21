//! Product-level CBAM [cost] from dated [data] with replayable [receipts](receipt).
//! The `*_json` functions expose the same calculations to the C interface.
//! All tables are compiled in. Calculations use [dec::Dec].

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )
)]
#![deny(missing_docs)]

pub mod cost;
pub mod data;
pub mod dec;
pub mod json;
pub mod receipt;
pub mod sha256;

use cost::{CarbonPricePaid, CostError, CostInput};
use dec::Dec;
use json::{canonical, obj, parse, Value};

/// The cost of a good, as `{"result", "receipt"}` or `{"error"}`.
pub fn cost_value(inputs: &Value) -> Value {
    match cost_receipt(inputs) {
        Ok((result, receipt)) => obj([("result", result), ("receipt", receipt)]),
        Err(e) => obj([("error", e.to_json())]),
    }
}

fn cost_receipt(inputs: &Value) -> Result<(Value, Value), CostError> {
    let input = CostInput::from_json(inputs)?;
    let c = cost::cost(&input)?;
    let result = c.to_json();
    let receipt = receipt::make("cbam_cost", input.to_json(), result.clone(), c.rows.clone());
    Ok((result, receipt))
}

fn not_json(e: String) -> Value {
    obj([(
        "error",
        obj([
            ("kind", Value::str("InvalidInput")),
            ("param", Value::str("request")),
            ("got", Value::str("text that is not JSON")),
            ("expected", Value::str("a JSON object")),
            ("hint", Value::str(&e)),
            (
                "message",
                Value::str(format!("the request is not JSON: {e}")),
            ),
        ]),
    )])
}

/// [cost_value] from and to JSON text.
///
/// ```
/// use euets_rules::{cost_json, receipt, json::{canonical, parse, Value}};
/// let answer = parse(&cost_json(r#"{"cn":"72085120","origin":"TR","year":2026,"price":"75.36"}"#))?;
/// let result = answer.get("result").ok_or("missing result")?;
/// assert_eq!(result.get("eur_per_tonne").and_then(Value::as_str), Some("100.61"));
/// let proof = canonical(answer.get("receipt").ok_or("missing receipt")?);
/// assert_eq!(receipt::verify(&proof).get("ok"), Some(&Value::Bool(true)));
/// # Ok::<(), String>(())
/// ```
pub fn cost_json(request: &str) -> String {
    canonical(&match parse(request) {
        Ok(v) => cost_value(&v),
        Err(e) => not_json(e),
    })
}

/// Return one result and receipt or error per input row, in request order.
pub fn cost_batch_json(rows: &str) -> String {
    canonical(&match parse(rows) {
        Ok(Value::Arr(items)) => Value::Arr(items.iter().map(cost_value).collect()),
        Ok(_) => not_json("the batch is a JSON array of input objects".into()),
        Err(e) => not_json(e),
    })
}

const SHEET_KNOWN: [&str; 15] = [
    "cn",
    "origin",
    "years",
    "price",
    "prices",
    "emissions",
    "benchmark",
    "route",
    "carbon_price_paid",
    "sector",
    "emissions_per",
    "clinker",
    "nitrogen",
    "indirect_emissions",
    "emissions_basis",
];

/// One exporter row: the cost on default values and on the exporter's
/// actual emissions, the same good, origin, year and price.
fn exporter_row(inputs: &Value) -> Result<(Value, Value), CostError> {
    let actual = CostInput::from_json(inputs)?;
    if actual.emissions.is_none() {
        return Err(CostError {
            kind: "MissingArgument",
            param: "emissions",
            got: "nothing".into(),
            expected: "the exporter's actual specific embedded emissions, tCO2e per tonne".into(),
            hint:
                "An exporter sheet compares default values with actual emissions; give emissions=."
                    .into(),
        });
    }
    let default = CostInput {
        carbon_price_paid: match &actual.carbon_price_paid {
            Some(CarbonPricePaid::Default { .. }) => actual.carbon_price_paid.clone(),
            _ => None,
        },
        sector: actual.sector,
        ..CostInput::new(
            actual.cn.clone(),
            actual.origin.clone(),
            actual.year,
            actual.price,
        )
    };
    let d = cost::cost(&default)?;
    let a = cost::cost(&actual)?;
    let saving = d.eur_per_tonne.try_minus(a.eur_per_tonne)?;
    let saving_certs = d.certificates.try_minus(a.certificates)?;
    let mut rows = d.rows.clone();
    for r in &a.rows {
        if !rows.contains(r) {
            rows.push(r.clone());
        }
    }
    let result = obj([
        ("year", Value::int(actual.year as i64)),
        ("default", d.to_json()),
        ("actual", a.to_json()),
        ("saving_eur_per_tonne", Value::str(saving.to_string())),
        ("saving_certificates_per_tonne", Value::str(saving_certs.to_string())),
        (
            "basis",
            Value::str("Article 7(2) of Regulation (EU) 2023/956: embedded emissions are determined on actual emissions or by reference to default values. Actual emissions must be verified by an accredited verifier (Article 8(1)); this library takes the exporter's figure as given and does not verify it. Default values carry the mark-up of Annex I to Implementing Regulation (EU) 2025/2621 (10 % in 2026, 20 % in 2027, 30 % from 2028 for cement, iron and steel, aluminium and hydrogen; 1 % for fertilisers)."),
        ),
    ]);
    let receipt = receipt::make("cbam_exporter_row", actual.to_json(), result.clone(), rows);
    Ok((result, receipt))
}

/// Compare default and actual costs by year. Errors stay on the affected row.
/// Supply `cn`, `origin`, `emissions` in tCO2e/t and either one EUR `price`
/// or a `prices` map by year. `years` defaults to 2026 through 2034.
/// Optional inputs include `benchmark`, `route` and `carbon_price_paid`.
pub fn exporter_sheet_value(request: &Value) -> Value {
    if let Err(e) = cost::check_keys(request, &SHEET_KNOWN, "inputs") {
        return obj([("error", e.to_json())]);
    }
    let years: Vec<Value> = match request.get("years") {
        None | Some(Value::Null) => (2026..=2034).map(Value::int).collect(),
        Some(Value::Arr(ys)) => ys.clone(),
        Some(_) => {
            return obj([(
                "error",
                CostError {
                    kind: "WrongType",
                    param: "years",
                    got: "not a list".into(),
                    expected: "a list of years".into(),
                    hint: "Give years as a list, such as [2026, 2027].".into(),
                }
                .to_json(),
            )])
        }
    };
    let mut out = Vec::new();
    for y in years {
        let price = match (request.get("price"), request.get("prices")) {
            (Some(p), None) => Some(p.clone()),
            (None, Some(Value::Obj(m))) => {
                let key = match &y {
                    Value::Num(t) => t.clone(),
                    _ => String::new(),
                };
                m.get(&key).cloned()
            }
            _ => None,
        };
        let mut inputs = std::collections::BTreeMap::new();
        for k in cost::COST_KEYS {
            if k == "year" || k == "price" {
                continue;
            }
            if let Some(v) = request.get(k) {
                inputs.insert(k.to_string(), v.clone());
            }
        }
        inputs.insert("year".to_string(), y.clone());
        if let Some(p) = price {
            inputs.insert("price".to_string(), p);
        }
        out.push(match exporter_row(&Value::Obj(inputs)) {
            Ok((result, receipt)) => obj([("result", result), ("receipt", receipt)]),
            Err(e) => obj([("year", y), ("error", e.to_json())]),
        });
    }
    obj([("rows", Value::Arr(out))])
}

/// [exporter_sheet_value] from and to JSON text.
pub fn exporter_sheet_json(request: &str) -> String {
    canonical(&match parse(request) {
        Ok(v) => exporter_sheet_value(&v),
        Err(e) => not_json(e),
    })
}

/// Reruns a receipt's calculation: the fresh receipt, or the refusal. None for an unknown kind.
pub(crate) fn rerun(kind: &str, inputs: &Value) -> Option<Result<Value, CostError>> {
    match kind {
        "cbam_cost" => Some(cost_receipt(inputs).map(|(_, r)| r)),
        "cbam_exporter_row" => Some(exporter_row(inputs).map(|(_, r)| r)),
        _ => None,
    }
}

/// Verifies a receipt given as JSON text; the report as JSON text.
pub fn verify_json(receipt_text: &str) -> String {
    canonical(&receipt::verify(receipt_text))
}

/// Total the `lines` of a declaration, retaining each result and receipt.
/// Each line adds `tonnes` (`mwh` for electricity) to a [cost_value] request.
/// Quantities must be positive with at most six decimal places.
///
/// Multiply by mass before rounding. Article 9 divisions retain twelve decimals.
/// Round total EUR to cents, half away from zero. `eur_rounded_lines` sums
/// individually rounded lines for reconciliation. Show `certificates` and
/// `embedded_emissions` (tCO2e) to six decimals. Rounding `certificates_whole`
/// up is a policy choice pending a published Registry convention.
pub fn declaration_value(request: &Value) -> Value {
    declaration(request).unwrap_or_else(|e| obj([("error", e.to_json())]))
}

fn declaration(request: &Value) -> Result<Value, CostError> {
    let Some(Value::Arr(lines)) = request.get("lines") else {
        return Err(CostError::new(
            "WrongType",
            "lines",
            "not a list",
            "a list of cost requests, each with tonnes",
            "Pass {\"lines\": [{\"tonnes\": 10000, \"cn\": \"72085120\", \"origin\": \"TR\", \"year\": 2026, \"price\": 75.36}]}.",
        ));
    };
    if lines.is_empty() {
        return Err(CostError::new(
            "MissingArgument",
            "lines",
            "an empty list",
            "at least one line",
            "Give one line a good.",
        ));
    }
    let mut out = Vec::new();
    let (mut certificates, mut eur) = (Dec::new(0, 0), Dec::new(0, 0));
    let mut eur_lines = Dec::new(0, 2);
    let mut embedded = Dec::new(0, 0);
    let mut notes: Vec<Value> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Value::Obj(fields) = line else {
            return Err(CostError::new(
                "WrongType",
                "lines",
                "a line that is not an object",
                "an object a line",
                format!("Line {i} is not an object."),
            ));
        };
        let mut request = fields.clone();
        let electricity =
            matches!(request.get("cn"), Some(Value::Str(cn)) if cost::is_electricity(cn));
        let (param, other, what) = if electricity {
            ("mwh", "tonnes", "the electricity in MWh")
        } else {
            ("tonnes", "mwh", "the mass of the good in tonnes")
        };
        if request.contains_key(other) {
            return Err(CostError::new(
                "NotAllowed",
                other,
                format!("{other} on line {i}"),
                if electricity { "mwh: electricity is declared in MWh" } else { "tonnes: goods other than electricity are declared by mass" },
                "Article 4 of Implementing Regulation (EU) 2025/2547: the functional unit of electricity is energy (kWh), of every other good its mass.",
            ));
        }
        let quantity = cost::decimal(
            request.remove(param).as_ref(),
            param,
            6,
            if electricity { "MWh" } else { "tonnes" },
        )?
        .ok_or_else(|| {
            CostError::new(
                "MissingArgument",
                param,
                "nothing",
                what,
                format!("Line {i} has no {param}."),
            )
        })?;
        if quantity.is_zero() {
            return Err(CostError::new(
                "OutOfRange",
                param,
                format!("0 on line {i}"),
                format!("above 0: {what}"),
                "A declaration line declares a quantity imported; a line of nothing is an error in the input, refused rather than counted as zero.",
            ));
        }
        let request = Value::Obj(request);
        let (input, c) = match CostInput::from_json(&request)
            .and_then(|input| cost::cost(&input).map(|c| (input, c)))
        {
            Ok(both) => both,
            Err(e) => {
                let mut e = e.to_json();
                if let Value::Obj(m) = &mut e {
                    m.insert("line".into(), Value::count(i));
                }
                return Ok(obj([("error", e)]));
            }
        };
        let (numerator, denominator) = c.exact;
        let one = denominator == Dec::new(1, 0);
        let line_certificates = if one {
            numerator.try_times(quantity)?
        } else {
            notes.push(Value::str(format!("line {i} has an Art. 9 reduction: its certificates are carried to twelve decimals before the sum")));
            Dec::try_div_round(numerator.try_times(quantity)?, denominator, 12)?
        };
        let line_eur = line_certificates.try_times(c.price)?;
        embedded = embedded.try_plus(c.emissions.try_times(quantity)?)?;
        certificates = certificates.try_plus(line_certificates)?;
        eur = eur.try_plus(line_eur)?;
        eur_lines = eur_lines.try_plus(line_eur.try_round(2)?)?;
        let result = c.to_json();
        let receipt = receipt::make("cbam_cost", input.to_json(), result.clone(), c.rows.clone());
        out.push(obj([
            (param, Value::str(quantity.to_string())),
            (
                "certificates",
                Value::str(line_certificates.try_round(6)?.to_string()),
            ),
            ("eur", Value::str(line_eur.try_round(2)?.to_string())),
            ("result", result),
            ("receipt", receipt),
        ]));
    }
    let whole = {
        let down = certificates.try_round(0)?;
        if down < certificates {
            down.try_plus(Dec::new(1, 0))?
        } else {
            down
        }
    };
    notes.push(Value::str("the total is exact certificates times price, rounded once to the cent; certificates_whole rounds the exact certificates up to whole ones (a POLICY CHOICE: the Registry's rounding is not published)"));
    Ok(obj([
        ("lines", Value::Arr(out)),
        (
            "certificates",
            Value::str(certificates.try_round(6)?.to_string()),
        ),
        (
            "certificates_whole",
            Value::str(whole.try_round(0)?.to_string()),
        ),
        ("eur", Value::str(eur.try_round(2)?.to_string())),
        ("eur_rounded_lines", Value::str(eur_lines.to_string())),
        (
            "embedded_emissions",
            Value::str(embedded.try_round(6)?.to_string()),
        ),
        ("notes", Value::Arr(notes)),
    ]))
}

/// [declaration_value] from and to JSON text.
pub fn declaration_json(request: &str) -> String {
    canonical(&match parse(request) {
        Ok(v) => declaration_value(&v),
        Err(e) => not_json(e),
    })
}

/// Return default [cost::cost] terms at zero price for each `{cn, origin, year}` row.
/// Results preserve input order and include a list of candidates or a row error.
/// Each candidate includes its code, sector, terms and rule rows or a named error.
///
/// Expand four- to seven-digit CN prefixes against the benchmark table.
/// Where Annex I to 2025/2621 splits a CN code, return every TARIC variant.
/// The caller chooses among matches when trade statistics lack that detail.
pub fn demand_terms_json(request: &str) -> String {
    let rows = match parse(request) {
        Ok(Value::Arr(rows)) => rows,
        Ok(_) => return canonical(&not_json("expected a JSON array".to_string())),
        Err(e) => return canonical(&not_json(e)),
    };
    let one = |row: &Value| -> Value {
        let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_string);
        let year = row.get("year").and_then(|v| match v {
            Value::Num(n) => n.parse::<u16>().ok(),
            _ => None,
        });
        let (Some(cn), Some(origin), Some(year)) = (text("cn"), text("origin"), year) else {
            return not_json(
                "each row needs cn and origin as text and year as a whole number".to_string(),
            );
        };
        if !(cn.len() >= 4 && cn.len() <= 8 && cn.bytes().all(|b| b.is_ascii_digit())) {
            return not_json(format!("cn must be 4 to 8 digits; got {cn}"));
        }
        let mut eight: Vec<&str> = data::BENCHMARKS
            .iter()
            .map(|b| b.cn)
            .filter(|c| c.starts_with(cn.as_str()))
            .collect();
        eight.dedup();
        if eight.is_empty() && cn.len() == 8 {
            eight.push(cn.as_str());
        }
        // An 8-digit code that Annex I gives only on 10-digit TARIC codes
        // (white and grey clinker and cement, calcined clay: 2026/1740,
        // recitals 42 and 46) stands for each of them, in the act's order.
        let mut codes: Vec<&str> = Vec::new();
        for code in eight {
            let mut taric: Vec<&str> = data::DEFAULT_VALUES
                .iter()
                .filter(|r| r.country == "XX" && r.cn.len() == 10 && r.cn.starts_with(code))
                .map(|r| r.cn)
                .collect();
            taric.dedup();
            if taric.is_empty() {
                codes.push(code);
            } else {
                codes.extend(taric);
            }
        }
        let candidates = codes
            .into_iter()
            .map(|code| {
                let input = CostInput::new(code, origin.clone(), year, Dec::new(0, 2));
                match cost::cost(&input) {
                    Ok(c) => obj([
                        ("cn", Value::str(code)),
                        ("sector", Value::str(c.sector.name())),
                        (
                            "terms",
                            Value::Obj(
                                c.terms
                                    .iter()
                                    .map(|t| (t.name.to_string(), Value::str(&t.value)))
                                    .collect(),
                            ),
                        ),
                        ("rows", Value::Arr(c.rows.iter().map(Value::str).collect())),
                    ]),
                    Err(e) => obj([("cn", Value::str(code)), ("error", e.to_json())]),
                }
            })
            .collect();
        obj([("candidates", Value::Arr(candidates))])
    };
    canonical(&Value::Arr(rows.iter().map(one).collect()))
}

/// The rule-data version: `{"version", "law_as_of", "digest", "versions"}` as JSON text.
pub fn rule_data_version_json() -> String {
    let v = data::current_version();
    canonical(&obj([
        ("version", Value::str(v.id)),
        ("law_as_of", Value::str(v.law_as_of)),
        ("digest", Value::str(data::data_digest())),
        (
            "versions",
            Value::Arr(
                data::VERSIONS
                    .iter()
                    .map(|v| {
                        obj([
                            ("version", Value::str(v.id)),
                            ("law_as_of", Value::str(v.law_as_of)),
                            ("change", Value::str(v.change)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ]))
}

/// Every legal source, and the tables with their sizes and sources, as JSON text.
// Compiled version list is nonempty.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
pub fn rule_sources_json() -> String {
    let sources = data::SOURCES
        .iter()
        .map(|s| {
            obj([
                ("id", Value::str(s.id)),
                ("act", Value::str(s.act)),
                ("provision", Value::str(s.provision)),
                ("date", Value::str(s.date)),
                ("url", Value::str(s.url)),
                ("retrieved", Value::str(s.retrieved)),
                ("supplies", Value::str(s.supplies)),
            ])
        })
        .collect();
    let year_rows = |rows: &[(u16, u32)], source: &str, id: &str| {
        Value::Arr(
            rows.iter()
                .map(|(y, v)| {
                    obj([
                        ("year", Value::int(*y as i64)),
                        ("value", Value::str(Dec::new(*v as i128, 4).to_string())),
                        ("source", Value::str(source)),
                        ("row", Value::str(format!("{id}/{y}"))),
                    ])
                })
                .collect(),
        )
    };
    let mut markups = Vec::new();
    for s in [
        data::Sector::IronSteel,
        data::Sector::Aluminium,
        data::Sector::Cement,
        data::Sector::Fertilisers,
        data::Sector::Hydrogen,
    ] {
        for y in [2026u16, 2027, 2028] {
            let Some(percent) = data::markup_pct(s, y) else {
                continue;
            };
            markups.push(obj([
                ("sector", Value::str(s.name())),
                (
                    "year",
                    Value::str(if y == 2028 {
                        "2028 and onwards".to_string()
                    } else {
                        y.to_string()
                    }),
                ),
                ("percent", Value::int(percent as i64)),
                ("source", Value::str("ir-2025-2621-annex1")),
                (
                    "row",
                    Value::str(format!("markup/2025-2621-annex1/{}/{y}", s.name())),
                ),
            ]));
        }
    }
    let countries = data::COUNTRIES
        .iter()
        .map(|(iso, name, a, b)| {
            obj([
                ("code", Value::str(*iso)),
                ("name_in_act", Value::str(*name)),
                ("rows", Value::count(b - a)),
            ])
        })
        .collect();
    let v = data::current_version();
    canonical(&obj([
        ("version", Value::str(v.id)),
        ("digest", Value::str(data::data_digest())),
        (
            "tables",
            Value::Arr(vec![
                obj([
                    ("name", Value::str("default_values")),
                    ("rows", Value::count(data::DEFAULT_VALUES.len())),
                    ("sectors", tabled_sectors()),
                    ("source", Value::str("ir-2025-2621-annex1")),
                    ("row_id", Value::str("dv/2025-2621-annex1/<country>/<code>")),
                    ("countries", Value::Arr(countries)),
                ]),
                obj([
                    ("name", Value::str("benchmarks")),
                    ("rows", Value::count(data::BENCHMARKS.len())),
                    ("sectors", tabled_sectors()),
                    ("source", Value::str("ir-2025-2620-annex-5")),
                    (
                        "row_id",
                        Value::str("bm/2025-2620-annex5.3/<cn>/B/<route>/<years>"),
                    ),
                ]),
                obj([
                    ("name", Value::str("cbam_factor")),
                    (
                        "rows",
                        year_rows(
                            &data::REMAINING_FREE_ALLOCATION_SHARE_BP,
                            "dir-2003-87-art10a-1a",
                            "cbam_factor/2003-87-art10a-1a",
                        ),
                    ),
                ]),
                obj([
                    ("name", Value::str("cscf")),
                    (
                        "rows",
                        year_rows(&data::CSCF, "dec-2026-1862-art1", "cscf/2026-1862"),
                    ),
                ]),
                obj([
                    ("name", Value::str("markup")),
                    ("rows", Value::Arr(markups)),
                ]),
            ]),
        ),
        ("sources", Value::Arr(sources)),
        ("not_covered", not_covered()),
    ]))
}

/// The sectors with rows in the compiled default values and benchmarks, as named in results.
fn tabled_sectors() -> Value {
    Value::Arr(
        data::Sector::ALL
            .into_iter()
            .filter(|s| {
                data::DEFAULT_VALUES.iter().any(|r| r.sector == *s)
                    && data::BENCHMARKS.iter().any(|r| r.sector == *s)
            })
            .map(|s| Value::str(s.name()))
            .collect(),
    )
}

/// What the law has that the rule data does not carry, and why.
fn not_covered() -> Value {
    let item = |what: &str, source: &str, why: &str, instead: &str| {
        obj([
            ("what", Value::str(what)),
            ("source", Value::str(source)),
            ("why", Value::str(why)),
            ("instead", Value::str(instead)),
        ])
    };
    Value::Arr(vec![
        item(
            "default values for imported electricity (Annex III to Implementing Regulation (EU) 2025/2621)",
            "ir-2025-2621-art1",
            "IEA data the Official Journal marks CC BY-NC-SA 4.0: further use or redistribution for non-commercial purposes only",
            "the caller gives the value: emissions= with emissions_basis=\"default\" (cost per MWh)",
        ),
        item(
            "default emission factors for indirect emissions (Annex II to Implementing Regulation (EU) 2025/2621)",
            "ir-2025-2621-art1",
            "IEA data under the same licence notice; the default values of Annex I already include indirect emissions where they count",
            "the caller gives actual indirect emissions with indirect_emissions= (cement, fertilisers, 2601 12 00 only)",
        ),
        item(
            "supplementary units of the CN as functional units of the fertilisers of Article 4(4)(b) of Implementing Regulation (EU) 2025/2547",
            "ir-2025-2547-art4",
            "the units of Regulation (EEC) No 2658/87 are not transcribed here",
            "emissions per tonne of good for those codes; per tonne of nitrogen for 2808 00 00, 2814 and 3105",
        ),
        item(
            "the free allocation adjustment from actual data with precursors (point 3 of the Annex to 2025/2620) and the weighted benchmark of mixed cements (point 5.2.1)",
            "ir-2025-2620-annex-4",
            "needs installation data a product-level cost does not have",
            "benchmark= from actual data, or the default benchmark of Column B",
        ),
    ])
}

/// The CBAM goods the rule data covers: by sector, the CN codes, the rows
/// of each table, the unit, whether indirect emissions count and what the
/// actual emissions may be given per; and what is not covered. JSON text.
pub fn cbam_goods_json() -> String {
    let sectors = data::Sector::ALL
        .into_iter()
        .map(|s| {
            let mut codes: Vec<&str> = data::BENCHMARKS
                .iter()
                .filter(|b| b.sector == s)
                .map(|b| b.cn)
                .collect();
            if s == data::Sector::Electricity {
                codes.push(data::ELECTRICITY_CN);
            }
            codes.dedup();
            let per: Vec<Value> = match s {
                data::Sector::Cement => vec![Value::str("good"), Value::str("clinker")],
                data::Sector::Fertilisers => vec![Value::str("good"), Value::str("nitrogen")],
                _ => vec![Value::str("good")],
            };
            obj([
                ("sector", Value::str(s.name())),
                (
                    "unit",
                    Value::str(if s == data::Sector::Electricity {
                        "MWh"
                    } else {
                        "t"
                    }),
                ),
                (
                    "cn_codes",
                    Value::Arr(codes.into_iter().map(Value::str).collect()),
                ),
                (
                    "default_value_rows",
                    Value::count(
                        data::DEFAULT_VALUES
                            .iter()
                            .filter(|r| r.sector == s)
                            .count(),
                    ),
                ),
                (
                    "benchmark_rows",
                    Value::count(data::BENCHMARKS.iter().filter(|r| r.sector == s).count()),
                ),
                (
                    "default_values",
                    Value::str(if s == data::Sector::Electricity {
                        "the caller's (Annex III to 2025/2621 is not compiled)"
                    } else {
                        "compiled (Annex I to 2025/2621 as replaced by 2026/1740)"
                    }),
                ),
                (
                    "indirect_emissions_count",
                    Value::str(match s {
                        data::Sector::Cement | data::Sector::Fertilisers => "yes",
                        data::Sector::IronSteel => "only for 2601 12 00",
                        _ => "no",
                    }),
                ),
                (
                    "free_allocation",
                    Value::Bool(s != data::Sector::Electricity),
                ),
                ("emissions_per", Value::Arr(per)),
            ])
        })
        .collect();
    canonical(&obj([
        ("version", Value::str(data::current_version().id)),
        ("digest", Value::str(data::data_digest())),
        ("sectors", Value::Arr(sectors)),
        ("not_covered", not_covered()),
    ]))
}
