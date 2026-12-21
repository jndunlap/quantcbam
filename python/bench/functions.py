"""Daily array results against independent NumPy calculations, specialized to 2027."""

import argparse
import platform
import statistics
import time

import numpy as np
import polars as pl
import quant_cbam as qc
from holding import DAYS, table

DATES = np.array(DAYS, dtype="datetime64[D]")
EPOCH = int(DATES[0].astype("i8"))
DUE = [("certificates", "i8"), ("deadline", "i4"), ("liable", "?"), ("declared", "?")]
SPLIT = [
    ("surrendered", "i8"),
    ("refundable", "i8"),
    ("at_risk", "i8"),
    ("surrender_by", "i4"),
    ("sell_back_by", "i4"),
    ("at_risk_until", "i4"),
    ("cancelled_on", "i4"),
]


def weekly(auctions, days):
    """Four auctions per week, Tuesday changeover, no holidays or cancellations."""
    origin = np.datetime64("2027-01-04")
    week = (auctions["date"] - origin).astype("i8") // 7
    volume = np.zeros(53, dtype="i8")
    money = np.zeros_like(volume)
    np.add.at(volume, week, auctions["volume"])
    np.add.at(money, week, auctions["volume"] * auctions["clearing_price_cents"])
    cents = (2 * money + volume) // (2 * volume)
    return cents[((days - origin).astype("i8") - 8) // 7]


def calendar():
    ends = np.array(["2027-03-31", "2027-06-30", "2027-09-30", "2027-12-31"], dtype="datetime64[D]")
    return (ends[np.searchsorted(ends, DATES)] - DATES).astype("i8") < 7


def annual(rows, lot, name):
    """One purchase vintage and no previous returns. Daily snapshots through 31 December."""
    day = rows["date"] - EPOCH
    seen = np.minimum(365, np.maximum(day, rows["known_on"] - EPOCH))

    def totals(values):
        daily = np.zeros(366, dtype="i8")
        np.add.at(daily, seen, values)
        return daily[:-1].cumsum()

    base = totals(rows["certificates"])
    if name != "repurchase":
        liable = totals(rows["mass_kg"]) > 50_000
        amount = np.where(liable, base, 0)
        if name == "surrender":
            out = np.empty(365, dtype=DUE)
            out["certificates"], out["deadline"], out["liable"], out["declared"] = amount, 20280930, liable, False
            return out

    september = totals(np.where(day < 273, rows["mass_kg"], 0))
    cap = np.where(september > 50_000, (base + 1) // 2, 0)
    if name == "repurchase":
        return np.minimum(lot, cap)

    used = np.minimum(amount, lot)
    returned = np.minimum(lot - used, np.where(liable, cap, lot))
    out = np.empty(365, dtype=SPLIT)
    out["surrendered"], out["refundable"], out["at_risk"] = used, returned, lot - used - returned
    out["surrender_by"], out["sell_back_by"] = 20280930, 20281031
    out["at_risk_until"], out["cancelled_on"] = 20290930, 20291101
    return out


def compare(label, direct, prepared, reference, repeats):
    expected = reference()
    methods = [direct, prepared, reference]
    samples = [[], [], []]

    def check(value):
        if value.dtype != expected.dtype or not value.flags.c_contiguous or not np.array_equal(value, expected):
            raise AssertionError(f"{label}: result, layout or units differ")

    for run in methods:
        check(run())
    for i in range(repeats):
        for j in range(len(methods)):
            k = (i + j) % len(methods)
            start = time.perf_counter_ns()
            result = methods[k]()
            samples[k].append((time.perf_counter_ns() - start) / 1e6)
            check(result)
    print(f"{label:<22}", *(f"{statistics.median(s):10.3f}" for s in samples))


def market_cases(repeats):
    i = np.arange(212)
    start = np.datetime64("2027-01-04")
    auctions = dict(
        date=start + (i // 4 * 7 + i % 4).astype("timedelta64[D]"),
        clearing_price_cents=6200 + i * 29 % 3100,
        volume=i % 13 * 1000 + 500,
    )
    days = start + np.arange(8, 373).astype("timedelta64[D]")
    book = qc.prepare(auctions=auctions, no_auction_weeks=[])
    compare(
        "price / 212 auctions",
        lambda: qc.price_array(auctions, days, no_auction_weeks=[]),
        lambda: book.price_array(days),
        lambda: weekly(auctions, days),
        repeats,
    )
    compare("last_week", lambda: qc.last_week_array(DATES), lambda: book.last_week_array(DATES), calendar, repeats)


def annual_cases(n, repeats):
    frame = table(n, lag=14)
    rows = {k: frame[k].to_physical().to_numpy(allow_copy=False) for k in frame.columns}
    book = qc.prepare(rows)
    lot = n * 5
    for name, kwargs in [
        ("surrender", {}),
        ("repurchase", dict(purchased=lot)),
        ("split", dict(quantity=lot, purchased_on="2027-02-01")),
    ]:
        direct = getattr(qc, name + "_array")
        prepared = getattr(book, name + "_array")
        compare(
            f"{name} / {n:,}",
            lambda fn=direct, kw=kwargs: fn(rows, 2027, as_of=DATES, **kw),
            lambda fn=prepared, kw=kwargs: fn(2027, as_of=DATES, **kw),
            lambda key=name: annual(rows, lot, key),
            repeats,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeats", type=int, default=9)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    print(platform.platform(), "Python", platform.python_version(), "NumPy", np.__version__, "Polars", pl.__version__)
    print(f"365 daily results, median ms over {args.repeats} runs. QC includes preparation. Reuse excludes it.")
    print(f"{'Function / inputs':<22} {'QC':>10} {'QC reuse':>10} {'NumPy':>10}")
    market_cases(args.repeats)
    for size in (10_000, 100_000, 1_000_000):
        annual_cases(size, args.repeats)
