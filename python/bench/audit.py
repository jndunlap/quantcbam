"""Check holdings against row filters and optionally test local auction exports. Print only totals."""

import argparse
import csv
import random
from collections import defaultdict
from datetime import date, timedelta
from pathlib import Path

import quant_cbam as qc


class InvalidFile(ValueError):
    """Only safe descriptions of file errors, with no user-supplied values."""


def local_books(path):
    """Partition a local append-only history by declarant, then by update number."""
    books = defaultdict(dict)
    required = {"date", "mass_kg", "certificates"}
    allowed = required | {"declarant", "kind", "known_on", "update"}
    with path.open(encoding="utf-8-sig", newline="") as stream:
        reader = csv.DictReader(stream, strict=True)
        fields = reader.fieldnames or []
        if "holding_base" in fields:
            raise InvalidFile("The column holding_base is now called certificates. Rename it before running the audit.")
        if not required <= set(fields) <= allowed or len(fields) != len(set(fields)):
            raise InvalidFile("Expected date,mass_kg,certificates and optional declarant,kind,known_on,update")
        for row in reader:
            try:
                if None in row or None in row.values():
                    raise ValueError
                owner = row.get("declarant", "one").strip()
                update = int(row.get("update", "0"))
                kind = row.get("kind", "actual")
                if not owner or update < 0 or kind not in ("actual", "forecast"):
                    raise ValueError
                item = qc.Import(
                    row["date"], int(row["mass_kg"]), int(row["certificates"]), known_on=row.get("known_on") or None
                )
                if not 2026 <= item.date.year <= 9998:
                    raise ValueError
                if kind == "forecast" and (not item.known_on or item.known_on >= item.date):
                    raise ValueError
            except (ValueError, TypeError, OverflowError, qc.InvalidInput):
                raise InvalidFile(
                    f"Invalid import on CSV line {reader.line_num}. See python/bench/README.md for units and dates."
                ) from None
            books[owner].setdefault(update, ([], []))[kind == "forecast"].append(item)
    if not books:
        raise InvalidFile("Expected at least one import or forecast")
    return [[book[k] for k in sorted(book)] for book in books.values()]


def synthetic():
    rng = random.Random(4132)
    for year in range(2026, 2030):
        for month in (4, 7, 10):
            d = date(year, month, 1)
            for mass in (49_999, 50_000, 50_001):
                yield [
                    ([qc.Import(d - timedelta(days=1), mass, 5)], []),
                    ([qc.Import(d - timedelta(days=1), 1, 2, known_on=d + timedelta(days=1))], []),
                    ([], [qc.Import(d + timedelta(days=3), 50_001, 7, known_on=d - timedelta(days=2))]),
                    ([qc.Import(d, 50_001, 8)], []),
                ]
    for _ in range(64):
        batches = []
        for _ in range(12):
            actual, plans = [], []
            for _ in range(rng.randrange(10)):
                d = date(2026, 1, 1) + timedelta(days=rng.randrange(1461))
                known = d + timedelta(days=rng.randrange(-30, 400))
                actual.append(
                    qc.Import(d, rng.choice([0, 1, 300, 7000, 49999, 50000, 50001]), rng.randrange(100), known_on=known)
                )
            for _ in range(rng.randrange(5)):
                d = date(2026, 1, 1) + timedelta(days=rng.randrange(1461))
                known = d - timedelta(days=rng.randrange(1, 250))
                plans.append(qc.Import(d, rng.randrange(50003), rng.randrange(100), known_on=known))
            batches.append((actual, plans))
        yield batches


def checkpoints(year):
    # Both sides of the quarter boundary, late disclosures, forecast expiry and year end.
    days = {date(year, 12, 31), date(year, 3, 1) - timedelta(days=1)}
    for month in (1, 4, 7, 10):
        first = date(year, month, 1)
        days.update(first + timedelta(days=n) for n in (-1, 0, 1, 2, 3, 4) if month > 1 or n >= 0)
    return sorted(days)


def literal(actual, plans, d):
    """Independent definition. No QC queries, cumulative events or prefix indexes."""
    opening = (d.month - 1) // 3
    seen = [r for r in actual if r.date.year == d.year and r.date <= d and (r.known_on or r.date) <= d]
    prior = sum(r.mass_kg for r in seen if (r.date.month - 1) // 3 < opening)
    seen.extend(
        r for r in plans if r.date.year == d.year and (r.date.month - 1) // 3 == opening and r.known_on <= d < r.date
    )
    base = sum(r.certificates for r in seen)
    return ((base + 1) // 2 if d.year >= 2027 and prior > 50_000 else 0, base, sum(r.mass_kg for r in seen), prior)


def annual(book, rows, year):
    cutoff = date(year + 1, 9, 30)
    seen = [r for r in rows if r.date.year == year and (r.known_on or r.date) <= cutoff]
    base = sum(r.certificates for r in seen)
    liable = sum(r.mass_kg for r in seen) > 50_000
    due = book.surrender(year, as_of=cutoff)
    if (due.certificates, due.deadline, due.liable, due.declared) != (base if liable else 0, cutoff, liable, False):
        raise AssertionError("Annual surrender differs")
    if year == 2026:
        return 1
    before_q4 = sum(r.mass_kg for r in seen if r.date.month < 10)
    for bought in (3, base + 1):
        cap = min(bought, (base + 1) // 2) if before_q4 > 50_000 else (0 if liable else bought)
        if book.repurchase(year, purchased=bought, as_of=cutoff) != cap:
            raise AssertionError("Annual repurchase cap differs")
        if year <= 9997:
            split = book.split(year, quantity=bought, purchased_on=date(year, 3, 1), as_of=cutoff)
            used = min(base, bought) if liable else 0
            refunded = min(bought - used, cap)
            if (split.surrendered, split.refundable, split.at_risk) != (used, refunded, bought - used - refunded):
                raise AssertionError("Lot quantities differ")
            dates = (cutoff, date(year + 1, 10, 31), date(year + 2, 9, 30), date(year + 2, 11, 1))
            if (split.surrender_by, split.sell_back_by, split.at_risk_until, split.cancelled_on) != dates:
                raise AssertionError("Lot dates differ")
    return 5 if year <= 9997 else 3


def calendar(years):
    # Close two successive weekly decision dates in December of each year.
    closed = {date(year, 12, d) for year in years for d in (24, 31)}
    days = []
    expected = []
    for year in years:
        for month, day in ((3, 31), (6, 30), (9, 30), (12, 31)):
            end = date(year, month, day)
            for offset in range(22):
                days.append(end - timedelta(days=offset))
                later = (end - timedelta(days=n) for n in range(offset - 7, -1, -7))
                expected.append(year >= 2027 and all(d in closed for d in later))
    if qc.last_week(days, holidays=sorted(closed)) != expected:
        raise AssertionError("Last weekly decision differs")
    return len(days)


def verify(batches):
    actual, future = zip(*batches)
    years = sorted({r.date.year for pair in batches for part in pair for r in part})
    days = [d for year in years for d in checkpoints(year)]
    packed = iter(qc.holding(actual, days, forecast=future))
    reports = qc.holding(iter(actual), days, forecast=iter(future))
    details = qc.holding(iter(actual), days, forecast=iter(future), explain=True)
    rows, plans = [], []
    for step, (imports, forecasts) in enumerate(batches, 1):
        rows.extend(imports)
        plans.extend(forecasts)
        expected = [literal(rows, plans, d) for d in days]
        quantities = [e[0] for e in expected]
        if next(reports, None) != quantities or next(packed, None) != quantities:
            raise AssertionError(f"Holding differs at update {step}")
        got = [(x["quantity"], x["certificates"], x["mass_kg"], x["prior_quarters_kg"]) for x in next(details, [])]
        if got != expected:
            raise AssertionError(f"Holding explanation differs at update {step}")
    if any(next(source, None) is not None for source in (reports, packed, details)):
        raise AssertionError("Unexpected report after last update")
    book = qc.prepare(rows, forecast=plans)
    return len(days) * len(batches), sum(annual(book, rows, y) for y in years)


def _sales(paths):
    """Read inputs for the library and an independent integer reference from the same CSV."""
    sales = []
    weeks = defaultdict(list)
    seen = set()
    for path in paths:
        with path.open(encoding="utf-8-sig", newline="") as stream:
            reader = csv.DictReader(stream, strict=True)
            if reader.fieldnames != ["date", "auction", "status", "clearing_price", "volume"]:
                raise InvalidFile("Expected date,auction,status,clearing_price,volume")
            for row in reader:
                if None in row or None in row.values():
                    raise InvalidFile("Supply exactly five fields per auction")
                day = date.fromisoformat(row["date"])
                label = row["auction"]
                if not label.strip() or (day, label) in seen:
                    raise InvalidFile("Use five fields and a distinct label per auction on each day")
                seen.add((day, label))
                volume = int(row["volume"])
                price = row["clearing_price"]
                cancelled = row["status"] == "cancelled"
                if volume <= 0 or row["status"] not in ("successful", "cancelled") or cancelled != (price == ""):
                    raise InvalidFile("Use positive volumes and omit prices only for cancellations")
                monday = day - timedelta(days=day.weekday())
                bucket = weeks[monday]  # An all-cancelled week is present, unlike a gap.
                if not cancelled:
                    whole, dot, fraction = price.partition(".")
                    if not whole.isdecimal() or not dot or len(fraction) not in (1, 2) or not fraction.isdecimal():
                        raise InvalidFile("Supply positive prices in euros with one or two decimal places")
                    cents = int(whole) * 100 + int(fraction.ljust(2, "0"))
                    if not cents:
                        raise InvalidFile("Supply positive prices")
                    bucket.append((cents, volume))
                sales.append(qc.Auction(day, price or None, volume, auction=label, cancelled=cancelled))
    if not sales:
        raise InvalidFile("No auction weeks supplied")
    return sales, weeks


def _check_window(days, answers, monday, source, cents):
    expected = {
        "mode": "as_if",
        "status": "computed" if source == monday else "carried",
        "value": f"{cents // 100}.{cents % 100:02d}",
        "week_start": monday.isoformat(),
        "source_week_start": source.isoformat(),
        "published_on": (monday + timedelta(days=7)).isoformat(),
        "on_sale_from": days[0].isoformat(),
        "on_sale_until": days[-1].isoformat(),
        "next_change": (days[-1] + timedelta(days=1)).isoformat(),
    }
    for day, answer in zip(days, answers):
        if isinstance(answer, qc.Refused) or answer["as_of"] != day.isoformat():
            raise AssertionError("Expected a dated weekly price")
        for field, value in expected.items():
            if answer[field] != value:
                raise AssertionError(f"Weekly answer differs in {field}")


def weekly(paths):
    """Replay the original dates as if weekly pricing applied, without presumed quiet weeks."""
    sales, weeks = _sales(paths)
    book = qc.prepare(auctions=sales, as_if=True, no_auction_weeks=[])
    computed = carried = gaps = 0
    source = missing = None
    monday = min(weeks)
    last = max(weeks)
    while monday <= last:
        sold = weeks.get(monday)
        if sold is None:
            missing = monday
        elif sold:
            total = sum(price * volume for price, volume in sold)
            quantity = sum(volume for _, volume in sold)
            cents = (2 * total + quantity) // (2 * quantity)
            source, missing = monday, None
        elif source is None:
            raise InvalidFile("Include a priced week before the first cancellation-only week")
        # No holidays in this scenario. Every payment date from Tuesday
        # through the following Monday must refer to this same auction week.
        days = [monday + timedelta(days=i) for i in range(8, 15)]
        answers = book.price(days, explain=True)
        if len(answers) != 7:
            raise AssertionError("Incomplete payment window")
        if missing is not None:
            for answer in answers:
                if not isinstance(answer, qc.Refused) or not isinstance(answer.error, qc.MissingAuction):
                    raise AssertionError("An unexplained gap must refuse the price")
            gaps += 1
        else:
            _check_window(days, answers, monday, source, cents)
            if sold:
                computed += 1
            else:
                carried += 1
        monday += timedelta(days=7)
    return len(sales), computed, carried, gaps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--imports", type=Path, help="local import CSV in place of synthetic books")
    parser.add_argument(
        "--auctions", nargs="+", type=Path, help="local five-column auction CSVs on their original dates"
    )
    args = parser.parse_args()
    try:
        books = local_books(args.imports) if args.imports else list(synthetic())
        results = [verify(b) for b in books]
        years = sorted({r.date.year for book in books for pair in book for part in pair for r in part})
        decisions = calendar(years)
        print(
            "Local" if args.imports else "Synthetic",
            f"· {len(books)} declarants · {sum(x for x, _ in results):,} holdings with details",
            f"· {sum(y for _, y in results):,} annual checks · {decisions} calendar checks matched",
        )
        if args.auctions:
            rows, count, carries, gaps = weekly(args.auctions)
            print(
                f"As-if weekly replay · {rows:,} auction rows · {count} computed weeks · {carries} carries"
                f" · {gaps} refused windows · {7 * (count + carries + gaps):,} daily answers checked"
            )
    except InvalidFile as exc:
        parser.error(str(exc))
    except (OSError, ValueError, csv.Error, qc.InvalidInput, KeyError, TypeError, OverflowError):
        parser.error("Check local files, units and dates against python/bench/README.md")


if __name__ == "__main__":
    main()
