"""Dated accounts against independent single books and hand calculations."""

import json
import random
import unittest
from datetime import date, timedelta
from decimal import Decimal

import quant_cbam as qc


def item(account, record="base", qty=40, kg=60000, day="2027-01-02", known=None):
    return dict(account_id=account, record_id=record, date=day, mass_kg=kg, certificates=qty, known_on=known or day)


def portfolio(rows, **kwargs):
    return qc.prepare(rows, by="account_id", key="record_id", **kwargs)


class Histories(unittest.TestCase):
    def test_bad_cells_in_interleaved_groups(self):
        b = portfolio([item("a"), item("b")])
        ids = ["a", "b", "a", "b"]
        day = "2027-04-01"
        bad = [day, day, "2027-02-30", day]
        for answers in (
            b.holding(bad, account_id=ids),
            b.holding(bad, account_id=ids, explain=True),
            b.holding(day, account_id=ids, balance=[1, 2, -1, 3]),
            b.surrender([2027, 2027, 2025, 2027], account_id=ids),
            b.repurchase(2027, account_id=ids, purchased=[10, 10, -1, 10], as_of=day),
            b.split(2027, account_id=ids, quantity=1, purchased_on=[day, day, "2027-01-31", day]),
        ):
            self.assertEqual([isinstance(x, qc.Refused) for x in answers], [False, False, True, False])
            self.assertEqual(answers[2].error.detail["batch_index"], 2)
            self.assertEqual(answers[2].error.detail["account_id"], "a")
        with self.assertRaises(qc.InvalidInput) as caught:
            b.holding(bad, account_id=["a", "missing", "a", "b"], strict=True)
        self.assertEqual(caught.exception.detail["batch_index"], 1)
        with self.assertRaises(qc.InvalidInput) as caught:
            b.holding(bad, account_id=ids, balance=[-1, 1, 1, 1], strict=True)
        self.assertEqual(caught.exception.detail["batch_index"], 0)
        self.assertIsInstance(b.holding(day, account_id=["", "a"])[0], qc.Refused)

    def test_blank_disclosure_never_advances_a_report(self):
        for blank in (None, float("nan"), ""):
            row = dict(item("a"), known_on=blank)
            for prepare in (qc.prepare, portfolio):
                with self.assertRaises(qc.InvalidInput):
                    prepare([row])
            with self.assertRaises(qc.InvalidInput):
                qc.prepare(events=[dict(action="authorise", date="2027-01-01", known_on=blank)])

    def test_statement_vs_standalone_and_grouped(self):
        row = item("a", qty=41)
        for bought in [2, 21, 50]:
            events = [
                dict(action="authorise", date="2026-01-02", account_id="a"),
                dict(action="buy", date="2027-03-02", quantity=bought, lot=10, account_id="a"),
            ]
            book = qc.prepare([row], events=events)
            grouped = qc.prepare([row], events=events, by="account_id")
            days = ["2027-04-01", "2029-10-31", "2029-11-01", "2027-04-01"]
            expected = qc.repurchase([row], 2027, purchased=bought, as_of=days)
            self.assertEqual(expected, [min(21, bought), min(21, bought), 0, min(21, bought)])
            for b, opts in ((book, {}), (grouped, dict(account_id="a"))):
                statements = b.account(days, import_year=2027, vintage=2027, **opts)
                self.assertEqual([s["remaining_cap"] for s in statements], expected)
                self.assertEqual(b.repurchase(2027, purchased=bought, as_of=days, **opts), expected)
        with self.assertRaises(qc.InvalidInput):
            qc.split_lots([row], 2027, lots=[("2027-01-31", 70)], choice="fifo")
        self.assertTrue(qc.split_lots([row], 2027, lots=[("2027-02-01", 70)], choice="fifo"))

    def test_revision_order_matches_explicit_snapshots(self):
        first = qc.Auction("2027-04-06", "80", 10)
        later = qc.Auction("2027-04-06", "85", 10, known_on="2027-04-15")
        book = qc.prepare(auctions=[later, first])
        days = ["2027-04-15", "2027-04-13", "2027-04-16", "2027-04-14"]
        expected = [
            qc.price([qc.Auction("2027-04-06", "85" if d >= days[0] else "80", 10)], d, explain=True) for d in days
        ]
        self.assertEqual(book.price(days, explain=True), expected)
        delayed = qc.prepare(auctions=[later])
        self.assertIsInstance(delayed.price(days)[1], qc.Refused)

    def test_every_day_in_ten_books(self):
        days = [date(2027, 1, 1) + timedelta(days=i) for i in range(365)]
        names = ["01", "1", *range(8)]
        rows = [item(a, qty=i * 2 + 1, kg=30000 if i < 2 else 60000) for i, a in enumerate(names)]
        expected = [x for row in rows for x in qc.prepare([row]).holding(days)]
        for shuffle in (False, True):
            if shuffle:
                random.Random(381).shuffle(rows)
            books = portfolio(rows)
            ids = [a for a in names for _ in days]
            self.assertEqual(books.holding_array(days * 10, account_id=ids).tolist(), expected)
            self.assertEqual(books.holding("2027-04-01", account_id=names), [0, 0, 3, 4, 5, 6, 7, 8, 9, 10])
            self.assertEqual(len(books.accounts), 10)
            all_results = books.holding_all(iter(days))
            self.assertEqual([x for a in names for x in all_results[a]], expected)
            self.assertEqual(books.for_account(7).holding("2027-12-31"), 10)
        with self.assertRaises(qc.InvalidInput):
            books.holding("2027-04-01")
        with self.assertRaises(qc.InvalidInput):
            books.holding("2027-04-01", account_id=9)

    def test_revisions_across_quarters_and_years(self):
        a = item("a")
        old = portfolio([a, item("b")])
        current = old.append([item("a", qty=71, known="2027-05-01")])
        new = current.append(withdrawals=[dict(account_id="a", record_id="base", known_on="2027-07-01")])
        dates = ["2027-04-30", "2027-05-01", "2027-06-30", "2027-07-01"]
        self.assertEqual(old.holding(dates, account_id="a"), [20] * 4)
        self.assertEqual(new.holding(dates, account_id="a"), [20, 36, 36, 0])
        self.assertEqual(new.holding(dates, account_id="b"), [20] * 4)
        self.assertEqual(new.holding(dates, account_id="a", balance=21)[1]["shortfall"], 15)
        self.assertEqual(new.holding(dates, account_id="a", explain=True)[3]["prior_quarters_kg"], 0)
        next_year = current.append([item("a", qty=90, day="2028-01-01", known="2028-01-02")])
        self.assertEqual(
            [r.certificates for r in next_year.surrender(2027, account_id="a", as_of=["2028-01-01", "2028-01-02"])],
            [71, 0],
        )
        self.assertEqual(new.repurchase(2027, account_id="b", as_of="2028-06-30", purchased=60), 20)
        self.assertEqual(
            new.split(2027, account_id="b", purchased_on="2027-03-01", quantity=60),
            qc.prepare([item("b")]).split(2027, purchased_on="2027-03-01", quantity=60),
        )
        with self.assertRaises(qc.InvalidInput):
            old.append([a])
        with self.assertRaises(qc.InvalidInput):
            qc.prepare([a], by="account_id", key="account_id")

    def test_forecast_to_import_replaces_without_lookahead(self):
        base = item("a")
        plan = item("a", "sale", 20, 1, "2027-05-15", "2027-04-15")
        actual = item("a", "sale", 30, 1, "2027-05-01", "2027-05-03")
        days = ["2027-04-14", "2027-04-15", "2027-05-02", "2027-05-03", "2027-05-15"]
        book = portfolio([base, actual], forecast=[plan])
        self.assertEqual(book.holding(days, account_id="a"), [20, 30, 30, 35, 35])
        self.assertEqual(book.holding("2027-05-03", account_id="a", explain=True)["account_id"], "a")
        self.assertEqual(qc.prepare([base, base], by="account_id").holding(days, account_id="a"), [40] * 5)
        with self.assertRaises(qc.InvalidInput):
            portfolio([base], forecast=[dict(plan, known_on=plan["date"])])
        with self.assertRaises(qc.InvalidInput):
            portfolio([base], forecast=[qc.Import(plan["date"], 10, 5)])

    def test_dated_actions_and_expiry(self):
        events = [
            dict(action="authorise", date="2026-01-01"),
            dict(action="buy", date="2027-02-01", lot=1, vintage=2026, quantity=12),
            dict(action="declare", date="2027-03-01", quantity=10),
            dict(action="surrender", date="2027-09-30", quantity=10, lot=1, import_year=2026, vintage=2026),
            dict(action="repurchase", date="2027-10-31", quantity=1, lot=1, vintage=2026),
        ]
        b = qc.prepare([qc.Import("2026-01-02", 60000, 9)], events=events)
        before, declared, paid, returned, expired = b.account(
            ["2027-02-02", "2027-03-02", "2027-09-30", "2027-10-31", "2027-11-01"], import_year=2026, vintage=2026
        )
        self.assertEqual((before["due"], declared["due"], declared["reason"]), (9, 10, "surrender_pending"))
        self.assertEqual((paid["outstanding"], paid["eligible"]), (0, 2))
        self.assertEqual((returned["held"], returned["repurchased"]), (1, 1))
        self.assertEqual((expired["held"], expired["cancelled"]), (0, 1))
        invalid = b.append(events=[dict(events[-1], date="2027-11-01")])
        args = dict(import_year=2026, vintage=2026)
        answers = invalid.account(["2027-10-31", "2027-11-01"], **args)
        self.assertEqual(answers[0], returned)
        self.assertEqual(answers[1].error.detail["batch_index"], 1)
        with self.assertRaises(qc.InvalidInput):
            invalid.account(["2027-11-01"], strict=True, **args)
        with self.assertRaises(qc.InvalidInput):
            invalid.account("2027-11-01", **args)
        with self.assertRaises(qc.InvalidInput):
            b.append(events=[dict(action="transfer")])

    def test_auction_revisions_and_schedule(self):
        sales = [qc.Auction("2027-04-06", "85", 10, known_on="2027-04-15"), qc.Auction("2027-04-06", "80", 10)]
        days = ["2027-04-13", "2027-04-15"]
        b = qc.prepare(events=[], auctions=sales)
        self.assertEqual(b.price(days), [Decimal("80"), Decimal("85")])
        self.assertEqual(qc.price_in_force(sales, days[0]).value, Decimal("80"))
        self.assertEqual(b.working_day("2027-04-19", -1), date(2027, 4, 16))
        self.assertEqual(b.order_valid("2027-04-16", "2027-04-20", explain=True)["last_valid_fill"], "2027-04-19")
        info = b.last_week("2027-03-23", fill_lag=2, explain=True)
        self.assertEqual(
            (info["quarter_end"], info["latest_decision"], info["estimated_fill"]),
            ("2027-03-31", "2027-03-23", "2027-03-25"),
        )
        revisions = [qc.Published("2027-W14", "88", "2027-04-15"), qc.Published("2027-W14", "81", "2027-04-12")]
        answers = qc.fixing(iter(sales), ["2027-W14"] * 2, as_of=days, published=revisions)
        self.assertEqual([(x.computed_cents, x.published_cents) for x in answers], [(8000, 8100), (8500, 8800)])
        with self.assertRaises(qc.InvalidInput):
            qc.prepare(auctions=[sales[0]] * 2)
        with self.assertRaises(qc.InvalidInput):
            qc.prepare(auctions=[dict(date="2027-04-06", clearing_price="5", volume=1, known_on="2027-04-05")])

    def test_empty_registered_account_and_unknown_are_distinct(self):
        empty = qc.prepare(events=[])
        fields = dict(import_year=2027, vintage=2027)
        before = empty.account("2027-04-01", **fields)
        self.assertEqual(before["reason"], "no_inventory")
        for field in ("held", "due", "outstanding", "remaining_cap", "eligible", "shortfall", "required"):
            self.assertEqual(before[field], 0)
        future = empty.append(events=[dict(action="authorise", date="2027-04-02")])
        self.assertEqual(future.account("2027-04-01", **fields), before)
        with self.assertRaisesRegex(qc.InvalidInput, "Unknown account"):
            portfolio([]).account("2027-04-01", account_id="other", **fields)

    def test_json_preserves_integer_and_text_identity(self):
        book = portfolio([item(1, qty=20), item("1", qty=100), item("01", qty=4)])
        day = "2027-04-01"
        holdings = book.holding_all(day)
        self.assertEqual(holdings[1], 10)
        self.assertEqual(holdings["1"], 50)
        # A plain JSON object cannot represent these keys without losing one.
        with self.assertRaises(TypeError):
            json.dumps(holdings)
        result = json.loads(json.dumps(qc.serialize(holdings)))
        self.assertEqual(
            result,
            [{"account_id": 1, "holding": 10}, {"account_id": "1", "holding": 50}, {"account_id": "01", "holding": 2}],
        )
        detailed = qc.serialize(book.holding_all([day], explain=True))
        self.assertEqual(detailed[1]["holding"][0]["quantity"], 50)
        with self.assertRaises(qc.InvalidInput):
            qc.serialize(dict(holdings))
        self.assertEqual(qc.serialize(book.holding_array(day, account_id=["1", 1])), [50, 10])

    def test_unknown_account_refuses_its_own_row_across_methods(self):
        book = portfolio([item("a"), item("b", qty=22)])
        day = "2027-04-01"
        ids = ["b", "missing", "a", "b", "other"]
        results = book.holding(day, account_id=ids)
        self.assertEqual([results[i] for i in [0, 2, 3]], [11, 20, 11])
        for rows in (
            results,
            book.holding(day, account_id=ids, explain=True),
            book.holding(day, account_id=ids, balance=10),
            book.surrender(2027, account_id=ids),
            book.repurchase(2027, account_id=ids, as_of="2028-07-01", purchased=30),
            book.split(2027, account_id=ids, purchased_on=day, quantity=40),
            book.account(day, account_id=ids, import_year=2027, vintage=2027),
        ):
            converted = json.loads(json.dumps(qc.serialize(rows)))
            for i in (1, 4):
                self.assertIsInstance(rows[i], qc.Refused)
                self.assertEqual(rows[i].reason, "unknown_account")
                self.assertEqual(converted[i]["error"]["batch_index"], i)
                self.assertEqual(converted[i]["error"]["account_id"], ids[i])
            for i in (0, 2, 3):
                self.assertNotIsInstance(rows[i], qc.Refused)
        for ask in (
            lambda: book.holding(day, account_id=ids, strict=True),
            lambda: book.holding(day, account_id=ids, balance=10, strict=True),
            lambda: book.holding_array(day, account_id=ids),
        ):
            with self.assertRaises(qc.InvalidInput) as caught:
                ask()
            self.assertEqual(caught.exception.detail["batch_index"], 1)
        with self.assertRaises(qc.InvalidInput):
            book.holding(day, account_id="missing", balance=1)

    def test_refused_prices_serialize_independently_of_good_rows(self):
        sales = [qc.Auction("2027-04-06", "81.25", 100)]
        days = ["2027-04-13", "2026-12-24", "2027-04-13"]
        rows = qc.price(sales, days)
        encoded = json.loads(json.dumps(qc.serialize(rows)))
        self.assertEqual(encoded[0], "81.25")
        self.assertEqual(encoded[2], "81.25")
        error = encoded[1]["error"]
        self.assertEqual(error["kind"], "MissingFixing")
        self.assertEqual(error["reason"], "before_weekly_pricing")
        self.assertEqual(error["message"], rows[1].message)
        self.assertEqual(error["batch_index"], 1)
        self.assertEqual(qc.serialize(rows[1]), encoded[1])

    def test_masked_numeric_and_structured_rows_serialize(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("requires NumPy")
        sales = [qc.Auction("2027-04-06", "81.25", 100)]
        days = ["2027-04-13", "2026-12-24"]
        self.assertEqual(qc.serialize(qc.price_array(sales, days)), [8125, None])
        self.assertEqual(qc.serialize(qc.last_week_array(days)), qc.last_week(days))
        sample = qc.surrender_array([item("a")], [2027, 2027])
        sample.mask[1] = True
        encoded = json.loads(json.dumps(qc.serialize(sample)))
        self.assertEqual(encoded[0]["certificates"], 40)
        self.assertIsNone(encoded[1])
        with self.assertRaises(qc.InvalidInput):
            qc.serialize(np.array([3.5]))
