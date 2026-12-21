"""The observed fixing is separate from the price in force on a payment day."""

from __future__ import annotations

import ctypes
import unittest
from datetime import date
from decimal import Decimal, InvalidOperation, Rounded, localcontext

import quant_cbam as qc
from quant_cbam import Auction, Published, _native

APRIL = [Auction("2027-04-06", "80", 1000), Auction("2027-04-08", "84", 3000)]
JAN = [Auction("2027-01-04", "90", 1), Auction("2027-01-05", "90.01", 1), Auction("2027-01-11", "80", 200)]
WEEK = "2027-W14"


class ObservedFixings(unittest.TestCase):
    def test_cutoff_and_payment_lag(self) -> None:
        with self.assertRaises(qc.MissingFixing):
            qc.fixing(APRIL, WEEK, as_of="2027-04-07")
        with self.assertRaises(qc.MissingFixing):
            qc.fixing(APRIL, WEEK, as_of="2027-04-05", partial=True)
        running = qc.fixing(iter(APRIL), "2027-04-07", as_of="2027-04-07", partial=True)
        self.assertEqual(running, qc.Fixing(WEEK, Decimal("80"), "partial", False, None, 8000, None))
        closed = qc.fixing(APRIL, WEEK, as_of="2027-04-11", partial=True)
        self.assertEqual(closed, qc.Fixing(WEEK, Decimal("83"), "computed", True, None, 8300, None))
        self.assertIsNone(closed.difference_cents)
        self.assertEqual(qc.price_in_force(APRIL, "2027-04-13").value, closed.value)

    def test_prices_are_independent_of_decimal_context(self) -> None:
        day = "2027-04-14"
        expected = Decimal("83.05")
        rows = [Auction("2027-04-06", expected, 1000)]
        book = qc.prepare(auctions=rows)
        for trap in (True, False):
            with self.subTest(trap=trap), localcontext() as ctx:
                ctx.prec = 3
                ctx.traps[InvalidOperation] = trap
                ctx.traps[Rounded] = trap
                ctx.clear_flags()
                self.assertEqual(qc.price(rows, day), expected)
                self.assertEqual(qc.price_in_force(rows, day).value, expected)
                self.assertEqual(book.price([day]), [expected])
                self.assertEqual(qc.fixing(rows, WEEK, as_of=day).value, expected)
                self.assertEqual(Auction("2027-04-06", "83.0500", 1000).clearing_price, expected)
                self.assertEqual(Published(WEEK, expected, day).price, expected)
                with self.assertRaises(qc.InvalidInput):
                    Auction("2027-04-06", "83.051", 1000)
                self.assertFalse(any(ctx.flags.values()))

    def test_periods_and_precision(self) -> None:
        # 90.005 rounds up to 90.01 for W01. W02 and subsequent carries each have weight one.
        with localcontext() as ctx:
            ctx.prec = 2
            release = Published(WEEK, "83.05", "2027-04-12")
            observed = qc.fixing(APRIL, WEEK, as_of=release.published_on, published=[release])
            self.assertEqual(observed.value, Decimal("83.05"))
            for label, price in (
                ("2027-01", "82.5025"),
                ("2027Q1", "80.77"),
                ("2027H1", "80.385"),
                ("2027", "80.1925"),
            ):
                value = qc.fixing(JAN, label, as_of="2028-01-02")
                self.assertEqual(value.value, Decimal(price))
                self.assertIsNone(value.computed_cents)
            raw = qc.fixing(JAN, "2027-01", as_of="2027-01-31", index="AUCTION")
            self.assertEqual(raw.value, Decimal("80.0991"))
        # Monday 29 March belongs to Q1. The week closes on Sunday 4 April.
        with self.assertRaises(qc.MissingFixing):
            qc.fixing(JAN, "2027Q1", as_of="2027-03-31")
        with self.assertRaises(qc.MissingFixing):
            qc.fixing(JAN, "2027-01", partial=True, as_of="2027-01-09")
        strip = qc.fixing(JAN, "2027-01", partial=True, as_of="2027-01-12")
        self.assertEqual((strip.value, strip.complete, strip.status), (Decimal("90.01"), False, "partial"))

    def test_release_visibility_and_reconciliation(self) -> None:
        rows = [{"date": "2026-01-06", "clearing_price": "88", "volume": 100}]
        release = Published("2026Q1", Decimal("88.05"), date(2026, 4, 7))
        before = qc.fixing(rows, "2026Q1", as_of="2026-04-06", published=[release])
        self.assertEqual(before.value, Decimal("88.00"))
        self.assertIsNone(before.published_cents)
        after = qc.fixing(rows, "2026-01-06", as_of="2026-04-07", published=iter([release]))
        self.assertEqual(after, qc.Fixing("2026Q1", Decimal("88.05"), "published", True, None, 8800, 8805))
        self.assertEqual(after.difference_cents, 5)
        only = qc.fixing([], "2026Q1", as_of=release.published_on, published=[release])
        self.assertIsNone(only.computed_cents)
        self.assertIsNone(only.difference_cents)
        self.assertEqual(only.value, after.value)

    def test_carry_keeps_the_source_release(self) -> None:
        cancelled = Auction("2027-04-13", None, 1, cancelled=True)
        carry = qc.fixing(
            [*APRIL, cancelled], "2027-W15", as_of="2027-04-18", published=[Published(WEEK, "82.95", "2027-04-12")]
        )
        self.assertEqual((carry.carried_from, carry.status, carry.difference_cents), (WEEK, "carried", -5))
        self.assertEqual(carry.value, Decimal("82.95"))
        old = qc.fixing([Auction("2026-12-29", "70", 1)], "2027-W01", as_of="2027-01-10")
        self.assertEqual((old.status, old.carried_from), ("reconstructed", "2026-W53"))

    def test_missing_rows(self) -> None:
        with self.assertRaises(qc.MissingAuction) as caught:
            qc.fixing([Auction("2027-04-06", None, 10)], WEEK, as_of="2027-04-07", partial=True)
        self.assertEqual(caught.exception.detail["column"], "clearing_price")
        with self.assertRaises(qc.MissingAuction):
            qc.fixing([*APRIL, Auction("2027-04-20", "90", 1)], WEEK, as_of="2027-04-21")

    def test_invalid_releases_and_requests(self) -> None:
        release = Published(WEEK, "83.05", "2027-04-12")
        for bad in ["", "0", "-1", "1.001", "NaN", "1000000000000"]:
            with self.assertRaises(qc.InvalidInput):
                Published(WEEK, bad, "2027-04-12")
        with self.assertRaises(qc.InvalidInput):
            Published(WEEK, "83", "2027-04-31")
        for rows in (
            [release, release],
            [Published("2027-04", "80", "2027-05-01")],
            [Published(WEEK, "80", "2027-04-11")],
        ):
            with self.assertRaises(qc.InvalidInput) as caught:
                qc.fixing(APRIL, WEEK, as_of="2027-04-11", published=rows)
            self.assertEqual(caught.exception.detail["table"], "published")
            self.assertEqual(caught.exception.detail["row"], len(rows) - 1)
        for label in ["", "2027-W54", "2027-W14\x00", "á", "x" * 16]:
            with self.assertRaises(qc.InvalidInput):
                qc.fixing(APRIL, label, as_of="2027-04-12")
        with self.assertRaises(qc.InvalidInput):
            qc.fixing(APRIL, WEEK, as_of="2027-04-12", published=[release], index="AUCTION")
        for extra in (dict(partial=1), dict(index="bad"), dict(published=[{}])):
            with self.assertRaises(qc.InvalidInput):
                qc.fixing(APRIL, WEEK, as_of="2027-04-12", **extra)

    def test_native_layout(self) -> None:
        for cls, field, size, offset in [
            (_native.Published, "price_micros", 32, 24),
            (_native.FixingRequest, "partial", 32, 24),
            (_native.FixingResult, "carried_from", 64, 48),
        ]:
            self.assertEqual(ctypes.sizeof(cls), size)
            self.assertEqual(getattr(cls, field).offset, offset)
