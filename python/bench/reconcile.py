"""Compare a private desk snapshot or Commission releases with QC. No data leaves this process."""

import argparse
import csv
import sys
from collections import defaultdict
from datetime import date, timedelta
from pathlib import Path
from typing import NamedTuple

import quant_cbam as qc
from audit import InvalidFile, _sales


class Revision(NamedTuple):
    known_on: date
    imported: date
    mass_kg: int
    certificates: int


def rows(path, fields):
    with path.open(encoding="utf-8-sig", newline="") as stream:
        reader = csv.DictReader(stream, strict=True)
        if reader.fieldnames != fields.split(","):
            raise InvalidFile(f"Expected header {fields}")
        for row in reader:
            if None in row or None in row.values():
                raise InvalidFile(f"Wrong number of columns at line {reader.line_num}")
            yield reader.line_num, row


def day(text):
    value = date.fromisoformat(text)
    if text != value.isoformat():
        raise InvalidFile("Use ISO dates (YYYY-MM-DD)")
    return value


def number(text):
    if not text.isascii() or not text.isdecimal():
        raise InvalidFile("Use non-negative whole numbers")
    return int(text)


def owner(row):
    name = row["declarant"]
    if not name or name != name.strip():
        raise InvalidFile("Supply an exact declarant ID with no surrounding whitespace")
    return name


def identity(row):
    record = row["record_id"]
    if not record or record.strip() != record:
        raise InvalidFile("Supply an exact record ID with no surrounding whitespace")
    return owner(row), record


def actuals(path, cutoff):
    imports = []
    latest = {}
    for _, row in rows(path, "declarant,record_id,date,known_on,mass_kg,certificates"):
        key = identity(row)
        event, known = day(row["date"]), day(row["known_on"])
        if not 2026 <= event.year <= 9997:
            raise InvalidFile("Supply import dates in 2026–9997")
        mass, certificates = number(row["mass_kg"]), number(row["certificates"])
        if known <= cutoff and (key not in latest or latest[key].known_on < known):
            latest[key] = Revision(known, event, mass, certificates)
        imports.append(dict(row, mass_kg=mass, certificates=certificates))
    visible = {key: item for key, item in latest.items() if item.imported <= cutoff}
    if not visible:
        raise InvalidFile("No disclosed imports at this cutoff")
    return qc.prepare(imports, by="declarant", key="record_id"), visible


def check_register(path, cutoff, visible):
    """Match an independent snapshot, including records absent from both desk files."""
    seen, errors = set(), []
    for line, row in rows(path, "declarant,record_id,as_of,date,mass_kg,certificates"):
        key = identity(row)
        event = day(row["date"])
        if key in seen or day(row["as_of"]) != cutoff or event.year < 2026 or event > cutoff:
            raise InvalidFile(f"Repeated or misdated register entry at line {line}")
        seen.add(key)
        mass, certificates = number(row["mass_kg"]), number(row["certificates"])
        if key not in visible:
            errors.append(f"register line {line} missing from imports")
            continue
        actual = visible[key]
        for field, found, expected in (
            ("date", actual.imported, event),
            ("mass_kg", actual.mass_kg, mass),
            ("certificates", actual.certificates, certificates),
        ):
            if found != expected:
                errors.append(f"register line {line} {field}")
    missing = len(visible.keys() - seen)
    if not seen or missing:
        raise InvalidFile(f"Missing {missing} register entries for visible imports")
    return errors


def compare(line, row, expected):
    errors = []
    for key, value in expected.items():
        if value is None:
            if row[key] != "":
                raise InvalidFile(f"Leave {key} blank at line {line}")
        elif number(row[key]) != value:
            errors.append(f"line {line} {key}")
    return errors


def portfolio(args):
    book, visible = actuals(args.imports, args.as_of)
    required = {(who, item.imported.year) for (who, _), item in visible.items()}
    seen = set()
    errors = check_register(args.register, args.as_of, visible) if args.register else []
    header = "declarant,year,as_of,holding,estimated_due,purchased,repurchased,remaining_cap"
    for line, row in rows(args.controls, header):
        who, year, cutoff = owner(row), number(row["year"]), day(row["as_of"])
        key = (who, year)
        if cutoff != args.as_of or key in seen or key not in required:
            raise InvalidFile(f"Unexpected, repeated or misdated control at line {line}")
        seen.add(key)
        account = book.for_account(who)
        expected = {"estimated_due": account.surrender(year, as_of=cutoff).certificates}
        expected["holding"] = account.holding(cutoff) if year == cutoff.year else None
        if year == 2026:
            expected.update(purchased=None, repurchased=None, remaining_cap=None)
        else:
            expected["remaining_cap"] = account.repurchase(
                year, purchased=number(row["purchased"]), repurchased=number(row["repurchased"]), as_of=cutoff
            )
        errors.extend(compare(line, row, expected))
    if required != seen:
        raise InvalidFile(f"Missing {len(required - seen)} declarant-year controls")
    scope = f"{len(visible)} imports checked against register" if args.register else "register not checked"
    return f"{len(seen)} declarant-year controls · {scope}", errors


def period(label):
    """Inclusive calendar bounds. ISO 2026-W53 contributes January 1–3 only."""
    if label in ("2026Q1", "2026Q2", "2026Q3", "2026Q4"):
        quarter = int(label[-1])
        start = date(2026, 3 * quarter - 2, 1)
        end = date(2026, 3 * quarter, 31 if quarter in (1, 4) else 30)
    elif len(label) == 8 and label[4:6] == "-W":
        monday = date.fromisocalendar(number(label[:4]), number(label[6:]), 1)
        start, end = max(monday, date(2027, 1, 1)), monday + timedelta(days=6)
        if end < start:
            raise InvalidFile("Weekly controls start with 2026-W53")
    else:
        raise InvalidFile("Use 2026Q1–2026Q4 or YYYY-Www")
    return start, end


def releases(args):
    first, last = period(args.first)[0], period(args.last)[1]
    if first > last or last >= args.as_of:
        raise InvalidFile("Select completed periods in chronological order")
    sales, _ = _sales([args.auctions])
    by_day = defaultdict(list)
    for sale in sales:
        if not sale.cancelled:
            by_day[sale.date].append(sale.volume)
    errors, count, cursor = [], 0, first
    for line, row in rows(args.controls, "period,published_on,price_eur,auctions,volume"):
        start, end = period(row["period"])
        release = day(row["published_on"])
        if start != cursor or end > last or not end < release <= args.as_of:
            raise InvalidFile(f"Missing, repeated, out-of-order or misdated period at line {line}")
        cursor = end + timedelta(days=1)
        count += 1
        volumes = [v for i in range((end - start).days + 1) for v in by_day[start + timedelta(days=i)]]
        errors.extend(compare(line, row, {"auctions": len(volumes), "volume": sum(volumes)}))
        # Never pass a control release to the pricing engine. A published
        # value would take precedence over the very price being tested.
        answer = qc.fixing(sales, row["period"], as_of=release)
        if not answer.complete or answer.published_cents is not None or answer.computed_cents is None:
            raise InvalidFile(f"No independent fixing at line {line}")
        if answer.carried_from and period(answer.carried_from)[0] < first:
            raise InvalidFile("Start the comparison with the source week for the carry")
        whole, _, fraction = row["price_eur"].partition(".")
        if len(fraction) != 2 or not (cents := number(whole) * 100 + number(fraction)):
            raise InvalidFile(f"Expected positive EUR with two decimals at line {line}")
        if cents != answer.computed_cents:
            errors.append(f"line {line} price_eur")
    if cursor != last + timedelta(days=1):
        raise InvalidFile("Missing one or more release controls")
    return f"{count} publication controls", errors


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    desk = modes.add_parser("portfolio", help="Compare actual imports with independent desk totals")
    desk.add_argument("--imports", type=Path, required=True)
    desk.add_argument("--register", type=Path, help="Independent import snapshot at the same cutoff")
    market = modes.add_parser("prices", help="Compare auction-only prices with a contiguous release series")
    market.add_argument("--auctions", type=Path, required=True)
    market.add_argument("--first", required=True)
    market.add_argument("--last", required=True)
    for command in (desk, market):
        command.add_argument("--controls", type=Path, required=True)
        command.add_argument("--as-of", required=True)
    args = parser.parse_args(argv)
    try:
        args.as_of = day(args.as_of)
        summary, errors = portfolio(args) if args.mode == "portfolio" else releases(args)
    except InvalidFile as error:
        print(f"INVALID · {error}", file=sys.stderr)
        return 2
    except (OSError, ValueError, TypeError, OverflowError, csv.Error, qc.QuantCbamError):
        print("INVALID · check local files, dates, quantities and available history", file=sys.stderr)
        return 2
    if errors:
        print(f"FAIL · {summary} · {len(errors)} differences", file=sys.stderr)
        for error in errors[:20]:
            print(error, file=sys.stderr)
        return 1
    print(f"PASS · {summary} · cutoff {args.as_of} · no differences")
    return 0


if __name__ == "__main__":
    sys.exit(main())
