"""Compare 365 daily holding snapshots with vectorized Polars, including list output.

Run scripts/bench-holding.sh --scan with Polars and NumPy installed.
All implementations receive in-memory inputs and return Python lists.
"""

import argparse
import datetime as dt
import json
import os
import platform
import statistics
import subprocess
import time
from functools import partial

import numpy as np
import polars as pl
import quant_cbam as qc

START = dt.date(2027, 1, 1)
DAYS = [START + dt.timedelta(days=i) for i in range(365)]


def table(n, lag=0):
    index = pl.int_range(0, n, eager=True)
    dates = ((index * 137) % 365 + (START - dt.date(1970, 1, 1)).days).cast(pl.Date)
    frame = pl.DataFrame({"date": dates, "mass_kg": index % 21 + 1, "certificates": index % 13 + 2})
    if lag:
        delay = index % lag if lag > 0 else -(index % -lag + 1)
        frame = frame.with_columns(known_on=pl.col("date") + pl.duration(days=delay))
    return frame.rechunk()


def polars_totals(records, queries, plans=None):
    date = pl.col("date")
    kg = pl.col("mass_kg")
    base = pl.col("certificates")
    if plans is None:
        # One aggregate, then carry the previous quarter's closing mass forward.
        daily = records.lazy().group_by("date").agg(kg.sum(), base.sum())
        totals = (
            queries.lazy()
            .join_asof(daily.sort("date").with_columns(kg.cum_sum(), base.cum_sum()), on="date")
            .with_columns(pl.col("mass_kg", "certificates").fill_null(0))
            .with_columns(prior=kg.shift(1, fill_value=0).gather(pl.col("opening")))
        )
    else:
        known = pl.col("known_on")
        # A late report enters the previous-quarter subtotal on publication,
        # or at the next quarter boundary if it was already known by then.
        quarter = date.dt.truncate("1q")
        visible = pl.max_horizontal(known, date)
        prior = pl.max_horizontal(known, quarter.dt.offset_by("3mo"))
        opening = pl.max_horizontal(known, quarter)
        zero = pl.lit(0, dtype=pl.Int64)
        events = pl.concat(
            [
                records.lazy().select(date=visible, base=base, prior=zero),
                records.lazy().select(date=prior, base=zero, prior=kg),
                plans.lazy().select(date=opening, base=base, prior=zero),
                plans.lazy().select(date=date, base=-base, prior=zero),
            ]
        )
        daily = events.group_by("date").agg(pl.col("base").sum().alias("certificates"), pl.col("prior").sum())
        totals = (
            queries.lazy()
            .join_asof(daily.sort("date").with_columns(base.cum_sum(), pl.col("prior").cum_sum()), on="date")
            .with_columns(pl.col("certificates", "prior").fill_null(0))
        )
    return totals.select("certificates", "prior")


def polars_plan(records, queries, plans=None):
    totals = polars_totals(records, queries, plans)
    base = pl.col("certificates")
    # Construct the lazy plan once. Each execution reads and aggregates the full input.
    plan = totals.select(pl.when(pl.col("prior") > 50000).then((base + 1) // 2).otherwise(0).alias("holding"))

    def execute():
        return plan.collect()["holding"].to_list()

    return execute


def check(actual, expected):
    if len(actual) != len(expected) or len(expected) != len(DAYS):
        raise AssertionError(f"expected 365 days, got {len(actual)} and {len(expected)}")
    if actual != expected:
        i = next(i for i, value in enumerate(actual) if value != expected[i])
        raise AssertionError(f"{DAYS[i]}: got {actual[i]}, expected {expected[i]} certificates")


def compare(n, queries, repeats, case, sorted_input, pandas, loop):
    late = case == "delayed"
    records = table(n, 14 if late else 0)
    plans = table(n // 10, -30) if late else None
    if sorted_input:
        records = records.sort("date").rechunk()
        if late:
            plans = plans.sort("date").rechunk()
    calls = {
        "polars": polars_plan(records, queries, plans),
        "quant_cbam": partial(qc.holding, records, DAYS, forecast=() if plans is None else plans),
    }
    if pandas:
        import pandas_holding as pdh

        frame = pdh.frame(records)
        forecasts = pdh.frame(plans) if late else None
        opening = queries["opening"].to_numpy()
        calls["qc_pandas"] = partial(qc.holding, frame, DAYS, forecast=forecasts if late else ())
        calls["pandas"] = partial(pdh.vectorized, frame, opening, forecasts)
        if loop:
            calls["loop"] = partial(pdh.loop, frame, opening.tolist(), forecasts)
    expected = calls["polars"]()
    for name, call in calls.items():
        if name != "polars":
            check(call(), expected)
    runs = {key: [] for key in calls}
    for r in range(repeats):
        for key in reversed(calls) if r % 2 else calls:
            call = calls[key]
            start = time.perf_counter_ns()
            answer = call()
            elapsed = time.perf_counter_ns() - start
            check(answer, expected)
            runs[key].append(elapsed)
    medians = {name: statistics.median(times) / 1e6 for name, times in runs.items()}
    return dict(
        case=case,
        imports=n,
        forecasts=len(plans) if late else 0,
        **{f"{name}_ms": value for name, value in medians.items()},
        winner=min(medians, key=medians.get),
        samples_ns=runs,
        speedup=sorted(medians.values())[1] / min(medians.values()),
    )


def show(info, rows):
    print(f"Daily holdings  ·  {info['days']} dates  ·  {info['order']}  ·  median of {info['repeats']} in ms")
    columns = {
        "quant_cbam": "QC (pl)",
        "polars": "Polars",
        "qc_pandas": "QC (pd)",
        "pandas": "pandas",
        "loop": "pd loop",
    }
    labels = {key: label for key, label in columns.items() if key in rows[0]["samples_ns"]}
    print()
    headers = f"{'Imports':>10}  {'Forecasts':>9}" + "".join(f"{label:>11}" for label in labels.values())
    print(headers)
    print("─" * len(headers))
    previous = rows[0]["case"]
    for row in rows:
        if previous != row["case"]:
            print()
            previous = row["case"]
        forecasts = f"{row['forecasts']:,}" if row["case"] == "delayed" else "—"
        times = "".join(f"{row[key + '_ms']:>11.3f}" for key in labels)
        print(f"{row['imports']:>10,}  {forecasts:>9}{times}")
    print()
    versions = f"Polars {info['polars']}"
    if "pandas" in info:
        versions += f"  ·  pandas {info['pandas']}"
    print(f"{info['days'] * len(rows):,} results matched  ·  {info['cpu']}  ·  {versions}")
    if info["load"] is not None and info["cores"] and info["load"] > info["cores"]:
        print("High system load. Recheck timings on an idle machine.")


def reuse(n, queries, repeats, case, sorted_input):
    late = case == "delayed"
    records = table(n, 14 if late else 0)
    plans = table(n // 10, -30) if late else None
    if sorted_input:
        records = records.sort("date").rechunk()
        if late:
            plans = plans.sort("date").rechunk()
    delta = table(1000, 14 if late else 0)
    create = partial(qc.prepare, records, forecast=plans if late else ())
    book = create()
    expected = polars_plan(records, queries, plans)()
    check(book.holding(DAYS), expected)
    check(book.holding_array(DAYS).tolist(), expected)
    check([book.holding(d) for d in DAYS], expected)
    appended = polars_plan(pl.concat([records, delta]), queries, plans)()
    check(book.append(delta).holding(DAYS), appended)
    check(book.holding(DAYS), expected)

    def sample(fn, loops):
        times = []
        for _ in range(repeats):
            start = time.perf_counter_ns()
            for _ in range(loops):
                fn()
            times.append((time.perf_counter_ns() - start) / loops)
        return statistics.median(times) / 1000

    return dict(
        case=case,
        imports=n,
        forecasts=len(plans) if late else 0,
        prepare_us=sample(create, 3),
        lookup_us=sample(partial(book.holding, DAYS[-1]), 500),
        year_us=sample(partial(book.holding, DAYS), 50),
        array_us=sample(partial(book.holding_array, DAYS), 50),
        append_us=sample(partial(book.append, delta), 30),
    )


def show_reuse(info, rows):
    print(f"Prepared holdings  ·  microseconds  ·  median of {info['repeats']}")
    print()
    print(
        f"{'Imports':>10} {'Forecasts':>10} {'Prepare':>10} {'1 day':>9} {'365 days':>10} {'Array':>9} {'+1,000':>10}"
    )
    print("─" * 74)
    for row in rows:
        print(
            f"{row['imports']:>10,} {row['forecasts']:>10,} {row['prepare_us']:>10.2f} {row['lookup_us']:>9.2f} "
            f"{row['year_us']:>10.2f} {row['array_us']:>9.2f} {row['append_us']:>10.2f}"
        )
    print()
    print("All snapshots matched before and after append.")


def positive(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("use a positive integer")
    return value


def main():
    parser = argparse.ArgumentParser(prog="bench-holding.sh --scan", description=__doc__)
    parser.add_argument(
        "--rows", type=positive, nargs="+", default=[10_000, 100_000, 1_000_000], help="actual import counts"
    )
    parser.add_argument("--repeats", type=positive, default=15, help="timed calls per implementation (default 15)")
    parser.add_argument(
        "--case",
        choices=["all", "ordinary", "delayed"],
        default="all",
        help="delayed adds reports up to 13 days late and 10%% forecast rows",
    )
    parser.add_argument("--sorted", action="store_true", help="sort both inputs by import date before timing")
    parser.add_argument(
        "--prepared", action="store_true", help="measure preparation, reuse and incremental appends separately"
    )
    parser.add_argument("--pandas", action="store_true", help="also compare QC on pandas input and vectorized pandas")
    parser.add_argument("--loop", action="store_true", help="include --pandas and a slower pandas tuple loop")
    parser.add_argument("--json", action="store_true", help="write unrounded results and run settings as JSON")
    args = parser.parse_args()
    cpu = platform.processor() or platform.machine()
    if platform.system() == "Darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    info = dict(
        cpu=cpu,
        cores=os.cpu_count(),
        load=os.getloadavg()[0] if hasattr(os, "getloadavg") else None,
        python=platform.python_version(),
        polars=pl.__version__,
        numpy=np.__version__,
        polars_threads=pl.thread_pool_size(),
        quant_cbam_worker_limit=8,
        repeats=args.repeats,
        order="sorted" if args.sorted else "unsorted",
        days=len(DAYS),
    )
    # Both sides get the same fixed calendar. Give Polars the zero-based
    # opening day of the quarter to avoid a second group-by for prior mass.
    queries = (
        pl.DataFrame({"date": DAYS})
        .set_sorted("date")
        .with_columns(opening=(pl.col("date").dt.truncate("1q").dt.ordinal_day() - 1))
    )
    cases = ("ordinary", "delayed") if args.case == "all" else (args.case,)
    if args.pandas or args.loop:
        if args.prepared:
            parser.error("measure prepared calls separately from cold comparisons")
        try:
            import pandas
        except ImportError:
            parser.error("--pandas and --loop require pandas in the benchmark environment")
        info["pandas"] = pandas.__version__
    run = reuse if args.prepared else partial(compare, pandas=args.pandas or args.loop, loop=args.loop)
    rows = [run(n, queries, args.repeats, case, args.sorted) for case in cases for n in args.rows]
    if args.json:
        print(json.dumps({"settings": info, "results": rows}, indent=2))
    elif args.prepared:
        show_reuse(info, rows)
    else:
        show(info, rows)


if __name__ == "__main__":
    main()
