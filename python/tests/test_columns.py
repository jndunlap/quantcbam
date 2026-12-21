"""Check the optimized holding scan against a literal per-date calculation."""

from __future__ import annotations

import datetime as dt
import importlib
import random
import sys
import unittest
from array import array
from collections.abc import Iterator
from types import SimpleNamespace
from unittest.mock import patch

import quant_cbam as qc


class HoldingColumns(unittest.TestCase):
    def test_visibility_and_grace_over_years_and_quarters(self) -> None:
        rng = random.Random(101)
        start = dt.date(2026, 1, 1)
        days = [start + dt.timedelta(days=n) for n in range(1096)]
        actual, plans = [], []
        for _ in range(240):
            d = rng.choice(days)
            actual.append(
                qc.Import(
                    d, rng.randrange(3000), rng.randrange(200), known_on=d + dt.timedelta(days=rng.randrange(100))
                )
            )
            plans.append(
                qc.Import(
                    d, rng.randrange(3000), rng.randrange(200), known_on=d - dt.timedelta(days=rng.randrange(1, 130))
                )
            )
        rng.shuffle(days)
        days.extend(days[:10])
        answers = qc.serialize(qc.holding(actual, days, forecast=plans, explain=True))
        for d, answer in zip(days, answers):
            opening = dt.date(d.year, 1 + 3 * ((d.month - 1) // 3), 1)
            visible = [r for r in actual if r.date.year == d.year and r.date <= d and r.known_on and r.known_on <= d]
            prior = sum(r.mass_kg for r in visible if r.date < opening)
            visible.extend(
                r
                for r in plans
                if r.date.year == d.year
                and (r.date.month - 1) // 3 == (d.month - 1) // 3
                and r.known_on
                and r.known_on <= d < r.date
            )
            base = sum(r.certificates for r in visible)
            self.assertEqual(
                (answer["quantity"], answer["certificates"], answer["mass_kg"], answer["prior_quarters_kg"]),
                (
                    (base + 1) // 2 if d.year >= 2027 and prior > 50_000 else 0,
                    base,
                    sum(r.mass_kg for r in visible),
                    prior,
                ),
                d,
            )

    def test_threshold_and_overflow(self) -> None:
        for kg, quantity in [(50_000, 0), (50_001, 2)]:
            rows = [qc.Import("2027-03-31", kg, 3)]
            self.assertEqual(qc.holding(rows, ["2027-04-01", "2027-03-31"]), [quantity, 0])
        with self.assertRaises(qc.InvalidInput) as error:
            qc.holding([qc.Import("2027-02-01", 2**63 - 1, 1)] * 3, ["2027-01-31", "2027-04-01"])
        self.assertEqual(error.exception.detail["batch_index"], 1)
        for invalid in ("not-a-date", {"2027-01-01"}):
            with self.assertRaises(qc.InvalidInput):
                qc.holding([], invalid)

    def test_column_only_reader_without_numpy(self) -> None:
        # A minimal Arrow-like source. Only selected columns may be materialized.
        class Column:
            num_chunks = 1
            null_count = 0

            def __init__(self, name: str, values: list[int]) -> None:
                self.type = "date32[day]" if name == "date" else "int64"
                self.values = values

            def chunk(self, index: int) -> Column:
                return self

            def view(self, dtype: str) -> Column:
                return self

            def to_numpy(self, *, zero_copy_only: bool) -> None:
                raise ImportError("NumPy unavailable")

            def to_pylist(self) -> list[int]:
                return self.values

        class Table:
            column_names = ["date", "mass_kg", "certificates", "unused"]
            values = {"date": [20819, 20909], "mass_kg": [50_001, 2], "certificates": [7, 2]}

            def __len__(self) -> int:
                return 2

            def __getitem__(self, name: str) -> Column:
                return Column(name, self.values[name])

            def to_pylist(self) -> None:
                raise AssertionError("do not expand rows")

        self.assertEqual(qc.holding(Table(), ["2027-03-31", "2027-04-01"]), [0, 5])
        Column.null_count = 1
        Table.values["date"] = ["2027-01-01", "2027-04-01"]  # type: ignore[list-item]
        self.assertEqual(qc.holding(Table(), "2027-04-01"), 5)

    def test_polars_and_arrow_dates_with_a_timezone_are_refused(self) -> None:
        try:
            pl = importlib.import_module("polars")
            pa = importlib.import_module("pyarrow")
        except ImportError:
            self.skipTest("requires optional table libraries")
        when = [dt.datetime(2027, 2, 1, 12), dt.datetime(2027, 5, 1, 12)]
        frame = pl.DataFrame({"date": when, "mass_kg": [60_000, 10_000], "certificates": [101, 20]})
        self.assertEqual(qc.holding(frame, "2027-05-02"), 61, "naive datetimes keep their date")
        aware = frame.with_columns(pl.col("date").dt.replace_time_zone("America/New_York"))
        for source in (aware, aware.to_arrow()):
            with self.assertRaisesRegex(qc.InvalidInput, "with a timezone") as error:
                qc.holding(source, "2027-05-02")
            self.assertEqual((error.exception.detail["row"], error.exception.detail["column"]), (0, "date"))
        self.assertIsInstance(aware.to_arrow(), pa.Table)
        local = aware.with_columns(pl.col("date").dt.convert_time_zone("Europe/Brussels").dt.date())
        self.assertEqual(qc.holding(local, "2027-05-02"), 61)

    def test_parallel_input_and_first_bad_row(self) -> None:
        try:
            pl = importlib.import_module("polars")
            pa = importlib.import_module("pyarrow")
        except ImportError:
            self.skipTest("requires optional table libraries")
        size = 250_005
        idx = pl.int_range(0, size, eager=True)
        frame = pl.DataFrame({"date": dt.date(2027, 2, 1), "mass_kg": idx * 0 + 1, "certificates": idx * 0 + 3})
        cases = [
            frame,
            pl.concat([frame[:10], frame[10:]], rechunk=False),
            frame.with_columns(pl.col("mass_kg").cast(pl.Int32)),
            pa.concat_tables([frame[:10].to_arrow(), frame[10:].to_arrow()]),
        ]
        for source in cases:
            self.assertEqual(qc.holding(source, ["2027-03-31", "2027-04-01"]), [0, (size * 3 + 1) // 2])
        late = frame.with_columns(known_on=pl.lit(dt.date(2027, 4, 10)))
        self.assertEqual(qc.holding(late, ["2027-04-09", "2027-04-10"]), [0, (size * 3 + 1) // 2])
        invalid = frame.with_columns(mass_kg=pl.when(idx.is_in([90_000, 220_000])).then(-1).otherwise(1).cast(pl.Int64))
        with self.assertRaises(qc.InvalidInput) as error:
            qc.holding(invalid, "2027-04-01")
        self.assertEqual(error.exception.detail["row"], 90_000)

    def test_pandas_dates_and_counts_stay_columnar(self) -> None:
        try:
            pd = importlib.import_module("pandas")
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("requires pandas")
        from quant_cbam._buffers import _borrow

        frame = pd.DataFrame(
            {
                "date": pd.to_datetime(["2027-03-31 23:59", "2027-04-01 00:01", "2027-04-02 18:00"]),
                "mass_kg": np.array([50_001, 2, 3], dtype=np.int32),
                "certificates": np.array([7, 0, 4], dtype=np.uint16),
            },
            index=[15, 19, 2],
        ).iloc[::2]
        days = pd.date_range("2027-03-31", periods=3)
        for unit in ("s", "ms", "us", "ns"):
            data = frame.astype({"date": f"datetime64[{unit}]"})
            self.assertIsNotNone(_borrow(data, list(data.columns)))
            self.assertEqual(qc.holding(data, days), [0, 4, 6])
            book = qc.prepare(data)
            self.assertEqual(book.holding_array(days).tolist(), [0, 4, 6])
            self.assertEqual(book.holding_array(days.to_numpy()[::-1]).tolist(), [6, 4, 0])
            self.assertEqual(book.holding_array(days[:0]).tolist(), [])
        with patch.object(pd.DataFrame, "_get_column_array", None, create=True):
            self.assertEqual(qc.prepare(frame).holding(days), [0, 4, 6])
        late = frame.assign(known_on=pd.to_datetime(["2027-04-02", "2027-04-02"]))
        self.assertEqual(qc.holding(late, days), [0, 0, 6])
        plans = frame.iloc[1:].assign(known_on=pd.Timestamp("2027-04-01"))
        self.assertEqual(qc.prepare(frame).append(forecast=plans).holding(days), [0, 6, 6])
        # A column with a timezone is refused, its day depending on the timezone; its local dates are not.
        local = frame.assign(date=frame.date.dt.tz_localize("America/New_York"))
        with self.assertRaisesRegex(qc.InvalidInput, "with a timezone") as error:
            qc.holding(local, days)
        self.assertEqual((error.exception.detail["row"], error.exception.detail["column"]), (0, "date"))
        with self.assertRaisesRegex(qc.InvalidInput, "with a timezone"):
            qc.prepare(local)
        self.assertEqual(qc.holding(local.assign(date=local.date.dt.tz_localize(None)), days), [0, 4, 6])
        self.assertEqual(qc.holding(local.assign(date=local.date.dt.date), days), [0, 4, 6])
        for bad in [
            frame.assign(date=[frame.date.iloc[0], pd.NaT]),
            frame.assign(mass_kg=pd.array([1, None], dtype="Int64")),
            frame.assign(certificates=[1, -1]),
        ]:
            with self.assertRaises(qc.InvalidInput) as error:
                qc.prepare(bad)
            self.assertEqual(error.exception.detail["row"], 1)
        with self.assertRaises(qc.InvalidInput) as error:
            qc.prepare(frame).holding_array(np.array(["2027-01-01", "NaT"], dtype="datetime64[D]"))
        self.assertEqual(error.exception.detail["batch_index"], 1)

    def test_buffer_width_and_length_before_ffi(self) -> None:
        from quant_cbam._buffers import _checked

        days = array("i", [20819])
        counts = array("q", [1])
        self.assertIs(_checked(days, True, 1, None), days)
        self.assertIs(_checked(counts, False, 1, None), counts)
        self.assertIsNone(_checked(days, False, 1, None))
        self.assertIsNone(_checked(counts, True, 1, None))
        self.assertIsNone(_checked(days, True, 2, None))
        self.assertIsNone(_checked([1], False, 1, None))

    def test_chunked_polars_fallback_without_numpy(self) -> None:
        # Simulate a fragmented frame on a Polars installation without NumPy.
        # The reader must cast the logical date before extracting physical days.
        class Series:
            def __init__(self, dtype: str, values: list[int], chunks: int = 2):
                self.dtype, self.values, self.chunks = dtype, values, chunks

            def __iter__(self) -> Iterator[dt.date]:
                raise AssertionError("unexpected row iteration")

            def null_count(self) -> int:
                return 0

            def n_chunks(self) -> int:
                return self.chunks

            def rechunk(self) -> Series:
                return Series(self.dtype, self.values, 1)

            def cast(self, dtype: str) -> Series:
                return Series(dtype, self.values, self.chunks)

            def to_numpy(self, *, allow_copy: bool) -> None:
                raise ImportError("no NumPy")

            def to_list(self) -> list[int]:
                if self.chunks != 1 or self.dtype not in ("Int32", "Int64"):
                    raise AssertionError("expected a single integer chunk")
                return self.values

            def __len__(self) -> int:
                return len(self.values)

        class Frame:
            columns = ("certificates", "date", "mass_kg")

            def __len__(self) -> int:
                return 2

            def get_column(self, name: str) -> Series:
                return {
                    "certificates": Series("UInt16", [7, 2]),
                    "mass_kg": Series("Int64", [50001, 2]),
                    "date": Series("Date", [20908, 20909]),
                }[name]

            def to_dicts(self) -> None:
                raise AssertionError("unexpected row conversion")

        types = ("Date", "Int8", "Int16", "Int32", "Int64", "UInt8", "UInt16", "UInt32")
        pl = SimpleNamespace(DataFrame=Frame, Series=Series, **{k: k for k in types})
        with patch.dict(sys.modules, {"polars": pl, "numpy": None}):
            book = qc.prepare(Frame())
            self.assertEqual(book.holding_array(Series("Date", [20908, 20909])).tolist(), [0, 5])
            self.assertEqual(qc.holding(Frame(), "2027-04-01"), 5)

    def test_certificate_column_migration(self) -> None:
        hint = "holding_base is now called certificates"
        old = {"date": "2027-01-01", "mass_kg": 50_001, "holding_base": 7}
        with self.assertRaisesRegex(qc.InvalidInput, hint):
            qc.prepare([old])
        with self.assertRaisesRegex(qc.InvalidInput, hint):
            qc.holding([], "2027-06-30", forecast=[{**old, "known_on": "2026-12-20"}])
        row = qc.Import(date="2027-01-01", mass_kg=50_001, certificates=7)
        book = qc.prepare([row])
        self.assertEqual(book.holding("2027-06-30"), 4)
        detail = book.holding("2027-06-30", explain=True)
        assert isinstance(detail, dict)
        self.assertEqual(detail["certificates"], 7)
        self.assertNotIn("holding_base", detail)
        self.assertEqual(book.repurchase(2027, purchased=10, as_of=["2029-10-31", "2029-11-01"]), [4, 0])

    def test_old_column_in_numpy_table_append_or_batch(self) -> None:
        try:
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("requires NumPy")
        hint = "holding_base is now called certificates"
        days = ["2027-04-01"]
        old = dict(date=np.array([20819], np.int32), mass_kg=np.array([50001]), holding_base=np.array([7]))
        current = dict(date=old["date"], mass_kg=old["mass_kg"], certificates=old["holding_base"])
        book = qc.prepare(current)
        self.assertEqual(book.holding(days), [4])
        with self.assertRaisesRegex(qc.InvalidInput, hint) as error:
            book.append(old)
        self.assertEqual(error.exception.detail["column"], "certificates")
        with self.assertRaisesRegex(qc.InvalidInput, hint) as error:
            qc.holding_array([current, old], days)
        self.assertEqual(error.exception.detail["update_index"], 1)
        with self.assertRaisesRegex(qc.InvalidInput, hint):
            qc.prepare(forecast=dict(old, known_on=old["date"] - 1))
        with self.assertRaisesRegex(qc.InvalidInput, hint):
            qc.surrender(old, 2027)
        with self.assertRaises(qc.InvalidInput) as error:
            book.append(dict(current, certificates=np.array([-1])))
        self.assertEqual(error.exception.detail["column"], "certificates")
        for library in ("pandas", "polars", "pyarrow"):
            try:
                mod = importlib.import_module(library)
            except ImportError:
                continue
            frame = mod.table(old) if library == "pyarrow" else mod.DataFrame(old)
            with self.assertRaisesRegex(qc.InvalidInput, hint):
                qc.prepare(frame)

    def test_numpy_batches_match_fresh_scans(self) -> None:
        try:
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("requires NumPy")
        rng = np.random.default_rng(901)
        start = dt.date(2026, 1, 1)
        days = [start + dt.timedelta(days=i) for i in range(0, 1461, 5)]
        days.extend([dt.date(2028, 2, 29), days[20], days[20]])
        random.Random(25).shuffle(days)

        def batch(size: int, plan: bool) -> dict[str, object]:
            dates = np.datetime64(start) + rng.integers(0, 1461, size)
            lag = -rng.integers(1, 180, size) if plan else rng.integers(-20, 300, size)
            return dict(
                date=dates,
                known_on=dates + lag,
                mass_kg=rng.integers(1, 20000, size),
                certificates=rng.integers(0, 100, size),
            )

        actual = [batch(i % 5, False) for i in range(40)]
        plans = [batch(i % 3, True) for i in range(40)]
        expected = []
        rows: list[qc.Import] = []
        forecasts: list[qc.Import] = []
        for a, f in zip(actual, plans):
            for data, target in ((a, rows), (f, forecasts)):
                for d, k, m, b in zip(*(np.asarray(col).tolist() for col in data.values())):
                    target.append(qc.Import(d, m, b, known_on=k))
            expected.append(qc.holding(rows, days, forecast=forecasts))
        # A fresh scan after each batch, a lazy stream and a single native call must agree.
        self.assertEqual(qc.holding(actual, days, forecast=plans), expected)
        self.assertEqual(list(qc.holding(iter(actual), days, forecast=iter(plans))), expected)  # type: ignore[arg-type]
        result = qc.holding_array(actual, np.asarray(days, dtype="datetime64[D]"), forecast=plans)
        self.assertEqual(result.shape, (40, len(days)))
        self.assertEqual(result.dtype, np.int64)
        self.assertTrue(result.flags.c_contiguous)
        self.assertEqual(qc.serialize(result), expected)
        self.assertEqual(qc.holding_array(actual, [], forecast=plans).shape, (40, 0))
        self.assertEqual(qc.holding_array([rows], days, forecast=[forecasts]).tolist(), [expected[-1]])

    def test_numpy_public_columns_and_refusals(self) -> None:
        try:
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("requires NumPy")
        a = dict(date=np.array([20819], np.int32), mass_kg=np.array([50001]), certificates=np.array([7]))
        b = dict(
            date=np.array([20953], np.int32),
            known_on=np.array([20911], np.int32),
            mass_kg=np.array([1]),
            certificates=np.array([4]),
        )
        days = ["2027-04-03", "2027-05-15"]
        self.assertEqual(qc.holding_array(a, days, forecast=b).tolist(), [6, 4])
        self.assertEqual(qc.holding([a, a], days, forecast=b), [[6, 4], [9, 7]])
        self.assertEqual(qc.holding(a, days, forecast=[b, b]), [[6, 4], [8, 4]])
        self.assertEqual(qc.holding([a, a], days[0]), [4, 7])
        self.assertEqual(qc.holding_array([a, dict(a, known_on=a["date"])], days).tolist(), [[4, 4], [7, 7]])
        self.assertEqual(qc.prepare(a).holding(days), [4, 4])
        for broken in (
            dict(a, date=np.array(["NaT"], dtype="datetime64[D]")),
            dict(a, date=np.array([20270101], np.int32)),
            dict(a, mass_kg=np.array([1.0])),
            dict(a, mass_kg=np.array([1], np.uint64)),
            dict(a, certificates=np.array([[1]])),
            dict(a, certificates=np.array([], np.int64)),
            dict(a, certificates=np.array([-1])),
        ):
            with self.assertRaises(qc.InvalidInput) as bad:
                qc.holding_array([a, broken], days)
            self.assertEqual(bad.exception.detail["update_index"], 1)
        with self.assertRaises(qc.InvalidInput):
            qc.holding_array(a, days, forecast=a)
        with self.assertRaises(qc.InvalidInput):
            qc.holding_array(a, days[0])
        with self.assertRaises(qc.InvalidInput):
            qc.holding_array(iter([a]), days)
        with self.assertRaises(qc.InvalidInput) as overflow:
            qc.holding([dict(a, certificates=np.array([2**63 - 1]))] * 3, days)
        self.assertEqual(overflow.exception.detail["update_index"], 2)

    def test_finite_dataframes_share_one_call(self) -> None:
        try:
            pd = importlib.import_module("pandas")
            pl = importlib.import_module("polars")
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("requires dataframe adapters")
        from quant_cbam import _native

        days = ["2027-03-31", "2027-04-01", "2027-04-02"]
        for frame in (pl.DataFrame, pd.DataFrame):
            data = frame(
                dict(
                    date=np.array(["2027-03-31", "2027-02-01"], dtype="datetime64[ms]"),
                    mass_kg=[50000, 1],
                    certificates=[5, 8],
                )
            )
            if frame is pl.DataFrame:
                data = data.with_columns(pl.col("date").cast(pl.Date))
            batches = [data[:1], data[1:], data[:0]]
            with patch.object(_native.lib, "ets_holding_updates", wraps=_native.lib.ets_holding_updates) as native:
                self.assertEqual(qc.holding(batches, days), [[0, 0, 0], [0, 7, 7], [0, 7, 7]])
                self.assertEqual(native.call_count, 1)
            self.assertEqual(qc.holding_array(batches, days).tolist(), [[0, 0, 0], [0, 7, 7], [0, 7, 7]])
            self.assertEqual(qc.holding([data, []], days), [[0, 7, 7], [0, 7, 7]])


class ResultArrays(unittest.TestCase):
    def test_numpy_outputs_and_standard_dispatch(self) -> None:
        try:
            np = importlib.import_module("numpy")
        except ImportError:
            self.skipTest("NumPy is optional")
        rows = {
            "date": np.array(["2027-01-01", "2027-09-30"], dtype="datetime64[D]"),
            "known_on": np.array(["2027-01-01", "2027-10-01"], dtype="datetime64[D]"),
            "mass_kg": np.array([50000, 1]),
            "certificates": np.array([30, 11]),
        }
        auctions = {
            "date": np.array(["2027-09-20", "2027-09-21"], dtype="datetime64[D]"),
            "clearing_price": np.array(["80.00", "80.01"]),
            "volume": np.array([10, 10]),
        }
        days = np.array(["2027-10-01", "2027-09-30", "2027-10-01"], dtype="datetime64[D]")
        book = qc.prepare(rows, auctions=auctions)
        prices = qc.price_array(auctions, days)
        self.assertEqual(prices.tolist(), [8001, 8001, 8001])
        auctions["date"] = auctions["date"].astype("i4")
        self.assertEqual(qc.price_array(auctions, days).tolist(), prices.tolist())
        self.assertEqual(book.price_array(days).tolist(), prices.tolist())
        cents = dict(date=auctions["date"], clearing_price_cents=np.array([8000, 8001]), volume=auctions["volume"])
        self.assertEqual(qc.price_array(cents, days).tolist(), prices.tolist())
        for bad in (
            dict(date=days),
            dict(date=days[:2].astype("i8")),
            dict(volume=np.array([0, 1])),
            dict(volume=np.array([2**63, 1], dtype="u8")),
            dict(clearing_price_cents=np.array([1, 10**14])),
            dict(clearing_price_cents=np.array([80.0, 80.1])),
            dict(cancelled=np.array([True, False])),
        ):
            with self.assertRaises(qc.InvalidInput):
                qc.price_array({**cents, **bad}, days)
        self.assertEqual(book.last_week_array(days).tolist(), [False, True, False])
        self.assertEqual(qc.last_week_array(days).tolist(), book.last_week(days))
        due = qc.surrender_array(rows, 2027, as_of=days)
        self.assertEqual(due["deadline"].tolist(), [20280930] * 3)
        self.assertEqual(due["certificates"].tolist(), [41, 0, 41])
        self.assertEqual(due["liable"].tolist(), [True, False, True])
        self.assertEqual(due.tolist(), book.surrender_array(2027, as_of=days).tolist())
        self.assertEqual(qc.surrender(rows, 2027, as_of=days), book.surrender(2027, as_of=days))
        caps = qc.repurchase_array(rows, 2027, purchased=100, as_of=days)
        self.assertEqual(caps.tolist(), [21, 0, 21])
        self.assertEqual(caps.tolist(), book.repurchase_array(2027, purchased=100, as_of=days).tolist())
        self.assertEqual(caps.tolist(), qc.repurchase(rows, 2027, purchased=100, as_of=days))
        split = qc.split_array(rows, 2027, quantity=100, purchased_on="2027-02-01", as_of=days)
        self.assertEqual(split["at_risk"].tolist(), [38, 0, 38])
        self.assertEqual(split["cancelled_on"].tolist(), [20291101] * 3)
        self.assertEqual(
            split.tolist(), book.split_array(2027, quantity=100, purchased_on="2027-02-01", as_of=days).tolist()
        )
        self.assertEqual(
            qc.split(rows, 2027, quantity=100, purchased_on="2027-02-01", as_of=days),
            book.split(2027, quantity=100, purchased_on="2027-02-01", as_of=days),
        )
        for result in (prices, caps, due, split, qc.last_week_array(days)):
            # A masked array over a compact copy, never over the native answer buffer.
            self.assertIsInstance(result, np.ma.MaskedArray)
            data = np.ma.getdata(result)
            owner = data if data.base is None else data.base
            self.assertTrue(data.flags.c_contiguous and owner.flags.owndata)
            mask = np.ma.getmaskarray(result)
            self.assertFalse((mask.view(np.bool_) if mask.dtype.names else mask).any())
        for result in (
            qc.price_array(auctions, days, strict=True),
            qc.repurchase_array(rows, 2027, purchased=100, as_of=days, strict=True),
            qc.last_week_array(days, strict=True),
        ):
            self.assertNotIsInstance(result, np.ma.MaskedArray)
            self.assertTrue(result.flags.c_contiguous and result.flags.owndata)
        self.assertEqual(qc.surrender_array(rows, []).size, 0)
        self.assertEqual(qc.surrender_array(rows, [2027, 2027], declared=[0, 1])["certificates"].tolist(), [0, 1])
        with self.assertRaises(qc.InvalidInput):
            qc.surrender_array(rows, 2027)
        with self.assertRaises(qc.InvalidInput) as error:
            qc.price_array({**auctions, "volume": np.array([2])}, days)
        self.assertEqual(error.exception.detail["column"], "volume")
        with self.assertRaises(qc.InvalidInput):
            qc.price_array({**auctions, "clearing_price": np.array([80.0, 80.01])}, days)
        with self.assertRaises(qc.InvalidInput) as error:
            qc.last_week_array(np.array(["2027-10-01", "NaT"], dtype="datetime64[D]"))
        self.assertEqual(error.exception.detail["batch_index"], 1)
