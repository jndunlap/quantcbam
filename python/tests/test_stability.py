"""Every public name has a status, stable names and layouts stay, and the docs show the same list."""

from __future__ import annotations

import ctypes
import inspect
import re
import unittest
from datetime import date
from decimal import Decimal
from pathlib import Path

import quant_cbam as qc
from quant_cbam import _native, _stability

ROOT = Path(__file__).resolve().parents[2]
RUST = ROOT / "engine" / "crates" / "euets-c" / "src"
HEADER = ROOT / "cpp" / "include" / "quant_cbam.hpp"
REFERENCE = ROOT / "docs" / "reference"
STABLE, EXPERIMENTAL = _stability.STABLE, _stability.EXPERIMENTAL
# The ctypes mirror of each stable struct; test_quant_cbam checks these against the Rust.
MIRRORS = {
    "ets_auction": _native.Auction,
    "ets_import": _native.Import,
    "ets_certificate_price": _native.CertificatePrice,
    "ets_surrender_due": _native.SurrenderDue,
    "ets_holding_split": _native.HoldingSplit,
}


def cpp_names(text: str) -> set[str]:
    """Public names declared at namespace level in qc::, outside namespace detail."""
    text = re.sub(r"\nnamespace detail \{\n.*?\n\}  // namespace detail\n", "\n", text, flags=re.S)
    names: set[str] = set()
    for pattern in (
        r"^(?:struct|class|enum class) (\w+)\b(?!;)",
        r"^using (\w+) =",
        r"^(?:\[\[nodiscard\]\] )?inline (?!constexpr)[^;{=(]*?\b(\w+)\(",
        r"^inline constexpr \w+ (\w+)",
    ):
        names |= set(re.findall(pattern, text, re.M))
    return names - {"operator"}


def reference_sections(name: str) -> list[str]:
    """The text under each reference heading for ``name``, or its whole page."""
    sections = []
    for page in sorted(REFERENCE.glob("*.mdx")):
        text = page.read_text(encoding="utf-8")
        if re.search(rf'^title: "{re.escape(name)}"$', text, re.M):
            sections.append(text)
        for heading in re.finditer(rf"^(#{{2,4}}) `?{re.escape(name)}`?\s*$", text, re.M):
            end = re.compile(rf"^#{{2,{len(heading[1])}}} ", re.M).search(text, heading.end())
            sections.append(text[heading.end() : end.start() if end else len(text)])
    return sections


class Stability(unittest.TestCase):
    maxDiff = None

    def assert_listed(self, listed: dict[str, str], public: set[str], where: str) -> None:
        for name, status in listed.items():
            self.assertIn(status, (STABLE, EXPERIMENTAL), name)
        gone = {n for n in listed.keys() - public if listed[n] == STABLE}
        self.assertFalse(gone, f"stable {where} names removed: a breaking change needs a major version")
        self.assertEqual(sorted(listed.keys() - public), [], f"experimental {where} names removed: unlist them")
        self.assertEqual(sorted(public - listed.keys()), [], f"public {where} names without a status")

    def test_every_python_name_has_a_status(self) -> None:
        self.assert_listed(_stability.PYTHON, set(qc.__all__), "Python")

    def test_recommended_python_calls_keep_their_guarantee(self) -> None:
        for name in ("price", "holding", "last_week", "surrender", "repurchase", "split", "Refused"):
            self.assertEqual(_stability.PYTHON[name], STABLE, name)
            for section in reference_sections(name):
                self.assertIn("**Stable.**", section, name)

    def test_single_and_batch_contracts_against_one_worked_account(self) -> None:
        # No legacy function or prepared book supplies the expected results.
        sales = [qc.Auction("2027-04-06", "80.00", 1000), qc.Auction("2027-04-08", "84.00", 3000)]
        imports = [qc.Import("2027-02-01", 60000, 101), qc.Import("2027-05-01", 10000, 20)]
        april, june = "2027-04-14", "2027-06-24"
        # 1/4 at 80 and 3/4 at 84. A refusal must preserve the adjacent prices.
        self.assertIs(type(qc.price(sales, april)), Decimal)
        quotes = qc.price(sales, [april, "2026-12-31", april])
        assert isinstance(quotes, list)
        self.assertEqual(quotes[::2], [Decimal("83.00"), Decimal("83.00")])
        refused = quotes[1]
        assert isinstance(refused, qc.Refused)
        self.assertIsInstance(refused.error, qc.MissingFixing)
        self.assertEqual((refused.reason, refused.detail["batch_index"]), ("before_weekly_pricing", 1))
        # Only 101 certificates are known in April, all 121 by June.
        self.assertEqual(qc.holding(imports, [june, april]), [61, 51])
        self.assertEqual(qc.holding(imports, april), 51)
        self.assertIs(qc.last_week(june), True)
        self.assertEqual(qc.last_week(["2027-06-17", june]), [False, True])
        deadline = date(2028, 9, 30)
        due = qc.SurrenderDue(121, deadline, True, False)
        self.assertEqual(qc.surrender(imports, 2027), due)
        self.assertEqual(qc.surrender(imports, [2027]), [due])
        # Of 210 purchases, 121 go to surrender and at most 61 can be sold back.
        self.assertEqual(qc.repurchase(imports, 2027, purchased=210, as_of="2028-10-01"), 61)
        self.assertEqual(qc.repurchase(imports, 2027, purchased=210, repurchased=[0, 2], as_of="2028-10-01"), [61, 59])
        lot = qc.HoldingSplit(121, 61, 28, deadline, date(2028, 10, 31), date(2029, 9, 30), date(2029, 11, 1))
        self.assertEqual(qc.split(imports, 2027, quantity=210, purchased_on=april), lot)
        self.assertEqual(qc.split(imports, 2027, quantity=[210], purchased_on=april), [lot])

    def test_every_c_function_and_struct_has_a_status(self) -> None:
        if not RUST.is_dir():
            self.skipTest("no engine/crates/euets-c beside this checkout")
        source = "\n".join(f.read_text() for f in sorted(RUST.glob("*.rs")))
        functions = set(re.findall(r'pub (?:unsafe )?extern "C" fn (ets_\w+)', source))
        structs = set(re.findall(r"pub struct (ets_\w+)", source))
        self.assert_listed(_stability.C_FUNCTIONS, functions, "C function")
        self.assert_listed(_stability.C_STRUCTS, structs, "C struct")

    def test_every_cpp_name_has_a_status(self) -> None:
        if not HEADER.is_file():
            self.skipTest("no cpp/include beside this checkout")
        self.assert_listed(_stability.CPP, cpp_names(HEADER.read_text(encoding="utf-8")), "C++")

    def test_stable_cpp_functions_take_only_stable_types(self) -> None:
        if not HEADER.is_file():
            self.skipTest("no cpp/include beside this checkout")
        text = HEADER.read_text(encoding="utf-8")
        text = re.sub(r"\nnamespace detail \{\n.*?\n\}  // namespace detail\n", "\n", text, flags=re.S)
        experimental = {n for n, s in _stability.CPP.items() if s == EXPERIMENTAL}
        allowed = _stability.CPP_EXPERIMENTAL_OVERLOADS
        for name, status in _stability.CPP.items():
            if status != STABLE or not name[0].islower():
                continue
            declared = rf"^(?:\[\[nodiscard\]\] )?inline ([^;{{=]*?)\b{name}\((.*?)\)\s*(?:noexcept\s*)?\{{"
            found = re.findall(declared, text, re.M | re.S)
            self.assertTrue(found, f"{name} is declared")
            for result, parameters in found:
                used = {t for t in experimental if re.search(rf"\b{t}\b", result + parameters)}
                self.assertLessEqual(used, set(allowed.get(name, ())), f"stable {name} takes {sorted(used)}")
        for name, types in allowed.items():
            self.assertEqual(_stability.CPP[name], STABLE, name)
            self.assertTrue(all(_stability.CPP[t] == EXPERIMENTAL for t in types), name)

    def test_stable_structs_keep_their_layout(self) -> None:
        stable = {n for n, s in _stability.C_STRUCTS.items() if s == STABLE}
        self.assertEqual(stable, _stability.LAYOUTS.keys(), "every stable struct has a frozen layout")
        self.assertEqual(stable, MIRRORS.keys())
        for name, (size, fields) in _stability.LAYOUTS.items():
            mirror = MIRRORS[name]
            found = tuple((f[0], getattr(mirror, f[0]).offset) for f in mirror._fields_)
            self.assertEqual((ctypes.sizeof(mirror), found), (size, fields), f"{name} changed layout")

    def test_experimental_names_say_so_and_stable_names_do_not(self) -> None:
        for name, status in _stability.PYTHON.items():
            doc = inspect.getdoc(getattr(qc, name)) or ""
            sections = reference_sections(name)
            self.assertTrue(sections, f"{name} has a reference section")
            if status == EXPERIMENTAL:
                self.assertIn(_stability.EXPERIMENTAL_NOTE, doc, f"{name} docstring")
                for text in sections:
                    self.assertIn("**Experimental:**", text, f"{name} reference section")
            else:
                self.assertNotIn(_stability.EXPERIMENTAL_NOTE, doc, name)

    def test_the_stability_page_shows_the_same_list(self) -> None:
        text = (REFERENCE / "stability.mdx").read_text(encoding="utf-8")
        tables = re.split(r"^## ", text, flags=re.M)
        shown = {t.split("\n", 1)[0]: dict(re.findall(r"^\| `([^`]+)` \| (\w+) \|$", t, re.M)) for t in tables}
        self.assertEqual(shown["Python names"], _stability.PYTHON)
        self.assertEqual(shown["C functions"], _stability.C_FUNCTIONS)
        self.assertEqual(shown["C structs"], _stability.C_STRUCTS)
        self.assertEqual(shown["C++ names"], _stability.CPP)


if __name__ == "__main__":
    unittest.main()
