"""Compare each prepared query to a fresh run over the same observation log."""

from __future__ import annotations

import copy
import datetime as dt
import gc
import pickle
import random
import unittest
from concurrent.futures import ThreadPoolExecutor

import quant_cbam as qc


class PreparedTests(unittest.TestCase):
    def test_all_calls_and_explanations(self) -> None:
        rows = [qc.Import("2027-02-01", 60_000, 101), qc.Import("2027-05-01", 10_000, 20)]
        plans = [qc.Import("2027-05-01", 10_000, 30, known_on="2027-04-10")]
        auctions = [qc.Auction("2027-04-06", "80", 1000), qc.Auction("2027-04-08", "84", 3000)]
        days = ["2027-04-14", "2027-04-15", "2027-04-14"]
        book = qc.prepare(rows[:1], auctions=auctions, forecast=plans, holidays=["2027-06-30"]).append(rows[1:])
        gc.collect()
        self.assertIs(copy.copy(book), book)
        self.assertIs(copy.deepcopy(book), book)
        self.assertEqual(book.holding(days), [66] * 3)
        self.assertEqual(book.holding("2027-05-01"), 61)
        self.assertEqual(book.holding([]), [])
        self.assertEqual(book.price([]), [])
        self.assertEqual(book.holding_array(iter(days)).itemsize, 8)
        for explain in (True, False):
            self.assertEqual(
                book.holding(days, explain=explain), qc.holding(rows, days, forecast=plans, explain=explain)
            )
            self.assertEqual(book.price(days, explain=explain), qc.price(auctions, days, explain=explain))
            self.assertEqual(
                book.last_week("2027-06-23", explain=explain),
                qc.last_week("2027-06-23", holidays=["2027-06-30"], explain=explain),
            )
            self.assertEqual(
                book.surrender(2027, as_of=days, explain=explain), qc.surrender(rows, 2027, as_of=days, explain=explain)
            )
            self.assertEqual(
                book.split(2027, quantity=200, purchased_on=["2027-04-01", "2028-02-01"], explain=explain),
                qc.split(rows, 2027, quantity=200, purchased_on=["2027-04-01", "2028-02-01"], explain=explain),
            )
            self.assertEqual(
                book.repurchase(2027, purchased=200, as_of=days, explain=explain),
                qc.repurchase(rows, 2027, purchased=200, as_of=days, explain=explain),
            )

    def test_append_and_boundaries(self) -> None:
        rng = random.Random(2027)
        start = dt.date(2026, 1, 1)
        days = [start + dt.timedelta(days=i) for i in range(1461)]
        actual: list[qc.Import] = []
        plans: list[qc.Import] = []
        book = qc.prepare()
        for _ in range(5):
            chunk = []
            future = []
            for day in rng.sample(days, 60):
                chunk.append(
                    qc.Import(
                        day,
                        rng.randrange(15000),
                        rng.randrange(90),
                        known_on=day + dt.timedelta(days=rng.randrange(450)),
                    )
                )
                future.append(qc.Import(day, 10000, 42, known_on=day - dt.timedelta(days=60)))
            old = book
            book = old.append(chunk, forecast=future)
            checks = rng.sample(days, 50)
            self.assertEqual(old.holding(checks), qc.holding(actual, checks, forecast=plans))
            actual.extend(chunk)
            plans.extend(future)
            self.assertEqual(book.holding(checks), qc.holding(actual, checks, forecast=plans))
            for date in [None, "2027-09-30", "2028-10-31", "2029-02-01", "2031-03-01"]:
                self.assertEqual(
                    book.surrender([2026, 2027, 2028], as_of=date), qc.surrender(actual, [2026, 2027, 2028], as_of=date)
                )
                self.assertEqual(
                    book.split(2027, purchased_on="2028-01-05", quantity=9999, as_of=date),
                    qc.split(actual, 2027, purchased_on="2028-01-05", quantity=9999, as_of=date),
                )
            self.assertEqual(
                book.repurchase(2027, purchased=9999, as_of=checks),
                qc.repurchase(actual, 2027, purchased=9999, as_of=checks),
            )

    def test_sorted_lane_boundaries_and_slow_fallback(self) -> None:
        for n in [511, 512, 513, 1024]:
            rows = [qc.Import("2027-01-01", 100, (1 << 55) - 1)] * n
            if n <= 512:
                self.assertEqual(qc.prepare(rows).holding("2027-04-01"), qc.required_holding(rows, "2027-04-01"))
            else:
                with self.assertRaises(qc.InvalidInput):
                    qc.prepare(rows).holding("2027-04-01")
        rows = [qc.Import("2027-01-02", 100, 3)] * 512 + [qc.Import("2027-01-01", 1, 1 << 55)]
        self.assertEqual(qc.prepare(rows).holding("2027-04-01"), (512 * 3 + (1 << 55)) // 2)
        early = qc.prepare([qc.Import("1000-01-01", 100000, 3), qc.Import("9999-01-01", 100000, 5)])
        self.assertEqual(early.holding(["1000-04-01", "2028-02-29", "9999-12-31"]), [0, 0, 3])

    def test_snapshot_ownership_and_errors(self) -> None:
        rows = [qc.Import("2027-02-01", 60_000, 101)]
        book = qc.prepare(rows)
        rows.clear()
        days = [dt.date(2027, 4, 1)] * 3
        values = book.holding_array(days)
        values[0] = 0
        self.assertEqual(book.holding(days), [51] * 3)
        with ThreadPoolExecutor(max_workers=4) as pool:
            self.assertEqual(list(pool.map(book.holding, days * 100)), [51] * 300)
        with self.assertRaises(qc.InvalidInput):
            book.append(forecast=[qc.Import("2027-06-30", 1, 1, known_on="2027-07-01")])
        with self.assertRaises(qc.InvalidInput):
            book.holding_array("2027-04-01")
        with self.assertRaises(qc.InvalidInput):
            book.holding("bad")
        with self.assertRaises(qc.InvalidInput) as bad:
            book.holding(["2027-04-01", "bad"])
        self.assertEqual(bad.exception.detail["batch_index"], 1)
        with self.assertRaises(qc.InvalidInput) as bad:
            book.repurchase(2027, purchased=[100, 0], repurchased=1, as_of="2027-06-30", strict=True)
        self.assertEqual(bad.exception.detail["batch_index"], 1)
        caps = book.repurchase(2027, purchased=[100, 0], repurchased=1, as_of="2027-06-30")
        assert isinstance(caps, list)
        first, second = caps
        self.assertIsInstance(first, int)
        assert isinstance(second, qc.Refused)
        self.assertEqual((second.kind, second.detail["batch_index"]), ("InvalidInput", 1))

    def test_switch_years_with_different_forecast_coverage(self) -> None:
        rows = [qc.Import("2027-03-30", 51_000, 10), qc.Import("2029-03-31", 51_000, 20)]
        plans = [
            qc.Import("2028-06-30", 1, 40, known_on="2028-04-01"),
            qc.Import("2029-06-30", 1, 30, known_on="2029-04-01"),
        ]
        book = qc.prepare(rows, forecast=plans)
        dates = ["2029-04-01", "2029-06-30", "2027-05-05", "2028-04-01", "2030-04-01", "2029-04-02"]
        self.assertEqual(book.holding(dates), [25, 10, 5, 0, 0, 25])
        updated = book.append([qc.Import("2029-05-01", 1, 4)])
        self.assertEqual(updated.holding(dates), [25, 12, 5, 0, 0, 25])
        self.assertEqual(book.holding(dates), [25, 10, 5, 0, 0, 25])

    def test_ordinary_holding_takes_batches(self) -> None:
        a = qc.Import("2027-01-12", 50_000, 7)
        b = qc.Import("2027-03-30", 1, 2, known_on="2027-04-10")
        plan = qc.Import("2027-06-01", 20, 30, known_on="2027-04-01")
        days = ["2027-04-09", "2027-04-10", "2027-06-01"]
        batches = [[a], [b], []]
        forecasts = [[], [], [plan]]
        expected = [[0, 0, 0], [0, 5, 5], [0, 20, 5]]
        self.assertEqual(qc.holding(batches, iter(days), forecast=forecasts), expected)
        self.assertEqual(qc.holding(batches, days[1], forecast=forecasts), [0, 5, 20])
        self.assertEqual(qc.holding(batches, [], forecast=forecasts), [[], [], []])
        self.assertEqual(qc.holding([a, b], days[1], forecast=forecasts), [5, 5, 20])
        self.assertEqual(qc.holding(batches, days[1], forecast=[plan]), [0, 20, 20])
        self.assertEqual(
            qc.holding([[a], [b]], days, explain=True),
            [qc.holding([a], days, explain=True), qc.holding([a, b], days, explain=True)],
        )
        self.assertEqual(qc.holding([[a, b]], days[1], explain=True), [qc.holding([a, b], days[1], explain=True)])
        batches[0] = []
        self.assertEqual(qc.holding(batches, days[1]), [0, 0, 0])

    def test_stream_is_lazy_and_reports_errors_in_position(self) -> None:
        from collections.abc import Iterator

        seen = []

        def inputs() -> Iterator[list[qc.Import]]:
            for i in range(3):
                seen.append(i)
                yield [qc.Import("2027-01-01", 60_000, 10)]

        result = qc.holding(inputs(), "2027-04-01")
        assert isinstance(result, Iterator)
        self.assertEqual(next(result), 5)
        self.assertEqual(seen, [0])
        self.assertEqual(list(result), [10, 15])
        empty: list[qc.Import] = []
        for actuals, plans in [([empty, empty], [empty]), ([empty], [empty, empty])]:
            with self.assertRaises(qc.InvalidInput) as exc:
                qc.holding(actuals, "2027-04-01", forecast=plans)
            self.assertEqual(exc.exception.detail["update_index"], 1)
        with self.assertRaises(qc.InvalidInput) as exc:
            qc.holding([[], [{"date": "bad", "mass_kg": 100, "certificates": 1}]], "2027-04-01")
        self.assertEqual(exc.exception.detail["update_index"], 1)
        self.assertEqual(exc.exception.detail["row"], 0)


class ScalarParity(unittest.TestCase):
    def test_september_shipment_changes_the_cap_and_excess_at_risk(self) -> None:
        purchase = "2027-12-17"
        for arrival, minimum, cap, risk in (("2027-09-30", 51, 51, 0), ("2027-10-01", 0, 0, 50)):
            rows = [qc.Import("2027-05-12", 49_000, 80), qc.Import(arrival, 11_000, 21)]
            book = qc.prepare(rows)
            self.assertEqual(book.holding(purchase), minimum)
            self.assertEqual(book.repurchase(2027, purchased=120, as_of=purchase), cap)
            sizes = [120, min(120, 70 + cap)]
            lots = book.split(2027, quantity=sizes, purchased_on=purchase, declared=70, as_of=purchase)
            self.assertEqual(
                lots, [qc.holding_split(rows, 2027, quantity=n, bought=purchase, declared=70) for n in sizes]
            )
            assert isinstance(lots, list)
            for lot, expected in zip(lots, [risk, 0]):
                assert isinstance(lot, qc.HoldingSplit)
                self.assertEqual(lot.at_risk, expected)

    def test_supplied_rows_keep_forecasts_and_ignore_reporting_dates(self) -> None:
        rows = [
            qc.Import("2027-03-31", 50_001, 41, known_on="2029-01-01"),
            qc.Import("2027-06-30", 1, 22, known_on="2027-08-05"),
            qc.Import("2027-07-01", 1, 8),
            qc.Import("2028-02-29", 50_001, 10),
            qc.Import("2028-10-31", 1, 4),
            qc.Import("2028-11-01", 1, 40),
        ]
        data = qc.Obligation(rows)
        self.assertEqual(qc.required_holding(data, "2027-04-01"), 32)
        self.assertEqual(qc.prepare(data).holding("2027-04-01"), 0)
        self.assertEqual(qc.surrender_due(data, 2027).certificates, 71)
        self.assertEqual(qc.repurchase_cap(data, 2027, bought=100, as_of="2027-04-01"), 21)
        split = qc.holding_split(data, 2027, quantity=100, bought="2028-09-30")
        self.assertEqual((split.surrendered, split.refundable, split.at_risk), (71, 7, 22))
        self.assertEqual(split, qc.holding_split(rows, 2027, quantity=100, bought="2028-09-30"))
        for book in (copy.deepcopy(data), pickle.loads(pickle.dumps(data))):
            self.assertEqual(book, data)
            self.assertEqual(qc.required_holding(book, "2027-04-01"), 32)
        rows[0] = qc.Import("2027-03-31", 1, 41)
        self.assertEqual(qc.required_holding(rows, "2027-04-01"), 0)
        self.assertEqual(qc.required_holding(data, "2027-04-01"), 32)

    def test_scalar_index_matches_all_days_and_refusals(self) -> None:
        start = dt.date(2028, 1, 1)
        dates = [start + dt.timedelta(days=i) for i in range(366)]
        rows = [qc.Import(d, 1000, 1 + (i % 8), known_on="2030-01-01") for i, d in enumerate(dates)]
        book = qc.Obligation(rows)
        with ThreadPoolExecutor(max_workers=4) as pool:
            observed = list(pool.map(lambda d: qc.required_holding(book, d), dates))
        self.assertEqual(observed, [qc.required_holding(rows, d) for d in dates])
        for d in dates:
            self.assertEqual(
                qc.repurchase_cap(book, 2028, bought=500, as_of=d), qc.repurchase_cap(rows, 2028, bought=500, as_of=d)
            )
        errors = []
        for source in (rows, book):
            with self.assertRaises(qc.InvalidInput) as error:
                qc.repurchase_cap(source, 2028, bought=10, as_of=dates[-1], repurchased=11)
            errors.append(error.exception.detail)
        self.assertEqual(errors[0], errors[1])
        self.assertNotIn("batch_index", errors[0])
        huge = [qc.Import("2027-01-01", 2**63 - 1, 1)] * 3
        for data in (huge, qc.Obligation(huge)):
            with self.assertRaisesRegex(qc.InvalidInput, "add up"):
                qc.required_holding(data, "2027-05-01")
            with self.assertRaisesRegex(qc.InvalidInput, "add up"):
                qc.surrender_due(data, 2027)
            with self.assertRaisesRegex(qc.InvalidInput, "add up"):
                qc.holding_split(data, 2027, quantity=10, bought="2027-03-01")

    def test_sorted_prices_match_unsorted_history_and_see_edits(self) -> None:
        start = dt.date(2026, 12, 21)
        rows = [
            qc.Auction(start + dt.timedelta(weeks=i, days=j), str(70 + i + j), j + 1) for i in range(15) for j in (0, 3)
        ]
        for offset in range(15, 108):
            day = start + dt.timedelta(days=offset)
            holidays = ["2027-02-01"]
            self.assertEqual(
                qc.price_in_force(rows, day, holidays=holidays), qc.price_in_force(rows[::-1], day, holidays=holidays)
            )
        earlier = qc.price_in_force(rows, "2027-01-12")
        rows[4] = qc.Auction("2027-01-04", "35", 500)
        changed = qc.price_in_force(rows, "2027-01-12")
        self.assertNotEqual(changed.value, earlier.value)
        self.assertEqual(changed, qc.price_in_force(pickle.loads(pickle.dumps(rows)), "2027-01-12"))
        rows.insert(5, rows[4])
        with self.assertRaises(qc.InvalidInput) as error:
            qc.price_in_force(rows, "2027-01-12")
        self.assertEqual(error.exception.detail["row"], 5)

    def test_annual_interleaved_years_late_disclosure_and_purchase_vintage(self) -> None:
        start = dt.date(2027, 1, 1)
        rng = random.Random(981)
        rows = [
            qc.Import("2027-09-30", 50_000, 5),
            qc.Import("2027-10-01", 1, 30),
            qc.Import("2027-09-30", 1, 10, known_on="2028-02-29"),
            qc.Import("2028-06-10", 51_000, 55, known_on="2028-11-10"),
            qc.Import("2028-11-01", 2000, 50_000),
        ]
        for _ in range(40):
            day = start + dt.timedelta(days=rng.randrange(365, 800))
            rows.append(qc.Import(day, 100, 1, known_on=day + dt.timedelta(days=rng.randrange(410))))
        book = qc.prepare(rows[:3], forecast=[qc.Import("2027-06-01", 100000, 500, known_on=start)]).append(rows[3:])
        days = [start + dt.timedelta(days=i) for i in (272, 273, 424, 423, 669, 670, 679, 680, 1000, 273)]
        for at in days:
            visible = [r for r in rows if max(r.date, r.known_on or r.date) <= at]
            for declared in [None, 0, 57]:
                self.assertEqual(
                    book.surrender(2027, as_of=at, declared=declared),
                    qc.surrender_due(visible, 2027, declared=declared),
                )
                for bought in ("2027-05-01", "2028-04-01"):
                    self.assertEqual(
                        book.split(2027, quantity=300, purchased_on=bought, declared=declared, as_of=at),
                        qc.holding_split(visible, 2027, quantity=300, bought=bought, declared=declared),
                    )
            self.assertEqual(
                book.repurchase(2027, purchased=200, repurchased=2, as_of=at),
                qc.repurchase_cap(visible, 2027, bought=200, repurchased=2, as_of=at),
            )

    def test_weekly_prices_and_holidays_against_one_day_at_a_time(self) -> None:
        start = dt.date(2027, 1, 4)
        holidays = ["2027-01-25", "2027-03-31", "2027-03-24"]
        rows = [qc.Auction(start + dt.timedelta(weeks=w), str(70 + w), 1) for w in range(15)]
        days = [start + dt.timedelta(days=i) for i in range(8, 102)]
        days = days[::-1] + days[::4]
        book = qc.prepare(auctions=rows, holidays=holidays)
        expected = [qc.price_in_force(rows, d, holidays=holidays) for d in days]
        self.assertEqual(book.price(days), [p.value for p in expected])
        self.assertEqual(book.last_week(days), [qc.last_week_of_quarter(d, holidays=holidays) for d in days])
        for d, p in zip(days, expected):
            detail = book.price(d, explain=True)
            self.assertIsInstance(detail, dict)
            assert isinstance(detail, dict)
            self.assertEqual(detail["source_week"], p.source_week)
        # Duplicate outcomes in a future week must not contaminate a valid earlier answer.
        invalid = qc.prepare(auctions=[*rows, rows[-1]])
        self.assertEqual(invalid.price("2027-01-12"), 70)
        with self.assertRaises(qc.InvalidInput) as error:
            invalid.price(["2027-01-12", "2027-04-21"], strict=True)
        self.assertEqual(error.exception.detail["batch_index"], 1)
        both = invalid.price(["2027-01-12", "2027-04-21"])
        assert isinstance(both, list)
        kept, refused = both
        self.assertEqual(kept, 70)
        assert isinstance(refused, qc.Refused)
        self.assertEqual(refused.detail, error.exception.detail)
        quiet = qc.prepare(auctions=rows[:1], no_auction_weeks=["2027-01-11"])
        self.assertEqual(quiet.price(["2027-01-19", "2027-01-20"]), [70, 70])
        with self.assertRaises(qc.MissingAuction):
            quiet.price("2027-01-27")

    def test_market_shortcut_and_fallback_match_scalar_evidence(self) -> None:
        rng = random.Random(1775)
        start = dt.date(2026, 12, 14)

        def day(offset: int) -> dt.date:
            return start + dt.timedelta(days=offset)

        for trial in range(9):
            holidays = rng.sample([day(i) for i in range(140)], 15)
            rows = []
            quiet = []
            for week in range(20):
                event = rng.randrange(7)
                if event == 0:
                    if rng.randrange(2):
                        quiet.append(day(week * 7))
                    continue
                for offset in rng.sample(range(5), rng.randint(1, 4)):
                    price = None if event == 1 else str(rng.randint(55, 95))
                    rows.append(qc.Auction(day(week * 7 + offset), price, rng.randint(5, 300), cancelled=event == 1))
            rng.shuffle(rows)
            if trial % 3 == 1:
                rows.append(qc.Auction(day(140), None, 1))
            if trial % 3 == 2:
                rows.append(rows[0])
            book = qc.prepare(auctions=rows, holidays=holidays, no_auction_weeks=quiet)
            for i in rng.sample(range(18, 152), 90):
                at = day(i)
                try:
                    scalar = qc.price_in_force(rows, at, holidays=holidays, no_auction_weeks=quiet)
                except qc.QuantCbamError as error:
                    with self.assertRaises(type(error)) as failed:
                        book.price(at, explain=True)
                    detail = {k: v for k, v in failed.exception.detail.items() if k != "batch_index"}
                    self.assertEqual(detail, error.detail)
                else:
                    result = book.price(at, explain=True)
                    assert isinstance(result, dict)
                    for key, value in qc.serialize(scalar).items():
                        self.assertEqual(result[key], value)
