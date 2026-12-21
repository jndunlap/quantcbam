"""Top-level rule names, including the migration from scalar and NumPy entry points."""

import importlib.util
import unittest
import warnings

import quant_cbam as qc

DAY = "2027-04-14"
AUCTIONS = [qc.Auction("2027-04-06", "83.05", 1000)]
IMPORTS = [qc.Import("2027-02-01", 60000, 101), qc.Import("2027-05-01", 60000, 20)]


class RuleNames(unittest.TestCase):
    def legacy(self, name, *args, **kwargs):
        with warnings.catch_warnings(record=True) as caught:
            warnings.simplefilter("always", DeprecationWarning)
            result = getattr(qc, name)(*args, **kwargs)
        self.assertEqual(len(caught), 1)
        self.assertIs(caught[0].category, DeprecationWarning)
        self.assertIn(name, str(caught[0].message))
        self.assertEqual(caught[0].filename, __file__)
        return result

    def test_scalar_names_keep_their_result_and_argument_names(self):
        with warnings.catch_warnings():
            warnings.simplefilter("error", DeprecationWarning)
            quote = self.legacy("price_in_force", AUCTIONS, DAY)
            self.assertEqual(qc.price(AUCTIONS, DAY, typed=True), quote)
            self.assertEqual(qc.price(AUCTIONS, [DAY], typed=True), [quote])
            self.assertEqual(qc.holding(IMPORTS, DAY), 51)
            self.assertEqual(qc.holding(IMPORTS, DAY, supplied=True), 61)
            self.assertEqual(self.legacy("required_holding", IMPORTS, DAY), 61)
            self.assertEqual(self.legacy("last_week_of_quarter", DAY), qc.last_week(DAY))
            self.assertEqual(self.legacy("surrender_due", IMPORTS, 2027), qc.surrender(IMPORTS, 2027))
            self.assertEqual(
                self.legacy("repurchase_cap", IMPORTS, 2027, bought=100, repurchased=4, as_of=DAY),
                qc.repurchase(IMPORTS, 2027, purchased=100, repurchased=4, as_of=DAY),
            )
            self.assertEqual(
                self.legacy("holding_split", IMPORTS, 2027, quantity=150, bought=DAY),
                qc.split(IMPORTS, 2027, quantity=150, purchased_on=DAY),
            )

    def test_prior_sales_reduce_the_shared_cap_once(self):
        rows = [qc.Import("2027-02-01", 60_000, 10)]
        book = qc.prepare(rows)
        for n, prior, refund in [(18, 0, 5), (18, 2, 3), (18, 6, 0), (11, 4, 1), (10, 3, 0)]:
            args = dict(quantity=n, repurchased=prior)
            lot = qc.split(rows, 2027, purchased_on=DAY, **args)
            self.assertEqual((lot.surrendered, lot.refundable, lot.at_risk), (10, refund, n - 10 - refund))
            self.assertEqual(book.split(2027, purchased_on=DAY, **args), lot)
            for data in (rows, qc.Obligation(rows)):
                self.assertEqual(self.legacy("holding_split", data, 2027, bought=DAY, **args), lot)
        details = qc.split(rows, 2027, quantity=18, purchased_on=DAY, repurchased=[2, 5], explain=True)
        self.assertEqual([(r["repurchased"], r["refundable"]) for r in details], [(2, 3), (5, 0)])
        for invalid in (-1, True, 1.5):
            with self.assertRaisesRegex(qc.InvalidInput, "repurchased"):
                qc.split(rows, 2027, quantity=18, purchased_on=DAY, repurchased=invalid)

    def test_supplied_holding_accepts_empty_forecasts(self):
        for rows in ([], (), None, iter(())):
            self.assertEqual(qc.holding(IMPORTS, DAY, supplied=True, forecast=rows), 61)
        with self.assertRaises(qc.InvalidInput):
            qc.holding(IMPORTS, DAY, supplied=True, forecast=iter(IMPORTS))

    def test_scalar_refusals_have_no_batch_position(self):
        for query in (
            lambda: qc.price(AUCTIONS, "2026-12-30", typed=True),
            lambda: qc.repurchase(IMPORTS, 2027, purchased=1, repurchased=2, as_of=DAY),
            lambda: qc.prepare(IMPORTS).split(2027, quantity=5, purchased_on="2027-01-31"),
        ):
            with self.assertRaises(qc.QuantCbamError) as caught:
                query()
            self.assertNotIn("batch_index", caught.exception.detail)
        bad = "2027-01-31"
        with self.assertRaisesRegex(qc.InvalidInput, "purchased_on must be from") as scalar:
            qc.split(IMPORTS, 2027, quantity=5, purchased_on=bad)
        self.assertNotIn("batch_index", scalar.exception.detail)
        with self.assertRaises(qc.InvalidInput) as batch:
            qc.split(IMPORTS, 2027, quantity=5, purchased_on=[bad], strict=True)
        self.assertEqual(batch.exception.detail["batch_index"], 0)
        self.assertIn("purchased_on", batch.exception.detail["message"])
        with self.assertRaisesRegex(qc.InvalidInput, "bought must be from"):
            self.legacy("holding_split", IMPORTS, 2027, quantity=5, bought=bad)

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "requires numpy")
    def test_split_arrays_consume_prior_returns(self):
        rows = [qc.Import("2027-02-01", 60_000, 10)]
        args = dict(quantity=18, purchased_on=DAY, repurchased=[0, 2, 5])
        for array in (
            qc.split(rows, 2027, as_array=True, **args),
            qc.prepare(rows).split_array(2027, **args),
            self.legacy("split_array", rows, 2027, **args),
        ):
            self.assertEqual(array["refundable"].tolist(), [5, 3, 0])

    def test_output_modes_are_explicit(self):
        for flags in (
            dict(typed=1),
            dict(as_array=1),
            dict(as_array=True, explain=True),
            dict(typed=True, explain=True),
        ):
            with self.assertRaises(qc.InvalidInput):
                qc.price(AUCTIONS, DAY, **flags)
        with self.assertRaises(qc.InvalidInput):
            qc.holding(IMPORTS, DAY, supplied=True, forecast=IMPORTS)
        with self.assertRaises(qc.InvalidInput):
            qc.holding(IMPORTS, DAY, as_array=True)

    @unittest.skipUnless(importlib.util.find_spec("numpy"), "requires numpy")
    def test_array_names_preserve_masks_and_units(self):
        for name, args, kwargs in (
            ("price", (AUCTIONS, [DAY, "2026-01-01"]), {}),
            ("holding", (IMPORTS, [DAY]), {}),
            ("last_week", ([DAY],), {}),
            ("surrender", (IMPORTS, [2027]), {}),
            ("repurchase", (IMPORTS, [2027]), dict(purchased=150, as_of=DAY)),
            ("split", (IMPORTS, [2027]), dict(quantity=150, purchased_on=DAY)),
        ):
            with self.subTest(name=name):
                old = self.legacy(name + "_array", *args, **kwargs)
                new = getattr(qc, name)(*args, as_array=True, **kwargs)
                self.assertEqual(old.dtype, new.dtype)
                self.assertEqual(old.tolist(), new.tolist())
