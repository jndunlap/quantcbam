"""Run with python -m unittest discover -s python/bench."""

import tempfile
import unittest
from pathlib import Path

import report


class ReplayReport(unittest.TestCase):
    def test_fixed_rounds_alternate_both_inputs(self):
        calls = []
        results = report.collect({"Polars": "a", "pandas": "b"}, calls.append, 3)
        self.assertEqual(calls, list("abbaab"))
        self.assertEqual([len(runs) for runs in results.values()], [3, 3])

    def test_single_sample_is_never_repeated(self):
        calls = []
        report.collect({"Polars": "a", "pandas": "b"}, calls.append, 1)
        self.assertEqual(calls, ["a", "b"])

    def test_saved_baseline_must_match_and_cannot_be_overwritten(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "before.json"
            config = {"updates": 2000}
            samples = {"pandas": [dict.fromkeys(report.METRICS, 30)]}
            report.save(path, config, samples)
            self.assertEqual(report.read_baseline(path, config, samples), samples)
            with self.assertRaises(FileExistsError):
                report.save(path, config, samples)
            with self.assertRaises(ValueError):
                report.read_baseline(path, {"updates": 30}, samples)
            with self.assertRaises(ValueError):
                report.read_baseline(path, config, {"Polars": []})

    def test_show_regressions_and_improvements(self):
        self.assertEqual(report.change(100, 90), "10.0% less")
        self.assertEqual(report.change(100, 110), "10.0% more")
        self.assertEqual(report.change(100, 100), "unchanged")
