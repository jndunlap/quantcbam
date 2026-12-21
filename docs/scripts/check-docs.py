#!/usr/bin/env python3
"""Check the MDX examples and reference against a built quantcbam checkout."""

import argparse
import ast
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# Rust crates, the native library and the external tools directory keep their names.
REMOVED = re.compile(
    r"\b(?:euets(?!-(?:fixing|rules|c|tools)\b)|EuetsError|EUETS_LIBRARY|"
    r"cbam_cost|inspect_market|simulate_quarter|QuarterSimulation|DecisionWeek)\b"
)
# These names also occur in ordinary prose and exchange URLs.
COMMON_NAME = re.compile(r"\b(?:Market|Estimate|ice|eex|describe)\b")
URL = re.compile(r"https?://[^\s`'\")]+")
API_CONTEXT = re.compile(
    r"`[^`\n]+`|\bfrom\s+quant_cbam\s+import\b.*|\b(?:quant_cbam|qc)\.\w+|\b\w+(?=\()"
)
FENCE = re.compile(r"\s*(`{3,}|~{3,})")
CODE_GROUP = re.compile(r"<CodeGroup(?:\s+[^>]*)?>")
# Mintlify uses the front matter title as the page's H1.
HEADING = re.compile(r"^\s*(?:#{1,6}\s+|title:\s+)(.+?)\s*$")
API_NAME = re.compile(r"(?:quant_cbam\.)?([A-Za-z_]\w*)(?:\(.*\))?")
LABELS = {"Parameters", "Returns", "Raises", "Example", "Types", "Errors"}


# The longest label that fits on one sidebar row ("The last week of the quarter").
SIDEBAR_MAX = 28


def sidebar_label(path):
    """The sidebar label Mintlify shows: sidebarTitle, else title."""
    text = (ROOT / path).read_text(encoding="utf-8")
    if not text.startswith("---"):
        return ""
    head = text.split("---")[1]
    for key in ("sidebarTitle", "title"):
        match = re.search(rf"^{key}:\s*\"?(.*?)\"?\s*$", head, re.M)
        if match:
            return match.group(1)
    return ""


def pages():
    for directory, dirs, files in os.walk(ROOT):
        dirs[:] = sorted(d for d in dirs if not d.startswith(".") and d != "node_modules")
        for name in sorted(files):
            if name.endswith(".mdx"):
                yield (Path(directory) / name).relative_to(ROOT)


# -I ignores PYTHONPATH. Keep the requested checkout first and add the
# Cookbook only for examples that import the shared scenario.
RUN = """
import os, sys
sys.path.insert(0, os.environ["PYTHONPATH"])
import quant_cbam
if len(sys.argv) > 2:
    sys.path.insert(1, sys.argv.pop())
try:
    exec(compile(sys.stdin.read(), sys.argv[1], "exec"), {"__name__": "__main__"})
except quant_cbam.QuantCbamError as error:
    print(f"{type(error).__module__}.{type(error).__name__}: {error}")
"""


def needs_numpy(code):
    """True for an example that imports NumPy or asks for array output."""
    for node in ast.walk(ast.parse(code)):
        if isinstance(node, ast.Import) and any(a.name.split(".")[0] == "numpy" for a in node.names):
            return True
        if isinstance(node, ast.ImportFrom) and (node.module or "").split(".")[0] == "numpy":
            return True
        name = node.attr if isinstance(node, ast.Attribute) else node.id if isinstance(node, ast.Name) else ""
        if isinstance(node, ast.keyword) and node.arg == "as_array" and not (
            isinstance(node.value, ast.Constant) and node.value.value is False
        ):
            return True
        if name.endswith("_array"):
            return True
    return False


_NUMPY = {}


def numpy_available(source):
    """Whether the isolated example interpreter can import NumPy, probed once per checkout."""
    if source not in _NUMPY:
        probe = "import os, sys\nsys.path.insert(0, os.environ['PYTHONPATH'])\nimport numpy\n"
        result = subprocess.run(
            [sys.executable, "-I", "-B", "-c", probe],
            capture_output=True,
            check=False,
            env={**os.environ, "PYTHONPATH": str(source)},
        )
        _NUMPY[source] = result.returncode == 0
    return _NUMPY[source]


def run_example(source, where, code, expected):
    command = [sys.executable, "-I", "-B", "-c", RUN, where]
    for node in ast.walk(ast.parse(code)):
        if (isinstance(node, ast.ImportFrom) and node.module == "scenario") or (
            isinstance(node, ast.Import) and any(alias.name == "scenario" for alias in node.names)
        ):
            command.append(str(ROOT / "cookbook"))
            break
    try:
        result = subprocess.run(
            command,
            input=code,
            text=True,
            capture_output=True,
            timeout=30,
            check=False,
            env={**os.environ, "PYTHONPATH": str(source)},
        )
    except subprocess.TimeoutExpired:
        return f"{where}: example timed out"
    if result.returncode:
        return f"{where}: example failed\n{result.stderr.strip() or result.returncode}"
    return compare_output(where, result.stdout, expected)


def compare_output(where, actual, expected):
    if expected.endswith("...\n") and expected[:-4].strip() and actual.startswith(expected[:-4]):
        return None
    if actual != expected:
        return f"{where}: output mismatch\n  expected {expected!r}\n  received {actual!r}"
    return None


def cpp_toolchain(checkout):
    compiler = os.environ.get("CXX") or "c++"
    cxx = shutil.which(compiler)
    include = checkout / "cpp/include"
    release = Path(os.environ.get("CARGO_TARGET_DIR", checkout / "engine/target")).resolve() / "release"
    library = release / "libeuets_c.a"
    if not cxx:
        print(f"C++ checks skipped: compiler {compiler!r} not found. Set CXX.", file=sys.stderr)
    elif not (include / "quant_cbam.hpp").is_file():
        print(f"C++ checks skipped: no quant_cbam.hpp in {include}.", file=sys.stderr)
    elif not library.is_file():
        print(f"C++ checks skipped: {library} missing. Run scripts/build-python.sh.", file=sys.stderr)
    else:
        # Same static library and system dependencies as scripts/check-cpp.sh.
        link = [str(library)]
        if sys.platform == "win32":
            link.extend(["-lws2_32", "-luserenv", "-lbcrypt", "-lntdll", "-ladvapi32"])
        elif sys.platform != "darwin":
            link.extend(["-lpthread", "-ldl", "-lm"])
        flags = ["-std=c++17", "-Wall", "-Wextra", "-Werror", "-I", str(include)]
        return [str(Path(cxx).absolute()), *flags], link
    return None


def run_cpp(toolchain, example):
    where, code, _ = example
    flags, link = toolchain
    with tempfile.TemporaryDirectory() as directory:
        source = Path(directory) / "example.cpp"
        program = Path(directory) / "example.exe"
        source.write_text(code, encoding="utf-8")
        build = list(flags)
        if re.search(r'^\s*#\s*include\s*"scenario\.hpp"', code, re.MULTILINE):
            build.extend(["-I", str(ROOT / "cookbook")])
        build.extend([str(source), *link, "-o", str(program)])
        try:
            for stage, command in (("compilation", build), ("execution", [str(program)])):
                result = subprocess.run(
                    command, cwd=directory, stdin=subprocess.DEVNULL, text=True, capture_output=True,
                    errors="replace", timeout=30,
                )
                if result.returncode:
                    return None, f"{where}: C++ {stage} failed\n{result.stderr.strip() or result.returncode}"
        except subprocess.TimeoutExpired:
            return None, f"{where}: C++ {stage} timed out"
        except OSError as exc:
            return None, f"{where}: C++ {stage} failed: {exc}"
        return result.stdout, None


def check_cpp(toolchain, examples, problems):
    compared = advisory = 0
    with ThreadPoolExecutor(max_workers=min(4, os.cpu_count() or 1)) as pool:
        # Keep diagnostics in page order even when compilers finish out of order.
        results = pool.map(lambda item: run_cpp(toolchain, item), examples)
        for (where, _, outputs), (actual, error) in zip(examples, results):
            if error:
                problems.append(error)
                continue
            expected = outputs.get("C++", outputs.get("shared"))
            if expected is not None:
                compared += 1
                mismatch = compare_output(f"{where}: C++", actual, expected)
                if mismatch:
                    problems.append(mismatch)
            elif "Python" in outputs:
                # A Python-only label doesn't promise matching C++ diagnostics.
                advisory += 1
                if compare_output(where, actual, outputs["Python"]):
                    print(f"{where}: C++ differs from Python output. C++ printed {actual!r}", file=sys.stderr)
    print(f"{len(examples)} C++ examples checked, {compared} with expected output, {advisory} compared to Python only")


def output_label(info):
    if info[:2] == ["text", "Output"]:
        return "shared"
    if info[:3] in (["text", "Python", "output"], ["text", "C++", "output"]):
        return info[1]
    return None


@dataclass
class Example:
    end: int
    tabs: dict[str, tuple[int, str]]
    outputs: dict[str, str] = field(default_factory=dict)


def pair_output(examples, lines, info, start, end, code):
    label = output_label(info)
    last = examples[-1] if examples else None
    adjacent = last and not any(s.strip() for s in lines[last.end : start - 1])
    if adjacent and (label == "shared" or label in last.tabs):
        if label in last.outputs:
            return f"duplicate {label} output"
        last.outputs[label] = code
        last.end = end
    elif (adjacent and not last.outputs) or "output" in (word.lower() for word in info[1:]):
        return "Output block not paired. Place text Output, text Python output or text C++ output after the example."


def check_page(path, headings, source, cpp_examples, skipped=None):
    lines = (ROOT / path).read_text(encoding="utf-8").splitlines(keepends=True)
    problems = []
    examples = []

    def check_line(number, line, python=False):
        for match in REMOVED.finditer(line):
            problems.append(f"{path}:{number}: removed API name {match[0]}")
        code = line if python else " ".join(API_CONTEXT.findall(line))
        for match in COMMON_NAME.finditer(URL.sub("", code)):
            problems.append(f"{path}:{number}: removed API name {match[0]}")
        if ">>>" in line:
            problems.append(f"{path}:{number}: leftover >>> prompt")

    # Each group owns its adjacent outputs, in either language order.
    group_start = None
    tabs = {}
    remaining = enumerate(lines, 1)
    for number, line in remaining:
        check_line(number, line)
        if CODE_GROUP.fullmatch(line.strip()):
            if group_start is not None:
                problems.append(f"{path}:{number}: nested CodeGroup")
            group_start = number
            tabs = {}
        elif line.strip() == "</CodeGroup>":
            if group_start is None:
                problems.append(f"{path}:{number}: unexpected </CodeGroup>")
            elif tabs:
                examples.append(Example(number, tabs))
            group_start = None
        elif opening := FENCE.match(line):
            marker = opening[1]
            info = line[opening.end() :].strip().split()
            language = info[0].lower() if info else ""
            title = info[1].strip("'\"").lower() if group_start is not None and len(info) > 1 else ""
            cpp = language in ("cpp", "c++") or title == "c++"
            python = not cpp and (language == "python" or title == "python")
            indent = opening.start(1)
            block = []
            code_lines = []
            for end, body in remaining:
                check_line(end, body, python=python)
                stripped = body.strip()
                if stripped.startswith(marker) and not stripped.strip(marker[0]):
                    if cpp and not any(text and not text.startswith("//") for text in code_lines):
                        problems.append(f"{path}:{number}: C++ examples must contain code, not only comments")
                    code = "".join(block)
                    if group_start is not None:
                        if output_label(info):
                            problems.append(f"{path}:{number}: place Output after </CodeGroup>")
                        elif python or cpp:
                            name = "Python" if python else "C++"
                            if name in tabs:
                                problems.append(f"{path}:{number}: multiple {name} tabs in CodeGroup")
                            tabs[name] = (number, code)
                    elif python or cpp:
                        name = "Python" if python else "C++"
                        examples.append(Example(end, {name: (number, code)}))
                    elif language in ("text", "txt"):
                        problem = pair_output(examples, lines, info, number, end, code)
                        if problem:
                            problems.append(f"{path}:{number}: {problem}")
                    break
                if cpp:
                    code_lines.append(stripped)
                    if "// [" in stripped:
                        problems.append(f"{path}:{end}: C++ example has a // [...] placeholder step")
                # Remove the fence indentation, preserving whitespace in the example.
                spaces = len(body) - len(body.lstrip(" "))
                block.append(body[min(spaces, indent) :])
            else:
                problems.append(f"{path}:{number}: unclosed code fence")
        elif path.parts[0] == "reference" and (heading := HEADING.match(line)):
            title = heading[1].strip("`'\" ")
            if title not in LABELS and (name := API_NAME.fullmatch(title)):
                headings[name[1]] = f"{path}:{number}"

    if group_start is not None:
        problems.append(f"{path}:{group_start}: unclosed CodeGroup")
    ran = compiled = 0
    for example in examples:
        if "C++" in example.tabs:
            start, code = example.tabs["C++"]
            # Reference signatures declare overloads without a runnable program.
            if example.outputs or re.search(r"\bmain\s*\(", code):
                cpp_examples.append((f"{path}:{start}", code, example.outputs))
        if "Python" not in example.tabs:
            continue
        start, code = example.tabs["Python"]
        try:
            compile(code, str(path), "exec")
        except SyntaxError as exc:
            problems.append(f"{path}:{start + (exc.lineno or 0)}: {exc.msg}")
            continue
        expected = example.outputs.get("Python", example.outputs.get("shared"))
        if expected is None:
            compiled += 1
        elif needs_numpy(code) and not numpy_available(source):
            if skipped is not None:
                skipped.append(f"{path}:{start}")
        else:
            ran += 1
            problem = run_example(source, f"{path}:{start}", code, expected)
            if problem:
                problems.append(problem)
    return ran, compiled, problems


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lib", type=Path, help="quantcbam checkout (defaults to the parent of docs/)")
    parser.add_argument("--no-cpp", action="store_true", help="skip compiling and running C++ examples")
    args = parser.parse_args()
    source = (args.lib.resolve() if args.lib else ROOT.parent) / "python"
    if not (source / "quant_cbam" / "__init__.py").is_file():
        parser.error(f"no quant_cbam package in {source}. Pass --lib PATH to select a quantcbam checkout.")
    sys.dont_write_bytecode = True
    sys.path.insert(0, str(source))
    try:
        import quant_cbam
    except ImportError as exc:
        parser.error(str(exc))

    ran = compiled = 0
    headings = {}
    problems = []
    cpp_examples = []
    skipped = []
    for path in pages():
        executed, checked, issues = check_page(path, headings, source, cpp_examples, skipped)
        ran += executed
        compiled += checked
        problems.extend(issues)
        label = sidebar_label(path)
        if len(label) > SIDEBAR_MAX:
            problems.append(f"{path}: sidebar label is {len(label)} characters, over {SIDEBAR_MAX}: {label}")

    if args.no_cpp:
        print("C++ checks skipped: --no-cpp", file=sys.stderr)
    elif cpp_examples and (toolchain := cpp_toolchain(source.parent)):
        check_cpp(toolchain, cpp_examples, problems)

    exports = set(quant_cbam.__all__)
    for name in sorted(exports - headings.keys()):
        problems.append(f"missing reference heading for quant_cbam.{name}")
    for name, where in headings.items():
        if not hasattr(quant_cbam, name) or (name not in exports and name != "DateLike"):
            problems.append(f"{where}: unknown reference name quant_cbam.{name}")

    for problem in problems:
        print(problem, file=sys.stderr)
    for where in skipped:
        print(f"{where}: skipped: numpy missing", file=sys.stderr)
    numpy_note = f", {len(skipped)} skipped: numpy missing" if skipped else ""
    print(
        f"{ran} Python examples run, {compiled} compile-only blocks{numpy_note}, "
        f"{len(problems)} documentation issues"
    )
    return int(bool(problems))


if __name__ == "__main__":
    sys.exit(main())
