"""The changelog agrees with the code it describes, and its release notes can be printed."""

from __future__ import annotations

import importlib.util
import re
import unittest
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
CHANGELOG = ROOT / "CHANGELOG.md"


def _script() -> Any:
    spec = importlib.util.spec_from_file_location("release_notes", ROOT / "scripts" / "release-notes.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Changelog(unittest.TestCase):
    def setUp(self) -> None:
        if not CHANGELOG.is_file():
            self.skipTest("no CHANGELOG.md beside this checkout")
        self.text = CHANGELOG.read_text(encoding="utf-8")
        self.script: Any = _script()

    def releases(self) -> dict[str, str]:
        found: dict[str, str] = self.script.releases(self.text)
        return found

    def test_unreleased_comes_first_and_releases_are_dated_newest_first(self) -> None:
        headings = re.findall(r"^## \[([^\]]+)\](?: - (\S+))?$", self.text, re.M)
        self.assertEqual(headings[0], ("Unreleased", ""), "every PR adds its line under Unreleased")
        versions = [tuple(int(p) for p in v.split(".")) for v, _ in headings[1:]]
        self.assertTrue(versions, "at least one release")
        self.assertEqual(versions, sorted(versions, reverse=True))
        for version, date in headings[1:]:
            self.assertRegex(version, r"^\d+\.\d+\.\d+$")
            self.assertRegex(date, r"^\d{4}-\d{2}-\d{2}$", version)
            self.assertIn(f"\n[{version}]: ", self.text, f"{version} has a link reference")

    def test_the_latest_release_is_the_version_the_code_declares(self) -> None:
        latest = next(v for v in self.releases() if v != "Unreleased")
        pyproject = (ROOT / "python" / "pyproject.toml").read_text()
        cargo = (ROOT / "engine" / "Cargo.toml").read_text()
        self.assertIn(f'\nversion = "{latest}"\n', pyproject, "python/pyproject.toml")
        self.assertIn(f'\nversion = "{latest}"\n', cargo, "engine/Cargo.toml")

    def test_each_release_names_its_abi_and_the_latest_is_the_libraries(self) -> None:
        released = {v: n for v, n in self.releases().items() if v != "Unreleased"}
        for version, notes in released.items():
            self.assertRegex(notes, r"^ABI: \d+\.\d+\n", version)
        latest = re.match(r"ABI: (\d+)\.(\d+)", next(iter(released.values())))
        assert latest is not None
        rust = (ROOT / "engine" / "crates" / "euets-c" / "src" / "lib.rs").read_text()
        found = re.search(r"pub const ETS_ABI_VERSION: u32 = (0x[0-9A-Fa-f_]+);", rust)
        assert found is not None
        abi = int(found.group(1).replace("_", ""), 16)
        # Keep tagged releases immutable. An explicitly announced safety guarantee
        # may require the next minor ABI before the package release is tagged.
        expected = (int(latest[1]), int(latest[2]))
        pending = self.releases()["Unreleased"]
        if "ABI:" in pending:
            self.assertRegex(pending, r"^ABI: \d+\.\d+\n")
            expected = (expected[0], expected[1] + 1)
            self.assertEqual(pending.splitlines()[0], f"ABI: {expected[0]}.{expected[1]}")
        self.assertEqual((abi >> 16, abi & 0xFFFF), expected)

    def test_release_notes_print_one_release(self) -> None:
        notes = self.script.notes
        latest = next(v for v in self.releases() if v != "Unreleased")
        printed = notes(None, self.text)
        self.assertEqual(printed, notes(f"v{latest}", self.text))
        self.assertTrue(printed.startswith("ABI: "))
        self.assertNotIn("## [", printed)
        self.assertNotIn("]: https://", printed)
        with self.assertRaisesRegex(SystemExit, "no release 0.0.0"):
            notes("0.0.0", self.text)
        with self.assertRaisesRegex(SystemExit, "no release yet"):
            notes(None, "# Changelog\n\n## [Unreleased]\n")


if __name__ == "__main__":
    unittest.main()
