"""Article 13 cutoffs and lagged decisions with no future auction observations."""

from __future__ import annotations

import unittest
from datetime import date, timedelta

import quant_cbam as qc


class PaymentTiming(unittest.TestCase):
    def test_weekly_replay_uses_only_rows_available_on_placement(self) -> None:
        # Every week has the same amount. Even an equal price starts a new quote.
        start = date(2027, 3, 1)
        rows = [qc.Auction(start + timedelta(weeks=k), "80", 100) for k in range(12)]
        holidays = [date(2027, 3, 22), date(2027, 4, 6)]
        for offset in range(14, 70):
            d = start + timedelta(days=offset)
            if d == date(2027, 4, 6):
                continue  # gap after Monday publication
            known = [a for a in rows if a.date <= d]
            book = qc.prepare(auctions=known, holidays=holidays)
            p = qc.price_in_force(known, d, holidays=holidays)
            detail = book.price(d, explain=True)
            assert isinstance(detail, dict)
            self.assertEqual(detail["next_change"], p.next_change.isoformat())
            # Only the verification step below can see later observations.
            for lag in [1, 2]:
                fill = book.working_day(d, lag)
                assert isinstance(fill, date)
                same = book.order_valid(d, fill)
                self.assertEqual(same, fill < p.next_change)
                future = qc.price_in_force(rows, fill, holidays=holidays)
                self.assertEqual(same, p.source_week == future.source_week)
            self.assertFalse(qc.order_valid(d, p.next_change, holidays=holidays))

    def test_calendar_and_missing_price_days(self) -> None:
        closed = ["2027-04-20"]
        p = qc.price_in_force([qc.Auction("2027-04-06", "83", 100)], "2027-04-16", holidays=closed)
        self.assertEqual((p.on_sale_until, p.next_change), (date(2027, 4, 19), date(2027, 4, 21)))
        self.assertEqual(
            qc.working_day("2027-04-16", [0, 1, 2], holidays=iter(closed)), [date(2027, 4, i) for i in (16, 19, 21)]
        )
        self.assertEqual(
            qc.order_valid("2027-04-16", ["2027-04-19", "2027-04-20", "2027-04-21"], holidays=closed),
            [True, False, False],
        )
        evidence = qc.order_valid("2027-04-16", "2027-04-21", holidays=closed, explain=True)
        assert isinstance(evidence, dict)
        self.assertFalse(evidence["order_valid"])
        self.assertEqual(evidence["rule"], "Article 13(1)")
        self.assertIn("ST-16474-2026-INIT", evidence["rule_url"])
        self.assertFalse(qc.order_valid("2027-01-31", "2027-02-01"))
        self.assertTrue(qc.order_valid("2027-02-01", "2027-02-01"))
        self.assertEqual(qc.schema("working_day")["required"], ["day", "n"])
        self.assertEqual(qc.schema("order_valid")["required"], ["placed_on", "fill_on"])

    def test_lag_moves_the_final_decision_and_excludes_late_fills(self) -> None:
        # A held-back order (R-26): Monday 29th's order paid two days later would cross Tuesday's
        # new quote, so it waits for Tuesday and clears 1 April, after the check. Monday 22nd's,
        # held to Tuesday 23rd, is the last that clears.
        days = ["2027-03-22", "2027-03-23", "2027-03-29", "2027-03-30"]
        expected = [True, True, False, False]
        self.assertEqual(qc.last_week(days, fill_lag=2), expected)
        book = qc.prepare()
        self.assertEqual(book.last_week(days, fill_lag=2), expected)
        self.assertEqual([qc.last_week_of_quarter(d, fill_lag=2) for d in days], expected)
        self.assertTrue(qc.last_week(days[0], fill_lag=2, holidays=["2027-03-31"]))
        self.assertEqual(qc.last_week(days[0], fill_lag=[0, 2]), [False, True])
        self.assertEqual(qc.serialize(book.last_week(days[1], fill_lag=2, explain=True))["fill_lag"], 2)
        with self.assertRaises(qc.InvalidInput):
            qc.order_valid(days[1], days[0])
        self.assertEqual(qc.working_day(days[0], -1), date(2027, 3, 19))
        for lag in [-1, 2**32, True]:
            if lag != -1:
                with self.assertRaises(qc.InvalidInput):
                    qc.working_day(days[0], lag)
            with self.assertRaises(qc.InvalidInput):
                qc.last_week(days[0], fill_lag=lag)

    def test_lag_arrays(self) -> None:
        try:
            import numpy as np
        except ImportError:
            self.skipTest("requires NumPy")
        days = np.array(["2027-03-23", "2027-03-30"], dtype="datetime64[D]")
        self.assertEqual(qc.last_week_array(days, fill_lag=2).tolist(), [True, False])
        self.assertEqual(qc.prepare().last_week_array(days, fill_lag=2).tolist(), [True, False])


def first_valid_order(decided: date, lag: int, quarter_end: date) -> tuple[date, date] | None:
    """The placement and fill of a decision's order, from the reference (fixing.md, R-26): the
    decision day or the first later working day whose fill, lag working days on, is still in
    its sale window (C(2026) 8367 Art. 13(1)). Built from order_valid and working_day only."""
    placed = decided
    while placed <= quarter_end:
        if placed == decided or qc.working_day(placed - timedelta(days=1), 1) == placed:
            fill = qc.working_day(placed, lag)
            assert isinstance(fill, date)
            if qc.order_valid(placed, fill):
                return placed, fill
        placed += timedelta(days=1)
    return None


def quarter_end_of(d: date) -> date:
    month = 3 * ((d.month - 1) // 3) + 3
    return (date(d.year + month // 12, month % 12 + 1, 1)) - timedelta(days=1)


class HeldBackOrders(unittest.TestCase):
    """R-26: last_week with a lag places each order on its first valid day."""

    def test_last_week_matches_orders_built_from_order_valid(self) -> None:
        def buys(d: date, lag: int) -> bool:
            order = first_valid_order(d, lag, quarter_end_of(d))
            return order is not None and order[1] <= quarter_end_of(d)

        start = date(2027, 2, 1)  # sales open
        days = [start + timedelta(days=i) for i in range(334)]
        for lag in (1, 2, 3):
            got = qc.last_week(days, fill_lag=lag)
            for d, last in zip(days, got):
                end = quarter_end_of(d)
                later = [d + timedelta(weeks=k) for k in range(1, 14) if d + timedelta(weeks=k) <= end]
                want = buys(d, lag) and not any(buys(e, lag) for e in later)
                self.assertEqual(last, want, f"{d} fill_lag={lag}")

    def test_the_reported_case(self) -> None:
        monday = date(2027, 3, 29)
        self.assertFalse(qc.last_week(monday, fill_lag=2))
        self.assertEqual(first_valid_order(monday, 2, date(2027, 3, 31)), (date(2027, 3, 30), date(2027, 4, 1)))
        self.assertTrue(qc.last_week(monday - timedelta(weeks=1), fill_lag=2))
        explained = qc.last_week(monday, fill_lag=2, explain=True)
        assert isinstance(explained, dict)
        self.assertEqual(explained["readings"], "R-18, R-19, R-26")
