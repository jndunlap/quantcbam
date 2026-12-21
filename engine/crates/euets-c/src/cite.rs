//! The rule each answer applies, named on its refusals as `rule` and `rule_url`, so a caller
//! can cite the article behind a wait (no price on sale) from the error alone, and the
//! readings of open law it depends on, as `readings`. The Python
//! package's explanations and the C++ result types cite the same articles; a test checks
//! that the three tables agree.

use crate::ffi::Fail;
use euets_rules::json::Value;

/// Regulation (EU) 2023/956, consolidated, as EUR-Lex serves it; an article number follows.
pub const LAW: &str =
    "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_";
/// Implementing Regulation (EU) 2025/2548, Article 5: how the weekly price is computed.
pub const PRICE_RULE: &str =
    "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32025R2548#art_5";
/// C(2026) 8367, Article 13(1): payment within the weekly sale window.
pub const ORDER_RULE: &str =
    "https://data.consilium.europa.eu/doc/document/ST-16474-2026-INIT/en/pdf#page=20";

/// A rule an answer applies: what a refusal cites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Query kinds 1 and 9 (replayed): the price in force (Art. 21(1)).
    Price,
    /// Query kind 2: the quarterly holding (Art. 22(2)).
    Holding,
    /// Query kinds 3 and 11 to 14 (the last fill and decision dates): the last weekly
    /// decision of the quarter (Art. 22(2)).
    LastWeek,
    /// Query kind 4: the annual surrender (Art. 22(1)).
    Surrender,
    /// Query kind 5: the repurchase cap (Art. 23(2)).
    Repurchase,
    /// Query kind 6: what becomes of a lot (Art. 24(1)).
    Split,
    /// Query kind 7: working days (Art. 2).
    WorkingDay,
    /// Query kinds 8 and 10 (replayed): an order paid in its sale window (C(2026) 8367 Art. 13(1)).
    OrderValid,
    /// `ets_fixing`: the weekly price computation (Implementing Regulation 2025/2548 Art. 5).
    Fixing,
}

impl Rule {
    /// The rule a query kind applies, or None for an unknown kind.
    pub fn of_kind(kind: i32) -> Option<Rule> {
        Some(match kind {
            1 => Rule::Price,
            2 => Rule::Holding,
            3 => Rule::LastWeek,
            4 => Rule::Surrender,
            5 => Rule::Repurchase,
            6 => Rule::Split,
            7 => Rule::WorkingDay,
            8 | 10 => Rule::OrderValid,
            9 => Rule::Price,
            11..=14 => Rule::LastWeek,
            _ => return None,
        })
    }

    /// The readings of open law the answer depends on, as `readings` gives them: the ids of
    /// docs/readings.mdx, which a compliance team signs off one by one. Empty when none.
    pub fn readings(self) -> &'static str {
        match self {
            Rule::Price => "R-1, R-2, R-3, R-4, R-5, R-6, R-8, R-9",
            Rule::Fixing => "R-1, R-2, R-3, R-4, R-5, R-8, R-9",
            Rule::OrderValid => "R-6, R-18",
            Rule::LastWeek => "R-18, R-19, R-26",
            Rule::Holding => "R-12, R-16, R-20, R-21, R-24",
            Rule::Surrender => "R-21, R-23, R-24",
            Rule::Repurchase => "R-13, R-14, R-22",
            Rule::Split => "R-13, R-14, R-15, R-17, R-23, R-24",
            Rule::WorkingDay => "",
        }
    }

    /// The article as `rule` gives it, and its link.
    pub fn citation(self) -> (&'static str, String) {
        let law = |article: &'static str, anchor: &str| (article, format!("{LAW}{anchor}"));
        match self {
            Rule::Price => law("Article 21(1)", "21"),
            Rule::Holding | Rule::LastWeek => law("Article 22(2)", "22"),
            Rule::Surrender => law("Article 22(1)", "22"),
            Rule::Repurchase => law("Article 23(2)", "23"),
            Rule::Split => law("Article 24(1)", "24"),
            Rule::WorkingDay => law("Article 2", "2"),
            Rule::OrderValid => ("Article 13(1)", ORDER_RULE.to_owned()),
            Rule::Fixing => ("Article 5", PRICE_RULE.to_owned()),
        }
    }
}

impl Fail {
    /// Names the rule that refused. An error about a row of the caller's data (it names a
    /// `table`) is not a rule's refusal and is left as it is, as is one already cited.
    pub fn cited(self, rule: Option<Rule>) -> Fail {
        let named = |key: &str| self.detail.iter().any(|(k, _)| k == key);
        match rule {
            Some(rule) if !named("table") && !named("rule") => {
                let (article, url) = rule.citation();
                let cited = self
                    .with("rule", Value::str(article))
                    .with("rule_url", Value::str(&url));
                match rule.readings() {
                    "" => cited,
                    ids => cited.with("readings", Value::str(ids)),
                }
            }
            _ => self,
        }
    }
}
