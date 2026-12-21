"""The readings of open law: numbered once, written up for sign-off, and named by the answers
that depend on them, the same in Rust, Python, C++ and the docs."""

from __future__ import annotations

import re
import unittest
from pathlib import Path

import quant_cbam as qc
from quant_cbam import _workflow

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "docs" / "readings.mdx"
FIELDS = ("Reading", "Text", "Alternative", "If the alternative held", "Calls", "Sign-off")
# The Python calls whose answers come from each rule of engine/crates/euets-c/src/cite.rs.
CALLS = {
    "Price": ("price_in_force", "price", "price_array"),
    "Fixing": ("fixing",),
    "OrderValid": ("order_valid",),
    "LastWeek": ("last_week_of_quarter", "last_week", "last_week_array"),
    "Holding": ("required_holding", "holding", "holding_array"),
    "Surrender": ("surrender_due", "surrender", "surrender_array"),
    "Repurchase": ("repurchase_cap", "repurchase", "repurchase_array"),
    "Split": ("holding_split", "split", "split_array", "split_lots"),
    "WorkingDay": ("working_day",),
}
# The rule behind each name of _workflow._READINGS.
RULE_OF = {
    "price": "Price",
    "holding": "Holding",
    "last_week": "LastWeek",
    "working_day": "WorkingDay",
    "order_valid": "OrderValid",
    "surrender": "Surrender",
    "repurchase": "Repurchase",
    "split": "Split",
}


def ids(text: str) -> list[str]:
    return [i for i in (s.strip() for s in text.split(",")) if i]


class Readings(unittest.TestCase):
    def setUp(self) -> None:
        if not PAGE.is_file():
            self.skipTest("no docs beside this checkout")
        self.page = PAGE.read_text(encoding="utf-8")
        found = list(re.finditer(r"^## (R-\d+)\. .+$", self.page, re.M))
        self.sections = {
            m[1]: self.page[m.end() : found[i + 1].start() if i + 1 < len(found) else len(self.page)]
            for i, m in enumerate(found)
        }

    def rust_readings(self) -> dict[str, list[str]]:
        source = (ROOT / "engine" / "crates" / "euets-c" / "src" / "cite.rs").read_text()
        body = source.split("pub fn readings(self)", 1)[1].split("\n    }\n", 1)[0]
        return {rule: ids(text) for rule, text in re.findall(r'Rule::(\w+) => "([^"]*)"', body)}

    def test_readings_are_numbered_once_and_in_order(self) -> None:
        numbers = [int(r[2:]) for r in self.sections]
        self.assertEqual(numbers, list(range(1, len(numbers) + 1)), "R-1, R-2, ... with no gap or repeat")
        self.assertGreaterEqual(len(numbers), 25)

    def test_each_reading_is_written_up_for_sign_off(self) -> None:
        for reading, text in self.sections.items():
            labels = re.findall(r"^\*\*([^*]+):\*\* \S", text, re.M)
            self.assertEqual(tuple(labels), FIELDS, reading)

    def test_the_rulebook_and_the_engine_records_number_the_same_readings(self) -> None:
        rulebook = (ROOT / "docs" / "rulebook.mdx").read_text(encoding="utf-8")
        table = rulebook.split("## Open points", 1)[1].split("\n## ", 1)[0]
        self.assertEqual(re.findall(r"^\| (R-\d+) \|", table, re.M), list(self.sections))
        reference = ROOT / "engine" / "reference"
        records = (reference / "fixing.md").read_text() + (reference / "account.md").read_text()
        for reading in self.sections:
            self.assertRegex(records, rf"\b{reading}\b", f"{reading} is recorded in engine/reference")

    def test_answers_name_the_readings_they_depend_on_alike_in_every_language(self) -> None:
        rust = self.rust_readings()
        self.assertEqual(rust.keys(), CALLS.keys())
        for name, rule in RULE_OF.items():
            self.assertEqual(ids(_workflow._READINGS[name]), rust[rule], name)
        header = (ROOT / "cpp" / "include" / "quant_cbam.hpp").read_text(encoding="utf-8")
        for typ, rule in (
            (qc.CertificatePrice, "Price"),
            (qc.SurrenderDue, "Surrender"),
            (qc.HoldingSplit, "Split"),
            ("OrderValidity", "OrderValid"),
        ):
            name = typ if isinstance(typ, str) else typ.__name__
            if not isinstance(typ, str):
                self.assertEqual(ids(typ.readings), rust[rule], name)
            body = header.split(f"struct {name} {{", 1)[1].split("};", 1)[0]
            self.assertIn(f'readings = "{", ".join(rust[rule])}";', body, name)
        # Every id the code names is a reading on the page, whose Calls line names the calls.
        for rule, readings in rust.items():
            for reading in readings:
                self.assertIn(reading, self.sections, rule)
                calls = re.search(r"^\*\*Calls:\*\* (.+)$", self.sections[reading], re.M)
                assert calls is not None
                for call in CALLS[rule]:
                    self.assertIn(f"`{call}`", calls[1], f"{reading} lists {call}")

    def test_an_explanation_and_a_wait_carry_the_readings(self) -> None:
        auctions = [{"date": "2027-04-06", "clearing_price": "80.00", "volume": 1000}]
        explained = qc.price(auctions, "2027-04-14", explain=True)
        assert isinstance(explained, dict)
        self.assertEqual(explained["readings"], qc.CertificatePrice.readings)
        with self.assertRaises(qc.MissingFixing) as wait:
            qc.price(auctions, "2026-12-30")
        self.assertEqual(wait.exception.detail["readings"], qc.CertificatePrice.readings)
        self.assertIn("R-6", ids(wait.exception.detail["readings"]))
        order = qc.order_valid("2027-04-14", "2027-04-15", explain=True)
        assert isinstance(order, dict)
        self.assertEqual(order["readings"], "R-6, R-18")


if __name__ == "__main__":
    unittest.main()
