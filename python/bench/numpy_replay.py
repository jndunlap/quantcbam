"""Compare NumPy and QC on the same native arrays, with finite and streaming frame controls."""

import argparse
import platform
import statistics
import time

import numpy as np
import paired
import polars as pl
import quant_cbam as qc
import replay


def columns(frame):
    return {name: frame[name].to_physical().to_numpy(allow_copy=False) for name in frame.columns}


def numpy_reports(actual, forecast, first, matrix):
    """Specialized to 365 days in 2027. Keep all arithmetic integral."""
    edges = np.array([0, 90, 181, 273, 365], dtype=np.int32)
    quarters = np.searchsorted(edges, np.arange(365), side="right")
    opening, following = edges[quarters - 1], edges[quarters]
    prior = np.zeros(366, dtype=np.int64)
    base = np.zeros_like(prior)
    output = np.empty((len(actual), 365), dtype=np.int64) if matrix else []
    for i, (a, f) in enumerate(zip(actual, forecast)):
        day, known = a["date"] - first, a["known_on"] - first
        np.add.at(prior, np.minimum(np.maximum(following[day], known), 365), a["mass_kg"])
        np.add.at(base, np.minimum(np.maximum(day, known), 365), a["certificates"])
        planned, issued = f["date"] - first, f["known_on"] - first
        np.add.at(base, np.maximum(opening[planned], issued), f["certificates"])
        np.subtract.at(base, planned, f["certificates"])
        report = np.where(prior[:-1].cumsum() > 50_000, (base[:-1].cumsum() + 1) // 2, 0)
        if matrix:
            output[i] = report
        else:
            output.append(report.tolist())
    return output


def numpy_matrix(actual, forecast, first):
    """Scatter new events by report and day, then integrate over both axes."""
    edges = np.array([0, 90, 181, 273, 365], dtype=np.int32)
    q = np.searchsorted(edges, np.arange(365), side="right")
    opening, following = edges[q - 1], edges[q]
    base = np.zeros((len(actual), 366), dtype=np.int64)
    prior = np.zeros_like(base)

    def add_actual(source, offset):
        day = source["date"] - first
        known = source["known_on"] - first
        np.add.at(prior.ravel(), offset + np.minimum(np.maximum(following[day], known), 365), source["mass_kg"])
        np.add.at(base.ravel(), offset + np.minimum(np.maximum(day, known), 365), source["certificates"])

    def add_forecast(source, offset):
        planned = source["date"] - first
        issued = source["known_on"] - first
        np.add.at(base.ravel(), offset + np.maximum(opening[planned], issued), source["certificates"])
        np.subtract.at(base.ravel(), offset + planned, source["certificates"])

    # Keep the large opening table intact. Only pack the incoming batches.
    for feed, add in ((actual, add_actual), (forecast, add_forecast)):
        add(feed[0], 0)
        if len(feed) > 1:
            lengths = [len(x["date"]) for x in feed[1:]]
            offsets = np.repeat(np.arange(1, len(feed), dtype=np.int32) * 366, lengths)
            add({k: np.concatenate([x[k] for x in feed[1:]]) for k in feed[0]}, offsets)
    for arr in (base, prior):
        np.cumsum(arr, axis=0, out=arr)
        np.cumsum(arr, axis=1, out=arr)
    base += 1
    base //= 2
    base[prior <= 50_000] = 0
    return base[:, :365].copy()


def methods(data):
    queries, imports, forecast, updates = data
    rows = [imports, *(x for x, _ in updates)]
    plans = [forecast, *(x for _, x in updates)]
    dates = queries["date"]
    days = dates.to_numpy()
    first = dates.to_physical()[0]
    actual, future = list(map(columns, rows)), list(map(columns, plans))
    return {
        "NumPy list": lambda: numpy_reports(actual, future, first, False),
        "Bulk list": lambda: numpy_matrix(actual, future, first).tolist(),
        "QC list": lambda: qc.holding(actual, days, forecast=future),
        "NumPy array": lambda: numpy_reports(actual, future, first, True),
        "Bulk array": lambda: numpy_matrix(actual, future, first),
        "QC array": lambda: qc.holding_array(actual, days, forecast=future),
        "QC frames": lambda: qc.holding(rows, dates, forecast=plans),
        "QC stream": lambda: list(qc.holding(iter(rows), dates, forecast=iter(plans))),
    }


def compare(data, rotation):
    candidates = methods(data)
    expected = candidates["NumPy array"]()
    reference = list(replay.numpy_incremental(*data))
    if expected.shape != (len(reference) + 1, 365) or not np.array_equal(expected[1:], reference):
        raise AssertionError("Raw NumPy disagreed with the frame reference")
    names = list(candidates)
    order = names[rotation:] + names[:rotation]

    def check(name, result):
        if name.endswith("array"):
            if result.dtype != np.int64 or not result.flags.c_contiguous:
                raise AssertionError(f"{name} must return a contiguous int64 matrix")
        elif not isinstance(result, list) or not all(isinstance(row, list) for row in result):
            raise AssertionError(f"{name} must return ordinary lists")
        if not np.array_equal(result, expected):
            raise AssertionError(f"{name} returned a different report")

    for name in order:
        check(name, candidates[name]())
    times = {}
    for name in order:
        start = time.perf_counter_ns()
        result = candidates[name]()
        times[name] = (time.perf_counter_ns() - start) / 1_000_000
        check(name, result)
        del result
    return times


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all", action="store_true", help="also compare the four smaller paired workloads")
    args = parser.parse_args()
    print(
        f"Python {platform.python_version()} · NumPy {np.__version__} · Polars {pl.__version__} · {platform.machine()}"
    )
    print("Median ms over eight runs · all 365 dates checked after opening and every update")
    print("Bulk = NumPy cumulative sums across batches and dates. Frames and stream use Polars inputs.")
    cases = [*paired.CASES, "long"] if args.all else ["long"]
    for case in cases:
        if case == "long":
            queries = pl.DataFrame({"date": replay.DAYS}).set_sorted("date")
            data = replay.inputs(
                queries, replay.table(1_200_000, 14), replay.table(120_000, -30), 1_000_000, 100, 2000, False
            )[0]
        samples = []
        for i in range(8):
            if case != "long":
                data = paired.workload(case, 4132 + i, False)
            samples.append(compare(data, i))
        if case == cases[0]:
            print(f"{'Workload':12}" + "".join(f"{name:>14}" for name in samples[0]))
        print(
            f"{case:12}" + "".join(f"{statistics.median(s[k] for s in samples):14.3f}" for k in samples[0]), flush=True
        )


if __name__ == "__main__":
    main()
