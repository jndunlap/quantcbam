"""Keyed books (prepare with by= and key=): every table form, ID types and refusal."""

from __future__ import annotations

import importlib
import unittest
from typing import Any

import quant_cbam as qc

DAY = "2027-04-01"


def row(account: Any, record: str = "base", qty: int = 40, day: str = "2027-01-02", known: Any = "") -> dict[str, Any]:
    return dict(account_id=account, record_id=record, date=day, mass_kg=60_000, certificates=qty, known_on=known or day)


def keyed(rows: Any = (), **tables: Any) -> Any:
    return qc.prepare(rows, by="account_id", key="record_id", **tables)


class TableForms(unittest.TestCase):
    """The same rows as dicts, a mapping of columns, and pandas, Polars and Arrow tables."""

    rows = [row("a", qty=40), row("b", "other", qty=10)]
    expected = [20, 5]

    def check(self, table: Any) -> None:
        book = keyed().append(table)
        self.assertEqual(book.holding(DAY, account_id=["a", "b"]), self.expected)
        self.assertEqual(book.accounts, ("a", "b"))

    def test_rows_and_columns(self) -> None:
        self.check(self.rows)
        self.check({key: [r[key] for r in self.rows] for key in self.rows[0]})

    def test_data_frames(self) -> None:
        for library, build in (
            ("pandas", lambda m: m.DataFrame(self.rows)),
            ("polars", lambda m: m.DataFrame(self.rows)),
            ("pyarrow", lambda m: m.Table.from_pylist(self.rows)),
        ):
            with self.subTest(library):
                try:
                    module = importlib.import_module(library)
                except ImportError:
                    self.skipTest(f"requires {library}")
                self.check(build(module))


class Identities(unittest.TestCase):
    def test_an_integer_like_id_is_an_integer(self) -> None:
        class Seven:  # stands in for numpy.int64: an integer by __index__ only
            def __index__(self) -> int:
                return 7

        book = keyed([row(Seven())])
        self.assertEqual(book.accounts, (7,))
        self.assertEqual(book.for_account(Seven()).holding(DAY), 20)
        self.assertEqual(book.holding(DAY, account_id=7), 20)

    def test_ids_must_be_text_or_integers(self) -> None:
        for bad in ("", "  ", True, 1.5, None):
            with self.subTest(bad=bad), self.assertRaisesRegex(qc.InvalidInput, "nonempty string or an integer"):
                keyed([row(bad)])
        with self.assertRaisesRegex(qc.InvalidInput, "record_id requires"):
            keyed([dict(row("a"), record_id=None)])

    def test_an_unknown_account(self) -> None:
        book = keyed([row("a")])
        with self.assertRaisesRegex(qc.InvalidInput, "Unknown account_id 'z'") as error:
            book.for_account("z")
        self.assertEqual(error.exception.detail["reason"], "unknown_account")

    def test_keyed_rows_need_names(self) -> None:
        with self.assertRaisesRegex(qc.InvalidInput, "named columns"):
            keyed([qc.Import("2027-01-02", 60_000, 40)])
        with self.assertRaisesRegex(qc.InvalidInput, "separate nonempty"):
            qc.prepare([], by=" ")


class Records(unittest.TestCase):
    def test_a_missing_known_on_is_refused(self) -> None:
        with self.assertRaisesRegex(qc.InvalidInput, "known_on is missing"):
            keyed([dict(row("a"), known_on=None)])
        with self.assertRaisesRegex(qc.InvalidInput, "known_on is missing"):
            keyed([row("a")], forecast=[dict(row("a", "plan", day="2027-05-01"), known_on=None)])

    def test_years_have_four_digits(self) -> None:
        for event in (
            dict(action="buy", date="2027-02-01", lot=1, vintage=10_000, quantity=1),
            dict(action="surrender", date="2027-09-30", lot=1, vintage=2026, quantity=1, import_year=10_000),
        ):
            with self.subTest(event["action"]), self.assertRaisesRegex(qc.InvalidInput, "four-digit years"):
                qc.prepare(events=[event])
        book = qc.prepare(events=[])
        with self.assertRaisesRegex(qc.InvalidInput, "four-digit years"):
            book.account(DAY, import_year=2027, vintage=10_000)


class Options(unittest.TestCase):
    book = keyed([row("a"), row("b", "other", qty=10)])

    def test_strict_and_explain_are_booleans(self) -> None:
        for call in (
            lambda: self.book.holding(DAY, account_id="a", strict=1),
            lambda: self.book.holding(DAY, account_id="a", explain="yes"),
            lambda: self.book.holding(DAY, account_id="a", balance=3, strict=1),
            lambda: self.book.surrender(2027, account_id="a", strict=None),
        ):
            with self.assertRaisesRegex(qc.InvalidInput, "strict and explain must be True or False"):
                call()

    def test_a_balance_gives_the_shortfall(self) -> None:
        one = self.book.holding(DAY, account_id="a", balance=15)
        self.assertEqual((one["account_id"], one["quantity"], one["balance"], one["shortfall"]), ("a", 20, 15, 5))
        many = self.book.holding(DAY, account_id=["a", "b", "z"], balance=[25, 1, 0])
        self.assertEqual([r["shortfall"] for r in many[:2]], [0, 4])
        self.assertIsInstance(many[2], qc.Refused)
        self.assertEqual(many[2].error.detail["account_id"], "z")

    def test_an_array_needs_a_column(self) -> None:
        self.assertEqual(self.book.holding_array([DAY, DAY], account_id=["a", "b"]).tolist(), [20, 5])
        with self.assertRaisesRegex(qc.InvalidInput, "column of dates or account IDs"):
            self.book.holding_array(DAY, account_id="a")


if __name__ == "__main__":
    unittest.main()
