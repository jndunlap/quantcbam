//! Safe side of the proposed C ABI. The caller supplies a UTF-8 pool plus
//! arrays of offset/length pairs. No pointers survive validation. The FFI
//! wrapper owns handles, byte lengths, error storage and panic containment.

use crate::{Auction, BoundaryWeek, CarrySource, Error, Fixing, Index, Market, Options, Published};

/// Byte range within the caller's shared UTF-8 pool. Zero length denotes blank.
#[derive(Default, Clone, Copy, Debug)]
#[repr(C)]
pub struct Field {
    /// Byte position of the first character.
    pub offset: u32,
    /// Length in bytes, excluding any terminator.
    pub length: u32,
}

impl Field {
    fn read(self, pool: &str) -> Result<&str, Error> {
        let start = self.offset as usize;
        (self.length as usize)
            .checked_add(start)
            .and_then(|end| pool.get(start..end))
            .ok_or_else(|| {
                Error::invalid(
                    "Keep each field inside the buffer and on UTF-8 character boundaries.",
                )
            })
    }
}

/// One auction in date, label, EUR price, volume, status, currency order.
pub type AuctionFields = [Field; 6];
/// One release in period, EUR price, publication date order.
pub type PublishedFields = [Field; 3];

/// Construct a reusable snapshot. allow_gaps is 0 or 1.
pub fn market(
    pool: &[u8],
    as_of: Field,
    auctions: &[AuctionFields],
    published: &[PublishedFields],
    allow_gaps: u32,
) -> Result<Market, Error> {
    let text =
        std::str::from_utf8(pool).map_err(|_| Error::invalid("Encode the market as UTF-8."))?;
    if allow_gaps > 1 {
        return Err(Error::invalid("Set allow_gaps to 0 or 1."));
    }
    let mut rows = Vec::with_capacity(auctions.len());
    for (i, r) in auctions.iter().enumerate() {
        let get = |k: usize, name| r[k].read(text).map_err(|e| e.at("auctions", i, name));
        rows.push(Auction {
            date: get(0, "date")?,
            auction: get(1, "auction")?,
            clearing_price: get(2, "clearing_price")?,
            volume: get(3, "volume")?,
            status: get(4, "status")?,
            currency: get(5, "currency")?,
        });
    }
    let mut releases = Vec::with_capacity(published.len());
    for (i, r) in published.iter().enumerate() {
        let get = |k: usize, name| r[k].read(text).map_err(|e| e.at("published", i, name));
        releases.push(Published {
            period: get(0, "period")?,
            price: get(1, "price")?,
            published_on: get(2, "published_on")?,
        });
    }
    Market::new(as_of.read(text)?, &rows, &releases, allow_gaps == 1)
}

/// Calculate an observed fixing. Index 0 is CBAM, 1 is AUCTION. Option bits
/// are partial 1, missing_return 2, half_even 4, reject_cancelled 8, any_day 16,
/// calendar_finality 32, by_end 64 or by_start 128, weekly_only 256 or any_week 512.
pub fn fixing(snapshot: &Market, index: u32, period: &[u8], flags: u32) -> Result<Fixing, Error> {
    let index = match index {
        0 => Index::Cbam,
        1 => Index::Auction,
        _ => return Err(Error::invalid("Choose 0 for CBAM or 1 for AUCTION.")),
    };
    if flags & !1023 != 0
        || flags & 192 == 192
        || flags & 768 == 768
        || (index == Index::Auction && flags & !35 != 0)
    {
        return Err(Error::invalid(
            "Remove unknown or inapplicable fixing flags.",
        ));
    }
    let period = std::str::from_utf8(period)
        .map_err(|_| Error::invalid("Encode the period as UTF-8."))?
        .parse()?;
    snapshot.fix(
        index,
        &period,
        Options {
            partial: flags & 1 != 0,
            missing_return: flags & 2 != 0,
            half_even: flags & 4 != 0,
            reject_cancelled: flags & 8 != 0,
            any_day: flags & 16 != 0,
            calendar_finality: flags & 32 != 0,
            boundary_week: match flags & 192 {
                64 => BoundaryWeek::ByEnd,
                128 => BoundaryWeek::ByStart,
                _ => BoundaryWeek::Split,
            },
            carry_source: match flags & 768 {
                256 => CarrySource::WeeklyOnly,
                512 => CarrySource::AnyWeek,
                _ => CarrySource::Reconstruct,
            },
        },
    )
}

/// Fast scalar access. Return the status code and write EUR × 10,000 to out.
/// Codes are computed 1, published 2, carried 3, partial 4, reconstructed 5, unavailable 0.
/// Use the receipt for values larger than a u64.
pub fn value(f: &Fixing, out: &mut u64) -> Result<i32, Error> {
    use crate::Status::*;
    *out =
        f.value.unwrap_or(0).try_into().map_err(|_| {
            Error::invalid("Read the exact value from the receipt. It exceeds u64.")
        })?;
    Ok(match f.status {
        Computed => 1,
        Published => 2,
        Carried => 3,
        Reconstructed => 5,
        Partial => 4,
        Unavailable => 0,
    })
}

/// UTF-8 JSON, without a terminator. Exact totals and monetary values are
/// decimal strings so a consumer never has to parse them through a double.
pub fn receipt(f: &Fixing) -> String {
    fn quoted(out: &mut String, s: &str) {
        out.push('"');
        for c in s.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
                _ => out.push(c),
            }
        }
        out.push('"');
    }
    fn optional(out: &mut String, s: Option<&str>) {
        if let Some(v) = s {
            quoted(out, v)
        } else {
            out.push_str("null")
        }
    }
    fn append(out: &mut String, f: &Fixing) {
        let e = &f.evidence;
        let index = if f.index == Index::Cbam {
            "CBAM"
        } else {
            "AUCTION"
        };
        out.push_str(&format!(
            r#"{{"index":"{index}","period":"{}","status":"{}","as_of":"#,
            f.period.label(),
            f.status.name()
        ));
        quoted(out, &f.as_of);
        out.push_str(&format!(
            r#","start":"{}","end":"{}","complete":{}"#,
            f.period.start(),
            f.period.end(),
            f.complete()
        ));
        out.push_str(r#","rule":"#);
        optional(out, f.rule.map(|r| r.id()));
        out.push_str(r#","value_1e4":"#);
        optional(out, f.value.map(|n| n.to_string()).as_deref());
        out.push_str(r#","computed_cents":"#);
        optional(out, f.computed.map(|n| n.to_string()).as_deref());
        out.push_str(r#","published_cents":"#);
        optional(out, f.published.map(|n| n.to_string()).as_deref());
        out.push_str(r#","difference_cents":"#);
        optional(out, f.difference_cents().map(|n| n.to_string()).as_deref());
        out.push_str(r#","carried_from":"#);
        optional(out, f.carried_from.as_ref().map(|p| p.label()));
        out.push_str(r#","reason":"#);
        optional(out, f.reason.as_deref());
        out.push_str(&format!(
            r#","included":{:?},"excluded":{:?},"weighted_cents":"{}","volume":"{}","components":["#,
            e.included, e.excluded, e.weighted_cents, e.volume
        ));
        for (i, c) in f.components.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            append(out, c);
        }
        out.push_str("]}");
    }
    let mut out = String::new();
    append(&mut out, f);
    out
}
