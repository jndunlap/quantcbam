"""Cross-check compact calls against the scalar interface and hand-worked snapshots."""

from __future__ import annotations

import datetime
import importlib
import inspect
import json
import random
import unittest
from collections.abc import Callable
from decimal import Decimal
from typing import Any

import quant_cbam as qc

IMPORTS = [
    {"date": "2027-02-01", "mass_kg": 60_000, "certificates": 101},
    {"date": "2027-05-01", "mass_kg": 10_000, "certificates": 20},
]
AUCTIONS = [
    {"date": "2027-04-06", "clearing_price": "80.00", "volume": 1000},
    {"date": "2027-04-08", "clearing_price": "84.00", "volume": 3000},
]
CALLS: dict[str, dict[str, Any]] = {
    "holding": {"imports": IMPORTS, "as_of": "2027-05-02"},
    "price": {"auctions": AUCTIONS, "as_of": "2027-04-14"},
    "last_week": {"as_of": "2027-06-30"},
    "surrender": {"imports": IMPORTS, "import_year": 2027},
    "repurchase": {"imports": IMPORTS, "purchase_year": 2027, "purchased": 200, "as_of": "2028-10-01"},
    "split": {"imports": IMPORTS, "import_year": 2027, "quantity": 200, "purchased_on": "2027-03-01"},
}


class Workflow(unittest.TestCase):
    def test_late_reports_and_forecasts_never_look_ahead(self) -> None:
        actual = [IMPORTS[0], {**IMPORTS[1], "known_on": "2027-05-03"}]
        forecast = [{**IMPORTS[1], "certificates": 30, "known_on": "2027-04-10"}]
        dates = ["2027-04-09", "2027-04-10", "2027-05-01", "2027-05-03"]
        self.assertEqual(qc.holding(actual, dates, forecast=forecast), [51, 66, 51, 61])
        self.assertEqual(qc.holding(actual, dates), [51, 51, 51, 61])
        self.assertEqual(qc.holding(qc.Obligation(actual), dates), [51, 51, 51, 61])
        with self.assertRaisesRegex(qc.InvalidInput, "known_on"):
            qc.holding([{**IMPORTS[0], "known_on": None}], dates)
        with self.assertRaises(qc.InvalidInput):
            qc.holding([{**IMPORTS[0], "mass_kg": "50000.000000000001"}], dates)
        self.assertEqual(qc.holding([{**IMPORTS[0], "certificates": "9007199254740993"}], dates[0]), 4503599627370497)
        self.assertEqual(qc.holding(qc.Obligation(IMPORTS), "2027-04-10"), 51)
        self.assertEqual(qc.required_holding(IMPORTS, "2027-04-10"), 61)
        self.assertEqual(
            qc.surrender(actual, 2027, as_of=dates),
            [qc.surrender_due(IMPORTS[:1], 2027)] * 3 + [qc.surrender_due(IMPORTS, 2027)],
        )
        self.assertEqual(qc.repurchase(actual, 2027, purchased=200, as_of=dates), [51, 51, 51, 61])
        for bad in [IMPORTS[1], {**IMPORTS[1], "known_on": "2027-05-01"}, {**IMPORTS[1], "mass_kg": -1}]:
            with self.assertRaises(qc.InvalidInput) as refused:
                qc.holding(actual, dates, forecast=[bad])
            self.assertEqual(refused.exception.detail["table"], "forecast")

    def test_daily_replay_against_independently_filtered_snapshots(self) -> None:
        rng = random.Random(44)
        start = datetime.date(2027, 1, 1)
        dates = [start + datetime.timedelta(days=i) for i in range(730)]
        actual = [qc.Import(rng.choice(dates), rng.randrange(9000), rng.randrange(120)) for _ in range(200)]
        rng.shuffle(dates)
        expected = [qc.required_holding([r for r in actual if r.date <= d], d) for d in dates]
        self.assertEqual(qc.holding(iter(actual), iter(dates)), expected)
        self.assertEqual(qc.last_week(dates), [qc.last_week_of_quarter(d) for d in dates])

    def test_one_shot_data_preserves_order_and_duplicates(self) -> None:
        days = ["2027-04-16", "2027-04-14", "2027-04-16"]
        self.assertEqual(qc.price(iter(AUCTIONS), days), [Decimal("83.00")] * 3)
        self.assertEqual(qc.price(AUCTIONS, days), [qc.price_in_force(AUCTIONS, d).value for d in days])
        self.assertEqual(qc.last_week(["2027-12-24", "2027-12-23"], holidays=iter(["2027-12-31"])), [True, False])
        self.assertEqual(qc.holding([], []), [])
        self.assertEqual(qc.holding([], ["2027-12-01"]), [0])
        self.assertEqual(qc.holding([], "2027-12-01"), 0)

    def test_annual_broadcast_and_previously_missed_boundaries(self) -> None:
        self.assertEqual(qc.surrender(IMPORTS, [2027, 2028]), [qc.surrender_due(IMPORTS, y) for y in [2027, 2028]])
        self.assertEqual(
            qc.surrender(IMPORTS, 2027, declared=[0, 12]),
            [qc.surrender_due(IMPORTS, 2027, declared=d) for d in [0, 12]],
        )
        due = qc.surrender_due(IMPORTS, 2027)
        self.assertTrue(due.estimated)
        self.assertEqual(due.quantity, 121)
        self.assertEqual(
            qc.repurchase(IMPORTS, 2027, purchased=[20, 200], repurchased=[3, 5], as_of="2028-10-31"), [17, 56]
        )
        days = ["2027-02-01", "2028-09-30"]
        self.assertEqual(
            qc.split(IMPORTS, 2027, quantity=200, purchased_on=days),
            [qc.holding_split(IMPORTS, 2027, quantity=200, bought=d) for d in days],
        )
        self.assertEqual(
            qc.serialize(qc.split(IMPORTS, 2027, quantity=200, purchased_on=days))[1]["at_risk_until"], "2030-09-30"
        )

    def test_a_column_answers_each_row_and_a_refused_row_says_why(self) -> None:
        # One Commission holiday in a column of days refuses that day alone.
        from quant_cbam import _native

        weekly = [
            {
                "date": str(datetime.date(2027, 3, 2) + datetime.timedelta(7 * k)),
                "clearing_price": f"{80 + k}.00",
                "volume": 1000,
            }
            for k in range(8)
        ]
        days = [str(datetime.date(2027, 3, 15) + datetime.timedelta(n)) for n in range(35)]
        calls = []
        lib: Any = _native.lib
        rows_call = lib.ets_prepared_query_rows

        def counted(*args: Any) -> Any:
            calls.append(args)
            return rows_call(*args)

        lib.ets_prepared_query_rows = counted
        try:
            out = qc.price(weekly, days, holidays=["2027-03-16"])
        finally:
            lib.ets_prepared_query_rows = rows_call
        assert isinstance(out, list)
        self.assertEqual(len(calls), 1, "every row in one native call")
        refused = [(i, o) for i, o in enumerate(out) if isinstance(o, qc.Refused)]
        self.assertEqual([i for i, _ in refused], [1])
        _, row = refused[0]
        self.assertEqual((row.kind, row.reason, row.detail["batch_index"]), ("MissingFixing", "holidays", 1))
        self.assertIsInstance(row.error, qc.MissingFixing)
        # The same error, word for word, as the strict call and the single day.
        with self.assertRaises(qc.MissingFixing) as strict:
            qc.price(weekly, days, holidays=["2027-03-16"], strict=True)
        self.assertEqual(strict.exception.detail, row.detail)
        with self.assertRaises(qc.MissingFixing) as alone:
            qc.price(weekly, "2027-03-16", holidays=["2027-03-16"])
        self.assertEqual(alone.exception.message, row.message)
        priced = qc.price(weekly, [d for i, d in enumerate(days) if i != 1], holidays=["2027-03-16"], strict=True)
        self.assertEqual([o for i, o in enumerate(out) if i != 1], priced)
        # explain gives the refusal in the row's place, and sale dates for the others.
        detail = qc.price(weekly, days[:3], holidays=["2027-03-16"], explain=True)
        assert isinstance(detail, list)
        self.assertIsInstance(detail[1], qc.Refused)
        first, third = detail[0], detail[2]
        assert isinstance(first, dict) and isinstance(third, dict)
        alone_detail = qc.price(weekly, days[2], holidays=["2027-03-16"], explain=True)
        assert isinstance(alone_detail, dict)
        self.assertEqual(third["value"], alone_detail["value"])
        # A single date still raises, and strict must be a bool.
        with self.assertRaises(qc.MissingFixing):
            qc.price(weekly, "2027-03-16", holidays=["2027-03-16"], strict=False)
        with self.assertRaisesRegex(qc.InvalidInput, "strict must be True or False"):
            qc.price(weekly, days, strict=1)  # type: ignore[arg-type]

    def test_typed_prices_and_every_wait_cites_its_article(self) -> None:
        # A replay logs a EUR-Lex citation for every decision, waits included.
        days = ["2027-04-14", "2026-12-30"]
        typed = qc.price(AUCTIONS, days, typed=True)
        assert isinstance(typed, list)
        priced, wait = typed
        self.assertEqual(priced, qc.price_in_force(AUCTIONS, "2027-04-14"))
        assert isinstance(priced, qc.CertificatePrice) and isinstance(wait, qc.Refused)
        self.assertEqual((priced.rule, wait.reason), ("Article 21(1)", "before_weekly_pricing"))
        self.assertTrue(priced.rule_url.endswith("#art_21"))
        self.assertEqual((wait.detail["rule"], wait.detail["rule_url"]), (priced.rule, priced.rule_url))
        self.assertEqual(qc.price(AUCTIONS, days[0], typed=True), priced)
        booked = qc.prepare(auctions=AUCTIONS).price(days, typed=True)
        assert isinstance(booked, list) and isinstance(booked[1], qc.Refused)
        self.assertEqual((booked[0], booked[1].detail), (priced, wait.detail))
        self.assertNotIn("rule", qc.serialize(priced), "the citation belongs to the type")
        # The explanation cites what the type and the refusal cite.
        explained = qc.price(AUCTIONS, days[0], explain=True)
        assert isinstance(explained, dict)
        self.assertEqual((explained["rule"], explained["rule_url"]), (priced.rule, priced.rule_url))
        # The strict and single-day refusals, and the price_in_force one, cite it too.
        calls: list[Callable[[], object]] = [
            lambda: qc.price(AUCTIONS, days, strict=True),
            lambda: qc.price(AUCTIONS, days[1]),
            lambda: qc.price_in_force(AUCTIONS, days[1]),
        ]
        for call in calls:
            with self.assertRaises(qc.MissingFixing) as refused:
                call()
            self.assertEqual(refused.exception.detail["rule"], "Article 21(1)")
        # A bad row of the caller's data is no rule's refusal.
        with self.assertRaises(qc.InvalidInput) as bad:
            qc.price([{**AUCTIONS[0], "volume": -1}], days[0])
        self.assertIn("table", bad.exception.detail)
        self.assertNotIn("rule", bad.exception.detail)
        with self.assertRaisesRegex(qc.InvalidInput, "not both"):
            qc.price(AUCTIONS, days, typed=True, explain=True)
        with self.assertRaisesRegex(qc.InvalidInput, "typed must be True or False"):
            qc.price(AUCTIONS, days, typed=1)  # type: ignore[arg-type]
        self.assertEqual((qc.SurrenderDue.rule, qc.HoldingSplit.rule), ("Article 22(1)", "Article 24(1)"))
        # The quarter a weekly pace spreads its buying over.
        for window in (qc.last_week("2027-06-30", explain=True), qc.holding(IMPORTS, "2027-05-02", explain=True)):
            assert isinstance(window, dict)
            self.assertEqual((window["quarter_start"], window["quarter_end"]), ("2027-04-01", "2027-06-30"))

    def test_failures_name_query_and_source_rows(self) -> None:
        with self.assertRaises(qc.MissingFixing) as missing:
            qc.price(AUCTIONS, ["2027-04-14", "2026-12-30"], strict=True)
        self.assertEqual(missing.exception.detail["batch_index"], 1)
        self.assertEqual(missing.exception.detail["reason"], "before_weekly_pricing")
        for callback in (
            lambda: qc.holding(IMPORTS, ["2027-04-05", "bad"]),
            lambda: qc.split(IMPORTS, 2027, quantity=1, purchased_on=["2028-09-30", "2028-10-01"], strict=True),
            lambda: qc.repurchase(IMPORTS, 2027, purchased=[10, 0], repurchased=1, as_of="2028-10-10", strict=True),
        ):
            with self.assertRaises(qc.InvalidInput) as invalid:
                callback()
            self.assertEqual(invalid.exception.detail["batch_index"], 1)
        with self.assertRaisesRegex(qc.InvalidInput, "equal-length"):
            qc.split([], 2027, quantity=[4], purchased_on=["2027-02-01", "2027-02-02"])
        with self.assertRaisesRegex(qc.InvalidInput, "ordered"):
            qc.last_week({"2027-03-31"})
        with self.assertRaises(qc.InvalidInput):
            qc.last_week("2027-02-30")
        with self.assertRaises(qc.InvalidInput):
            qc.holding(None, "2027-03-31")
        with self.assertRaises(qc.InvalidInput):
            qc.holding([{"date": "2027-01-01"}], "2027-06-30")
        with self.assertRaises(qc.InvalidInput):
            qc.holding([], "2027-03-31", explain=1)  # type: ignore[arg-type]

    def test_explanations_have_replayable_units_and_legal_sources(self) -> None:
        anchors = {
            "holding": "22",
            "price": "21",
            "last_week": "22",
            "surrender": "22",
            "repurchase": "23",
            "split": "24",
        }
        for name, params in CALLS.items():
            result = getattr(qc, name)(**params, explain=True)
            self.assertEqual(json.loads(json.dumps(result)), result)
            self.assertEqual(
                result["rule_url"],
                "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_"
                + anchors[name],
            )
        details = qc.serialize(qc.holding(IMPORTS, ["2027-03-31", "2027-06-30"], explain=True))
        self.assertTrue(details[0]["grace_quarter"])
        self.assertFalse(details[1]["grace_quarter"])
        for key, expected in {
            "rule": "Article 22(2)",
            "threshold_met": True,
            "quantity": 61,
            "certificates": 121,
            "percentage": 50,
            "rounding": "ceiling",
        }.items():
            self.assertEqual(details[1][key], expected)
        self.assertIn("convention", qc.serialize(qc.last_week("2027-06-30", explain=True)))
        self.assertEqual(qc.serialize(qc.price(AUCTIONS, "2027-04-14", explain=True))["value"], "83.00")
        self.assertEqual(qc.serialize(qc.price(AUCTIONS, "2027-04-14")), "83.00")
        self.assertEqual(qc.serialize(qc.surrender(IMPORTS, 2027))["deadline"], "2028-09-30")
        with self.assertRaises(qc.InvalidInput):
            qc.serialize(object())

    def test_schema_tracks_parameters_and_is_not_global_state(self) -> None:
        for name, kwargs in CALLS.items():
            spec = qc.schema(name)
            self.assertEqual(set(spec["properties"]), set(inspect.signature(getattr(qc, name)).parameters))
            self.assertLessEqual(set(spec["required"]), set(kwargs))
            self.assertEqual(json.loads(json.dumps(spec)), spec)
        qc.schema("holding")["properties"]["imports"]["items"]["properties"].clear()
        self.assertIn("mass_kg", qc.schema("holding")["properties"]["imports"]["items"]["properties"])
        with self.assertRaises(qc.InvalidInput):
            qc.schema("unknown")

    def test_table_columns_are_validated_before_conversion(self) -> None:
        class Frame:
            columns = ["date", "date"]

            def to_dict(self, orient: str) -> list[Any]:
                raise AssertionError("invalid columns cannot be read")

        with self.assertRaisesRegex(qc.InvalidInput, "duplicate"):
            qc.price(Frame(), "2027-04-14")
        Frame.columns = ["date"]
        with self.assertRaisesRegex(qc.InvalidInput, "mass_kg"):
            qc.holding(Frame(), "2027-04-01")

    def test_optional_real_table_adapters(self) -> None:
        try:
            pd = importlib.import_module("pandas")
            pl = importlib.import_module("polars")
            pa = importlib.import_module("pyarrow")
        except ImportError:
            self.skipTest("install pandas, polars and pyarrow separately to check real adapters")
        for factory in (pd.DataFrame, pl.DataFrame, pa.Table.from_pylist):
            self.assertEqual(qc.holding(factory(IMPORTS), "2027-05-02"), 61)
            batches = [factory(IMPORTS[:1]), factory(IMPORTS[1:])]
            self.assertEqual(qc.holding(batches, "2027-05-02"), [51, 61])
            self.assertEqual(qc.holding(batches, ["2027-04-01", "2027-06-01"]), [[51, 51], [51, 61]])
            self.assertEqual(qc.price(factory(AUCTIONS), "2027-04-14"), Decimal("83.00"))
            self.assertEqual(
                qc.split(factory(IMPORTS), 2027, quantity=200, purchased_on="2027-03-01"),
                qc.holding_split(IMPORTS, 2027, quantity=200, bought="2027-03-01"),
            )
