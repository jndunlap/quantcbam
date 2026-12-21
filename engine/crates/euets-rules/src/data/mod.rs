//! Dated rules with a legal source for each row.
//! `build.rs` compiles default values and benchmarks from the CSV files produced
//! by `engine/tools/build_rule_data.py`. See `python/COST.md` for the shorter tables.

/// Point 5.3 of the Annex to Commission Implementing Regulation (EU) 2025/2620,
/// from `data/benchmarks.csv`. CBAM benchmarks by CN code, in the act's order.
#[rustfmt::skip]
#[allow(clippy::all)]
mod benchmarks {
    use crate::data::{Bm, BmRow, Route, Sector, Years};
    include!(concat!(env!("OUT_DIR"), "/benchmarks.rs"));
}

/// Annex I to Commission Implementing Regulation (EU) 2025/2621, as replaced by
/// Implementing Regulation (EU) 2026/1740, from `data/default_values.csv` and
/// `data/countries.csv`. `DEFAULT_VALUES` holds the rows grouped by country
/// (sorted by ISO code), in the act's order within a country; `COUNTRIES` holds
/// (ISO code, name in the act, first row, end row) of each country table.
#[rustfmt::skip]
#[allow(clippy::all)]
mod default_values {
    use crate::data::{Cell, Cell::V, Dv, Route, Sector};
    include!(concat!(env!("OUT_DIR"), "/default_values.rs"));
}

pub(crate) use benchmarks::BENCHMARKS;
pub(crate) use default_values::{COUNTRIES, DEFAULT_VALUES};

use crate::dec::Dec;

/// A CBAM sector, as headed in the annexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sector {
    /// Iron and steel.
    IronSteel,
    /// Aluminium.
    Aluminium,
    /// Cement.
    Cement,
    /// Fertilisers.
    Fertilisers,
    /// Hydrogen.
    Hydrogen,
    /// Electricity (CN 2716 00 00): per MWh, not in Annex I to 2025/2621.
    Electricity,
}

impl Sector {
    /// The name used in results.
    pub fn name(self) -> &'static str {
        match self {
            Sector::IronSteel => "iron_and_steel",
            Sector::Aluminium => "aluminium",
            Sector::Cement => "cement",
            Sector::Fertilisers => "fertilisers",
            Sector::Hydrogen => "hydrogen",
            Sector::Electricity => "electricity",
        }
    }

    /// Every sector, in the order of Annex I to Regulation (EU) 2023/956.
    pub const ALL: [Sector; 6] = [
        Sector::Cement,
        Sector::Electricity,
        Sector::Fertilisers,
        Sector::IronSteel,
        Sector::Aluminium,
        Sector::Hydrogen,
    ];

    /// The sector for a name used in results.
    pub fn from_name(s: &str) -> Option<Sector> {
        Sector::ALL.into_iter().find(|x| x.name() == s)
    }
}

/// Whether only direct emissions count for a good: Article 7(1) of
/// Regulation (EU) 2023/956, "For goods listed in Annex II only direct
/// emissions shall be calculated and taken into account." Annex II lists
/// iron and steel (chapter 72 with the exceptions Annex I also makes, and
/// headings 7301 to 7311, 7318, 7326), aluminium, hydrogen (2804 10 00) and
/// electricity (2716 00 00); not cement, fertilisers or 2601 12 00
/// (agglomerated iron ores), whose indirect emissions count.
pub fn direct_only(sector: Sector, cn: &str) -> bool {
    match sector {
        Sector::IronSteel => !cn.starts_with("260112"),
        Sector::Aluminium | Sector::Hydrogen | Sector::Electricity => true,
        Sector::Cement | Sector::Fertilisers => false,
    }
}

/// The CN code of electrical energy (Annex I to Regulation (EU) 2023/956).
pub const ELECTRICITY_CN: &str = "27160000";

/// Point 5(c) of Annex IV to Regulation (EU) 2023/956: actual embedded
/// emissions in imported electricity may be applied only if "the installation
/// producing electricity does not emit more than 550 grammes of CO2 of fossil
/// fuel origin per kilowatt-hour of electricity": 0.550 tCO2/MWh, in grams per MWh.
pub const ELECTRICITY_ACTUAL_MAX_G_PER_MWH: u32 = 550_000;

/// Article 4(5) of Implementing Regulation (EU) 2025/2547: "For CN codes
/// 2523 10 00, 2523 21 00, 2523 29 00, 2523 90 00, the tonnes of clinker
/// contained in the goods produced under the respective CN codes shall
/// constitute the functional unit."
pub const CLINKER_UNIT_CODES: [&str; 4] = ["25231000", "25232100", "25232900", "25239000"];

/// Article 4(4)(a) of Implementing Regulation (EU) 2025/2547: "for CN codes
/// 2808 00 00, 2814, 3105, the kilograms of nitrogen contained in the goods
/// produced under the respective CN codes" are the functional unit. (Point
/// (b), the CN supplementary units of the other fertilisers, is not
/// transcribed here: those goods take emissions per tonne of good.)
pub const NITROGEN_UNIT_PREFIXES: [&str; 3] = ["28080000", "2814", "3105"];

/// The most nitrogen a CBAM good can contain, as a mass fraction, in
/// millionths: anhydrous ammonia (2814 10 00), NH3, is 14.007 / 17.031 =
/// 0.82245 nitrogen by mass, the richest of the goods of Annex I. Not a rule
/// of law: a bound on a physical quantity, so a percentage given as a
/// fraction (82 for 0.82) is refused rather than multiplied in.
pub const NITROGEN_FRACTION_MAX_MILLIONTHS: u32 = 822_500;

/// The CN code 2507 00 80 is in CBAM only as "ex 2507 00 80 – Other kaolinic
/// clays except non-calcined kaolinic clays" (Annex I to 2023/956 as amended
/// by 2025/2083); Implementing Regulation (EU) 2026/1740 (recital 46) uses
/// TARIC code 2507 00 80 80 for it.
pub const CALCINED_CLAY_TARIC: &str = "2507008080";

/// A production-route indicator of Annex I to Regulation (EU) 2025/2621 and
/// point 5.3 of the Annex to Regulation (EU) 2025/2620.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    /// Grey clinker / cement.
    A,
    /// White clinker / cement.
    B,
    /// Carbon steel based on BF/BOF.
    C,
    /// Carbon steel based on DRI/EAF.
    D,
    /// Carbon steel based on scrap/EAF.
    E,
    /// Low alloy steel based on BF/BOF.
    F,
    /// Low alloy steel based on DRI/EAF.
    G,
    /// Low alloy steel based on scrap/EAF.
    H,
    /// High alloy steel (based on EAF).
    J,
    /// Primary aluminium.
    K,
    /// Secondary aluminium.
    L,
}

impl Route {
    /// Every route, in the acts' order.
    pub const ALL: [Route; 11] = [
        Route::A,
        Route::B,
        Route::C,
        Route::D,
        Route::E,
        Route::F,
        Route::G,
        Route::H,
        Route::J,
        Route::K,
        Route::L,
    ];

    /// The letter.
    pub fn letter(self) -> &'static str {
        match self {
            Route::A => "A",
            Route::B => "B",
            Route::C => "C",
            Route::D => "D",
            Route::E => "E",
            Route::F => "F",
            Route::G => "G",
            Route::H => "H",
            Route::J => "J",
            Route::K => "K",
            Route::L => "L",
        }
    }

    /// The meaning the acts give the letter.
    pub fn meaning(self) -> &'static str {
        match self {
            Route::A => "grey clinker / cement",
            Route::B => "white clinker / cement",
            Route::C => "carbon steel based on BF/BOF",
            Route::D => "carbon steel based on DRI/EAF",
            Route::E => "carbon steel based on scrap/EAF",
            Route::F => "low alloy steel based on BF/BOF",
            Route::G => "low alloy steel based on DRI/EAF",
            Route::H => "low alloy steel based on scrap/EAF",
            Route::J => "high alloy steel (based on EAF)",
            Route::K => "primary aluminium",
            Route::L => "secondary aluminium",
        }
    }

    /// The route for a letter.
    pub fn from_letter(s: &str) -> Option<Route> {
        Route::ALL.into_iter().find(|r| r.letter() == s)
    }
}

/// A cell of Annex I: a value in grams CO2e a tonne, or what the act prints instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cell {
    /// A value: grams CO2e per tonne of good (the act's tCO2e/t to three decimals, times 10^6).
    V(u32),
    /// '-': no value; Annex I sends the reader to 'Other countries and territories'.
    Dash,
    /// 'N/A'.
    NotApplicable,
    /// 'see below': the value is on the longer CN codes that follow.
    SeeBelow,
}

/// A row of Annex I.
#[derive(Debug)]
pub(crate) struct Dv {
    /// ISO 3166-1 alpha-2, or 'XX' for 'Other countries and territories'.
    pub country: &'static str,
    /// CN or TARIC code, digits only (4 to 10).
    pub cn: &'static str,
    pub sector: Sector,
    /// For information only (2026/1740, recital 10).
    #[allow(dead_code)]
    pub direct: Cell,
    /// For information only (2026/1740, recital 10).
    #[allow(dead_code)]
    pub indirect: Cell,
    /// The column the mark-up is applied to.
    pub total: Cell,
    /// The production route(s) that select the CBAM benchmark.
    pub route: &'static [Route],
}

/// The production years a benchmark value applies to (2025/2620, point 5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Years {
    /// One value, no year indicator.
    All,
    /// Indicator (1): production years 2026-27.
    Y2026To2027,
    /// Indicator (2): production years 2028-30.
    Y2028To2030,
}

impl Years {
    pub(crate) fn covers(self, year: u16) -> bool {
        match self {
            Years::All => true,
            Years::Y2026To2027 => (2026..=2027).contains(&year),
            Years::Y2028To2030 => (2028..=2030).contains(&year),
        }
    }

    pub(crate) fn tag(self) -> &'static str {
        match self {
            Years::All => "all",
            Years::Y2026To2027 => "1",
            Years::Y2028To2030 => "2",
        }
    }
}

/// One value of a benchmark cell.
#[derive(Debug)]
pub(crate) struct Bm {
    pub grams: u32,
    pub route: Option<Route>,
    pub years: Years,
}

/// A row of point 5.3: Column A (BMg*, process) and Column B (BMg, default).
#[derive(Debug)]
pub(crate) struct BmRow {
    pub cn: &'static str,
    pub sector: Sector,
    pub description: &'static str,
    pub column_a: &'static [Bm],
    pub column_b: &'static [Bm],
}

/// A legal source of rule data.
#[derive(Debug, Clone, Copy)]
pub struct Source {
    /// Stable identifier, cited by results.
    pub id: &'static str,
    /// The act.
    pub act: &'static str,
    /// Article, annex or point.
    pub provision: &'static str,
    /// Date of the act and of its publication.
    pub date: &'static str,
    /// Where it was read.
    pub url: &'static str,
    /// When it was read.
    pub retrieved: &'static str,
    /// What it supplies here.
    pub supplies: &'static str,
}

const READ: &str = "2026-12-17";

/// Every legal source the rule data cites.
pub static SOURCES: [Source; 17] = [
    Source {
        id: "dir-2003-87-art10a-1a",
        act: "Directive 2003/87/EC (EU ETS), consolidated version of 1 March 2024",
        provision: "Article 10a(1a), first and second subparagraphs",
        date: "13 October 2003; paragraph 1a inserted by Directive (EU) 2023/959",
        url: "http://publications.europa.eu/resource/celex/02003L0087-20240301",
        retrieved: READ,
        supplies: "the CBAM factor for each year from 2026 to 2034",
    },
    Source {
        id: "reg-2023-956-art7-annex2",
        act: "Regulation (EU) 2023/956 (CBAM), consolidated version of 20 October 2025",
        provision: "Article 7(1) and Annex II",
        date: "10 May 2023; amended by Regulation (EU) 2025/2083",
        url: "http://publications.europa.eu/resource/celex/02023R0956-20251020",
        retrieved: READ,
        supplies: "only direct emissions count for the goods of Annex II (iron and steel except some ferro-alloys and 2601 12 00; aluminium)",
    },
    Source {
        id: "reg-2023-956-art8",
        act: "Regulation (EU) 2023/956 (CBAM), consolidated version of 20 October 2025",
        provision: "Article 8(1)",
        date: "10 May 2023",
        url: "http://publications.europa.eu/resource/celex/02023R0956-20251020",
        retrieved: READ,
        supplies: "actual embedded emissions must be verified by an accredited verifier",
    },
    Source {
        id: "reg-2023-956-art31",
        act: "Regulation (EU) 2023/956 (CBAM)",
        provision: "Article 31(1)",
        date: "10 May 2023",
        url: "http://publications.europa.eu/resource/celex/02023R0956-20251020",
        retrieved: READ,
        supplies: "certificates to surrender are adjusted for free allocation",
    },
    Source {
        id: "reg-2023-956-annex3",
        act: "Regulation (EU) 2023/956 (CBAM)",
        provision: "Annex III, point 1",
        date: "10 May 2023",
        url: "http://publications.europa.eu/resource/celex/02023R0956-20251020",
        retrieved: READ,
        supplies: "goods originating in Iceland, Liechtenstein, Norway and Switzerland are outside CBAM",
    },
    Source {
        id: "ir-2025-2621-annex1",
        act: "Commission Implementing Regulation (EU) 2025/2621 (default values), Annex I as replaced by Commission Implementing Regulation (EU) 2026/1740",
        provision: "Annex I: opening paragraphs (mark-up, fallback to 'Other countries and territories') and the country tables",
        date: "2025/2621 of 16 December 2025, OJ L 31.12.2025; 2026/1740 of 20 July 2026, OJ L 31.7.2026, applying from 1 January 2026",
        url: "http://publications.europa.eu/resource/celex/32026R1740",
        retrieved: READ,
        supplies: "default values (total emissions), the mark-up by sector and year, the production route of each row",
    },
    Source {
        id: "ir-2025-2620-annex-4",
        act: "Commission Implementing Regulation (EU) 2025/2620 (free allocation adjustment)",
        provision: "Article 3; Annex, points 2 and 4 (Equations 1 and 6)",
        date: "16 December 2025, OJ L 22.12.2025, applying from 1 January 2026",
        url: "http://publications.europa.eu/resource/celex/32025R2620",
        retrieved: READ,
        supplies: "FAA = SEFA x M; on default values SEFA = CBAM factor x CSCF x BMg",
    },
    Source {
        id: "ir-2025-2620-annex-5",
        act: "Commission Implementing Regulation (EU) 2025/2620 (free allocation adjustment)",
        provision: "Annex, points 5.1 and 5.3 (CBAM benchmarks, Columns A and B)",
        date: "16 December 2025, OJ L 22.12.2025",
        url: "http://publications.europa.eu/resource/celex/32025R2620",
        retrieved: READ,
        supplies: "CBAM benchmarks by CN code, route and production years; the highest value where alloy grades differ",
    },
    Source {
        id: "dec-2026-1862-art1",
        act: "Commission Implementing Decision (EU) 2026/1862 (cross-sectoral correction factor)",
        provision: "Article 1",
        date: "23 July 2026, OJ L 24.7.2026",
        url: "http://publications.europa.eu/resource/celex/32026D1862",
        retrieved: READ,
        supplies: "CSCF of 100 % for each year 2026 to 2030",
    },
    Source {
        id: "ir-2026-2498-art7",
        act: "Commission Implementing Regulation (EU) 2026/2498 (carbon price paid in a third country)",
        provision: "Article 7(1) to (3)",
        date: "5 November 2026, OJ L 16.11.2026, applying from 1 January 2026",
        url: "http://publications.europa.eu/resource/celex/32026R2498",
        retrieved: READ,
        supplies: "reduction in certificates = effective carbon price (or default carbon price x SEE) / yearly reference price",
    },
    Source {
        id: "ir-2025-2548",
        act: "Commission Implementing Regulation (EU) 2025/2548 (price of CBAM certificates)",
        provision: "Articles 1 and 5; recital 6",
        date: "10 December 2025, OJ L 22.12.2025",
        url: "http://publications.europa.eu/resource/celex/32025R2548",
        retrieved: READ,
        supplies: "the certificate price: quarterly in 2026, weekly from 2027, two decimals (an input here)",
    },
    Source {
        id: "reg-2023-956-art7-annex4",
        act: "Regulation (EU) 2023/956 (CBAM), consolidated version of 20 October 2025",
        provision: "Article 7(3) and (4); Annex IV, points 4.2, 4.3, 5 and 6",
        date: "10 May 2023; amended by Regulation (EU) 2025/2083",
        url: "http://publications.europa.eu/resource/celex/02023R0956-20251020",
        retrieved: READ,
        supplies: "electricity: default values by country of production, or actual emissions only under the cumulative criteria of point 5 (including at most 550 g CO2 of fossil origin per kWh); indirect emissions: default values, or actual values under point 6",
    },
    Source {
        id: "ir-2025-2547-art4",
        act: "Commission Implementing Regulation (EU) 2025/2547 (methods for the calculation of embedded emissions)",
        provision: "Article 4(3) to (5); Annex III, Equations 64 to 66",
        date: "10 December 2025, OJ L 22.12.2025",
        url: "http://publications.europa.eu/resource/celex/32025R2547",
        retrieved: READ,
        supplies: "functional units (kWh of electricity; tonnes of clinker in cement; kilograms of nitrogen in fertilisers of 2808 00 00, 2814 and 3105) and SEE of the good = SEE per functional unit x clinker or nitrogen content",
    },
    Source {
        id: "ir-2025-2621-art1",
        act: "Commission Implementing Regulation (EU) 2025/2621 (default values)",
        provision: "Article 1(3) and (4); Annexes II and III",
        date: "16 December 2025, OJ L 31.12.2025, applying from 1 January 2026",
        url: "http://publications.europa.eu/resource/celex/32025R2621",
        retrieved: READ,
        supplies: "default emission factors for indirect emissions (Annex II) and default values for electricity (Annex III), both IEA data under CC BY-NC-SA 4.0 (non-commercial redistribution only): NOT compiled here; the caller gives the value",
    },
    Source {
        id: "ir-2025-2620-recital11",
        act: "Commission Implementing Regulation (EU) 2025/2620 (free allocation adjustment)",
        provision: "Recital 11; Annex, point 2 ('each good g other than electricity')",
        date: "16 December 2025, OJ L 22.12.2025",
        url: "http://publications.europa.eu/resource/celex/32025R2620",
        retrieved: READ,
        supplies: "no free allocation adjustment for electrical energy (CN 2716 00 00): Article 10a(1), second subparagraph, of Directive 2003/87/EC gives no free allocation for electricity production",
    },
    Source {
        id: "ir-2026-1740-recital46",
        act: "Commission Implementing Regulation (EU) 2026/1740 (correcting Annexes I and IV to 2025/2621)",
        provision: "Recitals 42 and 46",
        date: "20 July 2026, OJ L 31.7.2026",
        url: "http://publications.europa.eu/resource/celex/32026R1740",
        retrieved: READ,
        supplies: "TARIC codes for white and grey clinker and cement (2523 10 00, 2523 90 00) and for calcined kaolinic clay (2507 00 80 80, the only part of 2507 00 80 in CBAM)",
    },
    Source {
        id: "dec-2011-833-reuse",
        act: "Commission Decision 2011/833/EU on the reuse of Commission documents",
        provision: "Articles 4(a) and 6",
        date: "12 December 2011, OJ L 330, 14.12.2011, p. 39",
        url: "http://publications.europa.eu/resource/celex/32011D0833",
        retrieved: READ,
        supplies: "the right to reuse the tables, with acknowledgement of the source",
    },
];

/// The CBAM factor of Article 10a(1a) of Directive 2003/87/EC, in
/// ten-thousandths: "97,5 % in 2026, 95 % in 2027, 90 % in 2028, 77,5 % in
/// 2029, 51,5 % in 2030, 39 % in 2031, 26,5 % in 2032 and 14 % in 2033. From
/// 2034, no CBAM factor shall apply." With the first subparagraph ("no free
/// allocation shall be given in relation to the production of goods listed in
/// Annex I"), no free allocation remains from 2034: 0.
pub static REMAINING_FREE_ALLOCATION_SHARE_BP: [(u16, u32); 9] = [
    (2026, 9750),
    (2027, 9500),
    (2028, 9000),
    (2029, 7750),
    (2030, 5150),
    (2031, 3900),
    (2032, 2650),
    (2033, 1400),
    (2034, 0),
];

/// The cross-sectoral correction factor in ten-thousandths, by year:
/// Implementing Decision (EU) 2026/1862, Article 1: "For each year in the
/// allocation period 2026 to 2030, the uniform cross-sectoral correction
/// factor ... shall be 100 %." Not set for later years.
pub(crate) static CSCF: [(u16, u32); 5] = [
    (2026, 10000),
    (2027, 10000),
    (2028, 10000),
    (2029, 10000),
    (2030, 10000),
];

/// The mark-up on 'total emissions' in percent (Annex I to 2025/2621 as
/// replaced by 2026/1740, opening paragraphs): "For goods in the cement, iron
/// and steel, aluminium and hydrogen sectors, the mark-up shall be 10 % for
/// the year 2026, 20 % for the year 2027 and 30 % for the year 2028 and
/// onwards. For goods in the fertiliser sector, the mark-up shall be 1 % for
/// the year 2026 and onwards."
///
/// Electricity has none: Annex I covers goods "except for electricity", and
/// point 4.2 of Annex IV to Regulation (EU) 2023/956 sets its default values
/// at the CO2 emission factor, with no mark-up.
pub(crate) fn markup_pct(sector: Sector, year: u16) -> Option<u32> {
    match sector {
        Sector::Electricity => None,
        Sector::Fertilisers => Some(1),
        _ => Some(match year {
            ..=2026 => 10,
            2027 => 20,
            _ => 30,
        }),
    }
}

/// Origins outside CBAM: Annex III, point 1 (countries), and the EU's own
/// Member States (goods of Union origin are not imported goods).
pub(crate) const OUTSIDE: [&str; 31] = [
    "IS", "LI", "NO", "CH", "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR",
    "HU", "IE", "IT", "LV", "LT", "LU", "MT", "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
];

/// A rule-data version the library carries.
#[derive(Debug, Clone, Copy)]
pub struct RuleVersion {
    /// Identifier cited in results and receipts.
    pub id: &'static str,
    /// The law it reflects, read on this date.
    pub law_as_of: &'static str,
    /// What changed from the previous version.
    pub change: &'static str,
}

/// The rule-data versions carried, oldest first. The last is current.
pub static VERSIONS: [RuleVersion; 1] = [RuleVersion {
    id: "cbam-rules-2026.12.18",
    law_as_of: "2026-12-18",
    change: "every CBAM good: Annex I of 2025/2621 as replaced by 2026/1740 and point 5.3 of 2025/2620 for cement, fertilisers, iron and steel, aluminium and hydrogen (every country table); Annex II of 2023/956 (direct emissions only), functional units of 2025/2547 (clinker, nitrogen), electricity per MWh (no free allocation; its default values, IEA data, not compiled); CBAM factor 2026-2034, CSCF 2026-2030 (2026/1862), mark-ups, Art. 9 reduction of 2026/2498. Replaces cbam-rules-2026.12.17 (iron and steel and aluminium only), whose tables are not carried: a receipt made under it names that version, and verification says it is needed",
}];

/// The current version.
// Compiled version list is nonempty.
#[cfg_attr(not(test), expect(clippy::arithmetic_side_effects))]
pub fn current_version() -> &'static RuleVersion {
    &VERSIONS[VERSIONS.len() - 1]
}

/// A value in grams per tonne as tonnes per tonne with six decimals.
pub(crate) fn tonnes(grams: u32) -> Dec {
    Dec::new(grams as i128, 6)
}

/// The digest of the rule data: SHA-256 of a plain listing of every table
/// row (one line each, fixed field order), so any change to any value changes it.
pub fn data_digest() -> &'static str {
    use std::sync::OnceLock;
    static DIGEST: OnceLock<String> = OnceLock::new();
    DIGEST.get_or_init(|| crate::sha256::sha256_hex(listing().as_bytes()))
}

fn cell_text(c: Cell) -> String {
    match c {
        Cell::V(g) => tonnes(g).to_string(),
        Cell::Dash => "-".into(),
        Cell::NotApplicable => "N/A".into(),
        Cell::SeeBelow => "see below".into(),
    }
}

fn bm_text(values: &[Bm]) -> String {
    values
        .iter()
        .map(|b| {
            format!(
                "{}@{}@{}",
                tonnes(b.grams),
                b.route.map_or("-", |r| r.letter()),
                b.years.tag()
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every row of every table, one line each.
pub fn listing() -> String {
    let mut out = String::new();
    out.push_str(&format!("version {}\n", current_version().id));
    for (y, f) in REMAINING_FREE_ALLOCATION_SHARE_BP {
        out.push_str(&format!("cbam_factor {y} {}\n", Dec::new(f as i128, 4)));
    }
    for (y, f) in CSCF {
        out.push_str(&format!("cscf {y} {}\n", Dec::new(f as i128, 4)));
    }
    for s in [
        Sector::IronSteel,
        Sector::Aluminium,
        Sector::Cement,
        Sector::Fertilisers,
        Sector::Hydrogen,
    ] {
        for y in [2026, 2027, 2028] {
            if let Some(m) = markup_pct(s, y) {
                out.push_str(&format!("markup {} {y} {m}\n", s.name()));
            }
        }
    }
    for s in Sector::ALL {
        out.push_str(&format!(
            "annex2 {} direct_only {}\n",
            s.name(),
            direct_only(s, "")
        ));
    }
    out.push_str("annex2 iron_and_steel 260112 direct_only false\n");
    out.push_str(&format!(
        "electricity {ELECTRICITY_CN} actual_max_g_per_mwh {ELECTRICITY_ACTUAL_MAX_G_PER_MWH}\n"
    ));
    out.push_str(&format!(
        "functional_unit clinker {}\n",
        CLINKER_UNIT_CODES.join(" ")
    ));
    out.push_str(&format!(
        "functional_unit nitrogen {} max_fraction_millionths {NITROGEN_FRACTION_MAX_MILLIONTHS}\n",
        NITROGEN_UNIT_PREFIXES.join(" ")
    ));
    out.push_str(&format!("scope calcined_clay {CALCINED_CLAY_TARIC}\n"));
    for (iso, name, a, b) in COUNTRIES {
        out.push_str(&format!("country {iso} {name} {a} {b}\n"));
    }
    for d in DEFAULT_VALUES.iter() {
        out.push_str(&format!(
            "dv {} {} {} {} {} {} {}\n",
            d.country,
            d.cn,
            d.sector.name(),
            cell_text(d.direct),
            cell_text(d.indirect),
            cell_text(d.total),
            d.route.iter().map(|r| r.letter()).collect::<String>()
        ));
    }
    for b in BENCHMARKS.iter() {
        out.push_str(&format!(
            "bm {} {} A[{}] B[{}]\n",
            b.cn,
            b.sector.name(),
            bm_text(b.column_a),
            bm_text(b.column_b)
        ));
    }
    for s in SOURCES.iter() {
        out.push_str(&format!(
            "source {} | {} | {} | {} | {}\n",
            s.id, s.act, s.provision, s.date, s.url
        ));
    }
    out
}
