//! CBAM cost per tonne of goods or MWh of electricity.
//!
//! ```text
//! E     = verified emissions or Annex I total default * (1 + mark-up)
//! SEFA  = CBAM factor * CSCF * benchmark                 (2025/2620, Eq. 6)
//! R     = EFF_CP / RefPrice or DCP * E / RefPrice       (2026/2498, Art. 7)
//! N     = max(0, E - SEFA - R)
//! cost  = N * certificate price
//! ```
//!
//! Keep R as a fraction until rounding certificates to six decimals and
//! cost to cents independently. Electricity uses caller-supplied defaults
//! without mark-up or free allocation. Annex II to 2023/956 determines
//! which goods count indirect emissions. For clinker and nitrogen inputs
//! see Equations 64 and 65 of 2025/2547.

use crate::data::{
    self, markup_pct, tonnes, Cell, Route, Sector, BENCHMARKS, COUNTRIES, CSCF, DEFAULT_VALUES,
    OUTSIDE, REMAINING_FREE_ALLOCATION_SHARE_BP,
};
use crate::dec::Dec;
use crate::json::{obj, Value};

/// A refused input: what, the value given, what was expected, and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostError {
    /// The error's name: `UnknownCode`, `NoDefaultValue`, `YearOutOfRange` and so on.
    pub kind: &'static str,
    /// The input it is about.
    pub param: &'static str,
    /// What was given.
    pub got: String,
    /// What is accepted.
    pub expected: String,
    /// How to fix it, citing the rule where there is one.
    pub hint: String,
}

impl From<crate::dec::ArithmeticError> for CostError {
    fn from(e: crate::dec::ArithmeticError) -> Self {
        Self::new(
            "InvalidInput",
            "inputs",
            e.to_string(),
            "valid decimal amounts within the arithmetic range",
            "Check magnitudes and decimal places.",
        )
    }
}

impl CostError {
    pub(crate) fn new(
        kind: &'static str,
        param: &'static str,
        got: impl Into<String>,
        expected: impl Into<String>,
        hint: impl Into<String>,
    ) -> CostError {
        CostError {
            kind,
            param,
            got: got.into(),
            expected: expected.into(),
            hint: hint.into(),
        }
    }

    /// As JSON: `{"kind", "param", "got", "expected", "hint", "message"}`.
    pub fn to_json(&self) -> Value {
        obj([
            ("kind", Value::str(self.kind)),
            ("param", Value::str(self.param)),
            ("got", Value::str(&self.got)),
            ("expected", Value::str(&self.expected)),
            ("hint", Value::str(&self.hint)),
            ("message", Value::str(self.to_string())),
        ])
    }
}

impl std::fmt::Display for CostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} must be {}; got {}. {}",
            self.param, self.expected, self.got, self.hint
        )
    }
}

/// The carbon price paid in the country of origin (Art. 9 of Regulation (EU) 2023/956).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CarbonPricePaid {
    /// Article 7(1) of 2026/2498: the effective carbon price in euro per
    /// tonne of good, from the certification report. Actual emissions only.
    Effective {
        /// EUR per tonne of good.
        eur_per_tonne: Dec,
        /// The yearly reference price of CBAM certificates, EUR/tCO2e.
        reference_price: Dec,
    },
    /// Article 7(2) of 2026/2498: a default carbon price the Commission makes
    /// available, in euro per tonne CO2e, applied to the declared emissions.
    Default {
        /// EUR per tonne CO2e.
        eur_per_tco2e: Dec,
        /// The yearly reference price of CBAM certificates, EUR/tCO2e.
        reference_price: Dec,
    },
}

/// What given actual emissions are per: Article 4 of Implementing Regulation
/// (EU) 2025/2547 (functional units).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Per {
    /// A tonne of good (a MWh of electricity): the general rule, Article 4(2).
    Good,
    /// A tonne of clinker in cement, Article 4(5); with the clinker content.
    Clinker,
    /// A tonne of nitrogen in fertilisers of 2808 00 00, 2814 and 3105,
    /// Article 4(4)(a) (kilograms there; the same ratio); with the nitrogen content.
    Nitrogen,
}

impl Per {
    /// The name used in requests.
    pub fn name(self) -> &'static str {
        match self {
            Per::Good => "good",
            Per::Clinker => "clinker",
            Per::Nitrogen => "nitrogen",
        }
    }
}

/// Where a given emissions figure comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Actual emissions (verified, Article 8(1)).
    Actual,
    /// A default value the caller read from an annex this library does not
    /// compile: Annex III to 2025/2621, for electricity only.
    Default,
}

/// One calculation's inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CostInput {
    /// CN code (8 digits) or TARIC code (10 digits).
    pub cn: String,
    /// Country of origin, ISO 3166-1 alpha-2.
    pub origin: String,
    /// Production year (presumed to be the year of import).
    pub year: u16,
    /// CBAM certificate price, EUR, exactly as given (any exact decimal: a
    /// published price has two decimals; an average or a forward may have
    /// more). [cost] rounds it once to the cent, half away from zero, before
    /// anything else uses it, and says so in the result's notes.
    pub price: Dec,
    /// Actual specific embedded emissions, tCO2e/t, six decimals. None: default values.
    pub emissions: Option<Dec>,
    /// Benchmark from actual data (point 3 of the Annex to 2025/2620), before
    /// the CBAM factor and CSCF, tCO2e/t. Actual emissions only.
    pub benchmark: Option<Dec>,
    /// Production route selecting the Column B benchmark when emissions are actual.
    pub route: Option<Route>,
    /// Carbon price paid in the country of origin.
    pub carbon_price_paid: Option<CarbonPricePaid>,
    /// The sector the caller names; checked against the CN code, never used in its place.
    pub sector: Option<Sector>,
    /// What `emissions` and `indirect_emissions` are per.
    pub emissions_per: Per,
    /// Clinker content, tonnes of clinker per tonne of good, with `Per::Clinker`.
    pub clinker: Option<Dec>,
    /// Nitrogen content, tonnes of nitrogen per tonne of good, with `Per::Nitrogen`.
    pub nitrogen: Option<Dec>,
    /// Actual specific indirect embedded emissions, per the same unit as
    /// `emissions`, which are then the direct ones. Only for goods not in
    /// Annex II to Regulation (EU) 2023/956.
    pub indirect_emissions: Option<Dec>,
    /// Whether `emissions` are actual or a default value given by the caller (electricity).
    pub emissions_basis: Basis,
}

impl CostInput {
    /// A request on default values, every option unset.
    pub fn new(
        cn: impl Into<String>,
        origin: impl Into<String>,
        year: u16,
        price: Dec,
    ) -> CostInput {
        CostInput {
            cn: cn.into(),
            origin: origin.into(),
            year,
            price,
            emissions: None,
            benchmark: None,
            route: None,
            carbon_price_paid: None,
            sector: None,
            emissions_per: Per::Good,
            clinker: None,
            nitrogen: None,
            indirect_emissions: None,
            emissions_basis: Basis::Actual,
        }
    }
}

/// One term of a result, for explain().
#[derive(Debug, Clone)]
pub struct Term {
    /// Short name.
    pub name: &'static str,
    /// Exact value as text.
    pub value: String,
    /// Unit.
    pub unit: &'static str,
    /// Source ids (see `data::SOURCES`), or `input`.
    pub sources: Vec<&'static str>,
    /// Rule-row id, if the value comes from a table row.
    pub row: Option<String>,
    /// What the rule says, briefly.
    pub note: String,
}

/// A calculation's result.
#[derive(Debug, Clone)]
pub struct Cost {
    /// The inputs, normalised.
    pub input: CostInput,
    /// `default` or `actual`.
    pub basis: &'static str,
    /// The sector of the good.
    pub sector: Sector,
    /// The unit the per-unit figures are per: `t` (a tonne of good) or `MWh` (electricity).
    pub unit: &'static str,
    /// The origin table used: the origin's own or `XX` (Other countries and territories).
    pub origin_table: String,
    /// Embedded emissions used, tCO2e/t, exact.
    pub emissions: Dec,
    /// CBAM benchmark used, tCO2e/t (None in 2034 and later: no free allocation).
    pub benchmark: Option<Dec>,
    /// Route of the benchmark, if any.
    pub benchmark_route: Option<Route>,
    /// CBAM factor, exact (None for electricity: no free allocation to adjust).
    pub remaining_free_allocation_share: Option<Dec>,
    /// Cross-sectoral correction factor (None when not needed).
    pub cscf: Option<Dec>,
    /// Specific embedded free allocation, tCO2e/t, exact.
    pub sefa: Dec,
    /// Art. 9 reduction, certificates per tonne, rounded to six decimals (display).
    pub reduction: Option<Dec>,
    /// Certificates per tonne, rounded to six decimals.
    pub certificates: Dec,
    /// True if the difference was negative and set to zero.
    pub floored: bool,
    /// Cost in euro per tonne, rounded to the cent.
    pub eur_per_tonne: Dec,
    /// The certificates per tonne, exact, as numerator and denominator (the
    /// denominator is 1 unless an Art. 9 reduction divides by a reference
    /// price): what a declaration total multiplies by the tonnes.
    pub exact: (Dec, Dec),
    /// The price used: the price given, rounded to the cent.
    pub price: Dec,
    /// Every term with its source.
    pub terms: Vec<Term>,
    /// Ids of every rule row used.
    pub rows: Vec<String>,
    /// Notes on simplifications in force for this result.
    pub notes: Vec<String>,
}

/// The most decimals a price may be given with. It is rounded to the cent
/// for the calculation.
pub const PRICE_SCALE: u32 = 12;

mod input;
pub use input::COST_KEYS;
pub(crate) use input::{check_keys, decimal};

fn country_rows(iso: &str) -> Option<&'static [data::Dv]> {
    COUNTRIES
        .iter()
        .find(|c| c.0 == iso)
        .map(|&(_, _, a, b)| &DEFAULT_VALUES[a..b])
}

/// The longest row of a table whose code begins the given code.
fn longest(rows: &'static [data::Dv], cn: &str) -> Option<&'static data::Dv> {
    rows.iter()
        .filter(|r| cn.starts_with(r.cn))
        .max_by_key(|r| r.cn.len())
}

struct DefaultValue {
    row: &'static data::Dv,
    table: &'static str,
    total: Dec,
    consulted: Vec<String>,
    why_other: Option<String>,
}

fn dv_id(r: &data::Dv) -> String {
    format!("dv/2025-2621-annex1/{}/{}", r.country, r.cn)
}

fn default_value(cn: &str, origin: &str) -> Result<DefaultValue, CostError> {
    let mut consulted = Vec::new();
    let mut why_other = None;
    if let Some(rows) = country_rows(origin) {
        match longest(rows, cn) {
            Some(r) => match r.total {
                Cell::V(g) => {
                    return Ok(DefaultValue {
                        row: r,
                        table: r.country,
                        total: tonnes(g),
                        consulted,
                        why_other,
                    })
                }
                Cell::SeeBelow => return Err(too_short(cn, origin)),
                Cell::Dash | Cell::NotApplicable => {
                    consulted.push(dv_id(r));
                    why_other = Some(format!(
                        "{origin} is listed in Annex I but its row {} shows no value ('-'); Annex I: \"the default value for the respective good from the table 'Other countries and territories' needs to be selected\"",
                        r.cn
                    ));
                }
            },
            None => {
                if rows
                    .iter()
                    .any(|r| r.cn.starts_with(cn) && r.cn.len() > cn.len())
                {
                    return Err(too_short(cn, origin));
                }
                why_other = Some(format!(
                    "{origin}'s table in Annex I has no row for {cn}; Annex I: where no value is provided the table 'Other countries and territories' is used"
                ));
            }
        }
    } else {
        why_other = Some(format!(
            "{origin} is not listed in Annex I; Annex I: \"Where a country or territory is not explicitly listed, the default value for the respective good from the table 'Other countries and territories' needs to be selected\""
        ));
    }
    let other = country_rows("XX").ok_or_else(|| no_default(cn, origin))?;
    match longest(other, cn) {
        Some(r) => match r.total {
            Cell::V(g) => Ok(DefaultValue {
                row: r,
                table: "XX",
                total: tonnes(g),
                consulted,
                why_other,
            }),
            Cell::SeeBelow => Err(too_short(cn, origin)),
            Cell::Dash | Cell::NotApplicable => Err(no_default(cn, origin)),
        },
        None => {
            if other
                .iter()
                .any(|r| r.cn.starts_with(cn) && r.cn.len() > cn.len())
            {
                Err(too_short(cn, origin))
            } else {
                Err(no_default(cn, origin))
            }
        }
    }
}

/// The TARIC codes under `cn` that the origin's table or 'Other countries and territories' gives a row for, sorted.
pub(crate) fn taric_codes(cn: &str, origin: &str) -> Vec<&'static str> {
    let mut codes: Vec<&'static str> = [country_rows(origin), country_rows("XX")]
        .into_iter()
        .flatten()
        .flat_map(|rows| rows.iter())
        .filter(|r| r.cn.starts_with(cn) && r.cn.len() > cn.len())
        .map(|r| r.cn)
        .collect();
    codes.sort_unstable();
    codes.dedup();
    codes
}

fn too_short(cn: &str, origin: &str) -> CostError {
    let codes = taric_codes(cn, origin);
    CostError::new(
        "CodeTooShort",
        "cn",
        cn,
        format!("one of the TARIC codes {}", codes.join(", ")),
        format!("Annex I gives {origin}'s value for this good on 10-digit TARIC codes ('see below'); give the 10-digit code."),
    )
}

fn no_default(cn: &str, origin: &str) -> CostError {
    CostError::new(
        "NoDefaultValue",
        "cn",
        format!("{cn} from {origin}"),
        "a good with a default value in Annex I",
        "Neither the origin's table nor 'Other countries and territories' of Annex I to Implementing Regulation (EU) 2025/2621 gives a value for this code ('-'); give actual emissions with emissions=.",
    )
}

fn benchmark_row(cn: &str) -> Result<&'static data::BmRow, CostError> {
    BENCHMARKS.iter().find(|b| b.cn == &cn[..8]).ok_or_else(|| {
        CostError::new(
            "UnknownCode",
            "cn",
            cn,
            "a CN code of a CBAM good (Annex I to Regulation (EU) 2023/956), as listed in point 5.3 of the Annex to Implementing Regulation (EU) 2025/2620, or 2716 00 00 (electricity)",
            "CBAM goods: cement (2507 00 80 80 calcined clay, 2523 10 00 to 2523 90 00), electricity (2716 00 00), fertilisers (2808 00 00, 2814, 2834 21 00, 3102, 3105 except 3105 60 00), iron and steel (2601 12 00, chapter 72 except ferro-alloys of 7202 2, 7202 30 to 7202 99 and scrap of 7204; 7301 to 7311, 7318, 7326), aluminium (7601, 7603 to 7614, 7616) and hydrogen (2804 10 00). Check the code against the customs declaration.",
        )
    })
}

fn bm_id(cn: &str, route: Option<Route>, years: data::Years) -> String {
    format!(
        "bm/2025-2620-annex5.3/{cn}/B/{}/{}",
        route.map_or("-", |r| r.letter()),
        years.tag()
    )
}

/// Column B of point 5.3 for a year and the routes Annex I gives (or the caller chose).
fn default_benchmark(
    row: &'static data::BmRow,
    year: u16,
    routes: &[Route],
    caller_route: bool,
) -> Result<(Dec, Option<Route>, String, String), CostError> {
    let in_year: Vec<&data::Bm> = row
        .column_b
        .iter()
        .filter(|b| b.years.covers(year))
        .collect();
    let routed = in_year.iter().any(|b| b.route.is_some());
    if caller_route && !routed {
        return Err(CostError::new(
            "NotAllowed",
            "route",
            routes.iter().map(|r| r.letter()).collect::<Vec<_>>().join("/"),
            "nothing: one benchmark for this code",
            format!("Point 5.3 of 2025/2620 gives CN {} one benchmark, not one per route; a route would not be used, and is refused rather than shown as used. Leave route out.", row.cn),
        ));
    }
    let picked: Vec<&&data::Bm> = if routed {
        in_year
            .iter()
            .filter(|b| b.route.is_some_and(|r| routes.contains(&r)))
            .collect()
    } else {
        in_year.iter().collect()
    };
    let available: Vec<&str> = in_year
        .iter()
        .filter_map(|b| b.route.map(|r| r.letter()))
        .collect();
    let best = picked.iter().max_by_key(|b| b.grams).ok_or_else(|| {
        if routes.is_empty() {
            CostError::new(
                "AmbiguousBenchmark",
                "route",
                "no route",
                format!("one of {}", available.join(", ")),
                "Annex I gives no production route for this row and point 5.3 has one benchmark per route; give route=.",
            )
        } else {
            CostError::new(
                "UnknownChoice",
                "route",
                routes.iter().map(|r| r.letter()).collect::<Vec<_>>().join("/"),
                format!("one of {}", available.join(", ")),
                format!("Point 5.3 of 2025/2620 gives {} no benchmark for that route.", row.cn),
            )
        }
    })?;
    let rule = if picked.len() > 1 {
        "point 5.1 of 2025/2620: where values differ by alloy grade or route for the same CN code, the highest value for the production year is used".to_string()
    } else if routed {
        "point 5.1 of 2025/2620: the benchmark of the production route Annex I gives the origin"
            .to_string()
    } else {
        "point 5.3 of 2025/2620: one benchmark for this CN code".to_string()
    };
    Ok((
        tonnes(best.grams),
        best.route,
        bm_id(row.cn, best.route, best.years),
        rule,
    ))
}

fn factor(year: u16) -> Result<Dec, CostError> {
    let f = REMAINING_FREE_ALLOCATION_SHARE_BP
        .iter()
        .find(|(y, _)| *y == year)
        .ok_or_else(|| {
            CostError::new(
                "InvalidInput",
                "year",
                year.to_string(),
                "2026 to 2034",
                "Choose a reporting year in the factor schedule.",
            )
        })?
        .1;
    Ok(Dec::new(f as i128, 4))
}

/// The sector of a CN code, and its row of point 5.3 (none for electricity).
fn good(cn: &str) -> Result<(Sector, Option<&'static data::BmRow>), CostError> {
    if cn.starts_with(data::ELECTRICITY_CN) {
        return Ok((Sector::Electricity, None));
    }
    if cn.starts_with("25070080") && cn != data::CALCINED_CLAY_TARIC {
        return Err(CostError::new(
            "UnknownCode",
            "cn",
            cn,
            "TARIC code 2507 00 80 80 (calcined kaolinic clay)",
            "Annex I to Regulation (EU) 2023/956 (as amended by Regulation (EU) 2025/2083) covers only \"ex 2507 00 80 – Other kaolinic clays except non-calcined kaolinic clays\"; Implementing Regulation (EU) 2026/1740 (recital 46) gives it TARIC code 2507 00 80 80. Non-calcined kaolinic clay is not a CBAM good.",
        ));
    }
    let row = benchmark_row(cn)?;
    Ok((row.sector, Some(row)))
}

fn not_allowed(
    param: &'static str,
    got: impl Into<String>,
    expected: impl Into<String>,
    hint: impl Into<String>,
) -> CostError {
    CostError::new("NotAllowed", param, got, expected, hint)
}

/// The checks that need the sector of the good.
fn check_for_good(input: &CostInput, sector: Sector) -> Result<(), CostError> {
    if let Some(named) = input.sector {
        if named != sector {
            return Err(not_allowed(
                "sector",
                named.name(),
                format!("{} (the sector of CN {})", sector.name(), input.cn),
                format!(
                    "Annex I to Regulation (EU) 2023/956 lists CN {} under {}; the sector follows from the code, and a request that names another is refused rather than guessed at. Check the code, or leave sector out.",
                    input.cn,
                    sector.name()
                ),
            ));
        }
    }
    if sector == Sector::Electricity {
        if input.emissions.is_none() {
            return Err(CostError::new(
                "MissingArgument",
                "emissions",
                "nothing",
                "the embedded emissions of the electricity, tCO2e per MWh",
                "Default values for imported electricity are Annex III to Implementing Regulation (EU) 2025/2621 (the CO2 emission factor of the country of production; the 'European Union' row where none is listed, point 4.2.2 of Annex IV to Regulation (EU) 2023/956). They are IEA data the Official Journal marks CC BY-NC-SA 4.0, non-commercial redistribution only, so this library does not ship them: give that value with emissions= and emissions_basis=\"default\", or actual emissions (point 5 of Annex IV).",
            ));
        }
        for (param, given) in [
            ("benchmark", input.benchmark.is_some()),
            ("route", input.route.is_some()),
            ("clinker", input.clinker.is_some()),
            ("nitrogen", input.nitrogen.is_some()),
            ("indirect_emissions", input.indirect_emissions.is_some()),
            ("emissions_per", input.emissions_per != Per::Good),
        ] {
            if given {
                return Err(not_allowed(
                    param,
                    "a value for electricity",
                    "nothing for electricity",
                    "Electricity (CN 2716 00 00) has no free allocation and so no benchmark or route (recital 11 of Implementing Regulation (EU) 2025/2620), its functional unit is energy (Article 4(3) of 2025/2547), and it is in Annex II to Regulation (EU) 2023/956: only its direct emissions count.",
                ));
            }
        }
        if input.emissions_basis == Basis::Actual {
            if let Some(e) = input.emissions {
                if e > tonnes(data::ELECTRICITY_ACTUAL_MAX_G_PER_MWH) {
                    return Err(not_allowed(
                        "emissions",
                        e.to_string(),
                        "actual emissions of at most 0.550 tCO2 per MWh, or a default value (emissions_basis=\"default\")",
                        "Point 5(c) of Annex IV to Regulation (EU) 2023/956: actual embedded emissions apply to imported electricity only if \"the installation producing electricity does not emit more than 550 grammes of CO2 of fossil fuel origin per kilowatt-hour of electricity\". Above that, the default value of the country of production applies.",
                    ));
                }
            }
        } else if let Some(CarbonPricePaid::Effective { .. }) = input.carbon_price_paid {
            return Err(not_allowed(
                "carbon_price_paid",
                "kind effective with a default value",
                "kind default when emissions are a default value",
                "Article 9(4) of Regulation (EU) 2023/956: \"Where the embedded emissions are determined on the basis of default values, a reduction may be claimed only by a reference to yearly default carbon prices.\"",
            ));
        }
        return Ok(());
    }
    if input.emissions.is_some() && input.emissions_basis == Basis::Default {
        return Err(not_allowed(
            "emissions_basis",
            "default",
            "actual (or leave emissions out to use the default value)",
            "For goods other than electricity the default values of Annex I to Implementing Regulation (EU) 2025/2621 are compiled in this library: leave emissions out to use them. emissions_basis=\"default\" is for electricity, whose default values the caller gives.",
        ));
    }
    match input.emissions_per {
        Per::Good => {}
        Per::Clinker => {
            if !data::CLINKER_UNIT_CODES.contains(&&input.cn[..8]) {
                return Err(not_allowed(
                    "emissions_per",
                    "clinker",
                    "good: the functional unit of this good is its tonnes",
                    "Article 4(5) of Implementing Regulation (EU) 2025/2547: tonnes of clinker are the functional unit of CN 2523 10 00, 2523 21 00, 2523 29 00 and 2523 90 00 only.",
                ));
            }
            if &input.cn[..8] == "25231000" && input.clinker != Some(Dec::new(1, 0)) {
                return Err(CostError::new(
                    "OutOfRange",
                    "clinker",
                    input.clinker.map_or("nothing".into(), |c| c.to_string()),
                    "1 for cement clinker (CN 2523 10 00)",
                    "A tonne of cement clinker is a tonne of clinker: give clinker=1, or emissions_per=\"good\".",
                ));
            }
        }
        Per::Nitrogen => {
            if !data::NITROGEN_UNIT_PREFIXES
                .iter()
                .any(|p| input.cn.starts_with(p))
            {
                return Err(not_allowed(
                    "emissions_per",
                    "nitrogen",
                    "good: give emissions per tonne of good for this code",
                    "Article 4(4)(a) of Implementing Regulation (EU) 2025/2547 makes the nitrogen content the functional unit of CN 2808 00 00, 2814 and 3105; for the other fertilisers point (b) uses the CN supplementary unit, which this library does not carry.",
                ));
            }
        }
    }
    if input.indirect_emissions.is_some() && data::direct_only(sector, &input.cn) {
        return Err(not_allowed(
            "indirect_emissions",
            "a value for a good of Annex II",
            "nothing: only direct emissions count for this good",
            format!(
                "Article 7(1) of Regulation (EU) 2023/956: \"For goods listed in Annex II only direct emissions shall be calculated and taken into account.\" CN {} ({}) is in Annex II, so an indirect figure would not be counted; it is refused rather than kept unused.",
                input.cn,
                sector.name()
            ),
        ));
    }
    Ok(())
}

/// Actual emissions (or electricity's default value) as given, converted to
/// the unit of the good: the terms list exactly what is counted.
fn given_emissions(
    input: &CostInput,
    sector: Sector,
    given: Dec,
    per_unit: &'static str,
    terms: &mut Vec<Term>,
    notes: &mut Vec<String>,
) -> Result<(Dec, &'static str), CostError> {
    if sector == Sector::Electricity {
        let (basis, sources, note) = match input.emissions_basis {
            Basis::Default => (
                "default",
                vec!["input", "ir-2025-2621-art1", "reg-2023-956-art7-annex4"],
                "the default value for electricity given by the caller, read from Annex III to Implementing Regulation (EU) 2025/2621 (the CO2 emission factor of the country of production, or the 'European Union' row where it is not listed: point 4.2.2 of Annex IV to Regulation (EU) 2023/956); no mark-up applies to electricity. This library does not ship Annex III (IEA data, CC BY-NC-SA 4.0) and cannot check the value",
            ),
            Basis::Actual => (
                "actual",
                vec!["input", "reg-2023-956-art7-annex4", "reg-2023-956-art8"],
                "actual embedded emissions of the electricity given by the caller; at most 0.550 tCO2/MWh (point 5(c) of Annex IV to Regulation (EU) 2023/956, checked here)",
            ),
        };
        if input.emissions_basis == Basis::Actual {
            notes.push("actual emissions for electricity: point 5 of Annex IV to Regulation (EU) 2023/956 also requires a power purchase agreement with the producer, a direct connection (or no congestion) to the Union transmission system, firm nomination of interconnection capacity for the same hour, and certification by an accredited verifier; this library checks only the 550 g CO2/kWh limit".into());
        }
        terms.push(Term {
            name: "embedded_emissions",
            value: given.to_string(),
            unit: per_unit,
            sources,
            row: None,
            note: note.into(),
        });
        return Ok((given, basis));
    }
    let fu = match input.emissions_per {
        Per::Good => "tCO2e/t",
        Per::Clinker => "tCO2e/t clinker",
        Per::Nitrogen => "tCO2e/t nitrogen",
    };
    let actual_note = "Article 8(1) of Regulation (EU) 2023/956 requires them to be verified by an accredited verifier; this library does not verify them";
    let per_unit_emissions = match input.indirect_emissions {
        None => {
            if !data::direct_only(sector, &input.cn) {
                notes.push(format!("indirect emissions count for CN {} (not in Annex II to Regulation (EU) 2023/956, Article 7(1)): the emissions given are taken to include them; give indirect_emissions= to state them apart", input.cn));
            }
            given
        }
        Some(indirect) => {
            terms.push(Term {
                name: "direct_emissions",
                value: given.to_string(),
                unit: fu,
                sources: vec!["input", "reg-2023-956-art8"],
                row: None,
                note: format!(
                    "actual specific direct embedded emissions given by the caller; {actual_note}"
                ),
            });
            terms.push(Term {
                name: "indirect_emissions",
                value: indirect.to_string(),
                unit: fu,
                sources: vec!["input", "reg-2023-956-art7-annex4"],
                row: None,
                note: "actual specific indirect embedded emissions given by the caller, counted because the good is not in Annex II to Regulation (EU) 2023/956 (Article 7(1)); determined by default (Article 7(4), Annex II to 2025/2621) or under point 6 of Annex IV; not checked here".into(),
            });
            given.try_plus(indirect)?
        }
    };
    let e = match input.emissions_per {
        Per::Good => per_unit_emissions,
        Per::Clinker | Per::Nitrogen => {
            let (name, content, what, eq) = match input.emissions_per {
                Per::Clinker => (
                    "clinker_content",
                    input.clinker,
                    "t clinker/t",
                    "Equation 64",
                ),
                _ => (
                    "nitrogen_content",
                    input.nitrogen,
                    "t nitrogen/t",
                    "Equation 65",
                ),
            };
            let content = content.ok_or_else(|| {
                CostError::new(
                    "MissingArgument",
                    if name == "clinker_content" { "clinker" } else { "nitrogen" },
                    "nothing",
                    format!("the content, {what}"),
                    "Emissions per functional unit need the content of the good to convert them (Annex III to 2025/2547).",
                )
            })?;
            if input.indirect_emissions.is_none() {
                terms.push(Term {
                    name: "emissions_per_functional_unit",
                    value: per_unit_emissions.to_string(),
                    unit: fu,
                    sources: vec!["input", "reg-2023-956-art8", "ir-2025-2547-art4"],
                    row: None,
                    note: format!("actual specific embedded emissions per functional unit given by the caller; {actual_note}"),
                });
            }
            terms.push(Term {
                name,
                value: content.to_string(),
                unit: what,
                sources: vec!["input", "ir-2025-2547-art4"],
                row: None,
                note: format!("the content of the good given by the caller ({eq} of Implementing Regulation (EU) 2025/2547)"),
            });
            per_unit_emissions.try_times(content)?
        }
    };
    let note = match (input.emissions_per, input.indirect_emissions.is_some()) {
        (Per::Good, false) => format!("actual specific embedded emissions given by the caller; {actual_note}"),
        (Per::Good, true) => "direct + indirect, exact".into(),
        (Per::Clinker, _) => "SEE per tonne of clinker x clinker content (Equation 64 of 2025/2547), exact".into(),
        (Per::Nitrogen, _) => "SEE per tonne of nitrogen x nitrogen content (Equation 65 of 2025/2547, per kilogram there: the same product), exact".into(),
    };
    terms.push(Term {
        name: "embedded_emissions",
        value: e.to_string(),
        unit: "tCO2e/t",
        sources: if input.emissions_per == Per::Good && input.indirect_emissions.is_none() {
            vec!["input", "reg-2023-956-art8"]
        } else {
            vec!["input", "reg-2023-956-art8", "ir-2025-2547-art4"]
        },
        row: None,
        note,
    });
    Ok((e, "actual"))
}

/// What a cost cites, in the order the steps add them: table rows, terms and notes.
#[derive(Default)]
struct Trail {
    rows: Vec<String>,
    terms: Vec<Term>,
    notes: Vec<String>,
}

/// The embedded emissions of a good and where they came from.
struct Embedded {
    emissions: Dec,
    basis: &'static str,
    origin_table: String,
    /// The production routes of the default value used, if any.
    dv_routes: &'static [Route],
}

/// The free allocation adjustment per tonne (SEFA) and its parts.
struct FreeAllocation {
    /// None for electricity: no free allocation to adjust.
    factor: Option<Dec>,
    benchmark: Option<Dec>,
    route: Option<Route>,
    cscf: Option<Dec>,
    sefa: Dec,
}

/// The certificates per tonne as an exact fraction, after any Art. 9 reduction.
struct Net {
    numerator: Dec,
    denominator: Dec,
    reduction: Option<Dec>,
    floored: bool,
}

/// Computes one cost.
pub fn cost(input: &CostInput) -> Result<Cost, CostError> {
    input.check()?;
    let (sector, bm_row) = good(&input.cn)?;
    check_for_good(input, sector)?;
    let electricity = sector == Sector::Electricity;
    let mut t = Trail::default();
    let embedded = embedded_emissions(input, sector, &mut t)?;
    let fa = match bm_row {
        Some(bm_row) => free_allocation(input, bm_row, embedded.dv_routes, &mut t)?,
        None => no_free_allocation(&mut t),
    };
    let net = art9_net(input, embedded.emissions, fa.sefa, electricity, &mut t)?;
    let (certificates, price, eur) = priced(input, &net, electricity, &mut t)?;
    let Embedded {
        emissions,
        basis,
        origin_table,
        ..
    } = embedded;
    let Net {
        numerator,
        denominator,
        reduction,
        floored,
    } = net;
    let Trail { rows, terms, notes } = t;
    Ok(Cost {
        input: input.clone(),
        basis,
        sector,
        unit: if electricity { "MWh" } else { "t" },
        origin_table,
        emissions,
        benchmark: fa.benchmark,
        benchmark_route: fa.route,
        remaining_free_allocation_share: fa.factor,
        cscf: fa.cscf,
        sefa: fa.sefa,
        reduction,
        certificates,
        floored,
        eur_per_tonne: eur,
        exact: (numerator, denominator),
        price,
        terms,
        rows,
        notes,
    })
}

/// Step 1: the embedded emissions, actual or the default value with its markup.
// A small integer markup widened to i128.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
fn embedded_emissions(
    input: &CostInput,
    sector: Sector,
    t: &mut Trail,
) -> Result<Embedded, CostError> {
    let year = input.year;
    let electricity = sector == Sector::Electricity;
    let dv = if !electricity
        && (input.emissions.is_none() || (input.route.is_none() && input.benchmark.is_none()))
    {
        Some(default_value(&input.cn, &input.origin))
    } else {
        None
    };
    let (emissions, basis, origin_table, dv_routes): (Dec, &'static str, String, &'static [Route]) =
        match input.emissions {
            Some(given) => {
                let per_unit = if electricity { "tCO2e/MWh" } else { "tCO2e/t" };
                let (e, basis) =
                    given_emissions(input, sector, given, per_unit, &mut t.terms, &mut t.notes)?;
                let (table, routes) = match &dv {
                    Some(Ok(d)) => (d.table.to_string(), d.row.route),
                    _ => (input.origin.clone(), &[][..]),
                };
                (e, basis, table, routes)
            }
            None => {
                let d = dv.ok_or_else(|| no_default(&input.cn, &input.origin))??;
                let m =
                    markup_pct(sector, year).ok_or_else(|| no_default(&input.cn, &input.origin))?;
                let e = d.total.try_times(Dec::new(100 + m as i128, 2))?;
                t.rows.extend(d.consulted.iter().cloned());
                t.rows.push(dv_id(d.row));
                t.rows.push(format!(
                    "markup/2025-2621-annex1/{}/{}",
                    sector.name(),
                    year.min(2028)
                ));
                if let Some(w) = &d.why_other {
                    t.notes.push(w.clone());
                }
                if !data::direct_only(sector, &input.cn) {
                    t.notes.push(format!("indirect emissions count for CN {} (not in Annex II to Regulation (EU) 2023/956, Article 7(1)): Annex I's 'total emissions' includes them", input.cn));
                }
                t.terms.push(Term {
                    name: "default_value_total",
                    value: d.total.to_string(),
                    unit: "tCO2e/t",
                    sources: vec!["ir-2025-2621-annex1"],
                    row: Some(dv_id(d.row)),
                    note: format!(
                        "Annex I, table '{}', CN {}, column 'total emissions'",
                        COUNTRIES
                            .iter()
                            .find(|c| c.0 == d.table)
                            .map_or(d.table, |c| c.1),
                        d.row.cn
                    ),
                });
                t.terms.push(Term {
                    name: "markup",
                    value: format!("{m}%"),
                    unit: "percent",
                    sources: vec!["ir-2025-2621-annex1"],
                    row: Some(format!(
                        "markup/2025-2621-annex1/{}/{}",
                        sector.name(),
                        year.min(2028)
                    )),
                    note: format!(
                        "{} sector, year {year}: Annex I opening paragraphs",
                        sector.name()
                    ),
                });
                t.terms.push(Term {
                    name: "embedded_emissions",
                    value: e.to_string(),
                    unit: "tCO2e/t",
                    sources: vec!["ir-2025-2621-annex1", "reg-2023-956-art7-annex2"],
                    row: None,
                    note: format!("default value x (1 + {m}%), kept exact; the CBAM Registry computes this product and its rounding is not published (2026/1740, recital 10)"),
                });
                (e, "default", d.table.to_string(), d.row.route)
            }
        };

    Ok(Embedded {
        emissions,
        basis,
        origin_table,
        dv_routes,
    })
}

/// Step 2: the free allocation adjustment, CBAM factor x CSCF x benchmark.
fn free_allocation(
    input: &CostInput,
    bm_row: &'static data::BmRow,
    dv_routes: &'static [Route],
    t: &mut Trail,
) -> Result<FreeAllocation, CostError> {
    let year = input.year;
    let f = factor(year)?;
    t.rows.push(format!("cbam_factor/2003-87-art10a-1a/{year}"));
    t.terms.push(Term {
        name: "cbam_factor",
        value: f.to_string(),
        unit: "fraction",
        sources: vec!["dir-2003-87-art10a-1a"],
        row: Some(format!("cbam_factor/2003-87-art10a-1a/{year}")),
        note: if year >= 2034 {
            "from 2034 no free allocation for CBAM goods (Art. 10a(1a), first subparagraph): no adjustment".into()
        } else {
            format!("Art. 10a(1a) of Directive 2003/87/EC, {year}")
        },
    });
    let (benchmark, benchmark_route, cscf, sefa) = if f.is_zero() {
        if let Some(r) = input.route {
            t.notes.push(format!("the route given, {}, is not used: from 2034 there is no free allocation and so no benchmark", r.letter()));
        }
        (None, None, None, Dec::new(0, 6))
    } else {
        let cscf_v = CSCF
            .iter()
            .find(|(y, _)| *y == year)
            .map(|(_, v)| Dec::new(*v as i128, 4));
        let (bm, route, row_id, rule, sources): (Dec, Option<Route>, Option<String>, String, Vec<&'static str>) =
            match input.benchmark {
                Some(b) => (b, None, None, "benchmark from actual data given by the caller (point 3 of the Annex to 2025/2620, Equations 2 to 4, before the CBAM factor and CSCF)".into(), vec!["input", "ir-2025-2620-annex-4"]),
                None => {
                    if year > 2030 {
                        return Err(CostError::new(
                            "BenchmarkNotSet",
                            "year",
                            year.to_string(),
                            "a production year from 2026 to 2030, or 2034",
                            "Point 5.3 of Implementing Regulation (EU) 2025/2620 sets CBAM benchmarks for production years 2026 to 2030 (from the EU ETS benchmarks of that period); none is set yet for 2031 to 2033.",
                        ));
                    }
                    let routes: Vec<Route> = match input.route {
                        Some(r) => vec![r],
                        None => dv_routes.to_vec(),
                    };
                    let (b, r, id, rule) = default_benchmark(bm_row, year, &routes, input.route.is_some())?;
                    if input.emissions.is_some() {
                        t.notes.push("SIMPLIFIED: with actual emissions, Article 2 of 2025/2620 computes the free allocation from actual data (point 3: process benchmark and precursors); without benchmark= this uses the default benchmark of Column B for the route".into());
                    }
                    (b, r, Some(id), rule, vec!["ir-2025-2620-annex-5"])
                }
            };
        if let Some(id) = &row_id {
            t.rows.push(id.clone());
        }
        let cscf_v = cscf_v.ok_or_else(|| {
            CostError::new(
                "CscfNotSet",
                "year",
                year.to_string(),
                "a production year from 2026 to 2030, or 2034",
                "Implementing Decision (EU) 2026/1862 sets the cross-sectoral correction factor for 2026 to 2030 only.",
            )
        })?;
        t.rows.push(format!("cscf/2026-1862/{year}"));
        t.terms.push(Term {
            name: "benchmark",
            value: bm.to_string(),
            unit: "tCO2e/t",
            sources,
            row: row_id,
            note: format!(
                "CN {} ({}): {}{}",
                bm_row.cn,
                bm_row.description,
                rule,
                route.map_or(String::new(), |r| format!(
                    "; route ({}) {}",
                    r.letter(),
                    r.meaning()
                ))
            ),
        });
        t.terms.push(Term {
            name: "cscf",
            value: cscf_v.to_string(),
            unit: "fraction",
            sources: vec!["dec-2026-1862-art1"],
            row: Some(format!("cscf/2026-1862/{year}")),
            note: "uniform cross-sectoral correction factor, 100 % for 2026 to 2030".into(),
        });
        let sefa = f.try_times(cscf_v)?.try_times(bm)?;
        (Some(bm), route, Some(cscf_v), sefa)
    };
    t.terms.push(Term {
        name: "free_allocation_adjustment",
        value: sefa.to_string(),
        unit: "tCO2e/t",
        sources: vec!["ir-2025-2620-annex-4", "reg-2023-956-art31"],
        row: None,
        note: "SEFA = CBAM factor x CSCF x benchmark (Equation 6); per tonne, so FAA = SEFA x mass (Equation 1)".into(),
    });
    Ok(FreeAllocation {
        factor: Some(f),
        benchmark,
        route: benchmark_route,
        cscf,
        sefa,
    })
}

/// Step 2, electricity: no free allocation is made for electricity production,
/// so no factor, benchmark or CSCF is used; the adjustment is zero by rule.
fn no_free_allocation(t: &mut Trail) -> FreeAllocation {
    t.rows.push("faa/2025-2620-recital11/electricity".into());
    t.terms.push(Term {
        name: "free_allocation_adjustment",
        value: Dec::new(0, 6).to_string(),
        unit: "tCO2e/MWh",
        sources: vec!["ir-2025-2620-recital11"],
        row: Some("faa/2025-2620-recital11/electricity".into()),
        note: "zero for electrical energy: no free allocation is made for electricity production (Article 10a(1), second subparagraph, of Directive 2003/87/EC; recital 11 and point 2 of the Annex to 2025/2620)".into(),
    });
    FreeAllocation {
        factor: None,
        benchmark: None,
        route: None,
        cscf: None,
        sefa: Dec::new(0, 6),
    }
}

/// Step 3: the Art. 9 reduction: net = (E - SEFA) - x / ref, carried as a fraction over ref.
fn art9_net(
    input: &CostInput,
    emissions: Dec,
    sefa: Dec,
    electricity: bool,
    t: &mut Trail,
) -> Result<Net, CostError> {
    let gross = emissions.try_minus(sefa)?;
    let (numerator, denominator, reduction) = match &input.carbon_price_paid {
        None => (gross, Dec::new(1, 0), None),
        Some(cp) => {
            let (x, refp, what) = match cp {
                CarbonPricePaid::Effective {
                    eur_per_tonne,
                    reference_price,
                } => (
                    *eur_per_tonne,
                    *reference_price,
                    "effective carbon price / reference price (Article 7(1))",
                ),
                CarbonPricePaid::Default {
                    eur_per_tco2e,
                    reference_price,
                } => (
                    eur_per_tco2e.try_times(emissions)?,
                    *reference_price,
                    "default carbon price x embedded emissions / reference price (Article 7(2))",
                ),
            };
            t.rows.push(format!(
                "art9/2026-2498-art7/{}",
                if matches!(cp, CarbonPricePaid::Effective { .. }) {
                    "1"
                } else {
                    "2"
                }
            ));
            let r = Dec::try_div_round(x, refp, 6)?;
            t.terms.push(Term {
                name: "carbon_price_reduction",
                value: r.to_string(),
                unit: if electricity {
                    "certificates/MWh"
                } else {
                    "certificates/t"
                },
                sources: vec!["input", "ir-2026-2498-art7"],
                row: None,
                note: format!("{what}; shown rounded to six decimals, carried exactly"),
            });
            (gross.try_times(refp)?.try_minus(x)?, refp, Some(r))
        }
    };
    let floored = numerator.is_negative();
    let numerator = numerator.floor_zero();
    if floored {
        t.notes.push("the free allocation adjustment and any Art. 9 reduction exceed the embedded emissions; the certificates for this good are set to zero (a POLICY CHOICE: whether a negative amount offsets other goods in a declaration is not settled here)".into());
    }
    Ok(Net {
        numerator,
        denominator,
        reduction,
        floored,
    })
}

/// Step 4: certificates per tonne, the price to the cent and the cost per tonne.
fn priced(
    input: &CostInput,
    net: &Net,
    electricity: bool,
    t: &mut Trail,
) -> Result<(Dec, Dec, Dec), CostError> {
    let (numerator, denominator) = (net.numerator, net.denominator);
    let certificates = Dec::try_div_round(numerator, denominator, 6)?;
    // Art. 21 and 2025/2548 publish cents. Round a higher-precision quote once before pricing.
    let price = input.price.try_round(2)?;
    if price != input.price {
        t.notes.push(format!(
            "the price {} was given with more than two decimals; it is rounded once, half away from zero, to {} EUR (certificate prices are in whole cents) before the cost is computed",
            input.price, price
        ));
    }
    let eur = Dec::try_div_round(numerator.try_times(price)?, denominator, 2)?;
    t.terms.push(Term {
        name: "certificates_per_tonne",
        value: certificates.to_string(),
        unit: if electricity { "certificates/MWh" } else { "certificates/t" },
        sources: vec!["reg-2023-956-art31"],
        row: None,
        note: "max(0, embedded emissions - adjustment - reduction), rounded to six decimals for display; the cost uses the exact value".into(),
    });
    t.terms.push(Term {
        name: "price",
        value: price.to_string(),
        unit: "EUR/certificate",
        sources: vec!["input", "ir-2025-2548"],
        row: None,
        note: if price == input.price {
            "the CBAM certificate price given by the caller".into()
        } else {
            format!(
                "the price given, {}, rounded once to the cent, half away from zero",
                input.price
            )
        },
    });
    t.terms.push(Term {
        name: "eur_per_tonne",
        value: eur.to_string(),
        unit: if electricity { "EUR/MWh" } else { "EUR/t" },
        sources: vec!["reg-2023-956-art31"],
        row: None,
        note: "exact certificates x price, rounded once to the cent, half away from zero".into(),
    });
    if input.carbon_price_paid.is_none() {
        t.notes.push(
            "no carbon price paid in the country of origin was given (Art. 9): none is deducted"
                .into(),
        );
    }
    Ok((certificates, price, eur))
}

impl Cost {
    /// The result as JSON (what a receipt records and verification compares).
    pub fn to_json(&self) -> Value {
        let dec = |d: Option<Dec>| d.map_or(Value::Null, |d| Value::str(d.to_string()));
        obj([
            ("cn", Value::str(&self.input.cn)),
            ("origin", Value::str(&self.input.origin)),
            ("origin_table", Value::str(&self.origin_table)),
            ("year", Value::int(self.input.year as i64)),
            ("sector", Value::str(self.sector.name())),
            ("unit", Value::str(self.unit)),
            ("basis", Value::str(self.basis)),
            ("embedded_emissions", Value::str(self.emissions.to_string())),
            ("benchmark", dec(self.benchmark)),
            (
                "benchmark_route",
                self.benchmark_route
                    .map_or(Value::Null, |r| Value::str(r.letter())),
            ),
            ("cbam_factor", dec(self.remaining_free_allocation_share)),
            ("cscf", dec(self.cscf)),
            (
                "free_allocation_adjustment",
                Value::str(self.sefa.to_string()),
            ),
            ("carbon_price_reduction", dec(self.reduction)),
            (
                "certificates_per_tonne",
                Value::str(self.certificates.to_string()),
            ),
            ("floored_at_zero", Value::Bool(self.floored)),
            ("price", Value::str(self.price.to_string())),
            ("eur_per_tonne", Value::str(self.eur_per_tonne.to_string())),
            (
                "terms",
                Value::Arr(
                    self.terms
                        .iter()
                        .map(|t| {
                            obj([
                                ("name", Value::str(t.name)),
                                ("value", Value::str(&t.value)),
                                ("unit", Value::str(t.unit)),
                                (
                                    "sources",
                                    Value::Arr(t.sources.iter().map(|s| Value::str(*s)).collect()),
                                ),
                                ("row", t.row.clone().map_or(Value::Null, Value::Str)),
                                ("note", Value::str(&t.note)),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "notes",
                Value::Arr(self.notes.iter().map(Value::str).collect()),
            ),
        ])
    }
}

/// Whether a CN code as written (digits, spaces or dots) is electrical energy, 2716 00 00.
pub fn is_electricity(cn: &str) -> bool {
    let digits: String = cn.chars().filter(|c| !matches!(c, ' ' | '.')).collect();
    digits.starts_with(data::ELECTRICITY_CN)
}
