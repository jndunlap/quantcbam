"""Unpack the TLC archive to a tab stream for the Rust integration test.

Formatting only. No Python implementation, fixing model or price calculation.
Each market gives its row counts and the outcome IDs in CBAM then AUCTION order.
"""
import gzip
import json
from pathlib import Path

from fixing_calendar import build

CASES = Path(__file__).resolve().parents[2] / "engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz"


def eur(n):
    return "%d.%02d" % divmod(n, 100)


def emit(*fields):
    print(*fields, sep="\t")


def main():
    with gzip.open(CASES, "rt") as fh:
        data = json.load(fh)
    for cfg in data["configs"]:
        dates = build(cfg["calendar"])["dates"]
        opts = cfg["options"]
        emit("config", cfg["config"], opts["Tie"], opts["AllCancelledWeek"],
             opts["BoundaryWeek"], opts["CarrySource"], opts["Finality"], int(opts["AllowGaps"]))
        for d, p in zip(dates, cfg["dayPeriod"]):
            emit("day", d, p)
        for index in ("cbam", "auction"):
            emit(index, *cfg[index + "Periods"])
        for o in cfg["outcomes"]:
            if o["status"] in ("error", "forward"):
                # "forward" stays "forward": tlc_cases.rs names Rust's "later as-of date" refusals so.
                emit("expected", o["error"] if o["status"] == "error" else "forward", o["why"])
            else:
                used = ",".join(dates[d-1] + "/" + label for d, label in o["used"])
                emit("expected", o["status"], o["value"], o["num"], o["den"], used, o["from"],
                     o["published"], o["computed"], o["difference"] if o["hasDiff"] else "-")
        for asof, rows, pubs, cbam, auction in cfg["markets"]:
            emit("market", dates[asof-1], len(rows), len(pubs), *cbam, *auction)
            for day, platform, status, price, volume in rows:
                emit(dates[day-1], platform, eur(price) if status == "held" else
                     ("99.99" if status == "cancelled" else ""), volume or 1000,
                     "successful" if status == "held" else status)
            for p, price, on in pubs:
                emit(p, eur(price), dates[on-1] if on else "")


if __name__ == "__main__":
    main()
