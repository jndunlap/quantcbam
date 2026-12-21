"""Benchmark the six scalar calls on fresh and reused typed inputs."""

import argparse
import datetime as dt
import statistics
import time

import quant_cbam as qc


def cases(size):
    start = dt.date(2027, 1, 1)
    dates = [start + dt.timedelta(days=i) for i in range(365)]
    price_dates = [day + dt.timedelta(days=11) for day in dates]
    imports = [qc.Import(dates[i * 137 % 365], 1200, i % 13 + 1) for i in range(size)]
    auctions = [
        qc.Auction(start + dt.timedelta(days=3 + i // 4 * 7 + i % 4), str(65 + i % 24), (1 + i % 7) * 100)
        for i in range(212)
    ]
    yield "price_in_force", lambda i: qc.price_in_force(auctions, price_dates[i])
    yield "last_week_of_quarter", lambda i: qc.last_week_of_quarter(dates[i])
    for label, data in (("rows", imports), ("Obligation", qc.Obligation(imports))):
        yield f"required_holding / {label}", lambda i, rows=data: qc.required_holding(rows, dates[i])
        yield f"surrender_due / {label}", lambda i, rows=data: qc.surrender_due(rows, 2027, declared=i)
        yield (
            f"repurchase_cap / {label}",
            lambda i, rows=data: qc.repurchase_cap(rows, 2027, bought=4000, as_of=dates[i]),
        )
        yield (
            f"holding_split / {label}",
            lambda i, rows=data: qc.holding_split(rows, 2027, quantity=4000, bought=dates[i]),
        )


def series(call):
    return [call(i) for i in range(365)]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rows", type=int, default=250)
    parser.add_argument("--repeats", type=int, default=7)
    args = parser.parse_args()
    if min(args.rows, args.repeats) < 1:
        parser.error("Give positive row and repeat counts")
    print(f"{args.rows:,} imports, 212 auctions. Medians over {args.repeats} runs.")
    print("Typed input construction excluded. Fresh includes first encoding or index build.")
    print(f"{'Function / input':32} {'1 fresh (µs)':>14} {'365 fresh (ms)':>16} {'365 reuse (ms)':>16}")
    row_answers = {}
    for name, call in cases(args.rows):
        expected = series(call)
        key, _, kind = name.partition(" / ")
        if kind == "rows":
            row_answers[key] = expected
        if kind == "Obligation" and expected != row_answers[key]:
            raise AssertionError(f"{key}: Obligation differs from row input")
        first, fresh, reused = [], [], []
        for i in range(args.repeats):
            # Use independent inputs for the single call and the fresh series.
            new_call = dict(cases(args.rows))[name]
            start = time.perf_counter_ns()
            one = new_call(182)
            first.append((time.perf_counter_ns() - start) / 1e3)
            if one != expected[182]:
                raise AssertionError(name)
            trials = [(dict(cases(args.rows))[name], fresh), (call, reused)]
            for run, samples in trials if i % 2 else reversed(trials):
                start = time.perf_counter_ns()
                result = series(run)
                elapsed = time.perf_counter_ns() - start
                if result != expected:
                    raise AssertionError(name)
                samples.append(elapsed / 1e6)
                del result
        print(
            f"{name:32} {statistics.median(first):14.2f} {statistics.median(fresh):16.3f} {statistics.median(reused):16.3f}",
            flush=True,
        )


if __name__ == "__main__":
    main()
