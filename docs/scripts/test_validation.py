"""Keep published mutation counts in sync with the engine's test suites."""

import ast
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def mistake_count(tool, name):
    # Read the lists without loading platform-specific runner dependencies.
    path = ROOT / "engine" / "tools" / tool
    tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
    for stmt in tree.body:
        if isinstance(stmt, ast.Assign) and any(isinstance(t, ast.Name) and t.id == name for t in stmt.targets):
            if isinstance(stmt.value, ast.List):
                return len(stmt.value.elts)
    raise AssertionError(f"Cannot count {name} in {tool}")


class ValidationCounts(unittest.TestCase):
    def test_every_published_count_matches_its_suite(self):
        validation = (ROOT / "docs/validation.mdx").read_text(encoding="utf-8")
        readme = (ROOT / "engine/README.md").read_text(encoding="utf-8")
        row = next(line for line in validation.splitlines() if line.startswith("| Planted mistakes |"))
        for tool, name, label in (
            ("break_on_purpose.py", "MISTAKES", "the Rust account"),
            ("break_primitives.py", "MISTAKES", "the public functions"),
            ("break_specs.py", "MISTAKES", "the models"),
            ("break_liveness.py", "MODEL", "progress checks"),
            ("break_calendar.py", "CASES", "calendar checks"),
        ):
            with self.subTest(tool=tool):
                count = mistake_count(tool, name)
                self.assertRegex(row, rf"\b{count} in {label}\b")
                self.assertRegex(readme, rf"`tools/{re.escape(tool)}`: {count}\b")
