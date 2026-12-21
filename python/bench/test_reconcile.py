"""Private totals and independent release controls. All rows below are invented."""

import io
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

import reconcile

IMPORTS = """declarant,record_id,date,known_on,mass_kg,certificates
PRIVATE-A,x,2027-01-03,2027-01-04,50001,11
PRIVATE-A,x,2027-01-03,2027-04-02,50001,19
PRIVATE-A,y,2027-02-02,2027-04-02,100,99
PRIVATE-B,x,2027-01-03,2027-01-04,50000,20
PRIVATE-A,z,2026-04-01,2026-04-02,60000,25
"""
CONTROLS = """declarant,year,as_of,holding,estimated_due,purchased,repurchased,remaining_cap
PRIVATE-A,2027,2027-04-01,6,11,5,2,3
PRIVATE-B,2027,2027-04-01,0,0,0,0,0
PRIVATE-A,2026,2027-04-01,,25,,,
"""
SALES = """date,auction,status,clearing_price,volume
2027-01-04,EU,successful,80.1,1
2027-01-05,DE,successful,80.11,1
2027-01-11,EU,cancelled,,99
"""
RELEASES = """period,published_on,price_eur,auctions,volume
2027-W01,2027-01-11,80.11,2,2
2027-W02,2027-01-18,80.11,0,0
"""


class Controls(unittest.TestCase):
    def check(self, data, expected, code, *, prices=False):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rows.csv"
            control = path.with_name("expected.csv")
            path.write_text(data)
            control.write_text(expected)
            args = ["portfolio", "--imports", str(path)]
            if prices:
                args = ["prices", "--auctions", str(path), "--first", "2027-W01", "--last", "2027-W02"]
            output = io.StringIO()
            with redirect_stdout(output), redirect_stderr(output):
                actual = reconcile.main([*args, "--controls", str(control), "--as-of", "2027-04-01"])
            self.assertEqual(actual, code, output.getvalue())
            for private in ("PRIVATE", "50001", "80.11", str(path)):
                self.assertNotIn(private, output.getvalue())
            return output.getvalue()

    def test_late_report_and_revision_are_invisible(self):
        self.check(IMPORTS, CONTROLS, 0)
        self.check(IMPORTS, CONTROLS.replace("6,11,5,2,3", "59,118,5,2,3"), 1)

    def test_totals_cannot_cancel_across_clients(self):
        controls = CONTROLS.replace("6,11", "5,11").replace("0,0,0,0,0", "1,0,0,0,0")
        self.assertIn("2 differences", self.check(IMPORTS, controls, 1))

    def test_require_complete_unique_covered_keys(self):
        for bad in (
            CONTROLS.split("PRIVATE-B", maxsplit=1)[0],
            CONTROLS + CONTROLS.splitlines()[1],
            CONTROLS.replace("PRIVATE-B", "PRIVATE-C"),
            CONTROLS.replace("04-01", "04-02"),
            CONTROLS.replace(",,25", ",0,25"),
            CONTROLS.replace("5,2,3", "5,6,0"),
        ):
            self.check(IMPORTS, bad, 2)
        self.check(IMPORTS.replace("50001", "PRIVATE"), CONTROLS, 2)
        self.check(IMPORTS.replace("2027-04-02", "2027-01-04"), CONTROLS, 2)

    def test_price_is_computed_without_publication_override(self):
        self.check(SALES, RELEASES, 0, prices=True)
        self.assertIn("line 2 price_eur", self.check(SALES, RELEASES.replace("80.11", "80.10", 1), 1, prices=True))
        self.assertIn("volume", self.check(SALES, RELEASES.replace(",2,2", ",2,3"), 1, prices=True))

    def test_truncated_auction_does_not_leak_the_raw_row(self):
        self.check(SALES + "PRIVATE\n", RELEASES, 2, prices=True)

    def test_incomplete_and_early_controls_fail(self):
        for bad in (
            RELEASES.split("2027-W02", maxsplit=1)[0],
            RELEASES.replace("W02", "W01"),
            RELEASES.replace("01-11", "01-10"),
            RELEASES.replace("01-18", "04-02"),
            RELEASES.replace("80.11", "80.111"),
            RELEASES.replace("W01", "W00"),
        ):
            self.check(SALES, bad, 2, prices=True)

    def test_first_week_does_not_double_count_december(self):
        self.assertEqual(str(reconcile.period("2026-W53")[0]), "2027-01-01")
