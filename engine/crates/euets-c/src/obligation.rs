//! The annual obligation: what to surrender for a year's imports and by when, and how many
//! certificates of a purchase year may still be sold back (account D1, D2, D4).

use crate::cbam::{ets_import, fixing_fail, totals};
use crate::ffi::*;
use crate::units::Ymd;

// For annual calculations the previous quarters end on 30 September.
fn annual(sums: &euets_fixing::HoldingBasis) -> euets_fixing::AnnualTotals {
    euets_fixing::AnnualTotals {
        mass: sums.mass,
        base: sums.base,
        through_september: sums.before,
    }
}

/// What to surrender for one import year.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_surrender_due {
    /// Whole certificates to surrender; 0 when not liable.
    pub certificates: i64,
    /// The surrender deadline, YYYYMMDD: 30 September of the next year.
    pub deadline: i32,
    /// 1 if the year's mass is above 50,000 kg, else 0.
    pub liable: i32,
    /// 1 if `certificates` is the declared figure, 0 if the estimate from import certificates.
    pub declared: i32,
    /// Reserved, zero.
    pub reserved: i32,
}

pub(crate) fn whole(n: i64, what: &str) -> Result<u64, Fail> {
    u64::try_from(n).map_err(|_| Fail::invalid(format!("{what} must not be negative")))
}

/// What to surrender for the imports dated in `year` (2026 or later) and by when: the declared
/// verified emissions `declared` (whole certificates), or with `declared` -1 the year's holding
/// base as an estimate; nothing when the year's mass is 50,000 kg or less.
///
/// # Safety
/// `imports` must be NULL with a count of 0, or point to that many initialised elements that
/// stay valid and unmodified for the call; `out` must be NULL or point to writable memory for
/// one result. NULL and misaligned pointers are refused with a status, not undefined behaviour.
#[no_mangle]
pub unsafe extern "C" fn ets_surrender_due(
    imports: *const ets_import,
    import_count: usize,
    year: i32,
    declared: i64,
    out: *mut ets_surrender_due,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Surrender, || {
        check_out(out, "out")?;
        // SAFETY: the caller passes `import_count` imports.
        let rows = unsafe { slice(imports, import_count, "imports") }?;
        let (imports, _) = totals(rows, year, 1231, 1001, false)?;
        let declared = if declared == -1 {
            None
        } else {
            Some(whole(declared, "declared")?)
        };
        let due = euets_fixing::surrender_from_totals(annual(&imports), year, declared)
            .map_err(fixing_fail)?;
        let result = encode_due(due)?;
        // SAFETY: checked above.
        unsafe { put(out, result, "out") }?;
        Ok(())
    })
}

/// How many of the `bought` certificates bought in `year` (2027 or later) may still be sold
/// back on `as_of` (YYYYMMDD), less the `repurchased` already sold back. The cap follows
/// the year-end holding requirement or covers all purchases for a closed exempt year.
/// It is zero from 1 November of the second year after purchase.
///
/// # Safety
/// As [`ets_surrender_due()`], with `out` writable for one `int64`.
#[no_mangle]
pub unsafe extern "C" fn ets_repurchase_cap(
    imports: *const ets_import,
    import_count: usize,
    year: i32,
    bought: i64,
    repurchased: i64,
    as_of: i32,
    out: *mut i64,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Repurchase, || {
        check_out(out, "out")?;
        let day = Ymd(as_of).text("as_of")?;
        // SAFETY: the caller passes `import_count` imports.
        let rows = unsafe { slice(imports, import_count, "imports") }?;
        let through = match (as_of / 10000).cmp(&year) {
            std::cmp::Ordering::Less => 0,
            std::cmp::Ordering::Equal => as_of % 10000,
            std::cmp::Ordering::Greater => 1231,
        };
        let (imports, _) = totals(rows, year, through, 1001, false)?;
        let (bought, repurchased) = (whole(bought, "bought")?, whole(repurchased, "repurchased")?);
        let n = euets_fixing::cap_from_totals(annual(&imports), year, bought, repurchased, &day)
            .map_err(fixing_fail)?;
        let n = i64::try_from(n).map_err(|_| Fail::invalid("the cap does not fit int64"))?;
        // SAFETY: checked above.
        unsafe { put(out, n, "out") }?;
        Ok(())
    })
}

/// A lot split by what becomes of it (account.md section 11).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_holding_split {
    /// Surrendered for the year.
    pub surrendered: i64,
    /// Of the rest, what may be sold back at the price paid.
    pub refundable: i64,
    /// The remainder, at risk of cancellation.
    pub at_risk: i64,
    /// The surrender deadline for the year, YYYYMMDD.
    pub surrender_by: i32,
    /// The last day to ask for the sell-back, YYYYMMDD.
    pub sell_back_by: i32,
    /// The last surrender deadline that can use the part at risk, YYYYMMDD.
    pub at_risk_until: i32,
    /// The day the part at risk is cancelled, YYYYMMDD.
    pub cancelled_on: i32,
    /// Reserved, zero.
    pub reserved: i64,
}

/// What becomes of `quantity` certificates bought on `bought` (YYYYMMDD) for the imports of
/// `year` (2027 or later): surrendered, refundable at the price paid, or at risk of
/// cancellation, with the date that ends each. `declared` is the verified figure for `year`,
/// or -1 for the estimate from import certificates.
///
/// # Safety
/// As [`ets_surrender_due()`], with `out` writable for one `ets_holding_split`.
#[no_mangle]
pub unsafe extern "C" fn ets_holding_split(
    imports: *const ets_import,
    import_count: usize,
    year: i32,
    quantity: i64,
    bought: i32,
    declared: i64,
    out: *mut ets_holding_split,
) -> ets_status {
    // SAFETY: identical input and output requirements.
    unsafe {
        ets_holding_split_with_repurchases(
            imports,
            import_count,
            year,
            quantity,
            bought,
            declared,
            0,
            out,
        )
    }
}

/// Split the remaining `quantity` after `repurchased` earlier returns from the
/// same purchase year. Earlier returns consume the cap, not the remaining lot.
///
/// # Safety
/// Same arrays and writable output as [`ets_holding_split()`].
#[no_mangle]
pub unsafe extern "C" fn ets_holding_split_with_repurchases(
    imports: *const ets_import,
    import_count: usize,
    year: i32,
    quantity: i64,
    bought: i32,
    declared: i64,
    repurchased: i64,
    out: *mut ets_holding_split,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Split, || {
        check_out(out, "out")?;
        // SAFETY: the caller passes `import_count` imports.
        let rows = unsafe { slice(imports, import_count, "imports") }?;
        let later = bought / 10000 != year;
        let (imports, next) = totals(rows, year, 1231, 1001, later)?;
        let day = Ymd(bought).text("bought")?;
        let declared = if declared == -1 {
            None
        } else {
            Some(whole(declared, "declared")?)
        };
        let h = euets_fixing::split_from_totals_with_repurchases(
            annual(&imports),
            annual(if later { &next } else { &imports }),
            year,
            whole(quantity, "quantity")?,
            &day,
            declared,
            whole(repurchased, "repurchased")?,
        )
        .map_err(fixing_fail)?;
        let result = encode_split(h)?;
        // SAFETY: checked above.
        unsafe { put(out, result, "out") }?;
        Ok(())
    })
}

/// Surrender the oldest lots first, and of the rest sell back the oldest first.
pub const ETS_LOT_FIFO: i32 = 1;
/// Surrender the cheapest lots first, and of the rest sell back the dearest first.
pub const ETS_LOT_CHEAPEST_SURRENDERED: i32 = 2;

/// One purchase of certificates for the imports of a year.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
#[allow(non_camel_case_types)]
pub struct ets_lot {
    /// The day of purchase, YYYYMMDD.
    pub bought: i32,
    /// Reserved, zero.
    pub reserved: i32,
    /// Certificates bought.
    pub quantity: i64,
    /// The price paid per certificate in micro-euros, or -1 if not given (then only
    /// ETS_LOT_FIFO can be used).
    pub price_micros: i64,
}

/// What becomes of each of `lot_count` lots bought for the imports of `year` (2027 or later),
/// sharing one obligation and one sell-back cap per purchase year: `out[i]` for `lots[i]`.
/// `choice` is ETS_LOT_FIFO or ETS_LOT_CHEAPEST_SURRENDERED; there is no default, because the
/// regulation does not say which lots the registry uses. `declared` as for
/// [`ets_holding_split()`].
///
/// # Safety
/// As [`ets_surrender_due()`], with `lots` readable for `lot_count` values and `out`
/// writable for `lot_count` values (either may be null when `lot_count` is 0).
#[no_mangle]
pub unsafe extern "C" fn ets_split_lots(
    imports: *const ets_import,
    import_count: usize,
    year: i32,
    lots: *const ets_lot,
    lot_count: usize,
    declared: i64,
    choice: i32,
    out: *mut ets_holding_split,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Split, || {
        if lot_count > 0 {
            check_out(out, "out")?;
        }
        let choice = match choice {
            ETS_LOT_FIFO => euets_fixing::LotChoice::Fifo,
            ETS_LOT_CHEAPEST_SURRENDERED => euets_fixing::LotChoice::CheapestSurrendered,
            _ => {
                return Err(Fail::invalid(format!(
                    "choice must be ETS_LOT_FIFO (1) or ETS_LOT_CHEAPEST_SURRENDERED (2); got \
                     {choice}. The regulation does not say which lots are used, so none is assumed."
                )))
            }
        };
        // SAFETY: the caller passes `import_count` imports and `lot_count` lots.
        let rows = unsafe { slice(imports, import_count, "imports") }?;
        // SAFETY: as above.
        let given = unsafe { slice(lots, lot_count, "lots") }?;
        let (imports, next) = totals(rows, year, 1231, 1001, true)?;
        let mut days = Vec::with_capacity(given.len());
        let mut parts = Vec::with_capacity(given.len());
        for (i, lot) in given.iter().enumerate() {
            days.push(
                Ymd(lot.bought)
                    .text("bought")
                    .map_err(|f| f.at("lots", i, "bought"))?,
            );
            let quantity =
                whole(lot.quantity, "quantity").map_err(|f| f.at("lots", i, "quantity"))?;
            let price = match lot.price_micros {
                -1 => None,
                p => Some(whole(p, "price_micros").map_err(|f| f.at("lots", i, "price_micros"))?),
            };
            parts.push((quantity, price));
        }
        let lots: Vec<euets_fixing::Lot<'_>> = days
            .iter()
            .zip(&parts)
            .map(|(d, &(quantity, price))| euets_fixing::Lot {
                bought: d,
                quantity,
                price,
            })
            .collect();
        let declared = if declared == -1 {
            None
        } else {
            Some(whole(declared, "declared")?)
        };
        let splits = euets_fixing::split_lots_from_totals(
            annual(&imports),
            annual(&next),
            year,
            &lots,
            declared,
            choice,
        )
        .map_err(fixing_fail)?
        .into_iter()
        .map(encode_split)
        .collect::<Result<Vec<_>, _>>()?;
        if !splits.is_empty() {
            // SAFETY: out has checked alignment and room for lot_count values by contract;
            // the fresh results cannot overlap it, and there is one per lot.
            unsafe { std::ptr::copy_nonoverlapping(splits.as_ptr(), out, splits.len()) };
        }
        Ok(())
    })
}

pub(crate) fn encode_due(due: euets_fixing::SurrenderDue) -> Result<ets_surrender_due, Fail> {
    let deadline = Ymd::parse_iso(&due.deadline).0;
    if deadline == 0 {
        return Err(Fail::new(ETS_E_INTERNAL, "deadline"));
    }
    Ok(ets_surrender_due {
        certificates: i64::try_from(due.certificates)
            .map_err(|_| Fail::invalid("the certificates do not fit int64"))?,
        deadline,
        liable: i32::from(due.liable),
        declared: i32::from(due.declared),
        reserved: 0,
    })
}

pub(crate) fn encode_split(h: euets_fixing::HoldingSplit) -> Result<ets_holding_split, Fail> {
    let count = |n: u64| i64::try_from(n).map_err(|_| Fail::invalid("a count does not fit int64"));
    Ok(ets_holding_split {
        surrendered: count(h.surrendered)?,
        refundable: count(h.refundable)?,
        at_risk: count(h.at_risk)?,
        surrender_by: Ymd::parse_iso(&h.surrender_by).0,
        sell_back_by: Ymd::parse_iso(&h.sell_back_by).0,
        at_risk_until: Ymd::parse_iso(&h.at_risk_until).0,
        cancelled_on: Ymd::parse_iso(&h.cancelled_on).0,
        reserved: 0,
    })
}
