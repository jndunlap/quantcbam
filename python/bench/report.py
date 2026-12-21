"""Wall-clock samples for the QC replay. A baseline contains timings and settings only."""

import json
import math
import os
import platform
import statistics
import subprocess

METRICS = ("replay", "prepare", "append", "report")


def settings(args, versions):
    cpu = platform.processor() or platform.machine()
    if platform.system() == "Darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    return {
        "workload": "holdings-2027-v2",
        "imports": args.rows,
        "updates": args.updates,
        "batch": args.batch,
        "cpu": cpu,
        "machine": platform.machine(),
        "cores": os.cpu_count(),
        "versions": versions,
    }


def read_baseline(path, config, sources):
    with path.open(encoding="utf-8") as f:
        saved = json.load(f)
    if not isinstance(saved, dict) or saved.get("settings") != config:
        raise ValueError("baseline needs the same workload, hardware, thread count and Python package versions")
    samples = saved.get("samples_ns")
    if not isinstance(samples, dict) or samples.keys() != sources.keys():
        raise ValueError("baseline needs the same input types")
    for runs in samples.values():
        if not isinstance(runs, list) or not runs:
            raise ValueError("missing baseline runs")
        for run in runs:
            if not isinstance(run, dict) or run.keys() != set(METRICS):
                raise ValueError("missing baseline metrics")
            if any(type(x) not in (int, float) or not 0 < x < math.inf for x in run.values()):
                raise ValueError("baseline timings must be positive finite numbers")
    return samples


def save(path, config, samples):
    with path.open("x", encoding="utf-8") as f:
        json.dump({"settings": config, "samples_ns": samples}, f, indent=2)
        f.write("\n")


def collect(sources, sample, repeats):
    """Alternate input order over exactly the requested number of profiling rounds."""
    names = list(sources)
    samples = {name: [] for name in names}
    for _ in range(repeats):
        for name in names:
            samples[name].append(sample(sources[name]))
        names.reverse()
    return samples


def median(runs, metric):
    return statistics.median(run[metric] for run in runs)


def change(before, after):
    pct = abs(after - before) * 100 / before
    if pct < 0.05:
        return "unchanged"
    return f"{pct:.1f}% {'less' if after < before else 'more'}"


def show(samples, baseline, config, elapsed, answers):
    count = len(next(iter(samples.values())))
    print(f"\nFull QC replay  ·  median of {count}  ·  preparation included")
    if baseline:
        header = f"{'Input':<10}{'Prior QC':>15}{'qc.holding':>16}{'Replay time':>15}{'Speedup':>10}"
        print(header)
        print("─" * len(header))
        for name, runs in samples.items():
            total = median(runs, "replay")
            old = median(baseline[name], "replay")
            print(
                f"{name:<10}{old / 1e6:>12,.2f} ms{total / 1e6:>13,.2f} ms{change(old, total):>15}{old / total:>9.2f}×"
            )
        print(f"Prior QC uses the saved median of {len(next(iter(baseline.values())))} automatic replays.")
        print()
    header = f"{'Input':<10}{'Replay':>13}{'P10–P90 (ms)':>21}{'Updates/s':>13}"
    print(header)
    print("─" * len(header))
    for name, runs in samples.items():
        total = median(runs, "replay")
        times = [r["replay"] / 1e6 for r in runs]
        spread = "—"
        if count >= 10:
            bounds = statistics.quantiles(times, n=10, method="inclusive")
            spread = f"{bounds[0]:.2f}–{bounds[-1]:.2f}"
        rate = config["updates"] * 1e9 / total
        print(f"{name:<10}{total / 1e6:>10.2f} ms{spread:>21}{rate:>13,.0f}")
    print("\nPer call  ·  medians")
    header = f"{'Input':<10}{'Prepare':>14}{'Append':>14}{'365 days':>14}"
    print(header)
    print("─" * len(header))
    for name, runs in samples.items():
        prepare, append, report = (median(runs, k) for k in METRICS[1:])
        print(f"{name:<10}{prepare / 1e6:>11.3f} ms{append / 1e3:>11.2f} µs{report / 1e3:>11.2f} µs")
    print(f"\n{answers:,} quantities verified per replay  ·  {elapsed:.1f} s elapsed  ·  {config['cpu']}")
