"""Offline structural checks only. Reviewing changes in the law still takes a person."""

import re
import unittest
from pathlib import Path

REFERENCE = Path(__file__).resolve().parents[2] / "engine" / "reference"


class RuleSources(unittest.TestCase):
    def test_rules_name_registered_sources(self):
        register = (REFERENCE / "acts.md").read_text(encoding="utf-8")
        entries = dict(re.findall(r"^\| (\w+) \| (.*) \|$", register, re.M))
        entries.pop("Source")
        self.assertIn("## Published acts\n", register)
        self.assertIn("## Platform\n", register)
        for name, entry in entries.items():
            with self.subTest(source=name):
                self.assertIn("https://eur-lex.europa.eu/", entry)
                self.assertRegex(entry, r"\d{1,2} [A-Z][a-z]{2} 20\d\d")

        account = (REFERENCE / "account.md").read_text(encoding="utf-8")
        fixing = (REFERENCE / "fixing.md").read_text(encoding="utf-8")
        actions = re.findall(r"^\*\*(R\d+\b.*)\n(.*)$", account, re.M)
        rules = fixing.split("## The rule, point by point\n")[1].split("## OPEN points\n")[0]
        topics = re.findall(r"^### (.*)\n\n?(.+)$", rules, re.M)
        self.assertGreaterEqual(len(actions), 7)
        self.assertGreaterEqual(len(topics), 10)
        used = set()
        for title, line in actions + topics:
            with self.subTest(rule=title):
                self.assertIn("[Sources](acts.md#published-acts)", line)
                names = set(re.findall(r"\b[A-Z][a-z]+\b", line)) - {"Sources", "Platform"}
                self.assertIn("Base", names)
                self.assertFalse(names - entries.keys(), names - entries.keys())
                if "Platform" in line:
                    self.assertIn("[Platform](acts.md#platform)", line)
                used.update(names)
        self.assertEqual(used, entries.keys())
