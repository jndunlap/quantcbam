# quant_cbam for Python

The Python package of quantcbam: the rules of the EU CBAM Regulation (EU) 2023/956, computed by
the Rust engine. Python 3.9 or later, no runtime dependencies. The full documentation is in
[docs/](https://github.com/jndunlap/quantcbam/tree/main/docs), starting with the [Python quickstart](https://github.com/jndunlap/quantcbam/blob/main/docs/quickstart.mdx).

## Install

```sh
pip install quant_cbam        # or, with uv: uv add quant_cbam (uv pip install quant_cbam)
```

Wheels hold the compiled engine for Linux (x86_64 and ARM64, glibc and musl), macOS (Apple
silicon and Intel) and Windows (x86_64 and ARM64). On another platform, the same command builds the engine from the
source archive, given Rust 1.82 or later (https://rustup.rs). To install from a checkout of
[the repository](https://github.com/jndunlap/quantcbam) instead:

```sh
python -m pip install ./python
```

To use a checkout without installing, run `scripts/build-python.sh`, which puts the native
library (`libeuets_c`, crate `engine/crates/euets-c`) in `python/quant_cbam/`, then set
`PYTHONPATH=python`. `QUANT_CBAM_LIBRARY=/path/to/libeuets_c.so` loads another build. A missing
library, or one with another ABI major version, is an `ImportError` that says what to rebuild.

## First example

```python
>>> import quant_cbam as qc
>>> auctions = [qc.Auction("2027-04-06", "80.00", 1000), qc.Auction("2027-04-08", "84.00", 3000)]
>>> qc.price(auctions, "2027-04-14", typed=True).value
Decimal('83.00')
>>> imports = [qc.Import("2027-02-01", mass_kg=60_000, certificates=101),
...            qc.Import("2027-05-01", mass_kg=10_000, certificates=20)]   # planned
>>> qc.holding(imports, "2027-04-14", supplied=True)
61
>>> qc.surrender(imports, 2027)
SurrenderDue(certificates=121, deadline=datetime.date(2028, 9, 30), liable=True, declared=False)
>>> qc.holding(imports, ["2027-04-14", "2027-06-30"])   # counts an import once its date has come
[51, 61]
>>> qc.holding(imports, "2027-06-30", explain=True)["rule"]
'Article 22(2)'

```

Dates are a `datetime.date`, a pandas `Timestamp`, a numpy `datetime64` or text `"YYYY-MM-DD"`.
Money is `Decimal` EUR or its text (`"80.00"`), never a float. Tables can be lists of records,
pandas or Polars DataFrames, or PyArrow Tables ([types](https://github.com/jndunlap/quantcbam/blob/main/docs/reference/types.mdx)).

## The functions

Use the same name for a single query or a column of queries. The old top-level
names still work and emit `DeprecationWarning`. The six previous scalar names
retain their [stable compatibility guarantee](https://github.com/jndunlap/quantcbam/blob/main/docs/reference/stability.mdx).
The six short names are stable for both single and batch queries, including `Refused` rows.
Prepared books and the legacy `*_array` functions remain experimental.

| Python call | Previous scalar name | Result |
| --- | --- | --- |
| `qc.price(auctions, day, typed=True)` | `price_in_force` | Price, source week and sale dates. Omit `typed=True` for Decimal EUR. |
| `qc.holding(imports, day, supplied=True)` | `required_holding` | Quarter-end certificates, counting all supplied rows as known |
| `qc.last_week(day)` | `last_week_of_quarter` | Last weekly opportunity before quarter end |
| `qc.surrender(imports, year)` | `surrender_due` | Certificates due and deadline |
| `qc.repurchase(imports, year, purchased=n, as_of=day)` | `repurchase_cap` | Remaining sell-back cap |
| `qc.split(imports, year, quantity=n, purchased_on=day)` | `holding_split` | Surrender, refund and cancellation risk for one isolated lot |

For historical decisions, `qc.holding(imports, day)` counts actual imports
only once their date and disclosure date have arrived. Put plans in `forecast`.
Use `supplied=True` only for one date when **all** supplied rows were already known.
For `qc.split`, pass the remaining `quantity` and any prior sell-backs from
the same purchase year as `repurchased`. Without that count, the refundable
amount is an upper bound for lots sharing a year. Use `qc.split_lots` to
share the annual cap across outstanding purchases. `qc.fixing`,
`qc.working_day` and `qc.order_valid` keep their names.

For repeated queries on one portfolio use `qc.prepare`.
See [snapshots and batches](https://github.com/jndunlap/quantcbam/blob/main/docs/reference/batches.mdx) for `explain=True`,
`qc.serialize` and `qc.schema`.

### The date of purchase

`qc.price` takes the day your payment clears, not the day you decide. You pay the price in
force on the date of purchase: the calendar day the platform receives the full payment in
cleared funds (Commission Delegated Regulation C(2026) 8367, Art. 1(4); adopted 25 November
2026, applies from 1 February 2027, not yet published in the Official Journal). If the funds
clear on or after the day the price changes, the request is cancelled and the money returned
(Art. 13(1)). A request cannot be amended once entered (Art. 2(3)). The
[rulebook](https://github.com/jndunlap/quantcbam/blob/main/docs/rulebook.mdx#date-of-purchase) cites this section as its source.

The price includes scheduled publication and inclusive payment dates for
the pricing week, even if an earlier auction supplied its value. Pass
Commission holidays through the following week. A quote that expires
before 1 February 2027 has `None` for both sale dates.

```python
>>> detail = qc.price(auctions, "2027-04-14", explain=True)
>>> detail["published_on"], detail["on_sale_from"], detail["on_sale_until"]
('2027-04-12', '2027-04-13', '2027-04-19')

```

### Historical weekly replay

Keep the original auction dates. `as_if=True` applies weekly pricing
hypothetically before 2027, with whole weeks and no live sales opening.
Provide complete weeks, including cancelled auctions. Unexplained gaps
still raise `MissingAuction`. This does not change `fixing` or account rules.

```python
>>> old = [qc.Auction("2013-01-08", "10.00", 1), qc.Auction("2013-01-10", "12.00", 3)]
>>> replay = qc.prepare(auctions=old, as_if=True)
>>> replay.price("2013-01-15")
Decimal('11.50')
>>> qc.price(old, "2013-01-15", as_if=True, explain=True)["mode"]
'as_if'
>>> replay.order_valid("2013-01-15", "2013-01-21")
True

```

Use the same keyword with `price` and `order_valid`.
Plain amounts and arrays keep their units. Use explanations to retain the mode.

### Clearing lag

`next_change` starts the next scheduled quote, even when the same value
carries. It may follow a gap. Pass the holidays covering both weeks.
Check the weekly payment cutoff separately from the quarter-end check.

```python
>>> placed = "2027-04-16"
>>> fill = qc.working_day(placed, 2)
>>> fill
datetime.date(2027, 4, 20)
>>> qc.price(auctions, placed, typed=True).next_change == fill
True
>>> qc.order_valid(placed, fill, explain=True)["order_valid"]
False
>>> qc.last_week("2027-03-23", fill_lag=2)
True

```

## Incoming batches

Use the same call for one table or a sequence of tables. Each batch adds
new rows. QC returns a running report after each batch.

```python
>>> import quant_cbam as qc
>>> goods = [qc.Import("2027-02-01", mass_kg=60_000, certificates=101),
...          qc.Import("2027-05-01", mass_kg=10_000, certificates=20)]
>>> qc.holding(goods, "2027-06-30")
61
>>> qc.holding([goods[:1], goods[1:]], "2027-06-30")
[51, 61]

```

A list of batches returns a list. An iterator of batches returns an iterator,
so you can read each result as it arrives. Pass each row once. For corrections,
call `qc.holding` again with the corrected table. Each call starts fresh.

## NumPy columns

Use `date`, `mass_kg` and `certificates` for each row. The last field is the
whole number of import certificates after free allocation. Rename the old
`holding_base` column to `certificates` before loading your data.

Pass a dictionary of one-dimensional arrays with matching lengths to
`qc.holding`, `qc.surrender`, `qc.repurchase`, `qc.split` or `qc.prepare`.
Each call indexes imports once for all query dates. For a contiguous NumPy `int64` result use
`qc.holding(..., as_array=True)`. One table gives a vector and a list of batches gives
a matrix with one row per batch and one column per query date.

```python
import numpy as np
import quant_cbam as qc

first = dict(date=np.array(["2027-01-01"], dtype="datetime64[D]"),
             mass_kg=np.array([50_000]), certificates=np.array([5]))
second = dict(date=np.array(["2027-03-31"], dtype="datetime64[D]"),
              mass_kg=np.array([1]), certificates=np.array([2]))
days = ["2027-03-31", "2027-04-01"]
qc.holding([first, second], days)        # [[0, 0], [0, 4]]
qc.holding([first, second], days, as_array=True)  # shape (2, 2)
```

Use NumPy datetime columns or signed `int32` days since 1970-01-01 for
`date` and `known_on`. Use whole numbers for kg and certificates
(signed up to 64 bits or unsigned up to 32 bits). Forecasts require
`known_on`. For auctions pass `date`, `volume` and `clearing_price` as EUR
text or Decimal, with optional `auction` and `cancelled`. For successful EU
auctions alone, integer `clearing_price_cents` can replace `clearing_price`.

The ordinary calls keep their Python results. For NumPy output, use an
ordered query column such as `as_of=days`. Pass `as_array=True` instead of calling the deprecated top-level `*_array` functions.
The following methods work on a prepared book without the input table argument.

| Call | Contiguous result |
| --- | --- |
| `price_array` | int64 euro cents per certificate |
| `last_week_array` | Boolean flags |
| `surrender_array` | Certificates, deadline, liable and declared |
| `repurchase_array` | int64 certificates |
| `split_array` | The three counts and four dates from `HoldingSplit` |

The two structured arrays store counts as int64 and dates as int32
YYYYMMDD. For example, `qc.surrender(first, 2027, as_of=days, as_array=True)["certificates"]`
selects just the counts. The package works without NumPy for ordinary calls.

Finite lists of compatible batches are packed once per call. This uses
extra memory for the packed columns and output matrix. Use an iterator
with `qc.holding` to process unbounded arrivals one at a time.

## Optional snapshots for other queries

```python
>>> import quant_cbam as qc
>>> book = qc.prepare([qc.Import("2027-02-01", 60_000, 101)])
>>> updated = book.append([qc.Import("2027-05-01", 10_000, 20)])
>>> book.holding("2027-06-30"), updated.holding("2027-06-30")
(51, 61)
>>> updated.holding_array(["2027-03-31", "2027-06-30"]).tolist()
[0, 61]
>>> updated.surrender(2027).quantity
121

```

The book owns its totals. Supply `forecast=`, `auctions=`, `holidays=` and
`no_auction_weeks=` when preparing it. All six methods accept the usual
query arguments and `explain=True`. Append adds imports or forecasts. Rebuild
from corrected inputs to replace a row. No data leaves the process.

For large tables, give `qc.prepare` or `qc.holding` typed columns. Use Polars
Date, Arrow date32 or timezone-naive pandas datetime columns with integer
`mass_kg` and `certificates`. Timestamps with a timezone are refused, because their
day depends on the timezone: convert them to the local date in Brussels first. Pass a typed date column to
`book.holding_array` for a contiguous signed 64-bit result. The
[benchmark](https://github.com/jndunlap/quantcbam/blob/main/python/bench/README.md) measures preparation, updates and daily queries.
[Check your own import CSV](https://github.com/jndunlap/quantcbam/blob/main/python/bench/README.md#independent-checks-with-local-data)
locally against independent row filters with `scripts/bench-holding.sh --audit --imports /local/imports.csv`.

## The example strategy

[examples/lag_strategy.py](https://github.com/jndunlap/quantcbam/blob/main/python/examples/lag_strategy.py) decides each week whether to buy this
quarter's certificates now or wait. The certificate price lags the market. When it is far enough
below today's EUA price, the strategy buys; in the last week before the quarter-end check, it
buys anyway. Its figures are illustrative.

```sh
PYTHONPATH=python python3 python/examples/lag_strategy.py
```

```text
2027-04-07 Wait(reason='discount too small to act on yet')
...
2027-06-30 Buy(quantity=3000, price=Decimal('80.00'), discount=Decimal('0.80'))
held 3000 saving EUR 2400.00
```

There is one more example per weekly function: [price_in_force.py](https://github.com/jndunlap/quantcbam/blob/main/python/examples/price_in_force.py),
[required_holding.py](https://github.com/jndunlap/quantcbam/blob/main/python/examples/required_holding.py) and
[last_week_of_quarter.py](https://github.com/jndunlap/quantcbam/blob/main/python/examples/last_week_of_quarter.py). The
[lag strategy cookbook page](https://github.com/jndunlap/quantcbam/blob/main/docs/cookbook/lag-strategy.mdx) walks through it.

## Errors

Every refusal is a `QuantCbamError` with a message that says what to change, and a `detail`
dict with `code` and `kind`. For a bad input row, `detail` also has `table`, `row` and `column`.

| Error | When |
| --- | --- |
| `InvalidInput` (also a `ValueError`) | A malformed input, such as a float price or a date that does not exist |
| `MissingAuction` | A week the price could come from has no auction in your data |
| `MissingFixing` | No price is on sale that day. `detail["reason"]` says whether to wait or fix your data |
| `EngineError` | An internal fault. Please report it |

The first three are `InputError`. Every case: [Errors](https://github.com/jndunlap/quantcbam/blob/main/docs/reference/errors.mdx).

A column of dates is answered row by row: a refused row, such as a holiday with no price on
sale, gets a `qc.Refused` holding its error, and the other rows their answers. `strict=True`
raises on the first one instead, and a single date always raises. See
[Refused rows](https://github.com/jndunlap/quantcbam/blob/main/docs/reference/batches.mdx#refused-rows).

## Development

```sh
scripts/build-python.sh          # rebuild the native library after a change under engine/crates
scripts/check-python.sh --quick  # ruff, ruff format and mypy --strict: seconds
scripts/check-python.sh          # also the tests, with branch coverage (floor 90%), and Python 3.9
scripts/check-install.sh         # install into a new, empty virtual environment and try it
```

The check tools are kept in a venv outside the repository:

```sh
uv venv /tmp/euets-tools && uv pip install --python /tmp/euets-tools ruff mypy 'coverage>=7.10' hypothesis
EUETS_TOOLS=/tmp/euets-tools scripts/check-python.sh
```

The tests (`python/tests/`) run this README's examples and check that the `ctypes` structs and
signatures match the Rust crate field by field.

## Dated accounts

Keep one account per declarant. Choose the ID columns with `by` and `key`.
A keyed row replaces the entire previous row on `known_on`, including when
a forecast becomes an import. A withdrawal removes the record on that day.
The same record ID can appear in different accounts. Two versions of one
record on the same disclosure day are refused. Without a key, rows add.

```pycon
>>> import quant_cbam as qc
>>> row = dict(account_id="A", record_id="shipment", date="2027-01-05", mass_kg=60000, certificates=40)
>>> book = qc.prepare([row, dict(row, account_id="B", mass_kg=30000)], by="account_id", key="record_id")
>>> updated = book.append([dict(row, certificates=71, known_on="2027-05-01")])
>>> updated.holding(["2027-04-30", "2027-05-01"], account_id="A")
[20, 36]
>>> updated.holding("2027-05-01", account_id=["B", "A"])
[0, 36]
>>> updated.holding("2027-05-01", account_id="A", balance=15)["shortfall"]
21
>>> book.holding("2027-05-01", account_id="A")
20

```

Use `holding_all(days)` for the same dates across accounts. Otherwise columns
pair in order and scalars repeat. `surrender`, `repurchase` and `split` accept
the same `account_id` selection. `for_account(id)` gives one prepared book
with its array methods. Supply `withdrawals=[dict(account_id="A", record_id="shipment", known_on="2027-05-10")]`
to `append` to retract a record. Use distinct keys across imports and actions.

An unknown account in a batch returns `Refused` at that position. A single
query, `strict=True` or `holding_array` raises instead. An explicitly
empty account (`qc.prepare(events=[])`) has zero balances.

### Certificate account

For one account without IDs, pass `events` to `prepare`. A statement replays
visible imports and dated actions using the reference machine's default
choices. Forecasts affect the projected requirement only. The model advances
through completed periods, so the end of October takes effect on 1 November.

```pycon
>>> events = [dict(action="authorise", date="2026-01-01"),
...           dict(action="buy", date="2027-02-01", lot=1, vintage=2026, quantity=12),
...           dict(action="declare", date="2027-03-01", quantity=10),
...           dict(action="surrender", date="2027-09-30", lot=1, vintage=2026, import_year=2026, quantity=10)]
>>> account = qc.prepare([qc.Import("2026-01-02", 60000, 10)], events=events)
>>> report = account.account("2027-10-01", import_year=2026, vintage=2026)
>>> report["held"], report["outstanding"], report["eligible"]
(2, 0, 2)

```

A buy defaults to ordinary certificates. Use vintage 2026 for the separate
class. `repurchase` events take the lot, vintage and quantity. Lot keys are
whole numbers. Declare the preceding year's quantity. On the same day,
imports run first and actions retain input order. `known_on` defaults to
the event date. Statements distinguish remaining cap from return eligibility.
Cancelled and repurchased totals cover the selected purchase year, including
both classes bought in 2027.

### Saving results

Pass `holding_all` results directly to `qc.serialize` before JSON encoding.
It returns one record per account with typed IDs, so `1` and `"1"` stay
distinct. Refused rows keep their position and carry the error details.

```pycon
>>> import json
>>> answers = updated.holding("2027-05-01", account_id=["A", "missing", "B"])
>>> saved = json.loads(json.dumps(qc.serialize(answers)))
>>> saved[0], saved[1]["error"]["reason"], saved[2]
(36, 'unknown_account', 0)

```

### Revised prices and timing

`Auction(..., known_on=...)` dates a correction for the same auction day
and label. Use a separate row for each version. A sale without a visible
price stays scheduled. `fixing` accepts paired periods and cutoffs and
uses the last visible publication for each period. `working_day(day, -1)`
steps back. With `explain=True`, `order_valid` returns `last_valid_fill`
and a reason, and `last_week` gives estimated fill, latest decision and
quarter end. Payment validity still needs the actual fill date.
