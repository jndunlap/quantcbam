//! Parse, validate and serialize cost requests.

use super::*;

/// Keys accepted by [CostInput::from_json].
pub const COST_KEYS: [&str; 14] = [
    "cn",
    "origin",
    "year",
    "price",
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

fn nearest<'a>(word: &str, choices: &[&'a str]) -> Option<&'a str> {
    // Edit distances bounded by input lengths below isize::MAX.
    #[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
    fn distance(a: &str, b: &str) -> usize {
        let b: Vec<char> = b.chars().collect();
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push(
                    (prev[j] + usize::from(ca != *cb))
                        .min(prev[j + 1] + 1)
                        .min(cur[j] + 1),
                );
            }
            prev = cur;
        }
        prev[b.len()]
    }
    choices
        .iter()
        .map(|c| (distance(word, c), *c))
        .filter(|(d, c)| *d <= 2.max(c.len() / 3))
        .min()
        .map(|(_, c)| c)
}

pub(crate) fn check_keys(
    v: &Value,
    known: &[&'static str],
    what: &'static str,
) -> Result<(), CostError> {
    let Value::Obj(m) = v else {
        return Err(CostError::new(
            "WrongType",
            what,
            "not an object",
            "a JSON object",
            "Pass the inputs as one object.",
        ));
    };
    for k in m.keys() {
        if !known.contains(&k.as_str()) {
            let hint = match nearest(k, known) {
                Some(n) => format!("Did you mean {n}?"),
                None => format!("The inputs are: {}.", known.join(", ")),
            };
            return Err(CostError::new(
                "UnknownArgument",
                what,
                k.clone(),
                format!("one of {}", known.join(", ")),
                hint,
            ));
        }
    }
    Ok(())
}

pub(crate) fn decimal(
    v: Option<&Value>,
    param: &'static str,
    max_scale: u32,
    unit: &str,
) -> Result<Option<Dec>, CostError> {
    let text = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Num(t)) | Some(Value::Str(t)) => t,
        Some(_) => {
            return Err(CostError::new(
                "WrongType",
                param,
                "not a number",
                format!("a decimal number in {unit}"),
                "Write it as a string such as \"80.00\", or a number.",
            ))
        }
    };
    let d = Dec::parse(text, max_scale).map_err(|e| {
        let kind = if e.contains("decimals") {
            "TooPrecise"
        } else {
            "WrongType"
        };
        CostError::new(
            kind,
            param,
            text.clone(),
            format!("a decimal number in {unit} with at most {max_scale} decimals"),
            e,
        )
    })?;
    if d.is_negative() {
        return Err(CostError::new(
            "OutOfRange",
            param,
            text.clone(),
            format!("zero or more, in {unit}"),
            "Negative values are not accepted.",
        ));
    }
    // The input has at most 24 digits. Widening by at most six
    // decimal places keeps the mantissa within i128.
    if param == "price" {
        // Keep the exact input for receipts. Strip only redundant zeros.
        // Parsing bounds the mantissa below 10^30. Padding to cents fits i128.
        return Ok(Some(d.trimmed(2)));
    }
    Ok(Some(d.try_round(max_scale)?))
}

fn text<'a>(v: Option<&'a Value>, param: &'static str, what: &str) -> Result<&'a str, CostError> {
    match v {
        Some(Value::Str(s)) => Ok(s),
        None | Some(Value::Null) => Err(CostError::new(
            "MissingArgument",
            param,
            "nothing",
            what.to_string(),
            format!("Give {param}."),
        )),
        Some(_) => Err(CostError::new(
            "WrongType",
            param,
            "not text",
            what.to_string(),
            "Write it as text.",
        )),
    }
}

/// Reads a CN code: digits, spaces and dots allowed in the input; 8 or 10 digits.
pub(crate) fn read_cn(v: Option<&Value>) -> Result<String, CostError> {
    let raw = text(v, "cn", "a CN code of 8 digits or a TARIC code of 10")?;
    let digits: String = raw.chars().filter(|c| !matches!(c, ' ' | '.')).collect();
    if !digits.bytes().all(|b| b.is_ascii_digit()) || !(digits.len() == 8 || digits.len() == 10) {
        return Err(CostError::new(
            "InvalidCode",
            "cn",
            raw,
            "a CN code of 8 digits or a TARIC code of 10, such as \"7208 51 20\"",
            "The CBAM benchmarks of 2025/2620 are given for 8-digit CN codes; give the full code from the customs declaration.",
        ));
    }
    Ok(digits)
}

pub(crate) fn read_origin(v: Option<&Value>) -> Result<String, CostError> {
    let raw = text(
        v,
        "origin",
        "a country code of two letters (ISO 3166-1 alpha-2)",
    )?;
    let code = raw.trim().to_ascii_uppercase();
    if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_uppercase()) || code == "XX" {
        return Err(CostError::new(
            "InvalidOrigin",
            "origin",
            raw,
            "a country code of two letters (ISO 3166-1 alpha-2), such as \"TR\"",
            "Use the code, not the name: TR for Türkiye, IN for India, CN for China.",
        ));
    }
    if OUTSIDE.contains(&code.as_str()) {
        return Err(CostError::new(
            "OutsideCbam",
            "origin",
            code,
            "a third country within CBAM",
            "Goods of Union origin, and goods originating in Iceland, Liechtenstein, Norway or Switzerland (Annex III, point 1, of Regulation (EU) 2023/956), carry no CBAM cost.",
        ));
    }
    Ok(code)
}

// y is checked to be within 2026..=2034 before the cast.
#[cfg_attr(
    not(test),
    expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)
)]
pub(crate) fn read_year(v: Option<&Value>) -> Result<u16, CostError> {
    let expected = "a production year from 2026 to 2034";
    let y = match v {
        Some(Value::Num(t)) => t.parse::<i64>().ok(),
        None | Some(Value::Null) => {
            return Err(CostError::new(
                "MissingArgument",
                "year",
                "nothing",
                expected,
                "Give year.",
            ))
        }
        _ => None,
    }
    .ok_or_else(|| {
        CostError::new(
            "WrongType",
            "year",
            "not a whole number",
            expected,
            "Write it as a whole number, such as 2027.",
        )
    })?;
    if !(2026..=2034).contains(&y) {
        return Err(CostError::new(
            "YearOutOfRange",
            "year",
            y.to_string(),
            expected,
            "The CBAM factor of Article 10a(1a) of Directive 2003/87/EC is set for 2026 to 2033, and from 2034 no free allocation applies; CBAM certificates are first surrendered for 2026.",
        ));
    }
    Ok(y as u16)
}

pub(crate) fn read_route(v: Option<&Value>) -> Result<Option<Route>, CostError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Str(s)) => Route::from_letter(s.trim().trim_matches(['(', ')'])).map(Some).ok_or_else(|| {
            CostError::new(
                "UnknownChoice",
                "route",
                s.clone(),
                "one of A, B, C, D, E, F, G, H, J, K, L",
                "A: grey clinker / cement, B: white clinker / cement, C: carbon steel BF/BOF, D: DRI/EAF, E: scrap/EAF, F/G/H: low alloy steel, J: high alloy steel, K: primary aluminium, L: secondary aluminium.",
            )
        }),
        Some(_) => Err(CostError::new(
            "WrongType",
            "route",
            "not text",
            "a route letter",
            "Write it as text, such as \"E\".",
        )),
    }
}

fn choice<'a>(
    v: Option<&'a Value>,
    param: &'static str,
    choices: &[&'static str],
    hint: &str,
) -> Result<Option<&'a str>, CostError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Str(s)) if choices.contains(&s.as_str()) => Ok(Some(s.as_str())),
        Some(Value::Str(s)) => Err(CostError::new(
            "UnknownChoice",
            param,
            s.clone(),
            format!("one of {}", choices.join(", ")),
            hint.to_string(),
        )),
        Some(_) => Err(CostError::new(
            "WrongType",
            param,
            "not text",
            format!("one of {}", choices.join(", ")),
            "Write it as text.",
        )),
    }
}

/// A content in (0, max]: a fraction of the good's mass.
fn content(
    v: Option<&Value>,
    param: &'static str,
    max: Dec,
    what: &str,
    hint: &str,
) -> Result<Option<Dec>, CostError> {
    let Some(d) = decimal(v, param, 6, what)? else {
        return Ok(None);
    };
    if d.is_zero() || d > max {
        return Err(CostError::new(
            "OutOfRange",
            param,
            d.to_string(),
            format!("above 0 and at most {max}, in {what}"),
            hint.to_string(),
        ));
    }
    Ok(Some(d))
}

pub(crate) fn read_carbon_price(v: Option<&Value>) -> Result<Option<CarbonPricePaid>, CostError> {
    let v = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    check_keys(v, &["kind", "eur", "reference_price"], "carbon_price_paid")?;
    let kind = text(
        v.get("kind"),
        "carbon_price_paid",
        "kind \"effective\" or \"default\"",
    )?;
    let eur = decimal(v.get("eur"), "carbon_price_paid", 6, "euro")?.ok_or_else(|| {
        CostError::new(
            "MissingArgument",
            "carbon_price_paid",
            "no eur",
            "eur: the carbon price",
            "Give eur.",
        )
    })?;
    let reference_price = decimal(v.get("reference_price"), "carbon_price_paid", 2, "EUR/tCO2e")?
        .filter(|d| !d.is_zero())
        .ok_or_else(|| {
            CostError::new(
                "MissingArgument",
                "carbon_price_paid",
                "no reference_price",
                "reference_price: the yearly reference price of CBAM certificates, above zero",
                "Article 7(3) of Implementing Regulation (EU) 2026/2498: the average of the CBAM certificate prices published for the year of import, rounded to the cent, published by the Commission in the CBAM registry.",
            )
        })?;
    match kind {
        "effective" => Ok(Some(CarbonPricePaid::Effective {
            eur_per_tonne: eur,
            reference_price,
        })),
        "default" => Ok(Some(CarbonPricePaid::Default {
            eur_per_tco2e: eur,
            reference_price,
        })),
        other => Err(CostError::new(
            "UnknownChoice",
            "carbon_price_paid",
            other,
            "kind \"effective\" (EUR per tonne of good, Art. 7(1)) or \"default\" (EUR per tCO2e, Art. 7(2))",
            "See Article 7 of Implementing Regulation (EU) 2026/2498.",
        )),
    }
}

impl CostInput {
    /// Reads and checks inputs from a JSON object.
    pub fn from_json(v: &Value) -> Result<CostInput, CostError> {
        check_keys(v, &COST_KEYS, "inputs")?;
        let input = CostInput {
            cn: read_cn(v.get("cn"))?,
            origin: read_origin(v.get("origin"))?,
            year: read_year(v.get("year"))?,
            price: decimal(v.get("price"), "price", PRICE_SCALE, "EUR per certificate")?.ok_or_else(|| {
                CostError::new(
                    "MissingArgument",
                    "price",
                    "nothing",
                    "the CBAM certificate price in euro",
                    "Give price, such as 75.36 (the Commission's price for 2026 Q1), or take it from a Market.",
                )
            })?,
            emissions: decimal(v.get("emissions"), "emissions", 6, "tCO2e per tonne")?,
            benchmark: decimal(v.get("benchmark"), "benchmark", 6, "tCO2e per tonne")?,
            route: read_route(v.get("route"))?,
            carbon_price_paid: read_carbon_price(v.get("carbon_price_paid"))?,
            sector: choice(
                v.get("sector"),
                "sector",
                &["cement", "electricity", "fertilisers", "iron_and_steel", "aluminium", "hydrogen"],
                "The sectors of Annex I to Regulation (EU) 2023/956. The sector follows from the CN code; give it only to have it checked.",
            )?
            .and_then(Sector::from_name),
            emissions_per: match choice(
                v.get("emissions_per"),
                "emissions_per",
                &["good", "clinker", "nitrogen"],
                "Article 4 of Implementing Regulation (EU) 2025/2547: tonnes of good, tonnes of clinker (cement of 2523 10 00 to 2523 90 00) or nitrogen (2808 00 00, 2814, 3105).",
            )? {
                None | Some("good") => Per::Good,
                Some("clinker") => Per::Clinker,
                _ => Per::Nitrogen,
            },
            clinker: content(
                v.get("clinker"),
                "clinker",
                Dec::new(1, 0),
                "tonnes of clinker per tonne of good",
                "The clinker content is a share of the good's mass: above 0 and at most 1 (0.75 for 75 %).",
            )?,
            nitrogen: content(
                v.get("nitrogen"),
                "nitrogen",
                tonnes(crate::data::NITROGEN_FRACTION_MAX_MILLIONTHS),
                "tonnes of nitrogen per tonne of good",
                "The nitrogen content is a share of the good's mass (0.46 for urea at 46 %); no CBAM good holds more than anhydrous ammonia, 0.8225.",
            )?,
            indirect_emissions: decimal(v.get("indirect_emissions"), "indirect_emissions", 6, "tCO2e per unit of emissions_per")?,
            emissions_basis: match choice(
                v.get("emissions_basis"),
                "emissions_basis",
                &["actual", "default"],
                "actual: verified actual emissions; default: a default value of Annex III to 2025/2621 for electricity, given by the caller.",
            )? {
                Some("default") => Basis::Default,
                _ => Basis::Actual,
            },
        };
        input.check()?;
        Ok(input)
    }

    pub(super) fn check(&self) -> Result<(), CostError> {
        if self.emissions.is_none() {
            for (param, given) in [
                ("emissions_per", self.emissions_per != Per::Good),
                ("clinker", self.clinker.is_some()),
                ("nitrogen", self.nitrogen.is_some()),
                ("indirect_emissions", self.indirect_emissions.is_some()),
                ("emissions_basis", self.emissions_basis != Basis::Actual),
            ] {
                if given {
                    return Err(CostError::new(
                        "NotAllowed",
                        param,
                        "a value with default emissions",
                        "nothing unless emissions are given",
                        "It describes the emissions given with emissions=; on the default values of Annex I to Implementing Regulation (EU) 2025/2621 (per tonne of good, indirect emissions included where they count) it would not be used, and is refused rather than shown as used.",
                    ));
                }
            }
            for (param, given) in [
                ("benchmark", self.benchmark.is_some()),
                ("route", self.route.is_some()),
            ] {
                if given {
                    return Err(CostError::new(
                        "NotAllowed",
                        param,
                        "a value with default emissions",
                        "nothing when emissions are default values",
                        "Article 3 of Implementing Regulation (EU) 2025/2620: on default values the adjustment uses the default CBAM benchmark of the route Annex I gives the origin. Give emissions to use actual data.",
                    ));
                }
            }
            if let Some(CarbonPricePaid::Effective { .. }) = self.carbon_price_paid {
                return Err(CostError::new(
                    "NotAllowed",
                    "carbon_price_paid",
                    "kind effective with default emissions",
                    "kind default when emissions are default values",
                    "Article 9(4) of Regulation (EU) 2023/956: \"Where the embedded emissions are determined on the basis of default values, a reduction may be claimed only by a reference to yearly default carbon prices.\"",
                ));
            }
        }
        if self.route.is_some() && self.benchmark.is_some() {
            return Err(CostError::new(
                "NotAllowed",
                "route",
                "a route with benchmark=",
                "route or benchmark, not both",
                "The route selects a default benchmark of Column B of point 5.3 of 2025/2620; with a benchmark from actual data it would not be used, and is refused rather than shown as used.",
            ));
        }
        for (param, per, given) in [
            ("clinker", Per::Clinker, self.clinker.is_some()),
            ("nitrogen", Per::Nitrogen, self.nitrogen.is_some()),
        ] {
            if given && self.emissions_per != per {
                return Err(CostError::new(
                    "NotAllowed",
                    param,
                    format!("{param} with emissions_per={}", self.emissions_per.name()),
                    format!("{param} only with emissions_per=\"{param}\""),
                    format!("The content converts emissions per tonne of {param} to emissions per tonne of good (Annex III to 2025/2547); with emissions per {} it would not be used.", self.emissions_per.name()),
                ));
            }
            if !given && self.emissions_per == per {
                return Err(CostError::new(
                    "MissingArgument",
                    param,
                    "nothing",
                    format!("the {param} content, tonnes per tonne of good"),
                    format!("Emissions per tonne of {param} need the {param} content of the good to give emissions per tonne of good (Equation {} of 2025/2547).", if per == Per::Clinker { 64 } else { 65 }),
                ));
            }
        }
        Ok(())
    }

    /// The inputs as canonical JSON values (decimals as fixed-scale strings).
    pub fn to_json(&self) -> Value {
        let dec = |d: Option<Dec>| d.map_or(Value::Null, |d| Value::str(d.to_string()));
        let mut out = obj([
            ("cn", Value::str(&self.cn)),
            ("origin", Value::str(&self.origin)),
            ("year", Value::int(self.year as i64)),
            ("price", Value::str(self.price.to_string())),
            ("emissions", dec(self.emissions)),
            ("benchmark", dec(self.benchmark)),
            (
                "route",
                self.route.map_or(Value::Null, |r| Value::str(r.letter())),
            ),
            (
                "carbon_price_paid",
                self.carbon_price_paid
                    .as_ref()
                    .map_or(Value::Null, CarbonPricePaid::to_json),
            ),
        ]);
        // Omitting unused sector fields preserves existing receipt digests.
        if let Value::Obj(m) = &mut out {
            let mut put = |k: &str, v: Value| {
                m.insert(k.to_string(), v);
            };
            if let Some(s) = self.sector {
                put("sector", Value::str(s.name()));
            }
            if self.emissions_per != Per::Good {
                put("emissions_per", Value::str(self.emissions_per.name()));
            }
            if let Some(c) = self.clinker {
                put("clinker", Value::str(c.to_string()));
            }
            if let Some(n) = self.nitrogen {
                put("nitrogen", Value::str(n.to_string()));
            }
            if let Some(i) = self.indirect_emissions {
                put("indirect_emissions", Value::str(i.to_string()));
            }
            if self.emissions_basis == Basis::Default {
                put("emissions_basis", Value::str("default"));
            }
        }
        out
    }
}

impl CarbonPricePaid {
    fn to_json(&self) -> Value {
        let (kind, amount, reference) = match self {
            Self::Effective {
                eur_per_tonne,
                reference_price,
            } => ("effective", eur_per_tonne, reference_price),
            Self::Default {
                eur_per_tco2e,
                reference_price,
            } => ("default", eur_per_tco2e, reference_price),
        };
        obj([
            ("kind", Value::str(kind)),
            ("eur", Value::str(amount.to_string())),
            ("reference_price", Value::str(reference.to_string())),
        ])
    }
}
