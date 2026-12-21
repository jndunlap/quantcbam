"""Exercise the fixed replay using the benchmark environment and the local build."""

import contextlib
import io
import unittest

try:
    import replay
except ModuleNotFoundError as exc:
    if exc.name not in {"numpy", "polars", "quant_cbam"}:
        raise
    replay = None


@unittest.skipIf(replay is None, "requires the benchmark environment")
class ReplayWorkload(unittest.TestCase):
    def test_daily_arrays_against_numpy(self):
        import functions

        with contextlib.redirect_stdout(io.StringIO()):
            functions.market_cases(1)
            functions.annual_cases(10_000, 1)

    def test_changed_history_and_incremental_reports_agree(self):
        queries = replay.pl.DataFrame({"date": replay.DAYS}).set_sorted("date")
        rows = replay.table(20_303, 14)
        plans = replay.table(2_030, -30)
        changes, history = replay.inputs(queries, rows, plans, 20_000, 101, 3, True)
        self.assertEqual([len(r) for r, _ in history[-1]], [20_101, 20_202, 20_303])
        self.assertEqual([len(f) for _, f in history[-1]], [2010, 2020, 2030])
        expected = list(replay.numpy_incremental(*changes))
        self.assertEqual(len(expected), 3)
        self.assertNotEqual(expected[0], expected[-1])
        for method, data in (
            (replay.automatic, changes),
            (replay.incremental, changes),
            (replay.qc_rebuild, history),
            (replay.rebuild, history),
        ):
            self.assertEqual(list(method(*data)), expected)

    def test_one_timed_pass_per_method_and_no_changed_or_missing_reports(self):
        calls = []

        def sample():
            calls.append(1)
            yield [0] * 365
            yield [1] * 365

        methods = {"first": (sample, ()), "second": (sample, ())}
        times = replay.measure(methods, 2)
        self.assertEqual(set(times), set(methods))
        # One first-report check, then exactly one full pass per method.
        self.assertEqual(len(calls), 4)
        with self.assertRaisesRegex(AssertionError, "incomplete"):
            replay.measure(methods, 3)

        def changed():
            yield [0] * 365
            yield [2] * 365

        methods["second"] = (changed, ())
        with self.assertRaisesRegex(AssertionError, "update 2"):
            replay.measure(methods, 2)

    def test_paired_threshold_dataset_crosses_on_first_update(self):
        import paired

        record = {"input": "Polars", "case": "threshold", "seed": 4132}
        data = paired.workload("threshold", 4132, False, record=record)
        query, opening, plans, updates = data
        initial = replay.polars_plan(opening, query, plans)()
        self.assertEqual(initial[90], 0)
        self.assertGreater(next(replay.automatic(*data))[90], 0)
        methods = {"QC": replay.automatic, "Polars": replay.incremental, "NumPy": replay.numpy_incremental}
        self.assertEqual(set(paired.compare(methods, data, list(methods), len(updates), record=record)), set(methods))
        self.assertEqual(record["answers"], 365 * len(updates))
        report = {"samples": [record], "cases": paired.CASES}
        paired.verify(report, dict(report, samples=[dict(record, milliseconds={})]))
        for change in (dict(inputs_sha256="wrong"), dict(sha256="wrong"), dict(seed=0), dict(order=[])):
            with self.assertRaises(ValueError):
                paired.verify(report, dict(report, samples=[dict(record, **change)]))

    def test_numpy_comparison_includes_opening_and_all_updates(self):
        import numpy_replay

        q = replay.pl.DataFrame({"date": replay.DAYS}).set_sorted("date")
        data = replay.inputs(q, replay.table(20_300, 14), replay.table(2_030, -30), 20_000, 100, 3, False)[0]
        self.assertEqual(numpy_replay.methods(data)["QC array"]().shape, (4, 365))
        self.assertEqual(len(numpy_replay.compare(data, 1)), 8)
