"""Paired comparisons on six different books per workload, with every method order represented."""

import argparse
import hashlib
import itertools
import json
import os
import platform
import statistics
import time
from datetime import date
from pathlib import Path

import numpy as np
import polars as pl
import quant_cbam as qc
import replay
from holding import DAYS, START

# (opening imports, imports per batch, batches). One forecast per ten imports.
CASES = {
    "threshold": (10_000, 10, 100),
    "bursts": (100_000, 1_000, 20),
    "late": (1_000_000, 100, 100),
    "sorted": (1_000_000, 100_000, 1),
}


def generate(case, size, rng, forecast):
    days = rng.integers(0, 365, size)
    if case == "bursts":
        days = rng.choice([0, 89, 90, 180, 181, 272, 273, 364], size)
    if case == "sorted":
        days.sort()
    # Make the opening Q1 total exactly 50,000 kg, then cross in the first update.
    mass = rng.integers(1, 31 if case == "threshold" else 25001, size)
    if case == "threshold" and not forecast:
        opening = CASES[case][0]
        days[0] = days[opening] = 0
        mass[0] += 50_000 - mass[:opening][days[:opening] < 90].sum()
        if mass[0] <= 0:
            raise AssertionError("Opening Q1 total exceeds the target")
    delay = -rng.integers(1, 121, size) if forecast else rng.integers(0, 121 if case == "late" else 15, size)
    if case == "threshold" and not forecast:
        delay.fill(0)
    epoch = days + (START - date(1970, 1, 1)).days
    return pl.DataFrame(
        {
            "date": pl.Series(epoch).cast(pl.Date),
            "mass_kg": mass,
            "certificates": (mass * rng.integers(1, 6, size) + 500) // 1000,
            "known_on": pl.Series(epoch + delay).cast(pl.Date),
        }
    )


def workload(case, seed, pandas, *, record=None):
    initial, batch, steps = CASES[case]
    rng = np.random.default_rng(seed)
    n = initial + steps * batch
    actual = generate(case, n, rng, False)
    plans = generate(case, n // 10, rng, True)
    queries = pl.DataFrame({"date": DAYS}).set_sorted("date")
    if record is not None:
        digest = hashlib.sha256()
        for frame in (queries, actual, plans):
            for column in frame:
                # Epoch days and quantities in a host-independent encoding.
                digest.update(np.asarray(column.to_physical().to_numpy(), dtype="<i8").tobytes())
        record["inputs_sha256"] = digest.hexdigest()
    if pandas:
        import pandas_holding as pdh

        queries, actual, plans = {"date": pdh.CALENDAR}, pdh.frame(actual), pdh.frame(plans)
    return replay.inputs(queries, actual, plans, initial, batch, steps, False)[0]


def compare(methods, data, order, steps, *, record=None):
    # Every day and update must agree before we take a timing and again after.
    expected = list(replay.numpy_incremental(*data))
    if len(expected) != steps or any(len(row) != len(DAYS) for row in expected):
        raise AssertionError("Incomplete reference report")
    for name in order:
        if list(methods[name](*data)) != expected:
            raise AssertionError(f"{name} disagreed before timing")
    elapsed = {}
    for name in order:
        start = time.perf_counter_ns()
        results = list(methods[name](*data))
        elapsed[name] = (time.perf_counter_ns() - start) / 1_000_000
        if results != expected:
            raise AssertionError(f"{name} disagreed during timing")
        del results
    if record is not None:
        answers = np.asarray(expected, dtype="<i8")
        record.update(
            order=list(order),
            answers=answers.size,
            sha256=hashlib.sha256(answers.tobytes()).hexdigest(),
            milliseconds=elapsed,
        )
    return elapsed


def verify(previous, current):
    # Timings and host information may change. The workload and every
    # answer must match, including queries that produce zero.
    def evidence(report):
        keys = ("input", "case", "seed", "order", "inputs_sha256", "answers", "sha256")
        return report["cases"], [tuple(sample[k] for k in keys) for sample in report["samples"]]

    if not current["samples"] or evidence(previous) != evidence(current):
        raise ValueError("Different benchmark workloads or answers")


def environment():
    library = Path(qc._native.lib._name)
    return {
        "cases": {k: list(v) for k, v in CASES.items()},
        "os": platform.system(),
        "arch": platform.machine(),
        "logical_cpus": os.cpu_count(),
        "python": platform.python_version(),
        "numpy": np.__version__,
        "polars": pl.__version__,
        "threads": pl.thread_pool_size(),
        "qc_abi": qc._native.lib.ets_abi_version(),
        "qc_library_sha256": hashlib.sha256(library.read_bytes()).hexdigest(),
        "samples": [],
    }


def run(pandas, report):
    label, group = "Polars", replay.incremental
    if pandas:
        import pandas_holding as pdh

        label, group = "pandas", pdh.incremental
        report["pandas"] = pdh.pd.__version__
        print("pandas", pdh.pd.__version__)
    methods = {"QC": replay.automatic, "NumPy": replay.numpy_incremental, label: group}
    print(f"\n{label} inputs · median [min–max] ms · QC fastest")
    print(f"{'Scenario':12}" + "".join(f"{name:>25}" for name in methods) + "   wins")
    for case, (_, _, steps) in CASES.items():
        samples = []
        for seed, order in enumerate(itertools.permutations(methods), 4132):
            record = {"case": case, "seed": seed, "input": label}
            data = workload(case, seed, pandas, record=record)
            samples.append(compare(methods, data, order, steps, record=record))
            report["samples"].append(record)
        cells = []
        for name in methods:
            times = [s[name] for s in samples]
            cells.append(f"{statistics.median(times):.2f} [{min(times):.2f}–{max(times):.2f}]")
        wins = sum(s["QC"] < min(s["NumPy"], s[label]) for s in samples)
        print(f"{case:12}" + "".join(f"{cell:>25}" for cell in cells) + f"    {wins}/6", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pandas", action="store_true", help="also measure the same books with pandas inputs")
    parser.add_argument("--record", type=Path, help="write all samples and answer digests to a new JSON file")
    parser.add_argument("--verify", type=Path, help="require identical workloads and answers to a prior JSON run")
    args = parser.parse_args()
    if args.record and args.record.exists():
        parser.error("Choose a new report path")
    result = environment()
    print(
        f"Python {platform.python_version()} · NumPy {np.__version__} · Polars {pl.__version__} ({pl.thread_pool_size()} threads)"
    )
    run(False, result)
    if args.pandas:
        run(True, result)
    if args.verify:
        verify(json.loads(args.verify.read_text(encoding="utf-8")), result)
        print("All sample workloads and answer digests matched.")
    if args.record:
        with args.record.open("x", encoding="utf-8") as stream:
            json.dump(result, stream, indent=2)
            stream.write("\n")
