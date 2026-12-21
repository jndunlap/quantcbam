# Benchmarks and local checks

## Six scalar functions

```sh
scripts/build-python.sh
scripts/bench-holding.sh --primitives --repeats 11
```

[The scalar benchmark](primitives.py) times ordinary Python calls including
result construction. It uses 250 unsorted imports, 212 successful auctions in
date order and no holidays. Each series starts with fresh typed inputs. The
timer includes first use of the native row encodings or index. Creating Python
input objects and loading the library happen before timing.

Medians on an Apple M6 with Python 3.12.16. The same script ran on commit
`d597b39` and this build. All 3,650 serialized results matched.

| Function and input | One call before (µs) | One call now (µs) | 365 calls before (ms) | 365 calls now (ms) |
| --- | ---: | ---: | ---: | ---: |
| price_in_force | 139.46 | 110.08 | 50.366 | 3.827 |
| last_week_of_quarter | 1.58 | 1.08 | 0.341 | 0.203 |
| required_holding, list | 106.50 | 80.12 | 38.553 | 3.007 |
| surrender_due, list | 107.71 | 80.46 | 39.061 | 3.240 |
| repurchase_cap, list | 107.46 | 80.00 | 38.762 | 3.182 |
| holding_split, list | 114.79 | 82.33 | 41.092 | 3.603 |
| required_holding, Obligation | 82.92 | 36.12 | 29.763 | 0.281 |
| surrender_due, Obligation | 83.96 | 37.67 | 30.110 | 0.512 |
| repurchase_cap, Obligation | 83.50 | 36.71 | 30.080 | 0.398 |
| holding_split, Obligation | 90.04 | 39.17 | 32.262 | 0.820 |

The single call uses the middle date. Each series keeps the same input rows
and varies the query date or declared amount. The script also measures a
second series with the same objects. A list is scanned on every call.
An immutable `Obligation` shares a daily index across the four import
calculations. Unsorted auctions, duplicate dates and carried prices use the
general pricing path. These timings do not cover those cases or table parsing.

## Five other daily calculations against NumPy

```sh
scripts/build-python.sh
scripts/bench-holding.sh --functions
```

The [comparison](functions.py) checks each named field, dtype and query
order before timing and after every run. Both sides receive the same
in-memory NumPy columns and return contiguous arrays. QC includes
preparation. QC reuse starts with a prepared book and warm weekly prices.
The script rotates the order over nine runs and reports median milliseconds.

Each result covers 365 dates. Pricing uses 212 successful auctions with no
missing weeks or holidays. The last-week calculation uses 2027 quarter ends.
The annual cases use 10,000, 100,000 and one million imports with reporting
delays of zero to 13 days. They assume one purchase vintage, no previous
returns and no declaration. The NumPy formulas specialize to these inputs.
They omit validation, cancellation and holiday handling. Compare the full
QC time when starting with a fresh book. For C++ run
`scripts/check-cpp.sh --bench`.

### Local array timings

Apple M6, Python 3.12.16, NumPy 2.5.5 and Polars 2.2.0.
Median milliseconds with `--functions --repeats 27`. The one-minute
load average was 9.5 at the start. QC can use multiple workers on the
million-row input. Polars only builds the inputs outside the timer.

| Function | Rows | QC including setup | QC reuse | NumPy |
| --- | ---: | ---: | ---: | ---: |
| price | 212 auctions | 0.256 | 0.132 | 0.012 |
| last_week | 365 dates | 0.114 | 0.108 | 0.005 |
| surrender | 10,000 | 0.208 | 0.149 | 0.043 |
| repurchase | 10,000 | 0.138 | 0.090 | 0.039 |
| split | 10,000 | 0.283 | 0.235 | 0.064 |
| surrender | 100,000 | 0.463 | 0.120 | 0.252 |
| repurchase | 100,000 | 0.397 | 0.085 | 0.256 |
| split | 100,000 | 0.528 | 0.212 | 0.367 |
| surrender | 1,000,000 | 1.140 | 0.164 | 2.979 |
| repurchase | 1,000,000 | 0.963 | 0.109 | 3.232 |
| split | 1,000,000 | 1.081 | 0.257 | 4.215 |

NumPy was faster for the market and calendar cases. For the three annual
calculations, QC won at 100,000 rows when reusing a book and at one
million rows even with preparation included. These are synthetic histories.

## Holding benchmarks

Use `--numpy` for a finite history, including native NumPy input and matrix
output. Use `--paired` for incoming streams.
Use `--audit` to check correctness against direct row filters. The original
[large replay](#refresh-365-daily-holdings-after-2000-updates) also measures
the cost of rereading the entire history.

## Finite history against NumPy

```sh
scripts/build-python.sh
scripts/bench-holding.sh --numpy
scripts/bench-holding.sh --numpy --all
```

The default case starts with one million actuals and 100,000 forecasts.
Each of 2,000 updates adds 100 actuals and ten forecasts. Including the
opening report, the output is 2,001 × 365 = 730,365 certificate counts.
`--all` adds the four workloads in the next section.

| Method | What the timer includes |
| --- | --- |
| NumPy | Scatter to day buckets with `add.at` and sum after each update |
| Bulk | NumPy scatter by batch and day, cumulative sums along both axes |
| QC | Pack the input columns and run all prefixes in Rust in one call |
| QC frames | Same public list call starting from Polars frames |
| QC stream | An iterator of Polars batches, consumed one report at a time |

The first three methods receive the same lists of NumPy columns. Compare
list with list and contiguous `int64` matrix with matrix. Both NumPy
implementations specialize to the 2027 calendar. They assume valid data
and quantities small enough for `int64`. QC validates each batch.
The last two columns isolate delivery costs on the same Polars slices.
The stream can deliver its first report before later batches arrive.

All methods start from in-memory inputs. Creating the inputs and checking
outputs take place outside the timer. The timer includes all concatenation
inside a method, preparation, calculation and output conversion. Before
timing and again after every timed call, the script compares all quantities
exactly. It rotates the order across eight runs and prints medians. The
large case uses the same book each time. Smaller cases use seeds 4132–4139.

### Local measurements

Apple M6, Python 3.12.16, NumPy 2.5.5, Polars 2.2.0 with eight threads.
Times below are median milliseconds over eight runs, starting at a lower
instantaneous CPU load on a shared machine. QC can use up to eight Rust
workers for a large opening book. The NumPy baselines use vector operations
from one Python thread.

| Case | NumPy list | Bulk list | QC list | NumPy array | Bulk array | QC array | QC frames | QC stream |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Threshold | 1.432 | 0.542 | 0.657 | 1.330 | 0.428 | 0.528 | 1.064 | 4.897 |
| Bursts | 1.003 | 0.850 | 1.524 | 0.927 | 0.783 | 1.482 | 2.120 | 2.542 |
| Late | 6.778 | 5.160 | 5.150 | 6.587 | 5.597 | 5.477 | 7.546 | 10.286 |
| Sorted | 6.654 | 7.465 | 4.174 | 6.359 | 6.836 | 4.039 | 5.224 | 3.466 |
| Long | 38.394 | 23.008 | 17.841 | 32.481 | 14.763 | 12.788 | 19.360 | 114.512 |

The bulk NumPy implementation won both threshold and burst cases. Late
reports were close. On the long case QC saved 5.17 ms for lists and
1.98 ms for arrays compared with bulk NumPy. The stream retains an
independent snapshot after each update and has higher per-call overhead.

Timing changes with CPU contention. In an earlier run with other model checks
saturating the machine, the long case took 37.25 ms for QC lists and 35.72 ms
for bulk NumPy lists. Matrix output took 24.11 and 25.05 ms respectively.
The finite and streaming columns measure different input delivery contracts.

## Paired comparisons

```sh
scripts/build-python.sh
scripts/bench-holding.sh --paired --pandas
```

NumPy and Polars are required for timing. Omit `--pandas` to run only the
Polars input tests. Each case uses six different synthetic books with seeds
4132–4137. The six permutations of execution order put each implementation
first twice. The same seeds and dates are used on both input types.

| Case | Opening imports | Updates × imports | What varies |
| --- | ---: | ---: | --- |
| Threshold | 10,000 | 100 × 10 | Exactly 50,000 kg in Q1, crossed by the first update |
| Bursts | 100,000 | 20 × 1,000 | Eight dates concentrated around quarter boundaries |
| Late | 1,000,000 | 100 × 100 | Reports delayed 0–120 days, including into the next year |
| Sorted | 1,000,000 | 1 × 100,000 | One large delivery in import-date order |

Each book also has one forecast per ten imports, issued 1–120 days ahead.
The runner checks every daily answer against the NumPy calculation before
timing and again on the timed output. Each method starts with the opening
tables and returns a Python list of all 365 holdings after each update.
QC also produces an opening report, included in its time. Generation, frame
slicing and output verification are excluded. This measures warm in-memory
calls. Each method constructs its own state from scratch.

### Measured medians in milliseconds

Apple M6, Python 3.12.16, Polars 2.2.0 with eight threads, pandas 3.1.2,
NumPy 2.5.5. The last column counts individual books where QC finished
ahead of both alternatives. The command also prints the full timing range.

| Input | Case | QC | NumPy | Input library group by | QC fastest |
| --- | --- | ---: | ---: | ---: | ---: |
| Polars | Threshold | 3.03 | 5.09 | 61.29 | 5/6 |
| Polars | Bursts | 2.01 | 1.90 | 17.64 | 1/6 |
| Polars | Late | 8.16 | 10.95 | 86.54 | 6/6 |
| Polars | Sorted | 2.38 | 5.89 | 10.36 | 6/6 |
| pandas | Threshold | 5.13 | 6.04 | 54.41 | 6/6 |
| pandas | Bursts | 3.19 | 2.40 | 16.85 | 0/6 |
| pandas | Late | 15.18 | 15.75 | 94.39 | 4/6 |
| pandas | Sorted | 3.73 | 5.37 | 11.66 | 6/6 |

NumPy won both burst medians. Late reports on pandas varied from
9.37–25.99 ms for QC and 8.97–27.02 ms for NumPy. Treat that comparison
as inconclusive. All timed books cover one synthetic declarant in 2027.
These timings say nothing about reading files or running other QC functions.

### Reproduce a run

Use a separate machine and checkout. Record the commit, CPU model, system
load, power mode and Rust compiler alongside the output. The two reports
here used the engine at `2b50df8` and this benchmark harness. The synthetic
data require no private files. For the Linux setup use Python 3.11,
NumPy 2.4.6 and Polars 2.2.0.

```sh
scripts/build-python.sh
POLARS_MAX_THREADS=4 scripts/bench-holding.sh --paired \
  --verify python/bench/evidence/macos.json --record /tmp/desk-benchmark.json
```

The command fails if the case definitions, seeds, method order, inputs or
any daily output change. It refuses to overwrite a report. Input digests
cover the query, import and forecast columns in order, with dates in days
since 1970-01-01. Both inputs and answers use little-endian signed 64-bit
integers. The verifier ignores elapsed times and environment differences.
Compare the six samples per case and retain the whole report, including losses.
CI repeats this comparison on Linux, macOS and Windows using the macOS report.
Only the workloads and answers must match. Timings depend on the runner.

The [macOS](evidence/macos.json) and [Linux](evidence/linux.json) reports
matched all 24 books and 483,990 daily answers per method. The same operator
ran both on one Apple M6, with Linux in a four-CPU arm64 container. This
checks portability. Independent performance review remains open.

| Median ms | macOS QC | NumPy | Polars | Linux QC | NumPy | Polars |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Threshold | 3.11 | 5.63 | 45.90 | 3.43 | 6.01 | 62.69 |
| Bursts | 1.97 | 1.74 | 12.18 | 1.91 | 1.95 | 18.97 |
| Late | 7.61 | 9.86 | 66.25 | 9.75 | 13.11 | 92.87 |
| Sorted | 2.44 | 5.41 | 15.98 | 2.91 | 7.57 | 19.87 |

NumPy won the macOS burst median. The Linux burst medians are too
close to establish a consistent advantage.

## Independent checks with local data

For independent desk totals and Commission releases, see the
[production review](../../docs/production.mdx). The offline checker
`reconcile.py` compares external controls. The audits below have a
different purpose. They check implementation agreement on the same inputs.

```sh
scripts/bench-holding.sh --audit
scripts/bench-holding.sh --audit --imports /local/imports.csv
scripts/bench-holding.sh --audit --auctions /local/2025.csv /local/2026.csv
```

The audit needs only Python and the local QC build. It reads local files,
writes no reports and prints aggregate counts. Keep private files outside
the checkout. Without `--imports` it uses 100 synthetic declarants over
2026–2029, including leap day, year boundaries, late reports and forecasts.
For each update the audit independently filters the visible rows at 25 dates
per represented year. It checks quantity, import certificates, mass and earlier
quarter mass. It also checks surrender on 30 September of the following
year, two repurchase quantities from 2027, and the split and dates of two
hypothetical lots bought on 1 March (purchase years 2027–9997). The calendar
check covers the last 22 days of each quarter with two successive December
closures. The default run checked 80,400 holdings with explanations, 1,168
annual answers and 352 calendar decisions.
These are separate checks of the project's rule interpretation. Direct row
scans can be slow for long update histories.

An invented import file looks like this.

```csv
declarant,update,kind,date,known_on,mass_kg,certificates
a,0,actual,2027-03-31,2027-04-02,50001,5
a,1,forecast,2027-04-04,2027-03-12,1000,2
```

Only `date` (ISO, 2026–9998), `mass_kg` (whole kg) and `certificates`
(whole certificates after free allocation) are required. Use goods covered
by the mass threshold. Missing optional columns mean one declarant, one
update and actuals known on arrival. Forecasts require an earlier `known_on`.
Rows are grouped by declarant and appended in numeric `update` order.
For replacements or withdrawals rerun with a corrected file.

For auctions use the [five-column EEX format](../../engine/reference/fixing.md#check-against-the-published-2026-prices).
The audit keeps the original dates and uses `as_if=True`. It groups sales
by Monday, weights whole cents by volume and rounds half cents up. It checks
the value, status, source week, publication, sale dates and next change for
every Tuesday through Monday. No holidays or quiet weeks are assumed. An
all-cancelled week carries an earlier price. An absent week must cause a
refusal, including when the missing week falls over Christmas.

Supply complete weeks in the five-column format, with prices to one or two decimal
places and distinct auction labels on each date. The audit cannot detect
one missing sale within an otherwise populated week. Use separate runs
for disjoint histories. No rows are printed or uploaded.

A local 2013–2026 export contained 2,984 rows. The audit checked 695 computed
weeks and 33 refused windows, or 5,096 daily answers. Cancellation-only carry
was tested separately with synthetic inputs. This is a hypothetical replay.
The separate Rust test linked above reproduced three published 2026 quarterly
prices, counts and volumes without using the published prices as inputs.
No private importer ledger was available. The 100-declarant check is synthetic.

## Refresh 365 daily holdings after 2,000 updates


Start with one million imports and 100,000 forecasts. Each new batch adds
100 imports and ten forecasts. Deliver the entire 2027 holdings report after
each batch. That gives **730,000 quantities** over a growing book. The final
report includes 1,200,000 actual rows and 120,000 forecast rows.

```sh
scripts/build-python.sh
scripts/bench-holding.sh            # QC and Polars
scripts/bench-holding.sh --pandas   # also run on pandas frames
```

Use a Python environment with NumPy and Polars. Only the second comparison
needs pandas. These packages are optional for the library.

### Same reports, different ways to update them

On pandas inputs, a full pandas recalculation took **25.820 seconds**.
QC updated the same reports in **0.095 seconds** including preparation.
Incremental pandas took 0.957 seconds and NumPy took 0.138 seconds.

| Input | `qc.holding` | Group by | NumPy | QC rescan | Frame rescan |
| --- | ---: | ---: | ---: | ---: | ---: |
| Polars | 0.083 s | 1.304 s | 0.107 s | 1.959 s | 19.340 s |
| pandas | 0.095 s | 0.957 s | 0.138 s | 5.963 s | 25.820 s |

All 730,000 quantities matched across all ten methods. These are single
wall-clock measurements on an Apple M6 using Python 3.12.16, Polars 2.2.0
with eight threads, NumPy 2.5.5 and pandas 3.1.2.

The benchmark runs the workload **once per method**. The size was chosen
from a sample of 100 growing prefixes to put a full dataframe recalculation
near 30 seconds on the test machine. There is no time target in the code.
Hardware and system load affect the result.

| Column | What the calculation does |
| --- | --- |
| `qc.holding` | One call with incoming batches updates all 365 dates automatically |
| Group by | Group only new events by day in Polars or pandas and add the changes to prior totals |
| NumPy | Update daily buckets with the incoming columns and compute cumulative totals |
| QC rescan | Call `qc.holding` on the full history at every update |
| Frame rescan | Recompute from the full history at every update using Polars or pandas |

Compare the first three columns for incremental performance. Compare the
last two for full recalculation. Switching from a full dataframe recalculation
to `qc.holding` changes both the implementation and the update strategy.

Each method starts from the same synthetic inputs. Reports can arrive up
to 13 days late and forecasts are issued 1–30 days ahead. A forecast expires
on its import date. Batches add rows, including earlier dates. They never
replace or remove an earlier report.

The automatic call also produces an opening report. Its cost is included and only the 2,000 updates are compared. Timing includes preparing the book, processing every update and returning a
Python list for each report. Frame generation, slicing and result checks
are outside the timer. Full scans get contiguous views of each growing history.
Before timing, the runner checks the first report across all methods. It
then compares all 730,000 quantities and refuses to print a result on mismatch.

The runner defaults to eight Polars threads unless `POLARS_MAX_THREADS` is
set. QC uses up to eight workers for at least 250,000 rows in one query year.

## Other measurements

| Option | Use |
| --- | --- |
| `--incremental-only` | Skip the full-history scans |
| `--library` | Profile QC preparation, appends, queries and a full prepared replay |
| `--repeats 7` | Request seven samples of the QC profile |
| `--rows 20000 --updates 10 --batch 100` | Run a quick correctness check |
| `--updates 3000` | Reproduce the earlier 1,095,000-quantity workload |

To compare two QC builds, save a baseline before changing the library.
Use the same benchmark script for both runs.

```sh
scripts/bench-holding.sh --pandas --repeats 7 --save-baseline /tmp/qc-before.json
# Rebuild the updated library.
scripts/build-python.sh
scripts/bench-holding.sh --pandas --repeats 7 --baseline /tmp/qc-before.json
```

The file contains settings and timings only. The runner checks the workload,
input types, CPU description, core count, Polars thread count and package
versions. Both builds use the same `qc.holding` call on streams of batches.

## One-off scans and prepared lookups

```sh
scripts/bench-holding.sh --scan --pandas
scripts/bench-holding.sh --scan --prepared --rows 1000000
```

The scan compares 10,000, 100,000 and 1,000,000 imports, first known on
arrival and then with late reports and forecasts. QC and Polars receive
the same Date and Int64 columns. QC and pandas receive the same
datetime64[ms] and int64 columns. The runner builds the Polars lazy query
before timing, alternates execution order and reports medians. Every call
returns 365 daily holdings and is checked against the Polars calculation.

| Option after `--scan` | Use |
| --- | --- |
| `--pandas` | Include vectorized pandas and QC on pandas |
| `--loop --repeats 3` | Include a one-pass pandas tuple loop |
| `--rows 1000000` | Run one size |
| `--case delayed` | Include late reports and forecasts only |
| `--sorted` | Sort both inputs by import date before timing |
| `--repeats 31` | Increase the timed calls per implementation |
| `--json` | Capture samples, versions, CPU, load and worker settings for scans |

Prepared timings are microseconds per call. Preparation includes releasing
the result. Lookups reuse the snapshot. Array output contains 365 contiguous
quantities. Append creates a new snapshot with 1,000 extra actuals. The
runner checks the original and updated results against fresh Polars
calculations before timing. For C++ use `scripts/check-cpp.sh --bench`.
