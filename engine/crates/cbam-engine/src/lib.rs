//! The CBAM certificate account as a rule machine: lots, obligations, surrender, sell-back,
//! expiry and the 2026 class (`engine/reference/account.md`). Each step returns a new
//! [Account](account::Account) or a [Rejected] action, and `check` and `check_step` report the
//! first [Violation]. The tests compare its reachable states and transitions with the TLA+
//! model in `engine/tla` and with `euets-fixing`'s `surrender_due` and `repurchase_cap`.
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

use std::fmt;

pub mod account;
pub mod history;
mod units;

/// The five periods of a calendar year, of the account machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Period {
    /// January to March.
    Q1,
    /// April to June.
    Q2,
    /// July to the September surrender deadline.
    Q3,
    /// October, ending with certificate expiry.
    Q4a,
    /// November and December.
    Q4b,
}

impl Period {
    /// Calendar order, matching the ledger’s B3 week counts.
    pub const ALL: [Period; 5] = [Period::Q1, Period::Q2, Period::Q3, Period::Q4a, Period::Q4b];

    /// The period label used by the models and scenario files.
    pub fn as_str(self) -> &'static str {
        match self {
            Period::Q1 => "Q1",
            Period::Q2 => "Q2",
            Period::Q3 => "Q3",
            Period::Q4a => "Q4a",
            Period::Q4b => "Q4b",
        }
    }

    /// Read an exact model period label.
    pub fn parse(name: &str) -> Option<Period> {
        Period::ALL.into_iter().find(|p| p.as_str() == name)
    }

    /// The period after this one, and whether the year turns.
    pub fn next(self) -> (Period, bool) {
        match self {
            Period::Q1 => (Period::Q2, false),
            Period::Q2 => (Period::Q3, false),
            Period::Q3 => (Period::Q4a, false),
            Period::Q4a => (Period::Q4b, false),
            Period::Q4b => (Period::Q1, true),
        }
    }
}

/// A refused step leaves the source state unchanged. Match its [Reason] by variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejected(
    /// The condition that prevented this step.
    pub Reason,
);

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl std::error::Error for Rejected {}

// Keep the model identifiers, public documentation and display text together.
macro_rules! rule_errors {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $message:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $(#[doc = $message] $variant,)+
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(match self {
                    $(Self::$variant => $message,)+
                })
            }
        }

        impl std::error::Error for $name {}
    };
}

rule_errors! {
    /// A failed rule condition or a quantity out of range.
    Reason {
        AlreadyAuthorised => "R1: already authorised",
        CannotBuy => "R3: needs at least one certificate, an authorised declarant and open sales",
        NoPreviousYear => "R4: there is no previous year to declare",
        CannotDeclare => "R4: needs an authorised declarant, a period before the deadline and no earlier declaration",
        CannotSurrender => "R5: the year must be over and declared or settled, the lot must hold enough, and no more than is still due",
        CannotRepurchase => "R6: the lot must hold enough, the cap must not be passed, and last year must be surrendered in full",
        Overflow => "a quantity is out of range",
    }
}

rule_errors! {
    /// The first failed account property (P1 to P12).
    Violation {
        P1Conservation => "P1 Conservation",
        P2SurrenderBounded => "P2 SurrenderBounded",
        P3RepurchaseBounded => "P3 RepurchaseBounded",
        P4NothingSurvivesExpiry => "P4 NothingSurvivesExpiry",
        P5UnauthorisedIsFlagged => "P5 UnauthorisedIsFlagged",
        P6ShortfallBounded => "P6 ShortfallBounded",
        P7OnlyAuthorisedAct => "P7 OnlyAuthorisedAct",
        P8NothingEarly => "P8 NothingEarly",
        P9FlagsAreSticky => "P9 FlagsAreSticky",
        P10NothingGoesBack => "P10 NothingGoesBack",
        P11ShortfallExact => "P11 ShortfallExact",
        P12HoldingCheckExact => "P12 HoldingCheckExact",
    }
}
