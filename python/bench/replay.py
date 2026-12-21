"""Refresh the 365-day holdings report after every new batch. Time one fixed replay per method."""

import argparse
import platform
import sys
import time
from itertools import chain
from pathlib import Path

import numpy as np
import polars as pl
import quant_cbam as qc
import report
from holding import DAYS, check, polars_plan, polars_totals, positive, table


def rebuild(queries, actual, plans, updates):
    # The full-scan baseline gets contiguous prefixes without concatenation costs.
    for rows, forecast in updates:
        yield polars_plan(rows, queries, forecast)()


def qc_rebuild(queries, actual, plans, updates):
    for rows, forecast in updates:
        yield qc.holding(rows, queries["date"], forecast=forecast)


def incremental(queries, actual, plans, updates):
    totals = polars_totals(actual, queries, plans).collect()
    base, prior = totals["certificates"], totals["prior"]
    for rows, forecast in updates:
        change = polars_totals(rows, queries, forecast).collect()
        base = base + change["certificates"]
        prior = prior + change["prior"]
        yield ((base + 1) // 2).zip_with(prior > 50_000, pl.Series([0], dtype=pl.Int64)).to_list()


def numpy_incremental(queries, actual, plans, updates):
    # A lower-overhead alternative on the same Polars columns. Convert only the
    # current batch, scatter its events into 365 buckets, prefix-sum the buckets.
    if isinstance(queries, pl.DataFrame):
        first_day = queries["date"].to_physical()[0]

        def offsets(series):
            return series.to_physical().to_numpy() - first_day
    else:
        first_day = np.datetime64(DAYS[0], "D").astype(np.int64)

        def offsets(series):
            return series.to_numpy().astype("datetime64[D]").view(np.int64) - first_day

    edges = np.array([0, 90, 181, 273, 365])
    quarters = np.searchsorted(edges, np.arange(365), side="right")
    base = np.zeros(366, dtype=np.int64)
    prior = np.zeros(366, dtype=np.int64)

    def add(rows, forecast):
        day = offsets(rows["date"])
        known = offsets(rows["known_on"])
        next_q = edges[quarters[day]]
        np.add.at(prior, np.minimum(np.maximum(next_q, known), 365), rows["mass_kg"].to_numpy())
        np.add.at(base, np.minimum(np.maximum(day, known), 365), rows["certificates"].to_numpy())
        planned = offsets(forecast["date"])
        issued = offsets(forecast["known_on"])
        qty = forecast["certificates"].to_numpy()
        np.add.at(base, np.maximum(edges[quarters[planned] - 1], issued), qty)
        np.subtract.at(base, planned, qty)

    add(actual, plans)
    for rows, forecast in updates:
        add(rows, forecast)
        yield np.where(prior[:-1].cumsum() > 50_000, (base[:-1].cumsum() + 1) // 2, 0).tolist()


def automatic(queries, actual, plans, updates):
    # One public call handles both feeds. The opening report is included in
    # the timing. Compare only the reports following the incoming batches.
    imports = chain((actual,), (rows for rows, _ in updates))
    forecasts = chain((plans,), (forecast for _, forecast in updates))
    reports = qc.holding(imports, queries["date"], forecast=forecasts)
    next(reports)
    yield from reports


def inputs(queries, rows, plans, initial, batch, count, rebuild_all):
    """Identical raw rows for both strategies. Slice the frames outside the timer."""
    updates = []
    prefixes = []
    a, b = initial, initial // 10
    for _ in range(count):
        end, stop = a + batch, b + batch // 10
        updates.append((rows[a:end], plans[b:stop]))
        if rebuild_all:
            prefixes.append((rows[:end], plans[:stop]))
        a, b = end, stop
    start = queries, rows[:initial], plans[: initial // 10]
    return (*start, updates), (*start, prefixes)


def measure(methods, count):
    # All methods must agree on the first report before any timing begins.
    first = [next(fn(*data)) for fn, data in methods.values()]
    for result in first:
        check(result, first[-1])
    expected = None
    times = {}
    for key, (method, data) in methods.items():
        if sys.stderr.isatty():
            print(f"\rRunning {' · '.join(key):<55}", file=sys.stderr, end="", flush=True)
        start = time.perf_counter()
        results = list(method(*data))
        times[key] = time.perf_counter() - start
        if len(results) != count or any(len(row) != len(DAYS) for row in results):
            raise AssertionError(f"{key} returned an incomplete report")
        if expected is None:
            expected = results
        else:
            for i, (answer, target) in enumerate(zip(results, expected), 1):
                if answer != target:
                    raise AssertionError(f"{key} differs on update {i}")
        del results
    if sys.stderr.isatty():
        print("\r" + " " * 65 + "\r", file=sys.stderr, end="")
    return times


def show(times, count):
    print("\nOne replay per method  ·  seconds including preparation")
    full = any(mode == "rebuild" for _, _, mode in times)
    header = f"{'Input':<10}{'qc.holding':>13}{'Group by':>13}{'NumPy':>13}"
    if full:
        header += f"{'QC rescan':>13}{'Frame rescan':>16}"
    print(header)
    print("─" * len(header))
    for name, method, mode in times:
        if (method, mode) != ("QC", "auto"):
            continue
        values = [
            times[name, "QC", "auto"],
            times[name, "group by", "incremental"],
            times[name, "NumPy", "incremental"],
        ]
        line = f"{name:<10}" + "".join(f"{seconds:>13.3f}" for seconds in values)
        if full:
            line += f"{times[name, 'QC', 'rebuild']:>13.3f}{times[name, 'group by', 'rebuild']:>16.3f}"
        print(line)
    print("\nqc.holding, Group by and NumPy update daily totals.")
    if full:
        print("QC rescan and Frame rescan reread the entire history after each batch.")
    print(f"{count * len(DAYS):,} quantities matched across all methods.")


def checked_time(method, data, expected):
    start = time.perf_counter_ns()
    results = list(method(*data))
    elapsed = time.perf_counter_ns() - start
    if results != expected:
        raise AssertionError("QC replay differs from the independent daily totals")
    return elapsed


def library(data, expected):
    """Measure public QC calls and the complete replay independently."""
    queries, rows, plans, batches = data
    days = queries["date"]
    start = time.perf_counter_ns()
    book = qc.prepare(rows, forecast=plans)
    initial = time.perf_counter_ns()
    for new, forecast in batches:
        book = book.append(new, forecast=forecast)
    appended = time.perf_counter_ns()
    for _ in batches:
        last = book.holding(days)
    viewed = time.perf_counter_ns()
    check(last, expected[-1])
    del book
    return dict(
        prepare=initial - start,
        append=(appended - initial) / len(batches),
        report=(viewed - appended) / len(batches),
        replay=checked_time(automatic, data, expected),
    )


def run_library(args, sources, config, start):
    baseline = report.read_baseline(args.baseline, config, sources) if args.baseline else None
    expected = list(numpy_incremental(*sources["Polars"]))
    for data in sources.values():
        check(next(automatic(*data)), expected[0])
    samples = report.collect(sources, lambda data: library(data, expected), args.repeats or 1)
    report.show(samples, baseline, config, time.perf_counter() - start, len(expected) * len(DAYS))
    if args.save_baseline:
        report.save(args.save_baseline, config, samples)
        print(f"Saved QC baseline to {args.save_baseline}")


def comparisons(sources, histories, count):
    methods = {}
    for name, data in sources.items():
        baseline, full = incremental, rebuild
        if name == "pandas":
            import pandas_holding as pdh

            baseline, full = pdh.incremental, pdh.rebuild
        methods[name, "QC", "auto"] = (automatic, data)
        methods[name, "group by", "incremental"] = (baseline, data)
        methods[name, "NumPy", "incremental"] = (numpy_incremental, data)
        if name in histories:
            methods[name, "QC", "rebuild"] = (qc_rebuild, histories[name])
            methods[name, "group by", "rebuild"] = (full, histories[name])
    show(measure(methods, count), count)


def main():
    start = time.perf_counter()
    parser = argparse.ArgumentParser(
        prog="bench-holding.sh",
        description=__doc__,
        epilog="For one-off scans and prepared lookups, run scripts/bench-holding.sh --scan --help.",
        formatter_class=argparse.ArgumentDefaultsHelpFormatter,
    )
    parser.add_argument("--rows", type=positive, default=1_000_000, help="initial imports")
    parser.add_argument("--updates", type=positive, default=2000, help="number of incoming batches")
    parser.add_argument("--batch", type=positive, default=100, help="new imports per update, plus 10%% forecasts")
    parser.add_argument("--pandas", action="store_true", help="also run on pandas frames")
    parser.add_argument("--library", action="store_true", help="only profile QC, with per-call timings")
    parser.add_argument("--repeats", type=positive, help="profile QC with this many samples (implies --library)")
    parser.add_argument("--save-baseline", type=Path, help="write QC timings to a new JSON file")
    parser.add_argument("--baseline", type=Path, help="compare with an earlier QC timing file")
    parser.add_argument("--compare", action="store_true", help="run the default comparison explicitly")
    parser.add_argument("--incremental-only", action="store_true", help="skip rebuilding the full history")
    args = parser.parse_args()
    if args.batch < 10 or args.rows < 10:
        parser.error("use at least ten imports per batch and in the initial book")
    if args.save_baseline and args.save_baseline.exists():
        parser.error("choose a new file for --save-baseline")
    profile = args.library or args.baseline or args.save_baseline or args.repeats
    if profile and (args.incremental_only or args.compare):
        parser.error("run QC profiling separately from comparisons")
    queries = pl.DataFrame({"date": DAYS}).set_sorted("date")
    count, batch = args.updates, args.batch
    initial = args.rows
    actual = table(initial + count * batch, 14)
    forecast = table(initial // 10 + count * (batch // 10), -30)
    full = not (profile or args.incremental_only)
    settings = initial, batch, count, full
    changes, history = inputs(queries, actual, forecast, *settings)
    versions = [
        f"Polars {pl.__version__} ({pl.thread_pool_size()} threads)",
        f"NumPy {np.__version__}",
        f"Python {platform.python_version()}",
    ]
    sources = {"Polars": changes}
    histories = {"Polars": history} if full else {}
    if args.pandas:
        try:
            import pandas
            import pandas_holding as pdh
        except ImportError:
            parser.error("--pandas requires pandas in the benchmark environment")
        versions.append(f"pandas {pandas.__version__}")
        changes, history = inputs({"date": pdh.CALENDAR}, pdh.frame(actual), pdh.frame(forecast), *settings)
        sources["pandas"] = changes
        if full:
            histories["pandas"] = history
    print(f"Daily holdings  ·  {count:,} updates × {len(DAYS)} dates")
    print(f"{initial:,} imports + {initial // 10:,} forecasts  ·  add {batch:,} + {batch // 10:,} per update")
    print("  ·  ".join(versions), flush=True)
    if profile:
        try:
            run_library(args, sources, report.settings(args, versions), start)
        except (OSError, ValueError) as exc:
            parser.error(str(exc))
    else:
        comparisons(sources, histories, count)


if __name__ == "__main__":
    main()
