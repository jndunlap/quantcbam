//! Observed fixings, independent of the certificate payment calendar.

use crate::cbam::{
    auction_text, engine_rows, ets_auction, fixing_fail, ETS_PRICE_CARRIED, ETS_PRICE_COMPUTED,
    ETS_PRICE_RECONSTRUCTED,
};
use crate::ffi::*;
use crate::units::{fill, fixed_text, Micros, Ymd};
use euets_fixing::{capi, Market, Published, Status};

/// An official release supplied by the caller.
pub const ETS_PRICE_PUBLISHED: i32 = 2;
/// The period is still open.
pub const ETS_PRICE_PARTIAL: i32 = 4;
/// Certificate fixing or mean of certificate fixings.
pub const ETS_INDEX_CBAM: i32 = 0;
/// Direct auction volume-weighted average.
pub const ETS_INDEX_AUCTION: i32 = 1;

/// One official release.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ets_published {
    /// NUL-padded 2026 quarter or ISO week label.
    pub period: [u8; 16],
    /// Actual publication date, YYYYMMDD.
    pub published_on: i32,
    /// Must be zero.
    pub reserved: i32,
    /// Positive EUR micros, whole cents.
    pub price_micros: i64,
}

/// A single observation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct ets_fixing_request {
    /// NUL-padded period label or ISO date.
    pub period: [u8; 16],
    /// Inclusive observation cutoff, YYYYMMDD.
    pub as_of: i32,
    /// ETS_INDEX_CBAM or ETS_INDEX_AUCTION.
    pub index: i32,
    /// One to allow an incomplete period, zero otherwise.
    pub partial: i32,
    /// Must be zero.
    pub reserved: i32,
}

/// The resolved price and any amounts available for reconciliation.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ets_fixing_result {
    /// EUR micros, retaining all four decimal places of a period average.
    pub value_micros: i64,
    /// Calculation in cents, or -1 if absent.
    pub computed_cents: i64,
    /// Release in cents, or -1 if absent.
    pub published_cents: i64,
    /// One of ETS_PRICE_*.
    pub status: i32,
    /// Zero for a partial observation, one otherwise.
    pub complete: i32,
    /// NUL-padded resolved period.
    pub period: [u8; 16],
    /// NUL-padded source week, empty without a carry.
    pub carried_from: [u8; 16],
}

fn label(bytes: &[u8; 16]) -> Result<&str, Fail> {
    let text = fixed_text(bytes, "period")?;
    if !text.is_ascii()
        || text.is_empty()
        || text.len() == bytes.len()
        || fill::<16>(text, "period")? != *bytes
    {
        return Err(Fail::invalid(
            "period must be a nonempty NUL-padded ASCII label",
        ));
    }
    Ok(text)
}

fn cents(value: Option<u64>) -> Result<i64, Fail> {
    value.map_or(Ok(-1), |v| {
        i64::try_from(v).map_err(|_| Fail::invalid("price does not fit int64 cents"))
    })
}

fn observe(
    rows: &[ets_auction],
    releases: &[ets_published],
    req: &ets_fixing_request,
) -> Result<ets_fixing_result, Fail> {
    observe_at(rows, releases, req, None)
}
fn observe_at(
    rows: &[ets_auction],
    releases: &[ets_published],
    req: &ets_fixing_request,
    known: Option<&[i32]>,
) -> Result<ets_fixing_result, Fail> {
    if req.reserved != 0 || !matches!(req.partial, 0 | 1) {
        return Err(Fail::invalid(
            "reserved must be zero and partial must be 0 or 1",
        ));
    }
    let index = match req.index {
        ETS_INDEX_CBAM => 0,
        ETS_INDEX_AUCTION if releases.is_empty() => 1,
        ETS_INDEX_AUCTION => return Err(Fail::invalid("AUCTION cannot use published prices")),
        _ => {
            return Err(Fail::invalid(
                "index must be ETS_INDEX_CBAM or ETS_INDEX_AUCTION",
            ))
        }
    };
    let period = label(&req.period)?;
    let cutoff = Ymd(req.as_of).text("as_of")?;
    let mut auctions = auction_text(rows)?;
    if let Some(days) = known {
        auctions = crate::columns::prepared::history::disclosed(&auctions, days, req.as_of)?;
    }
    let mut owned = Vec::with_capacity(releases.len());
    for (i, row) in releases.iter().enumerate() {
        if row.reserved != 0 {
            return Err(Fail::invalid("reserved must be zero").at("published", i, "reserved"));
        }
        if row.price_micros <= 0 || row.price_micros % 10_000 != 0 {
            return Err(
                Fail::invalid("published price must be positive whole cents").at(
                    "published",
                    i,
                    "price_micros",
                ),
            );
        }
        owned.push((
            label(&row.period).map_err(|e| e.at("published", i, "period"))?,
            Micros(row.price_micros).text(),
            Ymd(row.published_on)
                .text("published_on")
                .map_err(|e| e.at("published", i, "published_on"))?,
        ));
    }
    let published: Vec<_> = owned
        .iter()
        .map(|(period, price, published_on)| Published {
            period,
            price,
            published_on,
        })
        .collect();
    let market =
        Market::new(&cutoff, &engine_rows(&auctions), &published, false).map_err(fixing_fail)?;
    let value = capi::fixing(
        &market,
        index,
        period.as_bytes(),
        u32::from(req.partial == 1),
    )
    .map_err(fixing_fail)?;
    let status = match value.status {
        Status::Computed => ETS_PRICE_COMPUTED,
        Status::Carried => ETS_PRICE_CARRIED,
        Status::Reconstructed => ETS_PRICE_RECONSTRUCTED,
        Status::Published => ETS_PRICE_PUBLISHED,
        Status::Partial => ETS_PRICE_PARTIAL,
        Status::Unavailable => {
            return Err(Fail::new(ETS_E_MISSING_FIXING, "No observation available"))
        }
    };
    Ok(ets_fixing_result {
        value_micros: value
            .value
            .and_then(Micros::from_e4)
            .ok_or_else(|| Fail::invalid("price does not fit int64 micros"))?
            .0,
        computed_cents: cents(value.computed)?,
        published_cents: cents(value.published)?,
        status,
        complete: i32::from(value.complete()),
        period: fill(value.period.label(), "period")?,
        carried_from: fill(
            value.carried_from.as_ref().map_or("", |p| p.label()),
            "carried_from",
        )?,
    })
}

/// Observe one period through the request date. On error `out` is unchanged.
///
/// # Safety
/// Each nonempty array must be readable for its count, and `request` for one
/// request. Inputs must stay immutable for this call. `out` must be writable
/// for one result and disjoint from all inputs. Null pointers and misaligned
/// addresses are rejected (null arrays with zero count are allowed).
#[no_mangle]
pub unsafe extern "C" fn ets_fixing(
    auctions: *const ets_auction,
    auction_count: usize,
    published: *const ets_published,
    published_count: usize,
    request: *const ets_fixing_request,
    out: *mut ets_fixing_result,
) -> ets_status {
    crate::ffi::guard_rule(crate::cite::Rule::Fixing, || {
        check_out(out, "out")?;
        // SAFETY: caller guarantees readable inputs, slice checks alignment and lengths.
        let (rows, releases, req) = unsafe {
            (
                slice(auctions, auction_count, "auctions")?,
                slice(published, published_count, "published")?,
                slice(request, 1, "request")?,
            )
        };
        let request = req
            .first()
            .ok_or_else(|| Fail::invalid("missing request"))?;
        let result = observe(rows, releases, request)?;
        // SAFETY: caller guarantees a writable, disjoint destination.
        unsafe { put(out, result, "out") }
    })
}

/// As ets_fixing with one disclosure per auction, YYYYMMDD or zero for sale date.
/// # Safety
/// As ets_fixing. known must additionally point to auction_count readable dates.
#[no_mangle]
pub unsafe extern "C" fn ets_fixing_known(
    known: *const i32,
    auctions: *const ets_auction,
    auction_count: usize,
    published: *const ets_published,
    published_count: usize,
    request: *const ets_fixing_request,
    out: *mut ets_fixing_result,
) -> ets_status {
    guard(|| {
        check_out(out, "out")?;
        // SAFETY: caller guarantees readable inputs, slice checks alignment and lengths.
        let (rows, releases, req) = unsafe {
            (
                slice(auctions, auction_count, "auctions")?,
                slice(published, published_count, "published")?,
                slice(request, 1, "request")?,
            )
        };
        let request = req
            .first()
            .ok_or_else(|| Fail::invalid("missing request"))?;
        // SAFETY: caller supplies auction_count disclosure days, checked before access.
        let days = unsafe { slice(known, auction_count, "known_on")? };
        let result = observe_at(rows, releases, request, Some(days))?;
        // SAFETY: caller guarantees a writable, disjoint destination.
        unsafe { put(out, result, "out") }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(period: &str, as_of: i32) -> ets_fixing_request {
        ets_fixing_request {
            period: fill(period, "period").unwrap(),
            as_of,
            ..Default::default()
        }
    }

    fn sale(date: i32, price_micros: i64, volume_t: i64) -> ets_auction {
        ets_auction {
            date,
            status: 0,
            price_micros,
            volume_t,
            platform: [0; 8],
        }
    }

    #[test]
    fn week_observation_cutoff_and_release() {
        let rows = [
            sale(20270406, 80_000_000, 1000),
            sale(20270408, 84_000_000, 3000),
        ];
        let mut req = request("2027-W14", 20270407);
        let releases = [ets_published {
            period: req.period,
            published_on: 20270412,
            price_micros: 83_050_000,
            reserved: 0,
        }];
        assert!(observe(&rows, &releases, &req).is_err());
        req.partial = 1;
        let running = observe(&rows, &releases, &req).unwrap();
        assert_eq!(
            (running.value_micros, running.status, running.complete),
            (80_000_000, ETS_PRICE_PARTIAL, 0)
        );
        req.as_of = 20270411;
        let closed = observe(&rows, &releases, &req).unwrap();
        assert_eq!(
            (
                closed.computed_cents,
                closed.published_cents,
                closed.complete
            ),
            (8300, -1, 1)
        );
        req.as_of = 20270412;
        let released = observe(&rows, &releases, &req).unwrap();
        assert_eq!(
            (released.value_micros, released.status),
            (83_050_000, ETS_PRICE_PUBLISHED)
        );
        assert_eq!(released.published_cents - released.computed_cents, 5);
    }

    #[test]
    fn rounded_monday_weeks_have_equal_weight() {
        let rows = [
            sale(20270104, 90_000_000, 1),
            sale(20270105, 90_010_000, 1),
            sale(20270111, 80_000_000, 200),
        ];
        // First week rounds half up to 90.01. Each subsequent week contributes 80.
        for (label, expected) in [
            ("2027-01", 82_502_500),
            ("2027Q1", 80_770_000),
            ("2027H1", 80_385_000),
            ("2027", 80_192_500),
        ] {
            let obs = observe(&rows, &[], &request(label, 20280102)).unwrap();
            assert_eq!(obs.value_micros, expected, "{label}");
            assert_eq!((obs.computed_cents, obs.published_cents), (-1, -1));
        }
        let carried = observe(&rows, &[], &request("2027-01-23", 20270124)).unwrap();
        assert_eq!(carried.status, ETS_PRICE_CARRIED);
        assert_eq!(carried.carried_from, fill("2027-W02", "source").unwrap());
        let mut req = request("2027-01", 20270131);
        req.index = ETS_INDEX_AUCTION;
        assert_eq!(observe(&rows, &[], &req).unwrap().value_micros, 80_099_100);
        assert!(cents(Some(u64::MAX)).is_err());
    }
}
