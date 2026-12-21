"""The 2026 prices the Commission published, reproduced from their auction totals.

The auction rows cannot ship (EEX terms; engine/reference/fixing.md), so each quarter is
rebuilt from its committed totals: two auctions in whole cents whose allowances and
price-weighted total match the quarter's to within one cent-tonne. That checks the 2026 rule
(one volume-weighted average per calendar quarter, every platform, rounded once to the
cent), the quarter's dates and the publication day, against the published prices. It does
not check which auctions belong in the totals: the opt-in test
engine/crates/euets-fixing/tests/eex.rs does that against a local EEX export.
"""

from __future__ import annotations

import datetime
import json
import re
import unittest
from decimal import Decimal
from pathlib import Path
from typing import Any

import quant_cbam as qc

ROOT = Path(__file__).resolve().parents[2]
FIXTURE = Path(__file__).resolve().parent / "data" / "cbam-prices-2026.json"
QUARTER_START = {"Q1": (1, 1), "Q2": (4, 1), "Q3": (7, 1), "Q4": (10, 1)}


def load() -> dict[str, Any]:
    with FIXTURE.open(encoding="utf-8") as file:
        data: dict[str, Any] = json.load(file)
    return data


def published(data: dict[str, Any]) -> list[dict[str, Any]]:
    return [q for q in data["quarters"] if q["price"] is not None]


def rebuild(quarter: dict[str, Any]) -> list[qc.Auction]:
    """Two auctions on the quarter's first day with the quarter's allowances and total."""
    allowances: int = quarter["allowances"]
    total = int((Decimal(quarter["average"]) * 100 * allowances).to_integral_value())  # cent-tonnes
    low, upper = divmod(total, allowances)  # low cents for some allowances, one cent more for the rest
    month, day = QUARTER_START[quarter["period"][4:]]
    first = datetime.date(int(quarter["period"][:4]), month, day)
    rows = [qc.Auction(first, Decimal(low) / 100, allowances - upper, "EU")]
    if upper:
        rows.append(qc.Auction(first, Decimal(low + 1) / 100, upper, "DE"))
    return rows


class PublishedPrices2026(unittest.TestCase):
    data = load()

    def test_the_fixture_cites_the_commission(self) -> None:
        self.assertEqual(
            self.data["published"]["url"],
            "https://taxation-customs.ec.europa.eu/carbon-border-adjustment-mechanism/price-cbam-certificates_en",
        )
        self.assertEqual([q["period"] for q in self.data["quarters"]], ["2026Q1", "2026Q2", "2026Q3", "2026Q4"])
        self.assertEqual(len(published(self.data)), 3, "Q4 is published on 4 January 2027")

    def test_each_published_price_from_its_quarter_totals(self) -> None:
        for quarter in published(self.data):
            with self.subTest(quarter["period"]):
                rows = rebuild(quarter)
                self.assertEqual(sum(row.volume for row in rows), quarter["allowances"])
                cents = int(Decimal(quarter["price"]) * 100)
                # Far from half a cent, so the tie rule cannot decide it.
                self.assertLess(abs(Decimal(quarter["average"]) * 100 - cents), Decimal("0.45"))
                day = datetime.date.fromisoformat(quarter["published_on"])
                release = qc.Published(quarter["period"], quarter["price"], day)

                before = qc.fixing(rows, quarter["period"], as_of=day - datetime.timedelta(days=1), published=[release])
                self.assertEqual((before.status, before.complete), ("computed", True))
                self.assertEqual(before.computed_cents, cents)
                self.assertIsNone(before.published_cents, "not yet released the day before")

                on = qc.fixing(rows, quarter["period"], as_of=day, published=[release])
                self.assertEqual((on.status, on.value), ("published", Decimal(quarter["price"])))
                self.assertEqual(on.computed_cents, cents)
                self.assertEqual(on.difference_cents, 0)

    def test_the_other_copies_of_the_totals_agree(self) -> None:
        """engine/reference/fixing.md and the opt-in eex.rs test hold the same figures."""
        reference = (ROOT / "engine" / "reference" / "fixing.md").read_text(encoding="utf-8")
        table = {
            f"{year}Q{q}": (int(n), int(v.replace(",", "")), avg, price)
            for year, q, n, v, avg, price in re.findall(
                r"^\| (\d{4}) Q(\d) \| (\d+) \| ([\d,]+) \| ([\d.]+) \| [\d.]+ \| ([\d.]+) \|", reference, re.M
            )
        }
        eex = (ROOT / "engine" / "crates" / "euets-fixing" / "tests" / "eex.rs").read_text(encoding="utf-8")
        opt_in = {
            period: (int(n), int(v.replace("_", "")), int(c))
            for period, n, v, c in re.findall(r'\("(\d{4}Q\d)", "[\d-]+", (\d+), ([\d_]+), (\d+)\)', eex)
        }
        quarters = published(self.data)
        self.assertEqual(set(table), {q["period"] for q in quarters})
        self.assertEqual(set(opt_in), {q["period"] for q in quarters})
        for q in quarters:
            cents = int(Decimal(q["price"]) * 100)
            self.assertEqual(table[q["period"]], (q["auctions"], q["allowances"], q["average"], q["price"]))
            self.assertEqual(opt_in[q["period"]], (q["auctions"], q["allowances"], cents))
        self.assertIn(self.data["published"]["url"], reference)


if __name__ == "__main__":
    unittest.main()
