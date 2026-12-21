"""Adversarial and local-file tests. No third-party tables or private rows required."""

import tempfile
import unittest
from datetime import date
from pathlib import Path
from unittest.mock import patch

import audit
import quant_cbam as qc


class AuditTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name) / "test.csv"

    def test_boundary_cases_and_mixed_years(self):
        self.assertEqual(audit.calendar(range(2026, 2030)), 352)
        books = list(audit.synthetic())
        self.assertEqual(len(books), 100)
        totals = list(zip(*(audit.verify(book) for book in books)))
        self.assertEqual([sum(column) for column in totals], [80400, 1168])

    def test_different_declarants_and_out_of_order_updates(self):
        self.path.write_text(
            "declarant,update,date,known_on,mass_kg,certificates,kind\n"
            "a,10,2028-03-31,2028-04-02,1,2,actual\n"
            "b,0,2028-03-31,,1,100,actual\n"
            "a,2,2028-02-29,,50000,5,actual\n"
            "a,10,2028-04-04,2028-03-01,50001,7,forecast\n"
        )
        first, second = audit.local_books(self.path)
        self.assertEqual(first[0][0][0].mass_kg, 50_000)
        self.assertEqual(audit.verify(first), (50, 5))
        self.assertEqual(audit.verify(second), (25, 5))
        actual = first[0][0] + first[1][0]
        plans = first[1][1]
        # Strict crossing becomes known on 2 April. Forecast stops on 4 April.
        days = [date(2028, 4, d) for d in range(1, 5)]
        self.assertEqual([audit.literal(actual, plans, d)[0] for d in days], [0, 7, 7, 4])
        self.assertEqual(qc.holding(actual, days, forecast=plans), [0, 7, 7, 4])
        # A revised forecast or withdrawal must start from the corrected book.
        revised = [qc.Import("2028-04-04", 50001, 2, known_on="2028-03-01")]
        self.assertEqual(qc.holding(actual, days, forecast=revised), [0, 5, 5, 4])
        self.assertEqual(qc.holding(actual, days), [0, 4, 4, 4])

    def test_old_csv_header_gives_a_migration_hint(self):
        self.path.write_text("date,mass_kg,holding_base\n2027-01-01,50001,7\n")
        with self.assertRaisesRegex(audit.InvalidFile, "holding_base is now called certificates"):
            audit.local_books(self.path)

    def test_bad_data_rejected_without_echoing_identifiers(self):
        for row in ("forecast", "typo", "actual,extra"):
            self.path.write_text(f"date,mass_kg,certificates,declarant,kind\n2027-01-01,1,2,PRIVATE,{row}\n")
            with self.assertRaises(ValueError) as fail:
                audit.local_books(self.path)
            self.assertNotIn("PRIVATE", str(fail.exception))

    def test_mismatch_stops_audit(self):
        with (
            patch.object(qc, "holding", side_effect=lambda *_a, **_k: iter([[0]])),
            self.assertRaisesRegex(AssertionError, "Holding differs"),
        ):
            audit.verify(next(audit.synthetic()))

    def test_weighted_price_rounds_half_cent_up_and_excludes_cancelled(self):
        self.path.write_text(
            "date,auction,status,clearing_price,volume\n"
            "2025-04-01,EU,successful,10.00,3\n"
            "2025-04-02,DE,successful,10.02,1\n"
            "2025-04-03,PL,cancelled,,100\n"
        )
        self.assertEqual(audit.weekly([self.path]), (3, 1, 0, 0))

    def test_cancellation_gap_and_recovery_on_original_dates(self):
        self.path.write_text(
            "date,auction,status,clearing_price,volume\n"
            "2013-01-28,EU,successful,12.00,10\n"
            "2013-01-07,EU,successful,11.00,10\n"
            "2013-01-15,EU,cancelled,,10\n"
        )
        self.assertEqual(audit.weekly([self.path]), (3, 2, 1, 1))
        with self.assertRaisesRegex(audit.InvalidFile, "distinct label"):
            audit.weekly([self.path, self.path])

    def test_calendar_error_is_caught_even_with_the_right_price(self):
        self.path.write_text("date,auction,status,clearing_price,volume\n2019-12-30,DE,successful,11.00,1\n")
        book = qc.prepare(auctions=[qc.Auction("2019-12-30", "11", 1)], as_if=True)
        original = book.price

        def wrong_end(days, **kwargs):
            results = original(days, **kwargs)
            results[-1]["on_sale_until"] = results[0]["on_sale_from"]
            return results

        with patch.object(qc, "prepare") as prepare:
            prepare.return_value.price.side_effect = wrong_end
            with self.assertRaisesRegex(AssertionError, "on_sale_until"):
                audit.weekly([self.path])
