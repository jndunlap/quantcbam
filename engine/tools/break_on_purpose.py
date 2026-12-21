"""Breaks one rule of the Rust code at a time and confirms the checks fail.

Each entry below is a deliberate mistake: a file, the correct text, and the
wrong text put in its place. Run relevant tests on that copy until a test
fails. A mistake that survives, or a copy that cannot build, fails the check.

The comparison with the model checker is left out here because it takes
minutes for each mistake. `--with-model` includes it. `--model-only` runs
nothing but the comparison, and reports which mistakes it catches on its
own: a mistake it misses is outside the bounds of the graphs, or outside
what the model says.

Cargo builds the copies in one temporary workspace, sharing dependencies.
--jobs N sets the build and test parallelism (default: available processors).
Other arguments select mistakes by substring.
"""
import argparse
import concurrent.futures
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ENGINE = pathlib.Path(__file__).resolve().parent.parent
A = "account.rs"
# Files outside the model graphs, with the unit tests that alone count for them.
COMPARISONS = {}
MISTAKES = [
    ("liable at exactly the threshold", A, "self.of(y).mass > THRESHOLD_KG", "self.of(y).mass >= THRESHOLD_KG"),
    ("holding share rounds down when it should round up", A, "n.div_ceil(100)", "n / 100"),
    ("certificates last a year longer", A, "u64::from(vintage) + u64::from(EXPIRY_LAG) <= u64::from(year)", "u64::from(vintage) + u64::from(EXPIRY_LAG) < u64::from(year)"),
    ("the holding check never fails", A, "self.edit(y).holding_breach = true;", ""),
    ("the holding check starts a year late", A, "if y >= HOLDING_FROM_YEAR", "if y > HOLDING_FROM_YEAR"),
    ("the holding share is 40%", A, "pub const HOLDING_SHARE_PCT: u64 = 50;", "pub const HOLDING_SHARE_PCT: u64 = 40;"),
    ("no holding check at the year end", A, "Period::Q1 | Period::Q2 | Period::Q4b => s.holding_check(x, 0),", "Period::Q1 | Period::Q2 => s.holding_check(x, 0),\n                    Period::Q4b => {}"),
    ("a holding breach is recorded when a purchase is made", A, "increase(&mut s.edit(y).bought, n)?;", "increase(&mut s.edit(y).bought, n)?;\n                s.edit(y).holding_breach = true;"),
    ("holding check fails when exactly enough is held", A, "+ u128::from(extra) < u128::from(self.required(x, y))", "+ u128::from(extra) <= u128::from(self.required(x, y))"),
    ("no cap on sell-back", A, "&& n <= s.returnable(x, bought)", ""),
    ("sales open in 2026", A, "y >= SALES_OPEN_YEAR)", "y >= FIRST_IMPORT_YEAR)"),
    ("surrender without a declaration", A, "&& (r.declared || r.settled)", ""),
    ("surrender more than is due", A, "&& n <= s.due(t) - r.surrendered)", ")"),
    ("late declaration changes the assessed amount", A, "matches!(s.period, Period::Q1 | Period::Q2 | Period::Q3);", "true;"),
    ("unauthorised import not flagged", A, "if r.mass > THRESHOLD_KG && !authorised {", "if false {"),
    ("shortfall not recorded", A, "r.shortfall = shortfall;", ""),
    ("the 30 September check ignores the setting", A, "if x.holding_before_surrender {", "if false {"),
    ("the 30 September check adds back lots X1 does not count", A, "if x.carry_over_counts || purchased(bought) == y {", "if true {"),
    ("grace is never cleared", A, "s.edit(y).grace = false;", ""),
    ("grace is set again in a year already liable", A, "let crossed = !s.liable(y) && mass > THRESHOLD_KG;", "let crossed = mass > THRESHOLD_KG;"),
    ("carried-over certificates always count", A, "if x.carry_over_counts {", "if true {"),
    ("swap declaration inputs 0 and 1", A, "r.verified = verified;",
     "r.verified = match verified { 0 => 1, 1 => 0, v => v };"),
    ("ordinary cancellation one year early", A, "EXPIRY_LAG: u32 = 2;", "EXPIRY_LAG: u32 = 1;"),
    ("special class survives November 2027", A, "year >= 2027", "year >= 2028"),
    ("P4 rejects a lawful second year", A, "b.checked_add(2).is_some_and(|end| end < y)", "b.checked_add(1).is_some_and(|end| end < y)"),
    ("two classes merge at one price", A, "if for_2026 { SPECIAL } else { y }", "y"),
    ("holding uses the estimate", A, "self.of(y).holding) * u128::from(HOLDING", "self.of(y).emissions) * u128::from(HOLDING"),
    ("assessment follows the estimate", A, "increase(&mut r.assessment, assessment)?;", "increase(&mut r.assessment, emissions)?;"),
    ("no grace in the crossing quarter", A, "&& !self.of(y).grace", ""),
    ("legacy override allows premature sale", A, "&& clear)", "&& (clear || x.repurchase_before_surrender))"),
    ("November sell-back", A, "&& s.period != Period::Q4b", ""),
    ("exempt buyer loses repurchase right", A, "self.of(y).bought", "self.required(x, y)"),
    ("fourth-quarter crossing keeps a cap", A, "if self.of(y).late_crossing {", "if false {"),
    ("fourth-quarter crossing never recorded", A, "r.late_crossing |= late;", ""),
    ("refuse a late confirmation", A, "in_time || verified == s.of(p).assessment", "in_time"),
    ("2026 purchase allowed after special expiry", A, "y != 2027 || s.period == Period::Q4b", "y != 2027"),
    ("special return wrongly subject to ordinary cap", A, "self.held(2027)", "0"),
]


# Start with the small examples. Only build the next target for mistakes
# which survived.
TESTS = {
    "scenarios": (A,),
    "obligation": (A,),
    "random_runs": (A,),
}


def prepare(root, chosen, with_model):
    shutil.copy(ENGINE / "Cargo.lock", root)
    shutil.copytree(ENGINE / "scenarios", root / "scenarios")
    if with_model:
        shutil.copytree(ENGINE / "tla", root / "tla")
        (root.parent / "tools").symlink_to(ENGINE.parent / "tools")
    workspace = (ENGINE / "Cargo.toml").read_text()
    # Most copies only need the small examples. Skip optimisation for these
    # disposable builds, keeping the engine's test assertions and overflow checks.
    # Only the copies made below are members: the viewer's server is left out.
    workspace, found = re.subn(r"members = \[[^\]]*\]", 'members = ["crates/*"]', workspace)
    if found != 1:
        sys.exit("engine/Cargo.toml: expected one members list")
    (root / "Cargo.toml").write_text(workspace + """
[profile.mutation]
inherits = "test"
opt-level = 0
debug = 0
incremental = false
""")
    original = ENGINE / "crates/cbam-engine"
    # Share one unmodified copy of the legal tables across all mutants.
    shutil.copytree(original.parent / "euets-rules", root / "crates/euets-rules")
    shutil.copytree(original.parent / "euets-fixing", root / "crates/euets-fixing",
                    ignore=shutil.ignore_patterns("target"))
    manifest = (original / "Cargo.toml").read_text()
    for package, (what, file, right, wrong) in chosen.items():
        copy = root / "crates" / package
        shutil.copytree(original, copy)
        # Distinct package names, same library import in the unmodified tests.
        member = manifest.replace('name = "cbam-engine"', f'name = "{package}"\nautobins = false')
        (copy / "Cargo.toml").write_text(member + '\n[lib]\nname = "cbam_engine"\n')
        source = copy / "src" / file
        text = source.read_text()
        if text.count(right) != 1:
            sys.exit(f"{what}: the text to change must appear exactly once in {file}")
        source.write_text(text.replace(right, wrong))


def build(root, packages, target, jobs):
    """Require a successful build of every selected copy before running tests."""
    command = ["cargo", "test", "--profile", "mutation", "--quiet", "--no-run",
               "--test", target, "--jobs", str(jobs), "--message-format=json-render-diagnostics"]
    for package in packages:
        command.extend(["-p", package])
    env = dict(os.environ, CARGO_TARGET_DIR=str(root / "target"))
    result = subprocess.run(command, cwd=root, env=env, capture_output=True, text=True)
    if result.returncode:
        sys.exit(f"{result.stderr}build failed for {target}, no test failure credited")
    binaries = {}
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message["target"]["name"] == target:
            package = pathlib.Path(message["manifest_path"]).parent.name
            binaries[package] = message["executable"]
    if set(binaries) != set(packages) or not all(binaries.values()):
        sys.exit(f"missing test executable for {target}")
    return binaries


def failure(command, cwd):
    result = subprocess.run(command, cwd=cwd, capture_output=True, text=True)
    if result.returncode == 0:
        return None
    if any(error in result.stderr for error in ("TLC failed for", "run java", "scripts/fetch-tools.sh")):
        sys.exit(f"{cwd.name}: model checker error\n{result.stderr}")
    failed = re.search(r"^test (\S+) \.\.\. FAILED$", result.stdout, re.M)
    if result.returncode == 101 and failed and "test result: FAILED." in result.stdout:
        return failed.group(1)
    sys.exit(f"{cwd.name}: command failed without a failed test\n{result.stdout}{result.stderr}")


def run_test(binary, target, file, cwd):
    return failure([binary, "--test-threads=1"], cwd)


def check(root, chosen, jobs, with_model, model_only=False):
    remaining = dict(chosen)
    # Price generation, annual input preparation and replay are outside
    # the graphs. Only the specified reference test counts for each.
    for p, (_, file, _, _) in chosen.items():
        if file in COMPARISONS:
            names = COMPARISONS[file]
            test = failure(["cargo", "test", "--profile", "mutation", "--lib", "--",
                            "--exact", *([names] if isinstance(names, str) else names)],
                           root / "crates" / p)
            if test:
                print(f"caught:   {remaining.pop(p)[0]} ({test})", flush=True)

    if model_only:
        with_model = True
        remaining = dict(chosen)
    if with_model:
        # Each comparison uses several processors; the dumps are shared through the graph cache.
        def compared(p):
            return failure(["cargo", "test", "--profile", "model", "--test", "model", "--",
                            "--include-ignored", "--nocapture"], root / "crates" / p)
        with concurrent.futures.ThreadPoolExecutor(max(1, jobs // 4)) as pool:
            for p, test in zip(list(remaining), pool.map(compared, list(remaining))):
                if test:
                    print(f"caught:   {remaining.pop(p)[0]} (model::{test})", flush=True)

    # With --model-only, nothing but the comparison may catch a mistake.
    with concurrent.futures.ThreadPoolExecutor(jobs) as pool:
        for target, files in ({} if model_only else TESTS).items():
            packages = [p for p, (_, file, _, _) in remaining.items() if file in files]
            if not packages:
                continue
            binaries = build(root, packages, target, jobs)
            futures = {p: pool.submit(run_test, binaries[p], target, chosen[p][1], root / "crates" / p)
                       for p in packages}
            for p, future in futures.items():
                test = future.result()
                if test:
                    print(f"caught:   {remaining.pop(p)[0]} ({target}::{test})", flush=True)

    if model_only:
        for what, *_ in remaining.values():
            print("MISSED by the comparison: " + what)
        if remaining:
            sys.exit(f"{len(remaining)} of {len(chosen)} mistake(s) not noticed by the comparison alone")
        print(f"all {len(chosen)} mistakes caught by the comparison alone")
        return

    for what, *_ in remaining.values():
        print("SURVIVED: " + what)
    if remaining:
        sys.exit(f"{len(remaining)} mistake(s) not noticed by the tests")
    print(f"all {len(chosen)} mistakes caught")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    parser.add_argument("--with-model", action="store_true")
    parser.add_argument("--model-only", action="store_true",
                        help="only the comparison with the models, for the account, hedge and ledger mistakes")
    parser.add_argument("only", nargs="*")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    chosen = {f"mistake-{n}": m for n, m in enumerate(MISTAKES, 1)
              if not args.only or any(phrase in m[0] for phrase in args.only)}
    if args.model_only:
        chosen = {p: m for p, m in chosen.items() if m[1] == A}
    if not chosen:
        parser.error("no mistakes matched")
    with tempfile.TemporaryDirectory(prefix="break-") as work:
        root = pathlib.Path(work) / "engine"
        root.mkdir()
        prepare(root, chosen, args.with_model or args.model_only)
        check(root, chosen, min(args.jobs, len(chosen)), args.with_model, args.model_only)


if __name__ == "__main__":
    main()
