# quant_cbam for C++

The C++ interface of quantcbam: the same calculations as the Python package, with the same
rules, answers and errors. It is header-only C++17, over the Rust library `libeuets_c` (crate
`engine/crates/euets-c`). Start with the [C++ quickstart](../docs/quickstart-cpp.mdx); every
[Reference](../docs/reference/) page has a C++ tab.

| File | What it is |
| --- | --- |
| `include/quant_cbam.hpp` | The C++ interface, `namespace quant_cbam`. Include this one |
| `include/quant_cbam.h` | The C interface it wraps, usable from C89 on. `engine/crates/euets-c/tests/header.rs` checks it against the Rust |
| `CMakeLists.txt` | The target `quant_cbam::quant_cbam`. It builds the Rust with cargo, and installs the prebuilt package |
| `cmake/quant_cbamConfig.cmake.in` | What `find_package(quant_cbam)` loads from an installed package |
| `tests/` | The Python tests' expected values and refusals, threads, and the C header alone |
| `bench/bench.cpp` | How long each call takes |

## Build

You need a C++17 compiler.

### Prebuilt, without Rust

A package, `quant_cbam-VERSION-OS-ARCH`, holds the two headers, `libeuets_c` static and shared,
and a CMake package file. Unpack it anywhere, and:

```cmake
find_package(quant_cbam 0.1 REQUIRED)   # configure with -DCMAKE_PREFIX_PATH=/path/to/the/package
target_link_libraries(app PRIVATE quant_cbam::quant_cbam)
```

The library is linked statically. Set `QUANT_CBAM_SHARED` to `ON` before `find_package` to link
the shared one, which your program then loads at run time. Before 1.0, a package matches only a
`find_package` of the same minor version.

To build the package yourself (needs Rust 1.82 or later and CMake 3.21 or later):

```sh
scripts/package-cpp.sh   # dist/quant_cbam-VERSION-OS-ARCH.tar.gz (.zip on Windows)
```

The script unpacks the archive in a new directory. It builds and runs a sample program
and the interface tests against those installed headers and libraries, first with static
linking and then shared. Tested on macOS arm64 and Debian 12 arm64 and x86-64.
The x86-64 run used emulation. Windows and Intel macOS remain unverified.

### From source

You need Rust 1.82 or later. With CMake:

```cmake
add_subdirectory(path/to/quantcbam/cpp)
target_link_libraries(app PRIVATE quant_cbam::quant_cbam)
```

The library is linked statically, so there is nothing to ship with your program.
`-DQUANT_CBAM_SHARED=ON` links `libeuets_c` as a shared library instead.

Without CMake, from the repository root:

```sh
(cd engine && cargo build --release --locked -p euets-c)
c++ -std=c++17 -Icpp/include app.cpp engine/target/release/libeuets_c.a   # Linux: add -lpthread -ldl -lm
```

Windows, shared linking and the compilers tested: [C++ build and link](../docs/reference/cpp-build.mdx).

## Example

```cpp
#include "quant_cbam.hpp"
#include <iostream>
#include <vector>

namespace qc = quant_cbam;

int main() {
    std::vector<qc::Auction> week = {
        {qc::Date{2027, 4, 6}, qc::Eur::parse("80.00"), 1000},
        {qc::Date{2027, 4, 8}, qc::Eur::parse("84.00"), 3000},
    };
    auto p = qc::price_in_force(week, qc::Date{2027, 4, 14});
    std::cout << p.value << " " << p.status << " " << p.week << "\n";  // 83.00 computed 2027-W14

    qc::Obligation imports({{qc::Date{2027, 1, 15}, 80'000, 4'000}});
    std::cout << qc::required_holding(imports, qc::Date{2027, 4, 7}) << "\n";  // 2000
}
```

| Function | Returns |
| --- | --- |
| [`fixing(auctions, period, as_of, partial, published, index)`](../docs/reference/fixing.mdx) | `Fixing` with the observed price in micros and optional calculated and published cents |
| `price_in_force(auctions, as_of, calendar = {})` | `CertificatePrice`: `value` (`Eur`), `status`, `week`, `week_start`, `source_week`, `source_week_start`, `published_on`, `on_sale_from`, `on_sale_until`, `next_change` |
| `required_holding(imports, as_of)` | `int64_t` certificates |
| `last_week_of_quarter(as_of, holidays = {}, fill_lag = 0)` | `bool` |
| `surrender_due(imports, year, declared = nullopt)` | `SurrenderDue`: `certificates`, `deadline`, `liable`, `declared` |
| `repurchase_cap(imports, year, bought, repurchased, as_of)` | `int64_t` certificates |
| `holding_split(imports, year, quantity, bought, declared = nullopt)` | `HoldingSplit`: three counts and four dates |
| `split_lots(imports, year, lots, choice, declared = nullopt)` | `std::vector<HoldingSplit>`, one per lot; `choice` is `LotChoice::fifo` or `LotChoice::cheapest_surrendered`, never defaulted |
| `holding(imports, as_of, forecast = {})` | The holding on one day or many, counting each import from its `known_on`: what a backtest knew on each day |
| `holding_details(...)`, `holding_columns(...)` | The same with the figures behind each answer; `holding_columns` reads Arrow or NumPy columns in place |
| `batch(queries, observations, auctions, calendar)` | Many queries in one call, as the C structs |

## Incoming batches

Pass a `std::vector<std::vector<qc::Import>>` to `qc::holding(batches, dates)`.
Each inner vector contains new rows for one declarant. The result contains
one cumulative report per batch. With forecasts, pass a third argument of
the same shape, using an empty vector for a batch with no new forecasts.
A single vector of imports still gives one report.

The fourth field of `qc::Import` is the optional reporting date, `known_on`.
Use `certificates` for the whole import certificates in `qc::Import`,
`qc::HoldingColumns` and `qc::HoldingDetail`. In C the corresponding
fields are `ets_import.certificates` and `ets_answer.certificates`.

For `price_in_force` and `book.price`, `published_on` is the scheduled
Commission release for the pricing week. Supply holidays through the
following week. The two sale dates are inclusive `std::optional<Date>`
values, both empty for a quote expiring before 1 February 2027.

`next_change` gives the next scheduled quote, including a carry. A gap
can follow the last day of payment. Check the weekly price separately
from the quarter-end deadline.

```cpp
const auto fill = qc::working_day(placed, 2, holidays);
const bool valid = qc::order_valid(placed, fill, holidays);
const auto evidence = qc::order_valid(placed, fill, holidays, qc::explain);
const bool last = qc::last_week(placed, 2, holidays);
```

A prepared book accepts the same calls without the holiday argument.

## Repeated queries

```cpp
namespace qc = quant_cbam;
const auto book = qc::prepare({{qc::Date{2027, 2, 1}, 60000, 101}});
const auto updated = book.append({{qc::Date{2027, 5, 1}, 10000, 20}});
auto held = updated.holding(qc::Date{2027, 6, 30}); // 61, original book stays at 51
auto due = updated.surrender(2027);
```

`qc::prepare(imports, forecasts, auction_history, calendar)` owns the indexed
totals and market inputs through a shared handle. Use `Prepared::from_columns`
and `append_columns` with Date32 inputs. `holding_array` returns contiguous
int64 counts. `holding`, `surrender`, `repurchase`, `split`, `price`, `last_week`
and mixed `batch` queries all use the same snapshot. Each append adds rows.

For a vector of `Date` values, use `book.price_array(dates)` for integer
euro cents, `book.last_week_array(dates)` for byte flags, and
`book.repurchase_array(year, purchased, dates)` for counts.
`book.surrender_array(year, dates)` and
`book.split_array(year, quantity, purchased_on, dates)` return vectors of
`SurrenderDue` and `HoldingSplit`. Each sends one checked batch in input order.
Rebuild to correct earlier rows. Rebuild the native library whenever you update the headers.

### Historical weekly replay

Set `calendar.as_if = true` for hypothetical weekly prices on the
original dates. Supply whole weeks from the first successful auction.
Unexplained gaps still fail. A prepared book keeps this setting when
appending imports. It affects prices and payment windows only.

```cpp
qc::Calendar calendar{};
calendar.as_if = true;
const qc::AuctionHistory history({{qc::Date{2013, 1, 8}, qc::Eur::from_cents(1200), 1}});
auto book = qc::prepare({}, {}, history, calendar);
auto quote = book.price(qc::Date{2013, 1, 15}); // quote.mode == "as_if"
```


For a finite list of batches, `qc::holding(batches, dates, forecasts)` sends
all updates through Rust in one call. For already packed columns use
`qc::holding_array(actual, ends, days, forecast, plan_ends)`. Each end is the
total number of rows through that batch. Repeat it to add no rows. Use Date32
days and omit the last two arguments for actuals alone. The output is a flat
vector of whole certificates, ordered by batch then by query date.


## Conventions

In brief; the details are in [C++ conventions](../docs/reference/cpp-conventions.mdx).

- **Money** is `qc::Eur`: exact whole cents in an `int64_t`. `Eur::parse("80.00")` refuses a
  fraction of a cent. Arithmetic throws `std::overflow_error` rather than wrap.
  `to_double()` is for display only. `Fixing::value_micros` keeps fractions of a cent in millionths of a euro.
- **Dates** are `qc::Date{year, month, day}` or `Date::parse("2027-04-14")`. A day that does
  not exist is refused as `InvalidInput`. No function reads the clock.
- **Inputs** can be a `std::vector`, a `std::array`, a braced list, a C array, a pointer and
  count, or a C++20 `std::span`. In a backtest, build a `qc::AuctionHistory` or
  `qc::Obligation` once and reuse it.
- **Threads:** Readers can share an immutable prepared book.
- **Errors** are exceptions derived from `qc::Error`, a `std::runtime_error`: `qc::InvalidInput`,
  `qc::MissingAuction` and `qc::MissingFixing` (all `qc::InputError`), and `qc::EngineError`.

## Speed

Medians from `scripts/check-cpp.sh --bench` on an Apple M6 laptop. Treat them as a guide.

| Call | Time |
| --- | --- |
| `price_in_force`, 1 year of auctions (260) | 2.83 µs |
| `price_in_force`, 2 years (520) | 3.32 µs |
| `price_in_force`, 5 years (1,300) | 6.46 µs |
| `batch`, 357 days priced from 2 years | 0.231 ms (1.27 ms one by one) |
| `required_holding`, 250 imports | 0.73 µs |
| `surrender_due`, 250 imports | 0.91 µs |
| `repurchase_cap`, 250 imports | 1.09 µs |
| `holding_split`, 250 imports | 1.10 µs |
| `last_week_of_quarter` | 0.14 µs |
| `holding`, every day of a year, 250 imports | 0.017 ms (0.270 ms for 365 `required_holding` calls) |
| `holding_columns`, every day of a year, 1,000,000 imports | 0.808 ms |

The benchmark uses a sorted `AuctionHistory` with one successful auction
per weekday. Duplicate dates, unsorted rows and carries use the full history.

A single `price_in_force` call reads the auction history. For a series,
`batch` builds one market and reuses each completed week's computed price.
A prepared book can reuse that market across calls. Keep enough history
for any earlier weeks needed by a carry.

## Checks

```sh
scripts/check-cpp.sh           # C++17 and C++20, ASan, UBSan, TSan, the C header, the shared library
scripts/check-cpp.sh --quick   # the C++17 tests only
scripts/check-cpp.sh --bench   # the timings above
```

### Separate accounts and corrections

Use positive record keys for full replacements. A zero key adds a row.
Later disclosures leave earlier answers and earlier books unchanged.
`Event` fields in order are action, date, record, known_on, quantity,
mass_kg, lot, vintage and import_year. Forecasts require a disclosure
before the import date. A buy uses vintage 2026 for the special class
and zero for an ordinary purchase.

```cpp
using A = qc::Action;
const qc::Date jan{2027, 1, 1}, apr{2027, 4, 1}, may{2027, 5, 1};
auto accounts = qc::prepare_accounts({
    {"A", {A::import_goods, jan, 1, jan, 40, 60000}},
    {"B", {A::import_goods, jan, 1, jan, 20, 30000}}
});
auto revised = accounts.append({{"A", {A::import_goods, jan, 1, may, 71, 60000}}});
auto counts = revised.holding({{"A", apr}, {"B", may}, {"A", may}}); // 20, 0, 36
auto member = revised.for_account("A").with_history({
    {A::authorise, jan}, {A::buy, apr, 0, apr, 12, 0, 1}
});
auto report = member.account(may, 2027, 2027); // 12 held, 24 short
```

Use `accounts.holding_rows(requests)` to keep every valid result around
an unknown account. Inspect the refused row with `row.error()` or call
`row.value()` to throw its typed error. `accounts.holding(requests)` raises
at the first refusal. Both report the original `batch_index` and `account_id`.
`qc::prepare().with_history({})` starts a single account with zero balances.

A statement reports surrender for the given import year, remaining cap
and eligibility for the requested vintage. See the
[account conventions](../engine/reference/account.md).
Use `Auction::known_on` for revised clearing prices and a list of
`qc::Observation` values for multiple fixing periods and cutoffs.
`qc::working_day` accepts signed offsets. Pass `qc::explain` to
`order_valid` for the payment deadline or `last_week` for decision dates.
