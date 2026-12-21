"""docs/reference/java-dotnet.mdx against the C header: layouts, signatures, stability and output.

The Java and C# examples copy the header's structs and prototypes by hand. These tests read
them back out of the page and compare every field offset and size, struct size and argument type with
the ctypes mirrors in quant_cbam._native (which test_quant_cbam checks against the Rust) and
with cpp/include/quant_cbam.h. Where a JDK (21 or later) is installed, the Java example is
compiled and run against the library and must print what the page says.
"""

from __future__ import annotations

import ctypes
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from quant_cbam import _native, _stability

ROOT = Path(__file__).resolve().parents[2]
PAGE = ROOT / "docs" / "reference" / "java-dotnet.mdx"
HEADER = ROOT / "cpp" / "include" / "quant_cbam.h"

MIRRORS = {
    "ets_auction": _native.Auction,
    "ets_import": _native.Import,
    "ets_certificate_price": _native.CertificatePrice,
    "ets_holding_split": _native.HoldingSplit,
}
JAVA_STRUCTS = {
    "AUCTION": "ets_auction",
    "IMPORT": "ets_import",
    "CERTIFICATE_PRICE": "ets_certificate_price",
    "HOLDING_SPLIT": "ets_holding_split",
}
CSHARP_STRUCTS = {
    "EtsAuction": "ets_auction",
    "EtsImport": "ets_import",
    "EtsCertificatePrice": "ets_certificate_price",
    "EtsHoldingSplit": "ets_holding_split",
}
SIZES = {"i32": 4, "i64": 8}


def block(language: str) -> str:
    found = re.findall(rf"^```{language}\b[^\n]*\n(.*?)^```$", PAGE.read_text(encoding="utf-8"), re.M | re.S)
    assert len(found) == 1, f"one {language} block on {PAGE.name}"
    return str(found[0])


def snake(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def laid_out(fields: list[tuple[str, str, int]]) -> tuple[int, list[tuple[str, int, int]]]:
    """(name, offset, size) of each (name, kind, size) field placed in order at its natural alignment."""
    offset, placed, largest = 0, [], 1
    for name, kind, size in fields:
        align = 1 if kind == "bytes" else size
        largest = max(largest, align)
        offset += -offset % align
        placed.append((name, offset, size))
        offset += size
    return offset + -offset % largest, placed


def mirror(struct: str) -> tuple[int, list[tuple[str, int, int]]]:
    cls = MIRRORS[struct]
    return ctypes.sizeof(cls), [(f[0], getattr(cls, f[0]).offset, ctypes.sizeof(f[1])) for f in cls._fields_]


def java_layouts() -> dict[str, tuple[int, list[tuple[str, int, int]]]]:
    layouts = {}
    for name, body in re.findall(
        r"static final StructLayout (\w+) = MemoryLayout\.structLayout\((.*?)\);", block("java"), re.S
    ):
        fields: list[tuple[str, str, int]] = []
        for element in re.finditer(
            r'(JAVA_INT|JAVA_LONG|MemoryLayout\.sequenceLayout\((\d+), JAVA_BYTE\))\.withName\("(\w+)"\)', body
        ):
            if element[2]:
                fields.append((element[3], "bytes", int(element[2])))
            else:
                kind = "i32" if element[1] == "JAVA_INT" else "i64"
                fields.append((element[3], kind, SIZES[kind]))
        layouts[name] = laid_out(fields)
    return layouts


def csharp_layouts() -> dict[str, tuple[int, list[tuple[str, int, int]]]]:
    layouts = {}
    for name, body in re.findall(r"^struct (\w+)\s*\{(.*?)^\}", block("csharp"), re.M | re.S):
        fields: list[tuple[str, str, int]] = []
        for line in body.splitlines():
            text = re.search(r"SizeConst = (\d+)\)\] public string (\w+);", line)
            number = re.search(r"public (int|long) (\w+);", line)
            if text:
                fields.append((snake(text[2]), "bytes", int(text[1])))
            elif number:
                kind = "i32" if number[1] == "int" else "i64"
                fields.append((snake(number[2]), kind, SIZES[kind]))
        layouts[name] = laid_out(fields)
    return layouts


def c_signature(function: str) -> list[str]:
    """Return type then parameters of a header prototype, as i32, i64 or ptr (64-bit size_t)."""
    found = re.search(rf"^(\w[\w ]*?\**)\s*\b{function}\((.*?)\);", HEADER.read_text(encoding="utf-8"), re.M | re.S)
    assert found is not None, function

    def kind(declaration: str) -> str:
        if "*" in declaration:
            return "ptr"
        words = declaration.split()
        return {"int32_t": "i32", "uint32_t": "i32", "ets_status": "i32", "int64_t": "i64", "size_t": "i64"}[
            words[-2] if len(words) > 1 else words[0]
        ]

    parameters = [p.strip() for p in " ".join(found[2].split()).split(",") if p.strip() not in ("", "void")]
    return [kind(found[1] + " x")] + [kind(p) for p in parameters]


def java_signatures() -> dict[str, list[str]]:
    kinds = {"JAVA_INT": "i32", "JAVA_LONG": "i64", "ADDRESS": "ptr"}
    found = re.findall(r'function\("(ets_\w+)", FunctionDescriptor\.of\(([^)]*)\)\)', block("java"))
    return {name: [kinds[a.strip()] for a in arguments.split(",")] for name, arguments in found}


def csharp_signatures() -> dict[str, list[str]]:
    def kind(declaration: str) -> str:
        declaration = re.sub(r"\[\w+\]\s*", "", declaration).strip()
        if declaration.startswith("out ") or "[]" in declaration or declaration.startswith("IntPtr"):
            return "ptr"
        return {"int": "i32", "uint": "i32", "long": "i64", "nuint": "i64"}[declaration.split()[0]]

    found = re.findall(r"public static extern (\w+) (ets_\w+)\((.*?)\);", block("csharp"), re.S)
    return {
        name: [kind(result + " x")] + [kind(p) for p in " ".join(params.split()).split(",") if p.strip()]
        for result, name, params in found
    }


class JavaAndDotnetPage(unittest.TestCase):
    def test_abi_checks_match_the_native_library_requirement(self) -> None:
        major, minor = _native.ABI_MAJOR, _native.ABI_MINOR
        for language in ("java", "csharp"):
            source = block(language)
            self.assertIn(f"version >> 16 != {major} || (version & 0xFFFF) < {minor})", source)
            self.assertIn(f"needs {major}.{minor} or a later {major}.x", source)

    def test_java_layouts_match_the_header(self) -> None:
        layouts = java_layouts()
        self.assertEqual(sorted(layouts), sorted(JAVA_STRUCTS))
        for name, struct in JAVA_STRUCTS.items():
            self.assertEqual(layouts[name], mirror(struct), f"Java {name} is {struct}")

    def test_csharp_layouts_match_the_header(self) -> None:
        layouts = csharp_layouts()
        self.assertEqual(sorted(layouts), sorted(CSHARP_STRUCTS))
        for name, struct in CSHARP_STRUCTS.items():
            self.assertEqual(layouts[name], mirror(struct), f"C# {name} is {struct}")

    def test_signatures_match_the_header(self) -> None:
        java, csharp = java_signatures(), csharp_signatures()
        self.assertEqual(sorted(java), sorted(csharp))
        for name in java:
            self.assertEqual(java[name], c_signature(name), f"Java {name}")
            self.assertEqual(csharp[name], c_signature(name), f"C# {name}")

    def test_the_page_uses_only_stable_names(self) -> None:
        text = PAGE.read_text(encoding="utf-8")
        functions = set(re.findall(r"\b(ets_\w+)\(", text))
        self.assertTrue(functions)
        for name in functions:
            self.assertEqual(_stability.C_FUNCTIONS[name], _stability.STABLE, name)
        for struct in MIRRORS:
            self.assertEqual(_stability.C_STRUCTS[struct], _stability.STABLE, struct)

    def test_the_java_example_prints_what_the_page_says(self) -> None:
        javac, java = shutil.which("javac"), shutil.which("java")
        if not (javac and java):
            self.skipTest("no JDK")
        version = subprocess.run([javac, "-version"], check=False, capture_output=True, text=True)
        if version.returncode != 0:  # macOS ships a javac stub that fails when no JDK is installed
            self.skipTest("no JDK")
        release = int(re.findall(r"\d+", version.stdout + " 0")[0])
        if release < 21:
            self.skipTest(f"JDK {release}: the Foreign Function and Memory API needs 21 (preview) or 22")
        source, preview = block("java"), []
        if release == 21:
            # Java 21 has the same API as a preview, with three methods named differently.
            source = re.sub(r"\barena\.allocate\((\w+), (\d+)\)", r"arena.allocateArray(\1, \2)", source)
            source = source.replace(".getString(0)", ".getUtf8String(0)")
            preview = ["--enable-preview", "--release", "21"]
        expected = re.search(r"^```text Prints[^\n]*\n(.*?)^```$", PAGE.read_text(encoding="utf-8"), re.M | re.S)
        assert expected is not None
        with tempfile.TemporaryDirectory() as directory:
            Path(directory, "QuantCbam.java").write_text(source, encoding="utf-8")
            subprocess.run(
                [javac, *preview, "-d", directory, str(Path(directory, "QuantCbam.java"))],
                check=True,
                capture_output=True,
            )
            run = [java, *preview[:1], "--enable-native-access=ALL-UNNAMED", "-cp", directory, "QuantCbam"]
            environment = {**os.environ, "QUANT_CBAM_LIBRARY": str(_native.lib._name)}
            result = subprocess.run(run, capture_output=True, text=True, env=environment, timeout=60, check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, expected[1])


if __name__ == "__main__":
    unittest.main()
