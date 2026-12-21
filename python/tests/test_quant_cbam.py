"""The six functions, their inputs and refusals, and the examples."""

from __future__ import annotations

import contextlib
import ctypes
import datetime
import doctest
import io
import os
import random
import re
import runpy
import unittest
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal
from pathlib import Path
from typing import Any
from unittest import mock

import quant_cbam as qc
from quant_cbam import (
    Auction,
    HoldingSplit,
    Import,
    InvalidInput,
    MissingFixing,
    Obligation,
    SurrenderDue,
    _native,
    holding_split,
    last_week_of_quarter,
    price_in_force,
    repurchase_cap,
    required_holding,
    split_lots,
    surrender_due,
)

EXAMPLE = Path(__file__).resolve().parents[1] / "examples" / "lag_strategy.py"
RUST_SRC = Path(__file__).resolve().parents[2] / "engine" / "crates" / "euets-c" / "src"


def load_tests(loader: unittest.TestLoader, tests: unittest.TestSuite, pattern: Any) -> unittest.TestSuite:
    tests.addTests(doctest.DocTestSuite(qc))
    readme = Path(__file__).resolve().parents[1] / "README.md"
    if readme.is_file():  # the README's examples are tests too
        tests.addTests(doctest.DocFileSuite(str(readme), module_relative=False, optionflags=doctest.ELLIPSIS))
    return tests


class PriceInForce(unittest.TestCase):
    auctions = [Auction("2027-01-12", "80.00", 1000), Auction("2027-01-19", Decimal("83.00"), 1000)]

    def test_historical_weekly_replay(self) -> None:
        # 10 x 1 and 12 x 3 give EUR 11.50. Monday 14 publishes,
        # Tuesday 15 starts sales. Later auctions cannot supply this price.
        rows = [qc.Auction("2013-01-08", "10", 1), qc.Auction("2013-01-10", "12", 3)]
        day = "2013-01-15"
        for f in (qc.price, qc.price_in_force):
            with self.assertRaises(qc.MissingFixing) as live:
                f(rows, day)
            self.assertEqual(live.exception.detail["reason"], "before_weekly_pricing")
            with self.assertRaises(qc.MissingFixing) as early:
                f(rows, "2013-01-14", as_if=True)
            self.assertEqual(early.exception.detail["reason"], "auctions_missing")
            with self.assertRaises(qc.InvalidInput):
                invalid: Any = 1
                f(rows, day, as_if=invalid)
        self.assertEqual(qc.schema("price")["properties"]["as_if"]["type"], "boolean")
        p = qc.price_in_force(rows, day, as_if=True)
        self.assertEqual((p.mode, p.value, p.week), ("as_if", Decimal("11.50"), "2013-W02"))
        self.assertEqual(p.on_sale_from, datetime.date(2013, 1, 15))
        self.assertEqual(p.next_change, datetime.date(2013, 1, 22))
        dates = [day, "2013-01-21"]
        book = qc.prepare(auctions=rows, as_if=True).append()
        details = qc.price(rows, dates, as_if=True, explain=True)
        self.assertEqual(book.price(dates, explain=True), details)
        assert isinstance(details, list)
        self.assertEqual(len(details), 2)
        for detail in details:
            assert isinstance(detail, dict)
            self.assertEqual(detail["mode"], "as_if")
        result = book.price(["2013-01-14", day], explain=True)
        assert isinstance(result, list)
        self.assertIsInstance(result[0], qc.Refused)
        assert isinstance(result[1], dict)
        self.assertEqual(result[1]["mode"], "as_if")
        with self.assertRaises(qc.MissingFixing):
            book.price(["2013-01-14", day], strict=True)
        self.assertTrue(book.order_valid(*dates))
        self.assertFalse(qc.order_valid(*dates))
        decision = qc.order_valid(*dates, explain=True, as_if=True)
        assert isinstance(decision, dict)
        self.assertEqual(decision["mode"], "as_if")
        self.assertFalse(book.order_valid(day, "2013-01-22"))
        with self.assertRaises(qc.MissingAuction) as missing:
            book.price("2013-01-22")
        self.assertEqual(missing.exception.detail["week"], "2013-W03")
        with self.assertRaises(qc.MissingFixing) as gap:
            qc.price(rows, "2013-01-15", as_if=True, holidays=["2013-01-15"])
        self.assertEqual(gap.exception.detail["reason"], "holidays")
        carried = qc.price_in_force(rows, "2013-01-22", as_if=True, no_auction_weeks=[day])
        self.assertEqual((carried.source_week, carried.status), ("2013-W02", "carried"))
        december = [qc.Auction("2013-12-18", "9", 1)]
        self.assertEqual(qc.price(december, "2014-01-07", as_if=True), Decimal("9"))
        with self.assertRaises(qc.MissingAuction):
            qc.price(december, "2014-01-07", as_if=True, no_auction_weeks=[])

    def test_replay_array(self) -> None:
        try:
            import numpy
        except ImportError:
            self.skipTest("NumPy optional")
        rows = [qc.Auction("2013-01-08", "12.34", 1)]
        days = numpy.array(["2013-01-15", "2013-01-16"], dtype="datetime64[D]")
        self.assertEqual(qc.price_array(rows, days, as_if=True).tolist(), [1234, 1234])
        self.assertEqual(qc.price_array(rows, ["2013-01-14", "2013-01-15"], as_if=True).tolist(), [None, 1234])
        self.assertEqual(qc.prepare(auctions=rows, as_if=True).price_array(days).tolist(), [1234, 1234])

    def test_price_dates_across_sales_opening(self) -> None:
        # W02 expires before sales open. W03 has one payable day, 1 February.
        old = price_in_force(self.auctions, "2027-01-25")
        self.assertEqual(old.published_on, datetime.date(2027, 1, 18))
        self.assertEqual((old.on_sale_from, old.on_sale_until), (None, None))
        new = price_in_force(self.auctions, "2027-01-26")
        self.assertEqual(new.on_sale_from, datetime.date(2027, 2, 1))
        self.assertEqual(new.on_sale_until, new.on_sale_from)

    def test_carried_price_dates_use_the_pricing_week(self) -> None:
        # W10 is cancelled. W09 supplies the value. Publication shifts from
        # Monday 15th to Tuesday 16th. The following Monday is closed too.
        rows = [Auction("2027-03-02", "70", 100), Auction("2027-03-09", None, 100, cancelled=True)]
        holidays = ["2027-03-15", "2027-03-22"]
        days = ["2027-03-17", "2027-03-23"]
        p = price_in_force(rows, days[0], holidays=iter(holidays))
        self.assertEqual(p.source_week, "2027-W09")
        self.assertEqual(
            (p.published_on, p.on_sale_from, p.on_sale_until), tuple(datetime.date(2027, 3, i) for i in (16, 17, 23))
        )
        book = qc.prepare(auctions=rows, holidays=iter(holidays))
        answers = qc.price(rows, days, holidays=iter(holidays), explain=True)
        self.assertEqual(answers, book.price(days, explain=True))
        assert isinstance(answers, list)
        for a in answers:
            assert isinstance(a, dict)
            for key, value in qc.serialize(p).items():
                self.assertEqual(a[key], value)

    def test_last_weeks_auction_average(self) -> None:
        p = price_in_force(self.auctions, "2027-01-26")
        self.assertEqual(
            (p.value, p.week, p.week_start, p.status),
            (Decimal("83.00"), "2027-W03", datetime.date(2027, 1, 18), "computed"),
        )

    def test_on_a_monday_the_week_before_last(self) -> None:
        self.assertEqual(price_in_force(self.auctions, "2027-01-25").week, "2027-W02")
        self.assertEqual(price_in_force(self.auctions, "2027-01-31").week, "2027-W03")  # Sunday

    def test_a_monday_holiday_keeps_the_old_price_a_day_longer(self) -> None:
        p = price_in_force(self.auctions, datetime.date(2027, 1, 26), holidays=["2027-01-25"])
        self.assertEqual((p.value, p.week), (Decimal("80.00"), "2027-W02"))

    def test_volume_weighted(self) -> None:
        rows = [
            {"date": "2027-01-12", "clearing_price": "80.00", "volume": 1000, "auction": "EU"},
            {"date": "2027-01-12", "clearing_price": "84.00", "volume": 3000, "auction": "DE"},
        ]
        self.assertEqual(price_in_force(rows, "2027-01-19").value, Decimal("83.00"))

    def test_as_the_example_calls_it(self) -> None:
        # datetime.date dates, Decimal prices, any iterable, weekly decisions over a rising market.
        weekdays = [datetime.date(2027, 3, 29) + datetime.timedelta(days=n) for n in range(28) if n % 7 < 5]
        history = [Auction(d, Decimal(70 + i // 5), 1000) for i, d in enumerate(weekdays)]  # +1 EUR a week
        for week in range(1, 4):
            day = datetime.date(2027, 4, 7) + datetime.timedelta(weeks=week - 1)
            whole = price_in_force(history, day)
            upto = (Auction(d, a.clearing_price, a.volume) for d, a in zip(weekdays, history) if d <= day)
            self.assertEqual(whole, price_in_force(upto, day))
            self.assertEqual((whole.value, whole.status), (Decimal(f"{69 + week}.00"), "computed"))
        self.assertEqual(price_in_force(history, datetime.datetime(2027, 4, 7, 9, 30)).value, Decimal("70.00"))

    def test_no_look_ahead(self) -> None:
        later = [*self.auctions, Auction("2027-01-26", "99.00", 1000)]
        self.assertEqual(price_in_force(later, "2027-01-26").value, Decimal("83.00"))

    def test_an_auction_not_held_yet_is_ignored(self) -> None:
        for day in ("2027-01-26", "2027-01-27"):  # today's auction has not cleared, or is still to come
            rows = [*self.auctions, Auction(day, None, 1000)]
            self.assertEqual(price_in_force(rows, "2027-01-26").value, Decimal("83.00"))

    def test_a_week_without_auctions_carries_the_last(self) -> None:
        december = [Auction("2027-12-16", "90.00", 1000)]
        p = price_in_force(december, "2028-01-05")  # priced week 2027-W52 had no auction, nor had W51
        self.assertEqual(
            (p.value, p.week, p.week_start, p.status),
            (Decimal("90.00"), "2027-W52", datetime.date(2027, 12, 27), "carried"),
        )

    def test_before_the_first_weekly_sale_no_auction_can_help(self) -> None:
        with self.assertRaisesRegex(MissingFixing, "goes on sale on 2027-01-05. No auction can give"):
            price_in_force([Auction("2026-12-29", "80.00", 1000)], "2027-01-04")

    def test_missing_values_from_a_table_are_named(self) -> None:
        for missing in (None, float("nan")):  # pandas' NaT, like NaN, is not equal to itself
            with self.assertRaisesRegex(InvalidInput, "is missing"):
                Auction(missing, "80.00", 1000)  # type: ignore[arg-type]
        blank = Auction("2027-01-12", float("nan"), 1000, cancelled=numpy_true())  # type: ignore[arg-type]
        self.assertEqual((blank.clearing_price, blank.cancelled), (None, True), "a blank price cell is no price")

        class NA:  # stands in for pandas.NA: it cannot say whether it equals itself
            def __ne__(self, other: object) -> bool:
                raise TypeError("boolean value of NA is ambiguous")

        self.assertIsNone(Auction("2027-01-12", NA(), 1000).clearing_price)  # type: ignore[arg-type]

    def test_a_datetime64_is_a_date(self) -> None:
        class datetime64:  # stands in for numpy.datetime64, by its name and astype
            def astype(self, unit: str) -> Any:
                assert unit == "datetime64[D]"
                return mock.Mock(item=lambda: datetime.date(2027, 3, 25))

        self.assertTrue(last_week_of_quarter(datetime64()))  # type: ignore[arg-type]

    def test_imports_may_be_dicts_as_from_pandas(self) -> None:
        rows = [{"date": "2027-02-01", "mass_kg": 60_000, "certificates": 101}]
        self.assertEqual(required_holding(rows, "2027-05-02"), 51)
        with self.assertRaisesRegex(InvalidInput, "imports row 0 lacks certificates"):
            required_holding([{"date": "2027-02-01", "mass_kg": 60_000}], "2027-05-02")
        with self.assertRaisesRegex(InvalidInput, "holding_base is now called certificates"):
            required_holding([{"date": "2027-02-01", "mass_kg": 60_000, "holding_base": 101}], "2027-05-02")
        with self.assertRaisesRegex(InvalidInput, "read_csv"):
            Auction("2027-01-12", 80.1, 1000)  # type: ignore[arg-type]

    def test_blank_cells_from_a_table_are_no_value(self) -> None:
        nan = float("nan")
        rows = [  # as pandas' to_dict("records") gives a CSV with blank cells
            {"date": "2027-01-05", "clearing_price": "80.00", "volume": 1000.0, "auction": nan, "cancelled": nan},
            {"date": "2027-01-06", "clearing_price": nan, "volume": 1000.0, "auction": "DE", "cancelled": True},
            {"date": "2027-01-12", "clearing_price": "90.00", "volume": 2000.0, "auction": "", "cancelled": None},
        ]
        self.assertEqual(price_in_force(rows, "2027-01-13").value, Decimal("80.00"))
        imports = [{"date": "2027-02-01", "mass_kg": 60_000.0, "certificates": 101.0}]
        self.assertEqual(required_holding(imports, "2027-05-02"), 51)
        with self.assertRaisesRegex(InvalidInput, "auctions row 0: volume"):
            price_in_force([{"date": "2027-01-05", "clearing_price": "80.00", "volume": 1000.5}], "2027-01-13")
        with self.assertRaisesRegex(InvalidInput, "to_dict"):
            price_in_force(["2027-01-05"], "2027-01-13")  # type: ignore[list-item]

    def test_rows_from_the_csv_module_are_read_as_text(self) -> None:
        import csv

        text = "date,clearing_price,volume,auction,cancelled\n2027-01-05,80.00,1000,,\n2027-01-06,,1000,DE,True\n"
        rows = list(csv.DictReader(io.StringIO(text + "2027-01-12,90.00,2000,EU,False\n2027-01-13,,1000,,\n")))
        self.assertEqual(price_in_force(rows, "2027-01-13").value, Decimal("80.00"))
        with self.assertRaisesRegex(InvalidInput, "auctions row 0: volume .allowances. is missing"):
            price_in_force([{"date": "2027-01-05", "clearing_price": "80.00", "volume": ""}], "2027-01-13")

    def test_whole_numbers_written_as_text_with_a_point(self) -> None:
        rows = [{"date": "2027-02-01", "mass_kg": "60000.0", "certificates": "101"}]
        self.assertEqual(required_holding(rows, "2027-05-02"), 51)
        with self.assertRaisesRegex(InvalidInput, "must be from 0"):
            required_holding([{"date": "2027-02-01", "mass_kg": "-5", "certificates": "1"}], "2027-05-02")

    def test_a_missing_week_is_named_in_detail(self) -> None:
        with self.assertRaises(qc.MissingAuction) as e:
            price_in_force([Auction("2027-03-02", "70.00", 1000)], "2027-03-23")
        self.assertEqual((e.exception.detail["week"], e.exception.detail["week_start"]), ("2027-W11", "2027-03-15"))

    def test_a_label_with_a_nul_is_refused(self) -> None:
        with self.assertRaisesRegex(InvalidInput, "without NUL"):
            Auction("2027-01-12", "80.00", 1000, auction="EU\0X")

    def test_eex_auction_names_are_labels(self) -> None:
        a, b = "Auction 4. Period CAP3 EU", "EU (TCAP)"
        week = [Auction("2027-01-12", "80.00", 1000, a), Auction("2027-01-12", "82.00", 3000, b)]
        self.assertEqual(price_in_force(week, "2027-01-19").value, Decimal("81.50"))
        self.assertEqual(qc._label_key(a), qc._label_key(a))
        self.assertNotEqual(qc._label_key(a), qc._label_key(b))
        self.assertEqual(len(qc._label_key(a)), 7)
        with self.assertRaises(InvalidInput) as e:
            price_in_force([*week, Auction("2027-01-12", "81.00", 1000, a)], "2027-01-19")
        self.assertIn(repr(a), str(e.exception))
        self.assertIn("labelled 'EU'", str(e.exception))
        self.assertNotIn('"~', str(e.exception))

    def test_an_unknown_input_error_code_is_an_input_error_as_in_cpp(self) -> None:
        with mock.patch.object(_native, "last_error", return_value=("new", {})), self.assertRaises(qc.InputError):
            qc._raise(7)
        with mock.patch.object(_native, "last_error", return_value=("new", {})), self.assertRaises(qc.EngineError):
            qc._raise(150)

    def test_an_unknown_price_status_is_an_engine_error(self) -> None:
        with self.assertRaisesRegex(qc.EngineError, "price status 9"):
            qc._status(9)

    def test_integers_from_numpy_or_pandas_are_whole_numbers(self) -> None:
        class Int64:  # stands in for numpy.int64: an integer by __index__, not an int
            def __init__(self, value: int) -> None:
                self.value = value

            def __index__(self) -> int:
                return self.value

        item = Import("2027-01-15", Int64(80_000), Int64(4_000))
        self.assertEqual((item.mass_kg, type(item.mass_kg)), (80_000, int))
        with self.assertRaisesRegex(InvalidInput, "whole number such as 1000, not float"):
            Import("2027-01-15", 80_000.0, 4_000)  # type: ignore[arg-type]

    def test_no_price_on_sale_says_which_auctions_to_pass(self) -> None:
        cases = {
            "empty": [],
            "only this week": [Auction("2027-04-05", "80.00", 1000)],
            "only the future": [Auction("2027-04-08", "80.00", 1000)],
        }
        for name, rows in cases.items():
            with self.assertRaises(MissingFixing, msg=name) as e:
                price_in_force(rows, "2027-04-07")
            self.assertIn("No CBAM certificate price is on sale on 2027-04-07", str(e.exception))
            self.assertIn("Pass the auctions from 2027-03-22 (a Monday) up to 2027-04-07.", str(e.exception))
        with self.assertRaises(MissingFixing) as e:
            price_in_force([Auction("2027-04-08", "80.00", 1000)], "2027-04-07")
        self.assertIn("1 auction(s) dated after 2027-04-07 were left out", str(e.exception))
        to_new_year = [Auction(f"2027-12-{d:02d}", "80.00", 1000) for d in (7, 14)]
        christmas = [f"2027-12-{d}" for d in range(24, 32)] + ["2028-01-01"]
        with self.assertRaises(MissingFixing) as e:
            price_in_force(to_new_year, "2028-01-03", holidays=christmas)
        self.assertIn("earlier auctions would not change that", str(e.exception))
        self.assertIn("wait for the next working day with a price", str(e.exception))
        self.assertNotIn("Pass the auctions", str(e.exception))
        self.assertEqual(e.exception.detail["reason"], "holidays")

    def test_short_data_is_never_a_day_to_wait(self) -> None:
        # Auctions from 2027-W12 only; with complete data, W11's price is on sale on 30 March.
        rows = [Auction("2027-03-23", "80.00", 1000), Auction("2027-03-30", "80.00", 1000)]
        with self.assertRaises(MissingFixing) as e:
            price_in_force(rows, "2027-03-30", holidays=["2027-03-26", "2027-03-29"])
        self.assertEqual(e.exception.detail["reason"], "auctions_missing")
        self.assertIn("the auctions given start in 2027-W12 (2027-03-23), too late", str(e.exception))
        self.assertIn("Pass the auctions from 2027-03-15 (a Monday)", str(e.exception))

    def test_a_past_auction_without_a_price_is_named(self) -> None:
        rows = [Auction("2027-01-26", None, 1000), *self.auctions, Auction("2027-01-21", None, 1000)]
        with self.assertRaises(qc.MissingAuction) as e:
            price_in_force(rows, "2027-01-26")
        self.assertEqual((e.exception.detail["row"], e.exception.detail["column"]), (3, "clearing_price"))
        self.assertTrue(str(e.exception).startswith("auctions row 3 (2027-01-21) has no clearing price"))

    def test_a_bad_auction_is_refused_when_made_naming_the_column(self) -> None:
        bad: list[tuple[tuple[Any, ...], dict[str, Any], str]] = [
            (("2027-01-12", "-1.00", 1000), {}, "clearing_price"),
            (("2027-01-12", "80.001", 1000), {}, "clearing_price"),
            (("2027-01-12", 80.0, 1000), {}, "clearing_price"),
            (("2027-01-12", "eighty", 1000), {}, "clearing_price"),
            (("2027-01-12", "NaN", 1000), {}, "clearing_price"),
            (("2027-01-12", "80.00", 1000), {"cancelled": True}, "clearing_price"),
            (("2027-01-12", None, 1000), {"cancelled": "yes"}, "cancelled"),
            (("2027-01-12", "80.00", 0), {}, "volume"),
            (("2027-01-12", "80.00", "1000"), {}, "volume"),
            (("2027-01-12", "80.00", 1000, ""), {}, "auction"),
            (("12/01/2027", "80.00", 1000), {}, "date"),
            (("0999-01-12", "80.00", 1000), {}, "date"),
        ]
        for args, kwargs, column in bad:
            with self.assertRaises(InvalidInput, msg=repr(args)) as e:
                Auction(*args, **kwargs)
            self.assertEqual(e.exception.detail["column"], column, args)
            self.assertEqual(e.exception.detail["kind"], "InvalidInput")

    def test_an_auction_keeps_a_date_and_a_decimal(self) -> None:
        a = Auction("2027-01-12", "80.00", 1000)
        self.assertEqual((a.date, a.clearing_price), (datetime.date(2027, 1, 12), Decimal("80.00")))
        self.assertLess(a.date, datetime.date(2027, 2, 1), "comparable with a date, as a backtest filter needs")

    def test_refusals_name_the_row(self) -> None:
        bad_rows: list[tuple[Any, str | None]] = [
            ({"date": "2027-01-12", "clearing_price": "-1.00", "volume": 1000}, "clearing_price"),
            ({"date": "2027-01-12", "clearing_price": "80.00"}, "volume"),
            ({"date": "2027-02-30", "clearing_price": "80.00", "volume": 1000}, "date"),
            (("2027-01-12", "80.00", 1000), None),
            (Auction("2027-01-12", "80.00", 1000), "date"),  # the same date and label as row 0
        ]
        for row, column in bad_rows:
            with self.assertRaises(InvalidInput, msg=repr(row)) as bad:
                price_in_force([self.auctions[0], row], "2027-01-19")
            detail = bad.exception.detail
            self.assertEqual((detail["table"], detail["row"], detail.get("column")), ("auctions", 1, column), row)
            self.assertTrue(str(bad.exception).startswith("auctions row 1"), str(bad.exception))
        with self.assertRaises(InvalidInput) as bad:
            price_in_force(self.auctions, "2027-01-26", holidays=["2027-01-25", "2027-02-30"])
        self.assertEqual(
            {k: bad.exception.detail[k] for k in ("table", "row", "column")},
            {"table": "holidays", "row": 1, "column": "date"},
        )
        self.assertNotIn("auction", str(bad.exception), "a bad holiday is not reported as an auction")

    def test_refusals_of_the_day_and_holidays(self) -> None:
        for day in ("2026-12-01", "2027-01-04"):  # before weekly pricing: a day to wait, like holidays
            with self.assertRaises(MissingFixing) as wait:
                price_in_force(self.auctions, day)
            self.assertEqual(wait.exception.detail["reason"], "before_weekly_pricing", day)
        self.assertIn("2026 certificates take a quarterly price", str(wait.exception))
        with self.assertRaises(InvalidInput):
            price_in_force(self.auctions, 20270126)  # type: ignore[arg-type]
        with self.assertRaises(InvalidInput) as e:
            price_in_force(self.auctions, "2027-01-26", holidays="2027-01-25")
        self.assertIn("a list of dates", str(e.exception))
        with self.assertRaises(InvalidInput) as late:
            price_in_force(self.auctions, "9999-01-04")
        self.assertTrue(str(late.exception).startswith("as_of 9999-01-04 is after 9998"), str(late.exception))
        self.assertEqual(late.exception.detail["message"], str(late.exception))


class RequiredHolding(unittest.TestCase):
    obligation = Obligation([Import("2027-02-01", 60_000, 101), Import("2027-05-01", 10_000, 20)])

    def held(self, imports: list[Import], *days: str) -> list[int]:
        return [required_holding(Obligation(imports), day) for day in days]

    def test_half_the_base_rounded_up_after_the_crossing_quarter(self) -> None:
        self.assertEqual(required_holding(self.obligation, "2027-03-15"), 0)
        self.assertEqual(required_holding(self.obligation, "2027-05-02"), 61)
        self.assertEqual(required_holding(self.obligation.imports, datetime.date(2027, 4, 1)), 61)
        self.assertEqual(required_holding(self.obligation, datetime.datetime(2027, 4, 1, 9)), 61)
        self.assertEqual(required_holding(self.obligation, "2028-01-10"), 0)
        self.assertEqual(required_holding(Obligation(), "2027-05-02"), 0)
        self.assertEqual(required_holding([], "2027-05-02"), 0)

    def test_a_datetime_with_a_timezone_is_refused(self) -> None:
        # 23:30 on 31 March in New York is 1 April in Brussels: Q1 (0) or Q2 (61) depends on
        # where the day is read, so the caller must choose it.
        new_york = datetime.timezone(datetime.timedelta(hours=-5))
        late = datetime.datetime(2027, 3, 31, 23, 30, tzinfo=new_york)
        with self.assertRaisesRegex(
            InvalidInput, r"as_of is a datetime with a timezone \(2027-03-31T23:30:00-05:00\)"
        ) as error:
            required_holding(self.obligation, late)
        self.assertIn("Europe/Brussels", str(error.exception))
        self.assertIsInstance(error.exception, qc.InputError)
        brussels = datetime.timezone(datetime.timedelta(hours=2))
        self.assertEqual(required_holding(self.obligation, late.astimezone(brussels).date()), 61)
        self.assertEqual(required_holding(self.obligation, late.replace(tzinfo=None)), 0, "naive: its own date")
        utc = datetime.datetime(2027, 4, 1, tzinfo=datetime.timezone.utc)
        with self.assertRaises(InvalidInput):
            required_holding(self.obligation, utc)  # even a zero offset
        with self.assertRaisesRegex(InvalidInput, "imports row 0: date is a datetime with a timezone"):
            required_holding([{"date": utc, "mass_kg": 60_000, "certificates": 101}], "2027-05-02")
        with self.assertRaises(InvalidInput):
            Import(utc, 60_000, 101)
        with self.assertRaises(InvalidInput):
            last_week_of_quarter("2027-03-25", holidays=[utc])

        class Floating(datetime.tzinfo):  # a tzinfo without an offset leaves the datetime naive
            def utcoffset(self, dt: datetime.datetime | None) -> None:
                return None

            def dst(self, dt: datetime.datetime | None) -> None:
                return None

            def tzname(self, dt: datetime.datetime | None) -> None:
                return None

        floating = datetime.datetime(2027, 4, 1, 9, tzinfo=Floating())
        self.assertEqual(required_holding(self.obligation, floating), 61)

    def test_the_examples_obligation(self) -> None:
        # Crossed in Q1 with January's 80 t, so Q1 has no check; May's 40 t is forecast all of Q2.
        example = Obligation([Import("2027-01-15", 80_000, 4_000), Import("2027-05-15", 40_000, 2_000)])
        days = ("2027-03-31", "2027-04-01", "2027-04-07", "2027-06-30", "2027-07-01", "2028-01-05")
        self.assertEqual([required_holding(example, d) for d in days], [0, 3_000, 3_000, 3_000, 3_000, 0])

    def test_rounding(self) -> None:
        for base, held in ((0, 0), (1, 1), (2, 1), (101, 51), (4_001, 2_001)):
            self.assertEqual(self.held([Import("2027-01-05", 60_000, base)], "2027-04-01"), [held], base)

    def test_quarter_boundaries(self) -> None:
        last_day_of_q1 = [Import("2027-03-31", 60_000, 100)]
        self.assertEqual(self.held(last_day_of_q1, "2027-03-31", "2027-04-01", "2027-06-30"), [0, 50, 50])
        first_day_of_q2 = [Import("2027-04-01", 60_000, 100)]
        self.assertEqual(self.held(first_day_of_q2, "2027-03-31", "2027-06-30", "2027-07-01"), [0, 0, 50])

    def test_the_rest_of_the_quarter_is_a_forecast_and_later_quarters_are_not(self) -> None:
        imports = [
            Import("2027-01-05", 60_000, 100),
            Import("2027-06-30", 1_000, 10),
            Import("2027-07-01", 1_000, 1_000),
        ]
        self.assertEqual(self.held(imports, "2027-04-01", "2027-07-01"), [55, 555])

    def test_the_threshold_is_more_than_50_000_kg(self) -> None:
        at = [Import("2027-01-05", 50_000, 400)]
        self.assertEqual(self.held(at, "2027-03-31", "2027-06-30", "2027-12-31"), [0, 0, 0])
        over = [*at, Import("2027-04-01", 1, 0)]
        self.assertEqual(self.held(over, "2027-06-30", "2027-07-01", "2027-12-31"), [0, 200, 200])
        in_pieces = [Import("2027-01-05", 30_000, 100), Import("2027-08-01", 30_000, 100)]
        self.assertEqual(self.held(in_pieces, "2027-06-30", "2027-09-30", "2027-10-01"), [0, 0, 100])

    def test_each_year_starts_afresh(self) -> None:
        q4_crossing = [Import("2027-11-01", 60_000, 100)]
        self.assertEqual(self.held(q4_crossing, "2027-12-31", "2028-01-01", "2028-04-01"), [0, 0, 0])
        last_year_counts_for_nothing = [Import("2026-12-31", 90_000, 400), Import("2027-02-01", 10_000, 40)]
        self.assertEqual(self.held(last_year_counts_for_nothing, "2027-05-01"), [0])
        self.assertEqual(self.held([Import("2026-01-05", 90_000, 400)], "2026-06-30", "2026-12-31"), [0, 0])

    def test_one_obligation_serves_every_weekly_call(self) -> None:
        once = Obligation(m for m in self.obligation.imports)
        self.assertEqual([required_holding(once, "2027-05-02") for _ in range(2)], [61, 61])
        self.assertIsInstance(once.imports, tuple)

    def test_a_bad_import_is_refused_when_made_naming_the_column(self) -> None:
        rows: list[tuple[Any, str]] = [
            (("2027-02-30", 1, 1), "date"),
            (("2027-02-01", -1, 1), "mass_kg"),
            (("2027-02-01", 1.5, 1), "mass_kg"),
            (("2027-02-01", 1, True), "certificates"),
            (("2027-02-01", 1, Decimal("2")), "certificates"),
        ]
        for args, column in rows:
            with self.assertRaises(InvalidInput) as bad:
                Import(*args)
            self.assertEqual(bad.exception.detail["column"], column, args)
            self.assertIn(column, str(bad.exception))
        self.assertEqual(Import("2027-02-01", 1, 1).date, datetime.date(2027, 2, 1))
        with self.assertRaises(InvalidInput) as bad:
            required_holding([Import("2027-01-05", 1, 1), ("2027-02-01", 1, 1)], "2027-05-02")  # type: ignore[list-item]
        self.assertEqual((bad.exception.detail["table"], bad.exception.detail["row"]), ("imports", 1))

    def test_refusals_of_the_obligation_and_the_day(self) -> None:
        for not_a_list in (Import("2027-02-01", 60_000, 101), "2027-02-01", 3):
            with self.assertRaises(InvalidInput):
                Obligation(not_a_list)  # type: ignore[arg-type]
            with self.assertRaises(InvalidInput):
                required_holding(not_a_list, "2027-05-02")  # type: ignore[arg-type]
        for day in ("02/05/2027", 20270502, None):
            with self.assertRaises(InvalidInput):
                required_holding(self.obligation, day)  # type: ignore[arg-type]
        with self.assertRaises(InvalidInput):
            required_holding([Import("2027-02-01", 2**62, 1)] * 4, "2027-05-02")


class TheAnnualObligation(unittest.TestCase):
    """surrender_due and repurchase_cap. The Rust behind them is checked against the account
    machine the TLA+ model checks (engine/crates/cbam-engine/tests/obligation.rs); these check the
    Python edge: types, refusals, and a model of D1, D2 and D4 written here from the reference."""

    def test_the_surrender_due_and_its_deadline(self) -> None:
        imports = [Import("2027-01-15", 30_000, 4), Import("2027-06-01", 30_000, 5), Import("2028-01-10", 70_000, 9)]
        self.assertEqual(
            surrender_due(imports, 2027),
            SurrenderDue(certificates=9, deadline=datetime.date(2028, 9, 30), liable=True, declared=False),
        )
        self.assertEqual(surrender_due(Obligation(imports), 2027, declared=12).certificates, 12)
        self.assertTrue(surrender_due(imports, 2027, declared=12).declared)
        self.assertEqual(surrender_due(imports, 2026), SurrenderDue(0, datetime.date(2027, 9, 30), False, False))
        exactly = [Import("2027-01-15", 50_000, 4)]  # exactly 50 tonnes is not liable
        self.assertEqual(surrender_due(exactly, 2027, declared=7).certificates, 0)
        self.assertEqual(surrender_due([], 2028).liable, False)

    def test_zero_declaration_is_different_from_no_declaration(self) -> None:
        rows = [Import("2027-01-01", 50_001, 11)]
        self.assertEqual(surrender_due(rows, 2027).certificates, 11)
        zero = surrender_due(rows, 2027, declared=0)
        self.assertEqual(zero, SurrenderDue(0, datetime.date(2028, 9, 30), True, True))
        split = holding_split(rows, 2027, quantity=10, bought="2027-09-01", declared=0)
        self.assertEqual((split.surrendered, split.refundable, split.at_risk), (0, 6, 4))

    def test_the_repurchase_cap(self) -> None:
        liable = [Import("2027-01-15", 60_000, 9)]
        self.assertEqual(repurchase_cap(liable, 2027, bought=10, as_of="2027-10-15"), 5)
        self.assertEqual(repurchase_cap(liable, 2027, bought=10, repurchased=2, as_of="2028-10-15"), 3)
        self.assertEqual(repurchase_cap(liable, 2027, bought=4, repurchased=2, as_of="2028-10-15"), 2)
        exempt = [Import("2027-01-15", 40_000, 9)]
        self.assertEqual(repurchase_cap(exempt, 2027, bought=6, as_of="2027-12-31"), 0)
        self.assertEqual(repurchase_cap(exempt, 2027, bought=6, repurchased=1, as_of="2028-01-01"), 5)

    def test_a_fourth_quarter_crosser_has_a_cap_of_zero(self) -> None:
        # account.md D4 (S5e): no quarter end of 2027 required a holding, so nothing was obliged
        # under Art. 22(2) and nothing may be sold back. Crossed on 30 September instead, the
        # December check applies and the cap is the year-end requirement.
        late = [Import("2027-02-01", 40_000, 6), Import("2027-11-02", 20_000, 4)]
        ends = ("2027-03-31", "2027-06-30", "2027-09-30", "2027-12-31")
        self.assertEqual([required_holding(late, d) for d in ends], [0, 0, 0, 0])
        self.assertEqual(repurchase_cap(late, 2027, bought=10, as_of="2028-10-15"), 0)
        earlier = [late[0], Import("2027-09-30", 20_000, 4)]
        self.assertEqual(required_holding(earlier, "2027-12-31"), 5)
        self.assertEqual(repurchase_cap(earlier, 2027, bought=10, as_of="2028-10-15"), 5)

    def test_bad_input_is_refused_by_name(self) -> None:
        imports = [Import("2027-01-15", 60_000, 9)]
        for call, words in (
            (lambda: surrender_due(imports, 2025), "year must be from 2026"),
            (lambda: surrender_due(imports, 2027.0), "whole year"),  # type: ignore[arg-type]
            (lambda: surrender_due(imports, True), "whole year"),
            (lambda: surrender_due(imports, 2027, declared=-1), "declared must be from 0"),
            (lambda: repurchase_cap(imports, 2026, bought=1, as_of="2027-10-01"), "year must be from 2027"),
            (lambda: repurchase_cap(imports, 2027, bought=1, repurchased=2, as_of="2027-10-01"), "more than bought"),
            (lambda: repurchase_cap(imports, 2027, bought=-1, as_of="2027-10-01"), "bought must be from 0"),
            (lambda: repurchase_cap(imports, 2027, bought=1, as_of="2027-02-30"), "as_of"),
            (lambda: surrender_due([{"date": "2027-01-01", "mass_kg": -5, "certificates": 1}], 2027), "mass_kg"),
        ):
            with self.subTest(words), self.assertRaisesRegex(InvalidInput, words):
                call()

    def test_cap_ends_on_cancellation_day(self) -> None:
        for mass, remaining in ((60_000, 4), (50_000, 9)):
            imports = [Import("2027-02-01", mass, 10)]
            for day, expected in (("2029-10-31", remaining), ("2029-11-01", 0), ("2031-01-01", 0)):
                with self.subTest(mass=mass, day=day):
                    self.assertEqual(repurchase_cap(imports, 2027, bought=10, repurchased=1, as_of=day), expected)

    def test_against_the_reference_on_random_years(self) -> None:
        rng = random.Random(23)
        for _ in range(400):
            year = rng.choice((2027, 2028))
            imports = [
                Import(datetime.date(rng.choice((2026, 2027, 2028, 2029)), rng.randint(1, 12), rng.randint(1, 28)),
                       rng.choice((0, 10_000, 20_000, 25_000)), rng.randint(0, 50))
                for _ in range(rng.randint(0, 6))
            ]  # fmt: skip
            mine = [m for m in imports if m.date.year == year]
            mass, base = sum(m.mass_kg for m in mine), sum(m.certificates for m in mine)
            declared = rng.choice((None, rng.randint(0, 60)))
            due = surrender_due(imports, year, declared=declared)
            self.assertEqual(due.liable, mass > 50_000)
            self.assertEqual(due.certificates, (base if declared is None else declared) if mass > 50_000 else 0)
            bought = rng.randint(0, 40)
            sold = rng.randint(0, bought)
            as_of = datetime.date(rng.randint(year, year + 3), rng.randint(1, 12), 1)
            # The cap sees the account on the request date. The annual declaration above
            # still uses the complete import year.
            visible = [m for m in mine if m.date <= as_of]
            mass = sum(m.mass_kg for m in visible)
            base = sum(m.certificates for m in visible)
            to_september = sum(m.mass_kg for m in visible if m.date.month <= 9)
            late = mass > 50_000 >= to_september
            cap = 0 if late else -(-base // 2) if mass > 50_000 else bought if as_of.year > year else 0
            if as_of >= datetime.date(year + 2, 11, 1):
                cap = 0
            got = repurchase_cap(imports, year, bought=bought, repurchased=sold, as_of=as_of)
            self.assertEqual(got, max(0, min(cap, bought) - sold), (year, imports, bought, sold, as_of))


class SplitLotsOfSeveralLots(unittest.TestCase):
    """split_lots, against a model of account.md section 11 (several lots) written here."""

    @staticmethod
    def reference(
        imports: list[Import], year: int, lots: list[tuple[datetime.date, int, Decimal]], choice: str
    ) -> list[tuple[int, int, int]]:
        mine = [m for m in imports if m.date.year == year]
        due = sum(m.certificates for m in mine) if sum(m.mass_kg for m in mine) > 50_000 else 0
        cutoff = datetime.date(year + 1, 10, 31)
        index = range(len(lots))
        if choice == "fifo":
            give, take_back = sorted(index, key=lambda i: (lots[i][0], i)), sorted(index, key=lambda i: (lots[i][0], i))
        else:
            give = sorted(index, key=lambda i: (lots[i][2], lots[i][0], i))
            take_back = sorted(index, key=lambda i: (-lots[i][2], lots[i][0], i))
        h1 = [0] * len(lots)
        for i in give:
            h1[i] = min(lots[i][1], due)
            due -= h1[i]
        rest = [lots[i][1] - h1[i] for i in index]
        h2 = [0] * len(lots)
        for p in sorted({b.year for b, _, _ in lots}):
            own = [m for m in imports if m.date.year == p and m.date <= cutoff]
            mass, base = sum(m.mass_kg for m in own), sum(m.certificates for m in own)
            late = mass > 50_000 >= sum(m.mass_kg for m in own if m.date.month <= 9)
            total = sum(rest[i] for i in index if lots[i][0].year == p)
            cap = 0 if late else -(-base // 2) if mass > 50_000 else (total if p == year else 0)
            for i in take_back:
                if lots[i][0].year == p:
                    h2[i] = min(rest[i], cap)
                    cap -= h2[i]
        return [(h1[i], h2[i], rest[i] - h2[i]) for i in index]

    def test_against_the_reference(self) -> None:
        rng = random.Random(39)
        for _ in range(300):
            year = rng.choice((2027, 2028))
            imports = [
                Import(datetime.date(rng.choice((year, year + 1)), rng.randint(1, 12), rng.randint(1, 28)),
                       rng.choice((0, 20_000, 30_000)), rng.randint(0, 40))
                for _ in range(rng.randint(0, 5))
            ]  # fmt: skip
            lots = [
                (datetime.date(year, 1, 1) + datetime.timedelta(rng.randint(31 if year == 2027 else 0, 637)), rng.randint(0, 30),
                 Decimal(rng.choice(("70.00", "75.50", "80.00", "92.10"))))
                for _ in range(rng.randint(1, 5))
            ]  # fmt: skip
            for choice in ("fifo", "cheapest_surrendered"):
                got = split_lots(imports, year, lots=lots, choice=choice)
                case = (year, imports, lots, choice)
                self.assertEqual([(h.surrendered, h.refundable, h.at_risk) for h in got],
                                 self.reference(imports, year, lots, choice), case)  # fmt: skip
                for p in {b.year for b, _, _ in lots}:
                    mine = [h for h, (b, _, _) in zip(got, lots) if b.year == p]
                    bought = sum(n for b, n, _ in lots if b.year == p)
                    cap = repurchase_cap(imports, p, bought=bought, as_of=datetime.date(year + 1, 10, 31))
                    self.assertLessEqual(sum(h.refundable for h in mine), cap, case)
                for h, (b, n, _) in zip(got, lots):
                    self.assertEqual(h.surrendered + h.refundable + h.at_risk, n)
                    self.assertEqual(h.cancelled_on, datetime.date(b.year + 2, 11, 1))
                if len(lots) == 1:
                    one = holding_split(imports, year, quantity=lots[0][1], bought=lots[0][0])
                    self.assertEqual(got, [one], case)

    def test_the_choice_is_required_and_prices_only_for_cheapest_first(self) -> None:
        imports = [Import("2027-02-01", 60_000, 10)]
        rows: list[Any] = [("2027-03-01", 4), {"bought": "2027-04-01", "quantity": 8}]
        self.assertEqual([h.surrendered for h in split_lots(imports, 2027, lots=rows, choice="fifo")], [4, 6])
        for choice in (None, "", "FIFO", "lifo"):
            with self.subTest(choice), self.assertRaisesRegex(InvalidInput, "none is assumed"):
                split_lots(imports, 2027, lots=rows, choice=choice)  # type: ignore[arg-type]
        with self.assertRaises(TypeError):
            split_lots(imports, 2027, lots=rows)  # type: ignore[call-arg]
        with self.assertRaises(InvalidInput) as e:
            split_lots(imports, 2027, lots=rows, choice="cheapest_surrendered")
        self.assertEqual((e.exception.detail["table"], e.exception.detail["row"], e.exception.detail["column"]),
                         ("lots", 0, "price"))  # fmt: skip
        bad: Any
        for bad, column in (
            ([("2027-03-01", 1, 80.5)], "price"),
            ([("2027-03-01", -1)], "quantity"),
            ([("2027-02-30", 1)], "bought"),
            ([("2028-10-01", 1)], "bought"),
        ):
            with self.subTest(bad), self.assertRaises(InvalidInput) as e:
                split_lots(imports, 2027, lots=bad, choice="fifo")
            self.assertEqual((e.exception.detail["row"], e.exception.detail["column"]), (0, column))
        for bad in (["x"], [("2027-03-01",)], "2027-03-01", {"bought": "2027-03-01"}):
            with self.subTest(bad), self.assertRaisesRegex(InvalidInput, "lots"):
                split_lots(imports, 2027, lots=bad, choice="fifo")
        with self.assertRaisesRegex(InvalidInput, "2026 class|year must be from 2027"):
            split_lots(imports, 2026, lots=rows, choice="fifo")
        self.assertEqual(split_lots(imports, 2027, lots=[], choice="fifo"), [])


class HoldingSplitOfALot(unittest.TestCase):
    """holding_split, against a model of account.md section 11 written here."""

    @staticmethod
    def reference(imports: list[Import], year: int, n: int, bought: datetime.date) -> tuple[int, int, int]:
        mine = [m for m in imports if m.date.year == year]
        due = sum(m.certificates for m in mine) if sum(m.mass_kg for m in mine) > 50_000 else 0
        cutoff = datetime.date(year + 1, 10, 31)
        own = [m for m in imports if m.date.year == bought.year and m.date <= cutoff]
        mass, base = sum(m.mass_kg for m in own), sum(m.certificates for m in own)
        late = mass > 50_000 >= sum(m.mass_kg for m in own if m.date.month <= 9)
        cap = 0 if late else -(-base // 2) if mass > 50_000 else (n if bought.year < year + 1 else 0)
        h1 = min(n, due)
        h2 = min(n - h1, cap)
        return h1, h2, n - h1 - h2

    def test_against_the_reference(self) -> None:
        rng = random.Random(10)
        for _ in range(300):
            year = rng.choice((2027, 2028))
            imports = [
                Import(datetime.date(rng.choice((year, year + 1)), rng.randint(1, 12), rng.randint(1, 28)),
                       rng.choice((0, 20_000, 30_000)), rng.randint(0, 40))
                for _ in range(rng.randint(0, 5))
            ]  # fmt: skip
            bought = datetime.date(year, 1, 1) + datetime.timedelta(rng.randint(31 if year == 2027 else 0, 637))
            n = rng.randint(0, 60)
            h = holding_split(imports, year, quantity=n, bought=bought)
            self.assertEqual((h.surrendered, h.refundable, h.at_risk), self.reference(imports, year, n, bought),
                             (year, imports, bought, n))  # fmt: skip
            self.assertEqual(h.cancelled_on, datetime.date(bought.year + 2, 11, 1))
            self.assertEqual(h.at_risk_until, h.cancelled_on.replace(month=9, day=30))
            self.assertEqual(h.surrender_by, datetime.date(year + 1, 9, 30))
            self.assertEqual(h.sell_back_by, datetime.date(year + 1, 10, 31))
            self.assertEqual(h.at_risk_until, h.cancelled_on.replace(month=9, day=30))
            self.assertEqual(h.surrendered + h.refundable + h.at_risk, n)

    def test_late_purchase_survives_the_following_september(self) -> None:
        imports = [Import("2027-02-01", 60_000, 10), Import("2028-09-30", 60_000, 4)]
        expected = HoldingSplit(
            10,
            2,
            6,
            datetime.date(2028, 9, 30),
            datetime.date(2028, 10, 31),
            datetime.date(2030, 9, 30),
            datetime.date(2030, 11, 1),
        )
        for bought in ("2028-09-29", "2028-09-30"):
            self.assertEqual(holding_split(imports, 2027, quantity=18, bought=bought), expected)
        with self.assertRaises(InvalidInput):
            holding_split(imports, 2027, quantity=18, bought="2028-10-01")

    def test_the_october_refund_cannot_see_later_imports(self) -> None:
        rows = [Import("2027-02-01", 60_000, 10), Import("2028-09-30", 60_000, 4)]
        later = [Import("2028-11-01", 1, 30), Import("2028-12-31", 1, 30)]
        lot = holding_split(rows, 2027, quantity=18, bought="2028-02-01")
        self.assertEqual(lot.refundable, 2)
        for history in (rows, rows + later, later + rows):
            self.assertEqual(repurchase_cap(history, 2028, bought=18, as_of="2028-09-29"), 0)
            self.assertEqual(repurchase_cap(history, 2028, bought=18, as_of="2028-10-31"), 2)
            self.assertEqual(holding_split(history, 2027, quantity=18, bought="2028-02-01"), lot)
        self.assertEqual(repurchase_cap(rows + later, 2028, bought=18, as_of="2028-11-01"), 17)

    def test_the_cancellation_date_must_fit_the_calendar(self) -> None:
        with self.assertRaisesRegex(InvalidInput, "9997"):
            holding_split([], 9997, quantity=1, bought="9998-01-01")

    def test_purchase_after_the_import_year(self) -> None:
        imports = [Import("2027-02-01", 60_000, 10)]
        h = holding_split(imports, 2027, quantity=18, bought="2028-06-01")
        self.assertEqual((h.surrendered, h.refundable, h.at_risk), (10, 0, 8))
        self.assertEqual(h.surrender_by, datetime.date(2028, 9, 30))
        self.assertEqual(h.sell_back_by, datetime.date(2028, 10, 31))
        self.assertEqual(h.at_risk_until, datetime.date(2030, 9, 30))
        self.assertEqual(h.cancelled_on, datetime.date(2030, 11, 1))

    def test_cancellation_date_must_fit(self) -> None:
        last = holding_split([], 9997, quantity=1, bought="9997-12-31")
        self.assertEqual(last.cancelled_on, datetime.date(9999, 11, 1))
        with self.assertRaisesRegex(InvalidInput, "bought"):
            holding_split([], 9997, quantity=1, bought="9998-01-01")

    def test_the_parts_and_their_dates(self) -> None:
        h = holding_split([Import("2027-02-01", 60_000, 10)], 2027, quantity=18, bought="2027-03-01", declared=16)
        self.assertIsInstance(h, HoldingSplit)
        self.assertEqual((h.surrendered, h.refundable, h.at_risk), (16, 2, 0))
        self.assertEqual(
            (h.surrender_by, h.sell_back_by, h.at_risk_until, h.cancelled_on),
            (datetime.date(2028, 9, 30), datetime.date(2028, 10, 31), datetime.date(2029, 9, 30),
             datetime.date(2029, 11, 1)),
        )  # fmt: skip

    def test_bad_input_is_refused_by_name(self) -> None:
        imports = [Import("2027-02-01", 60_000, 10)]
        cases: tuple[tuple[dict[str, Any], str], ...] = (
            ({"quantity": 1, "bought": "2028-10-01"}, "bought must be from"),
            ({"quantity": -1, "bought": "2027-03-01"}, "quantity must be from 0"),
            ({"quantity": 1, "bought": "2027-03-01", "declared": -1}, "declared must be from 0"),
        )
        for kwargs, words in cases:
            with self.subTest(words), self.assertRaisesRegex(InvalidInput, words):
                holding_split(imports, 2027, **kwargs)
        with self.assertRaisesRegex(InvalidInput, "year must be from 2027"):
            holding_split(imports, 2026, quantity=1, bought="2026-03-01")


class WeeksOfData(unittest.TestCase):
    """A week missing from the data must not pass for a week without auctions."""

    def test_a_gap_is_accepted_only_when_the_price_is_the_full_historys(self) -> None:
        rng = random.Random(7)
        accepted = 0
        for _ in range(400):
            full = []
            for w in range(30):
                monday = datetime.date(2026, 11, 2) + datetime.timedelta(weeks=w)
                if monday.isocalendar()[1] in (52, 53, 1):
                    continue  # the Christmas and New Year weeks have none
                cancelled = rng.random() < 0.1
                for d in rng.sample(range(5), rng.randint(1, 3)):
                    day = monday + datetime.timedelta(days=d)
                    price = None if cancelled else f"{rng.randint(6000, 9000) / 100:.2f}"
                    full.append(Auction(day, price, rng.randint(1, 9) * 1000, auction=f"P{d}", cancelled=cancelled))
            weeks = sorted({a.date.isocalendar()[:2] for a in full})
            dropped = set(rng.sample(weeks, rng.randint(1, 4)))
            gappy = [a for a in full if a.date.isocalendar()[:2] not in dropped]
            as_of = datetime.date(2027, 1, 5) + datetime.timedelta(days=rng.randint(0, 150))
            closed = [
                datetime.date(2027, 1, 5) + datetime.timedelta(days=rng.randint(0, 160))
                for _ in range(rng.randint(0, 8))
            ]
            try:
                want = price_in_force(full, as_of, holidays=closed)
            except qc.QuantCbamError:
                continue
            try:
                got = price_in_force(gappy, as_of, holidays=closed)
            except qc.MissingAuction:
                continue
            accepted += 1
            self.assertEqual(got, want, f"{as_of} without weeks {sorted(dropped)}")
        self.assertGreater(accepted, 200)

    def test_only_a_gap_the_price_depends_on_is_refused(self) -> None:
        rows = [Auction("2027-03-02", "70.00", 1000), Auction("2027-03-16", "90.00", 1000)]  # no W10
        self.assertEqual(price_in_force(rows, "2027-03-23").value, Decimal("90.00"))  # W11's price
        with self.assertRaises(qc.MissingAuction) as e:
            price_in_force(rows, "2027-03-22")  # a Monday: still W10's price
        self.assertEqual(e.exception.detail["week"], "2027-W10")

    def test_a_week_missing_at_the_end_is_refused_not_carried(self) -> None:
        with self.assertRaises(qc.MissingAuction) as e:
            price_in_force([Auction("2027-03-02", "70.00", 1000)], "2027-03-23")
        self.assertIn("2027-W11", str(e.exception))  # the latest missing week: the price's own
        self.assertIn("cancelled=True", str(e.exception))
        self.assertEqual(e.exception.detail["kind"], "MissingAuction")

    def test_a_cancelled_week_carries_and_names_its_source(self) -> None:
        rows: list[Auction | dict[str, Any]] = [
            Auction("2027-03-02", "70.00", 1000),
            Auction("2027-03-09", None, 1000, cancelled=True),
            {"date": "2027-03-16", "clearing_price": "90.00", "volume": 1000},
        ]
        p = price_in_force(rows, "2027-03-17")
        self.assertEqual((p.value, p.status, p.week), (Decimal("70.00"), "carried", "2027-W10"))
        self.assertEqual((p.source_week, p.source_week_start), ("2027-W09", datetime.date(2027, 3, 1)))

    def test_weeks_without_auctions_are_the_callers_to_name(self) -> None:
        rows = [Auction("2027-12-21", "70.00", 1000), Auction("2028-01-11", "72.00", 1000)]
        with self.assertRaises(qc.MissingAuction):
            price_in_force(rows, "2028-01-12")
        p = price_in_force(rows, "2028-01-12", no_auction_weeks=["2027-12-27", datetime.date(2028, 1, 3)])
        self.assertEqual((p.status, p.source_week), ("carried", "2027-W51"))
        with self.assertRaises(qc.MissingAuction):
            price_in_force(rows, "2028-01-12", no_auction_weeks=[])
        with self.assertRaises(InvalidInput) as e:
            price_in_force(rows, "2028-01-12", no_auction_weeks=["2027-12-27", "soon"])
        self.assertEqual((e.exception.detail["table"], e.exception.detail["row"]), ("no_auction_weeks", 1))

    def test_christmas_is_a_week_without_auctions_by_default(self) -> None:
        rows = [Auction("2027-12-21", "70.00", 1000), Auction("2028-01-04", "72.00", 1000)]
        p = price_in_force(rows, "2028-01-05")
        self.assertEqual((p.value, p.status, p.source_week), (Decimal("70.00"), "carried", "2027-W51"))

    def test_every_error_detail_has_its_code_and_kind(self) -> None:
        with self.assertRaises(MissingFixing) as none_passed:
            price_in_force([], "2027-03-17")
        with self.assertRaises(MissingFixing) as too_late:
            price_in_force([Auction("2027-03-16", "80.00", 1000)], "2027-03-17")
        for e in (none_passed.exception, too_late.exception):
            self.assertEqual((e.detail["code"], e.detail["kind"]), (3, "MissingFixing"))


def numpy_true() -> Any:
    """Stands in for numpy.True_, by its type's name."""
    return type("bool_", (), {"__bool__": lambda self: True})()


class TheNativeBoundary(unittest.TestCase):
    """The ctypes view of the library must be the Rust crate's, field for field: the #[repr(C)]
    structs and extern "C" functions in engine/crates/euets-c/src are the definition."""

    def rust(self) -> str:
        if not RUST_SRC.is_dir():
            self.skipTest("no engine/crates/euets-c beside this checkout")
        return "\n".join(f.read_text() for f in sorted(RUST_SRC.glob("*.rs")))

    def test_the_citations_match_the_rust_and_the_cpp(self) -> None:
        # One table of articles, kept in three languages: a refusal from the engine, Python's
        # explanation and the typed results must cite the same article for the same rule.
        from quant_cbam import _workflow

        source = self.rust()
        self.assertIn(f'"{qc._LAW}"', source.replace("\n    ", ""))
        kinds = dict(re.findall(r"^ +(\d+) => Rule::(\w+),", source, re.M))
        cited = {}
        for names, article, anchor in re.findall(
            r"((?:Rule::\w+ \| )*Rule::\w+) => law\(\"([^\"]+)\", \"(\w+)\"\)", source
        ):
            for name in re.findall(r"Rule::(\w+)", names):
                cited[name] = (article, qc._LAW + anchor)
        self.assertEqual(len(cited), 7)
        for name, (kind, article) in _workflow._RULES.items():
            if name == "order_valid":
                continue
            rule = kinds[str(kind)]
            self.assertEqual(cited[rule], (f"Article {article}", qc._LAW + article.split("(")[0]), name)
        header = (Path(__file__).resolve().parents[2] / "cpp" / "include" / "quant_cbam.hpp").read_text()
        for kind, typ in ((1, qc.CertificatePrice), (4, qc.SurrenderDue), (6, qc.HoldingSplit)):
            self.assertEqual((typ.rule, typ.rule_url), cited[kinds[str(kind)]], typ.__name__)
            body = header.split(f"struct {typ.__name__} {{", 1)[1].split("};", 1)[0]
            self.assertIn(f'rule = "{typ.rule}";', body)
            self.assertIn(f'rule_url = "{typ.rule_url}";', body)

    def test_the_structs_match_the_rust(self) -> None:
        source = self.rust()
        types: dict[str, Any] = {
            "i32": ctypes.c_int32,
            "i64": ctypes.c_int64,
            "u64": ctypes.c_uint64,
            "ets_import": _native.Import,
            "ets_certificate_price": _native.CertificatePrice,
            "ets_surrender_due": _native.SurrenderDue,
            "ets_holding_split": _native.HoldingSplit,
        }
        for rust_name, view in (
            ("ets_published", _native.Published),
            ("ets_fixing_request", _native.FixingRequest),
            ("ets_fixing_result", _native.FixingResult),
            ("ets_query", _native.Query),
            ("ets_answer", _native.Answer),
            ("ets_observation", _native.Observation),
            ("ets_auction", _native.Auction),
            ("ets_certificate_price", _native.CertificatePrice),
            ("ets_sale_dates", _native.SaleDates),
            ("ets_event", _native.Event),
            ("ets_balance", _native.Balance),
            ("ets_quote_timing", _native.QuoteTiming),
            ("ets_import", _native.Import),
            ("ets_surrender_due", _native.SurrenderDue),
            ("ets_holding_split", _native.HoldingSplit),
            ("ets_lot", _native.Lot),
        ):
            body = re.search(rf"#\[repr\(C\)\][^{{]*?pub struct {rust_name} \{{(.*?)\n\}}", source, re.S)
            assert body is not None, rust_name
            fields = re.findall(r"pub (\w+): ([^,\n]+),", body.group(1))
            self.assertEqual([name for name, _ in fields], [f[0] for f in view._fields_], rust_name)
            for (name, kind), field in zip(fields, view._fields_):  # same order and types: one C layout
                text = re.fullmatch(r"\[u8; (\d+)\]", kind)
                self.assertIs(
                    field[1], ctypes.c_char * int(text.group(1)) if text else types[kind], f"{rust_name}.{name}"
                )

    def test_the_abi_version_must_be_compatible(self) -> None:
        found = re.search(r"pub const ETS_ABI_VERSION: u32 = (0x[0-9A-Fa-f_]+);", self.rust())
        assert found is not None
        version = int(found.group(1).replace("_", ""), 16)
        self.assertEqual(version, _native.ABI_MAJOR << 16 | _native.ABI_MINOR, "the package's ABI is the crate's")
        self.assertEqual(_native.lib.ets_abi_version(), version)
        _native.check_abi(version)
        _native.check_abi(version + 1)  # a newer minor only adds
        major, minor = _native.ABI_MAJOR, _native.ABI_MINOR
        with self.assertRaisesRegex(ImportError, rf"needs {major}\.{minor} or a later {major}\.x"):
            _native.check_abi(version + 0x10000)
        with self.assertRaisesRegex(ImportError, rf"has ABI {major}\.{minor - 1}\b"):
            _native.check_abi(version - 1)  # an older minor may lack what the package calls

    def test_no_page_names_another_abi_version(self) -> None:
        # The version lives in the crate, the C header and _native.py, which the test above and
        # header.rs keep equal. A page that states one must state the same.
        stated = f"{_native.ABI_MAJOR}.{_native.ABI_MINOR}"
        root = Path(__file__).resolve().parents[2]
        pages = [*root.glob("*.md"), *root.glob("*/README.md"), *root.glob("docs/**/*.md*")]
        for page in sorted(p for p in pages if p.name != "CHANGELOG.md"):  # it names past releases
            for found in re.findall(r"\bABI (?:version )?(\d+\.\d+)\b", page.read_text(encoding="utf-8")):
                self.assertEqual(found, stated, f"{page.relative_to(root)} names ABI {found}")

    def test_the_function_signatures_match_the_rust(self) -> None:
        source = self.rust()
        types = {
            "usize": ctypes.c_size_t,
            "*const usize": ctypes.POINTER(ctypes.c_size_t),
            "i32": ctypes.c_int32,
            "*const Prepared": ctypes.c_void_p,
            "*mut Prepared": ctypes.c_void_p,
            "*mut *mut Prepared": ctypes.POINTER(ctypes.c_void_p),
            "*const i32": ctypes.POINTER(ctypes.c_int32),
            "*const i64": ctypes.POINTER(ctypes.c_int64),
            "*mut i32": ctypes.POINTER(ctypes.c_int32),
            "*mut i64": ctypes.POINTER(ctypes.c_int64),
            "*const ets_observation": ctypes.POINTER(_native.Observation),
            "*const ets_query": ctypes.POINTER(_native.Query),
            "*mut ets_answer": ctypes.POINTER(_native.Answer),
            "*mut ets_status": ctypes.POINTER(ctypes.c_int32),
            "*const ets_published": ctypes.POINTER(_native.Published),
            "*const ets_fixing_request": ctypes.POINTER(_native.FixingRequest),
            "*mut ets_fixing_result": ctypes.POINTER(_native.FixingResult),
            "*const ets_auction": ctypes.POINTER(_native.Auction),
            "*const ets_import": ctypes.POINTER(_native.Import),
            "*mut ets_certificate_price": ctypes.POINTER(_native.CertificatePrice),
            "*mut ets_sale_dates": ctypes.POINTER(_native.SaleDates),
            "*const ets_event": ctypes.POINTER(_native.Event),
            "*mut ets_balance": ctypes.POINTER(_native.Balance),
            "*mut ets_quote_timing": ctypes.POINTER(_native.QuoteTiming),
            "i64": ctypes.c_int64,
            "*mut ets_surrender_due": ctypes.POINTER(_native.SurrenderDue),
            "*mut ets_holding_split": ctypes.POINTER(_native.HoldingSplit),
            "*const ets_lot": ctypes.POINTER(_native.Lot),
        }
        for name in _native.FUNCTIONS[3:]:
            found = re.search(rf'pub unsafe extern "C" fn {name}\((.*?)\) -> ets_status', source, re.S)
            assert found is not None, name
            params = [p.split(":", 1)[1].strip() for p in found.group(1).split(",") if p.strip()]
            self.assertEqual(list(getattr(_native.lib, name).argtypes), [types[p] for p in params], name)
            self.assertIs(getattr(_native.lib, name).restype, ctypes.c_int32, name)

    def test_concurrent_callers_each_get_their_own_answer_and_error(self) -> None:
        good = [Auction(f"2027-01-{d:02d}", "80.00", 1000) for d in (5, 6, 11, 12)]
        gap = [Auction("2027-01-05", "80.00", 1000)]

        def call(n: int) -> tuple[str, str]:
            if n % 2:
                return ("ok", str(price_in_force(good, "2027-01-13").value))
            try:
                price_in_force(gap, f"2027-02-{1 + n % 20:02d}")
            except qc.MissingAuction as e:
                return ("refused", e.detail["message"])
            return ("not refused", "")

        with ThreadPoolExecutor(max_workers=8) as pool:
            results = list(pool.map(call, range(400)))
        self.assertEqual({r for r in results[1::2]}, {("ok", "80.00")})
        self.assertTrue(
            all(kind == "refused" and "No auction is given for 2027-W0" in text for kind, text in results[::2])
        )

    def test_loading_names_what_is_wrong_with_the_library(self) -> None:
        import _ctypes
        import sysconfig

        # uv's standalone Python can build _ctypes into the interpreter.
        # In that case use libpython as the real, unrelated shared library.
        other = getattr(_ctypes, "__file__", None)
        if not other:
            other = str(Path(sysconfig.get_config_var("LIBDIR")) / sysconfig.get_config_var("LDLIBRARY"))

        cases = [
            (str(RUST_SRC / "no-such-library.dylib"), "is missing"),
            (str(RUST_SRC / "lib.rs"), "could not be loaded"),
            (other, "is not the quant_cbam native library: it lacks ets_abi_version"),
        ]
        for given, message in cases:
            with (
                mock.patch.dict(os.environ, {"QUANT_CBAM_LIBRARY": given}),
                self.assertRaisesRegex(ImportError, message),
            ):
                _native._load()
        here = os.getcwd()
        try:
            os.chdir(Path(_native.__file__).parent)
            with mock.patch.dict(os.environ, {"QUANT_CBAM_LIBRARY": _native._name()}):
                self.assertTrue(hasattr(_native._load(), "ets_price_in_force"), "a relative path, from here")
        finally:
            os.chdir(here)


class LastWeekWithHolidays(unittest.TestCase):
    def test_a_holiday_on_the_next_decision_day_brings_the_last_week_forward(self) -> None:
        self.assertFalse(last_week_of_quarter("2027-12-24"))
        self.assertTrue(last_week_of_quarter("2027-12-24", holidays=["2027-12-31"]))
        self.assertFalse(last_week_of_quarter("2027-12-17", holidays=[datetime.date(2027, 12, 31)]))
        with self.assertRaises(InvalidInput) as e:
            last_week_of_quarter("2027-12-24", holidays="2027-12-31")
        self.assertEqual(e.exception.detail["table"], "holidays")

    def test_the_last_seven_days_of_a_quarter(self) -> None:
        days: list[tuple[datetime.date | str, bool]] = [
            ("2027-03-24", False),
            ("2027-03-25", True),
            (datetime.datetime(2027, 3, 31, 9), True),
            ("2027-04-01", False),
            ("2027-12-25", True),
            ("2026-12-31", False),
        ]
        for day, last in days:
            self.assertEqual(last_week_of_quarter(day), last, day)

    def test_a_weekly_decision_gets_exactly_one_last_week_each_quarter(self) -> None:
        # Start on each of the seven weekdays and step a week at a time through 2027 and 2028.
        for start in range(7):
            day = datetime.date(2027, 1, 1) + datetime.timedelta(days=start)
            chances: dict[tuple[int, int], int] = {}
            while day.year < 2029:
                quarter = (day.year, (day.month - 1) // 3 + 1)
                chances[quarter] = chances.get(quarter, 0) + last_week_of_quarter(day)
                day += datetime.timedelta(weeks=1)
            self.assertEqual(len(chances), 8, start)
            self.assertEqual(set(chances.values()), {1}, (start, chances))

    def test_the_lag_strategy_decision_days(self) -> None:
        # The example's Wednesdays of Q2 2027: only the last, 30 June, is the last week.
        days = [datetime.date(2027, 4, 7) + datetime.timedelta(weeks=n) for n in range(13)]
        self.assertEqual([last_week_of_quarter(d) for d in days], [False] * 12 + [True])

    def test_refusals_are_named(self) -> None:
        for text in ["2027-02-30", "25/03/2027", "", "2027-03-25T09:00"]:
            with self.assertRaisesRegex(InvalidInput, r"as_of must be a date written YYYY-MM-DD"):
                last_week_of_quarter(text)
        wrong_types: list[Any] = [20270325, 2027.25]
        for value in wrong_types:
            with self.assertRaisesRegex(InvalidInput, r"as_of must be a datetime.date, a datetime"):
                last_week_of_quarter(value)


class Example(unittest.TestCase):
    def test_root_readme_example_matches_displayed_output(self) -> None:
        readme = Path(__file__).resolve().parents[2] / "README.md"
        section = readme.read_text(encoding="utf-8").split("## Example\n", 1)[1].split("\n## ", 1)[0]
        # Each python block is followed by the text it prints; later blocks reuse earlier names.
        blocks = re.findall(r"```(python|text)\n(.*?)```", section, re.DOTALL)
        self.assertEqual([kind for kind, _ in blocks], ["python", "text"] * (len(blocks) // 2))
        self.assertGreaterEqual(len(blocks), 2)
        names: dict[str, Any] = {}
        for (_, code), (_, expected) in zip(blocks[::2], blocks[1::2]):
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                exec(compile(code, str(readme), "exec"), names)
            self.assertEqual(out.getvalue(), expected)

    def test_each_functions_example_prints_what_its_comments_say(self) -> None:
        for name in ("price_in_force", "required_holding", "last_week_of_quarter"):
            path = EXAMPLE.with_name(f"{name}.py")
            # Each print line ends with "# <expected output>".
            expected = [
                line.split("  # ", 1)[1] for line in path.read_text().splitlines() if line.lstrip().startswith("print(")
            ]
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                runpy.run_path(str(path), run_name="__main__")
            self.assertEqual(out.getvalue().splitlines(), expected, name)

    def test_lag_strategy_waits_on_a_day_with_no_price_on_sale(self) -> None:
        example = runpy.run_path(str(EXAMPLE))  # its classes, without running its main block
        week = example["Week"](
            as_of=datetime.date(2028, 1, 4),
            auctions=tuple(Auction(f"2027-12-{d:02d}", "80.00", 1000) for d in (7, 14)),
            obligation=Obligation([Import("2027-10-01", mass_kg=60_000, certificates=100)]),
            eua_futures_price=Decimal("85.00"),
            cost_of_carry=Decimal("1.00"),
            holidays=tuple(datetime.date(2027, 12, 24) + datetime.timedelta(days=d) for d in range(11)),
        )
        decision = example["LagStrategy"](required_discount=Decimal("1.00")).decide(week)
        self.assertEqual(decision, example["Wait"]("no certificate price on sale today"))

    def test_lag_strategy_raises_on_short_data_rather_than_waiting(self) -> None:
        example = runpy.run_path(str(EXAMPLE))
        week = example["Week"](
            as_of=datetime.date(2027, 6, 30),
            auctions=(Auction("2027-06-28", "80.00", 1000),),  # starts in as_of's own week
            obligation=Obligation([Import("2027-01-15", mass_kg=60_000, certificates=100)]),
            eua_futures_price=Decimal("85.00"),
            cost_of_carry=Decimal("1.00"),
            holidays=(),
        )
        with self.assertRaises(MissingFixing) as e:
            example["LagStrategy"](required_discount=Decimal("1.00")).decide(week)
        self.assertEqual(e.exception.detail["reason"], "auctions_missing")

    def test_lag_strategy_waits_then_buys_in_the_last_week(self) -> None:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            runpy.run_path(str(EXAMPLE), run_name="__main__")
        lines = out.getvalue().splitlines()
        self.assertEqual(len(lines), 14)
        self.assertIn("Wait(reason='discount too small to act on yet')", lines[0])
        self.assertIn("2027-06-30 Buy(quantity=3000", lines[-2])
        self.assertEqual(lines[-1], "held 3000 saving EUR 2400.00")


if __name__ == "__main__":
    unittest.main()
