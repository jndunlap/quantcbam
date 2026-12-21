"""Exercise the docs CLI with a tiny checkout that needs no native build."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class DocsTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        root = Path(temp.name) / "docs"
        root.mkdir()
        self.script = root / "scripts/check-docs.py"
        self.script.parent.mkdir()
        shutil.copyfile(Path(__file__).with_name(self.script.name), self.script)
        self.lib = root.parent / "checkout"
        package = self.lib / "python/quant_cbam"
        package.mkdir(parents=True)
        (package / "__init__.py").write_text(
            '__all__ = ["QuantCbamError", "MissingAuction"]\n'
            "class QuantCbamError(Exception): pass\n"
            "class MissingAuction(QuantCbamError): pass\n"
            "DateLike = str\n"
        )
        self.reference = root / "reference/errors.mdx"
        self.reference.parent.mkdir()
        self.reference.write_text('title: "QuantCbamError"\n## MissingAuction\n## DateLike\n')
        self.page = root / "examples.mdx"

    def check(self, page, expected=0, *, use_default=False, flags=(), cxx="c++"):
        self.page.write_text(page)
        args = [] if use_default else ["--lib", self.lib]
        result = subprocess.run(
            [sys.executable, self.script, *args, *flags],
            env={**os.environ, "CXX": cxx, "CARGO_TARGET_DIR": str(self.lib / "engine/target")},
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(result.returncode, expected, result.stderr + result.stdout)
        return result.stdout + result.stderr

    def test_default_checkout_is_relative_to_docs_and_can_be_overridden(self):
        self.assertIn("--lib PATH", self.check("", 2, use_default=True))
        parent = self.lib.parent / "python"
        shutil.copytree(self.lib / "python", parent)
        with (parent / "quant_cbam/__init__.py").open("a") as package:
            package.write("marker = 'parent'\n")
        page = """~~~python
import quant_cbam
print(getattr(quant_cbam, "marker", "checkout"))
~~~
~~~text Output
{expected}
~~~"""
        self.check(page.format(expected="parent"), use_default=True)
        self.check(page.format(expected="checkout"))

    def test_removed_simulation_names(self):
        self.check("Estimate the number due with surrender_due.")
        for name in ("simulate_quarter", "QuarterSimulation", "DecisionWeek", "Estimate"):
            with self.subTest(name=name):
                self.assertIn(f"removed API name {name}", self.check(f"Use `{name}`.", 1))

    def test_isolated_interpreters_use_requested_checkout(self):
        output = self.check("""```python Python
import sys, os, quant_cbam
print(sys.flags.isolated, sys.path[0] == os.environ["PYTHONPATH"])
quant_cbam.first = True
```

```text Output
1 True
```
~~~python
import quant_cbam
print(hasattr(quant_cbam, "first"))
~~~
~~~text Output
False
~~~
""")
        self.assertIn("2 Python examples run", output)

    def test_scenario_import_uses_docs_checkout_only_when_requested(self):
        cookbook = self.page.parent / "cookbook"
        cookbook.mkdir()
        (cookbook / "scenario.py").write_text("from quant_cbam import DateLike\ndeclared = DateLike(80)\n")
        page = """~~~python
from scenario import declared
print(declared)
~~~
~~~text Output
80
~~~
~~~python
import sys
print(any(p.endswith('cookbook') for p in sys.path))
~~~
~~~text Output
False
~~~
"""
        self.assertIn("2 Python examples run", self.check(page))
        self.assertIn("output mismatch", self.check(page.replace("80", "79"), 1))

    def test_numpy_examples_run_only_when_numpy_imports_and_are_never_silently_skipped(self):
        page = """~~~python
import quant_cbam as qc
print(qc.holding_array)
~~~
~~~text Output
ok
~~~
~~~python
print("plain")
~~~
~~~text Output
plain
~~~
"""
        (self.lib / "python/quant_cbam/__init__.py").write_text(
            (self.lib / "python/quant_cbam/__init__.py").read_text() + 'holding_array = "ok"\n'
        )
        # Shadow the host installation so both cases work with or without NumPy.
        fake = self.lib / "python/numpy"
        fake.mkdir()
        (fake / "__init__.py").write_text("raise ImportError('numpy unavailable')\n")
        canonical = page.replace("print(qc.holding_array)", "print(qc.holding([], [], as_array=True))")
        self.assertIn("1 skipped: numpy missing", self.check(canonical))
        missing = self.check(page)
        self.assertIn("1 Python examples run, 0 compile-only blocks, 1 skipped: numpy missing", missing)
        self.assertIn("examples.mdx:1: skipped: numpy missing", missing)
        # A NumPy that the isolated example interpreter can import makes the example run.
        (fake / "__init__.py").write_text("")
        present = self.check(page)
        self.assertIn("2 Python examples run", present)
        self.assertNotIn("skipped", present)
        self.assertIn("output mismatch", self.check(page.replace("\nok\n", "\nno\n"), 1))

    def test_wrapped_pair_checks_the_output(self):
        example = """```python wrap
print("result")
```

```text Output wrap
result
```
"""
        self.assertIn("1 Python examples run, 0 compile-only", self.check(example))
        stale = example.replace("\nresult\n", "\nstale\n")
        self.assertIn("output mismatch", self.check(stale, 1))

    def test_code_group_pairs_python_with_named_output(self):
        page = """<CodeGroup>
```python Python wrap
print("result")
```

```cpp C++ wrap
std::cout << "result\n";
```
</CodeGroup>

```text Python output wrap
result
```
"""
        self.assertIn("1 Python examples run, 0 compile-only", self.check(page))
        stale = page.replace("\nresult\n", "\nstale\n")
        self.assertIn("examples.mdx:2: output mismatch", self.check(stale, 1))
        separated = page.replace("</CodeGroup>", "</CodeGroup>\nExtra text.")
        self.assertIn("Output block not paired", self.check(separated, 1))
        broken = page.replace('print("result")', "if )")
        self.assertIn("examples.mdx:3:", self.check(broken, 1))

    def test_python_output_is_not_a_python_tab(self):
        output = "~~~text Python output\n42\n~~~\n"
        group = "<CodeGroup>\n~~~python Python\nprint(42)\n~~~\n"
        self.assertIn("1 Python examples run", self.check(group + "</CodeGroup>\n" + output))
        self.assertIn("place Output after", self.check(group + output + "</CodeGroup>", 1))
        self.assertIn("Output block not paired", self.check(output, 1))

    def test_code_group_uses_language_or_title_in_either_order(self):
        for label in ("python wrap", "text Python wrap"):
            with self.subTest(label=label):
                group = f"""  <CodeGroup dropdown>
  ~~~cpp C++
  std::cout << 42 << "\n";
  ~~~
  ~~~{label}
  print(42)
  ~~~
  </CodeGroup>
"""
                output = "  ~~~text Output\n  42\n  ~~~\n"
                self.assertIn("1 Python examples run", self.check(group + output))
                excerpt = group.replace("print(42)", "raise AssertionError()")
                self.assertIn("1 compile-only", self.check(excerpt))
                self.assertIn("unclosed CodeGroup", self.check(group.replace("</CodeGroup>", ""), 1))
                inside = group.replace("</CodeGroup>", output + "</CodeGroup>")
                self.assertIn("place Output after", self.check(inside, 1))

    def test_cpp_fences_must_be_real_code(self):
        for label in ("cpp", "cpp C++ wrap", "c++"):
            with self.subTest(label=label):
                page = f"~~~{label}\n#include <iostream>\n\nint x = 1; // a comment\n/* code */\n~~~"
                self.check(page)
                placeholder = page.replace("// a comment", "// [read the price]")
                self.assertIn(
                    "examples.mdx:4: C++ example has a // [...] placeholder step",
                    self.check(placeholder, 1),
                )
                for body in ("  // only a comment\n", "", "\n\n"):
                    empty = f"~~~{label}\n{body}~~~"
                    self.assertIn(
                        "examples.mdx:1: C++ examples must contain code, not only comments",
                        self.check(empty, 1),
                    )
        group = "<CodeGroup>\n~~~text C++\n// [step]\n~~~\n</CodeGroup>"
        output = self.check(group, 1)
        self.assertIn("examples.mdx:3: C++ example has a // [...] placeholder step", output)
        self.assertIn("examples.mdx:2: C++ examples must contain code, not only comments", output)

    def test_code_group_rejects_ambiguous_python_tabs(self):
        page = "<CodeGroup>\n~~~python\npass\n~~~\n~~~text Python\npass\n~~~\n</CodeGroup>"
        self.assertIn("multiple Python tabs", self.check(page, 1))

    def test_cpp_skip_and_output_pairing(self):
        tab = "~~~cpp C++\nint main() {}\n~~~\n"
        group = "<CodeGroup>\n" + tab + "</CodeGroup>\n"
        output = "~~~text C++ output wrap\n~~~\n"
        self.assertIn("C++ checks skipped: --no-cpp", self.check(group + output, flags=["--no-cpp"]))
        self.assertIn("compiler 'missing-cxx' not found", self.check(group, cxx="missing-cxx"))
        self.assertIn("no quant_cbam.hpp", self.check(group, cxx=sys.executable))
        (self.lib / "cpp/include").mkdir(parents=True)
        (self.lib / "cpp/include/quant_cbam.hpp").touch()
        self.assertIn("libeuets_c.a missing", self.check(group, cxx=sys.executable))
        self.assertIn("duplicate C++ output", self.check(group + output * 2, 1))
        self.assertIn("multiple C++ tabs", self.check(group.replace(tab, tab * 2), 1))
        self.assertIn("place Output after", self.check(group.replace(tab, tab + output), 1))
        self.assertIn("Output block not paired", self.check(group + "Gap.\n" + output, 1))
        self.assertIn("Output block not paired", self.check("~~~python\npass\n~~~\n" + output, 1))
        bad_python = "~~~python\nprint(42)\n~~~\n~~~text Output\n0\n~~~"
        self.assertIn("output mismatch", self.check(group + bad_python, 1, flags=["--no-cpp"]))

    def build_cpp_fixture(self):
        # Exercise the real compiler and linker without depending on a Rust build.
        include = self.lib / "cpp/include"
        include.mkdir(parents=True)
        (include / "quant_cbam.hpp").write_text("int answer();\n")
        release = self.lib / "engine/target/release"
        release.mkdir(parents=True)
        subprocess.run(
            ["c++", "-x", "c++", "-c", "-", "-o", "answer.o"], cwd=release, check=True,
            input="int answer() { return 42; }", text=True,
        )
        subprocess.run(["ar", "rcs", "libeuets_c.a", "answer.o"], cwd=release, check=True)

    @unittest.skipUnless(shutil.which("c++") and shutil.which("ar"), "needs C++ and ar")
    def test_standalone_cpp_checks_output_but_skips_signatures(self):
        self.build_cpp_fixture()
        page = r"""~~~cpp
int answer();
~~~
~~~cpp
#include "quant_cbam.hpp"
#include <cstdio>
int main() { std::printf("%d\n", answer()); }
~~~
~~~text Output
42
~~~
"""
        self.assertIn("1 C++ examples checked", self.check(page))
        self.assertIn("output mismatch", self.check(page.replace("42", "43"), 1))

    @unittest.skipUnless(shutil.which("c++") and shutil.which("ar"), "needs C++ and ar")
    def test_cpp_scenario_include_is_per_example(self):
        self.build_cpp_fixture()
        cookbook = self.page.parent / "cookbook"
        cookbook.mkdir()
        (cookbook / "scenario.hpp").write_text(
            '#include "quant_cbam.hpp"\nnamespace scenario { inline const int declared = answer(); }\n'
        )
        page = r"""<CodeGroup>
~~~cpp C++
#include "scenario.hpp"
#include <cstdio>
int main() { std::printf("%d\n", scenario::declared); }
~~~
</CodeGroup>
~~~text Output
42
~~~
<CodeGroup>
~~~cpp C++
#if __has_include("scenario.hpp")
#error Unexpected Cookbook include path
#endif
int main() {}
~~~
</CodeGroup>
"""
        self.assertIn("2 C++ examples checked", self.check(page))

    @unittest.skipUnless(shutil.which("c++") and shutil.which("ar"), "needs C++ and ar")
    def test_cpp_compiles_links_runs_and_checks_outputs(self):
        self.build_cpp_fixture()
        group = r"""<CodeGroup>
~~~python Python
print(42)
~~~
~~~cpp C++ wrap
#include "quant_cbam.hpp"
#include <cstdio>
static_assert(__cplusplus >= 201703L);
int main() { std::printf("%d\n", answer()); }
~~~
</CodeGroup>
"""
        shared = "~~~text Output wrap\n42\n~~~\n"
        python = "~~~text Python output wrap\n42\n~~~\n"
        cpp = "~~~text C++ output wrap\n43\n~~~\n"
        different = group.replace("answer()", "answer() + 1")
        page = group + shared + different + python + cpp + different + cpp + python
        self.assertIn("3 C++ examples checked, 3 with expected output", self.check(page))
        self.assertIn("examples.mdx:5: C++: output mismatch", self.check(different + shared, 1))
        self.assertIn("received '42", self.check(group + python + cpp, 1))
        self.assertIn("C++ differs from Python output", self.check(different + python))
        self.assertIn("1 with expected output", self.check(different + shared + cpp))
        self.assertIn("1 with expected output", self.check(group + shared.replace("42", "4...")))
        failed = group.replace("answer());", "answer()); return 1;")
        self.assertIn("C++ execution failed", self.check(failed + shared, 1))
        self.assertIn("C++ execution failed", self.check(failed, 1))
        signature = "<CodeGroup>\n~~~cpp\nnamespace quant_cbam { int answer(); }\n~~~\n</CodeGroup>"
        self.assertNotIn("C++ examples checked", self.check(signature))
        unused = group.replace("int main() {", "int main() { int unused;")
        self.assertIn("C++ compilation failed", self.check(unused + shared, 1))
        self.assertIn("0 documentation issues", self.check(unused + shared, flags=["--no-cpp"]))

    def test_mismatch_and_whitespace(self):
        for expected in ("two", "one ", "o...e", "...", "   ..."):
            with self.subTest(expected=expected):
                output = self.check(
                    f'~~~python\nprint("one")\n~~~\n\n~~~text Output\n{expected}\n~~~', 1
                )
                self.assertIn("examples.mdx:1: output mismatch", output)
                self.assertIn("received", output)

    def test_long_sidebar_label_is_an_error(self):
        page = '---\ntitle: "A title far too long for one sidebar row"\n---\n\nText.\n'
        self.assertIn("sidebar label is 40 characters, over 28", self.check(page, 1))
        short = '---\ntitle: "A long title for the page itself"\nsidebarTitle: "Short"\n---\n\nText.\n'
        self.assertIn("0 documentation issues", self.check(short))

    def test_unpaired_output_is_an_error(self):
        for label, gap in [
            ("text output", ""),
            ("text Python Output wrap", ""),
            ("txt Output wrap", ""),
            ("TEXT OUTPUT", ""),
            ("text Output wrap", "A stray paragraph.\n"),
        ]:
            with self.subTest(label=label, gap=gap):
                page = f'~~~python\nprint("ok")\n~~~\n{gap}~~~{label}\nok\n~~~'
                line = 5 if gap else 4
                self.assertIn(f"examples.mdx:{line}: Output block not paired", self.check(page, 1))
        self.assertIn("Output block not paired", self.check("~~~text Output\nok\n~~~", 1))

    def test_bad_label_cannot_hide_a_failing_example(self):
        for label in ("text wrap Output", "text Ouptut", "text Result", "text"):
            with self.subTest(label=label):
                page = f"~~~python wrap\nraise RuntimeError()\n~~~\n\n~~~{label}\nok\n~~~"
                self.assertIn("examples.mdx:5: Output block not paired", self.check(page, 1))
        self.assertIn("1 compile-only", self.check("~~~python wrap\nraise RuntimeError()\n~~~"))

    def test_common_words_only_count_as_api_references(self):
        prose = (
            "## Market inputs\nWe describe ice and [EEX](https://www.eex.com).\n"
            "See `https://www.eex.com`.\n~~~python\nurl = 'https://www.eex.com'\n~~~"
        )
        self.check(prose)
        for code, name in [
            ("from quant_cbam import Auction, Market", "Market"),
            ("quant_cbam.eex", "eex"),
            ("qc.eex", "eex"),
            ("`ice`", "ice"),
            ("describe()", "describe"),
            ("~~~python\nold = Market\n~~~", "Market"),
        ]:
            with self.subTest(code=code):
                output = self.check(code, 1)
                self.assertIn(f"removed API name {name}", output)
                self.assertIn("examples.mdx:", output)

    def test_uncaught_library_error_after_stdout(self):
        page = """```python Python
from quant_cbam import MissingAuction
print("checking")
raise MissingAuction("missing 2027-W11")
```

```text Output
checking
quant_cbam.MissingAuction: missing ...
```
"""
        self.check(page)
        self.check(page.replace("missing ...", "missing 2027-W11"))
        self.assertIn("output mismatch", self.check(page.replace("missing ...", "wrong ..."), 1))

    def test_unrelated_exception_fails_even_if_output_looks_right(self):
        output = self.check(
            '~~~python\nprint("ok")\nraise RuntimeError("boom")\n~~~\n~~~text Output\nok\n~~~', 1
        )
        self.assertIn("RuntimeError: boom", output)

    def test_compile_only_and_fence_boundaries(self):
        output = self.check("""~~~python Python
raise AssertionError()
~~~
This paragraph separates the blocks.
~~~text
unrelated
~~~
    ``````python
    print("indented")
    ``````

    ```text Output
    indented
    ```
~~~text
~~~python
~~~
""")
        self.assertIn("1 Python examples run, 1 compile-only", output)
        self.assertIn("examples.mdx:3:", self.check("Note\n~~~python\nif )\n~~~", 1))
        self.assertIn("unclosed code fence", self.check("~~~python\npass", 1))

    def test_renamed_package_and_native_names(self):
        self.check(
            "quant_cbam, quant_cbam.price_in_force, QuantCbamError and QUANT_CBAM_LIBRARY\n"
            "euets-fixing, euets-rules, euets-c and libeuets_c.dylib\n"
            "libeuets_c.so, euets_c.dll and EUETS_TOOLS=/tmp/euets-tools"
        )
        for line, name in [
            ("import euets", "euets"),
            ("from euets import Auction", "euets"),
            ("pip install euets", "euets"),
            ("euets.MissingFixing", "euets"),
            ("except EuetsError:", "EuetsError"),
            ("export EUETS_LIBRARY=/tmp/libeuets_c.so", "EUETS_LIBRARY"),
        ]:
            with self.subTest(line=line):
                self.assertIn(f"removed API name {name}", self.check(line, 1))

    def test_prompts_old_names_and_reference_headings(self):
        self.reference.write_text("## QuantCbamError\n## UnknownType\n~~~text\n## Fake\n~~~")
        output = self.check("Old >>> prompt\nremoved simulate_quarter()", 1)
        self.assertIn("leftover >>> prompt", output)
        self.assertIn("removed API name simulate_quarter", output)
        self.assertIn("missing reference heading for quant_cbam.MissingAuction", output)
        self.assertIn("unknown reference name quant_cbam.UnknownType", output)
        self.assertNotIn("quant_cbam.Fake", output)


if __name__ == "__main__":
    unittest.main()
