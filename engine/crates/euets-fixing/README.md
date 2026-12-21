# euets-fixing

Calculate an observed CBAM price or an auction average from a supplied market.
The [fixing reference](../../reference/fixing.md) explains the legal rules,
the open conventions and the difference between a fixing and a forward.

```rust
use euets_fixing::{Auction, Index, Market, Options, Status};

let rows = [
    Auction { date: "2026-01-12", clearing_price: "80.00", volume: "1000", ..Auction::default() },
    Auction { date: "2026-03-13", clearing_price: "90.01", volume: "3000", ..Auction::default() },
];
// This synthetic example intentionally omits weeks of history.
let snapshot = Market::new("2026-04-07", &rows, &[], true)?;
let quarter = "2026Q1".parse()?;
let answer = snapshot.fix(Index::Cbam, &quarter, Options::default())?;
assert_eq!(answer.status, Status::Computed);
assert_eq!(answer.computed, Some(8751)); // cents, rounded once
let plain = snapshot.fix(Index::Auction, &quarter, Options::default())?;
assert_eq!(plain.value, Some(875075)); // EUR 87.5075
# Ok::<(), euets_fixing::Error>(())
```

Build the immutable snapshot once. Its sorted history, calendar and release
lookup can be shared by all readers. A CBAM day selects its calculation
quarter in 2026 or ISO week from 2027. An explicit ISO week uses the date
of its Sunday. Only 1–3 January contribute directly to CBAM 2026-W53.
An earlier allowance average used as a basis is labelled reconstructed.
Both indices wait for period end. See `WorkingDays` for scheduled dates
with caller-supplied Commission holidays. A longer CBAM period averages individual
rounded official prices. AUCTION uses the underlying sales over the entire
requested period. Neither takes a futures curve. A missing observed price
raises `MissingFixing` unless the caller requests an unavailable result.

Use ISO dates and ordinary decimal text, including scientific notation.
Cents and whole allowances must each fit in a positive `u64`. Weighted sums
must fit in `u128`. Bad table inputs identify the first problem with its
table, original zero-based row and column. On a gap the location points to
the row after the missing week. Setting `allow_gaps` still requires an
outcome for each supplied historical auction.

## Slice adapter for the C binding

`capi` accepts Rust slices. The `euets-c` crate owns pointers, error reporting
and handle lifetimes.

| Function | Contract |
| --- | --- |
| `market` | One UTF-8 pool, as-of field, auction and published row slices, allow-gaps 0 or 1. A field holds two u32 values, byte offset and byte length. Use length zero for blank. |
| Auction row | Six consecutive fields in date, auction label, clearing price in EUR, volume, status, currency order. |
| Published row | Three fields in period, price in EUR, publication date order. |
| `fixing` | Snapshot, index 0 CBAM or 1 AUCTION, UTF-8 period, option bits. Both series accept 1 partial, 2 return unavailable and 32 trust the calendar. CBAM also accepts 4 half-even, 8 refuse all-cancelled weeks 16 include overlapping weeks, 64 by_end or 128 by_start, 256 weekly_only or 512 any_week. Zero selects the defaults. |
| `value` | Write EUR × 10,000 to a u64 and return 1 computed, 2 published, 3 carried, 4 partial, 5 reconstructed or 0 unavailable. For 0 ignore the written zero. Overflow leaves the output unchanged. |
| `receipt` | JSON text with exact quantities as decimal strings, row indices into the original inputs, calculation dates, rule, publication comparison, carry source and component receipts. Retain the original rows for audit. |

## Check

In a repository checkout, run `cd engine && cargo test --locked -p euets-fixing`
for the ordinary tests. From the repository root, `scripts/check-fixing.sh`
also checks the TLA+ model, compares the Rust results with 249,593 TLC markets
and checks that the calendar tests catch planted mistakes. See
`engine/tla/COVERAGE.md` for the cases and limits.
