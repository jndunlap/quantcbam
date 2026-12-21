"""Plant mistakes in a copy of the TLA+ account machine and require the model checks to catch each.

    python3 engine/tools/break_specs.py [--jobs N] [--list] [NAME ...]

The Rust side has engine/tools/break_on_purpose.py: a mistake in the code must fail a test.
This is the other side: a mistake in Account.tla must fail a
property (P1 to P12), a scenario replay (the scenarios are what the
Rust code does, step for step), a deadlock check, or change the number of states found.
A mistake nothing catches means a property is missing or too weak.

The checks are the smoke runs of scripts/check-engine.sh (the account under all 8 settings
of X1 to X3 and both ways of X4, at bounds of a second or two) and the scenario replay.
An unchanged copy runs first: its state counts are what each mistake is held to, and it must
pass every check, so a check that cannot fail is not taken for one that caught a mistake.
Nothing in the repository changes.

Needs warpspec (scripts/fetch-tools.sh, with npm) for the account runs, java (11 to 21) and
tools/tla2tools.jar for the scenario replay; --tlc checks everything with TLC (minutes).
Standard library only.
"""
import argparse
import concurrent.futures
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
TLA = ROOT / "engine" / "tla"
JAR = pathlib.Path(os.environ.get("TLA2TOOLS_JAR", ROOT / "tools" / "tla2tools.jar"))
WARPSPEC = ROOT / "tools" / "warpspec" / "node_modules" / ".bin" / "warpspec"

A = "Account.tla"
# name, file, the text as it is, the text as the mistake has it.
MISTAKES = [
    # The certificate account (account.md).
    ("liable at exactly the threshold", A,
     "Liable(y) == years[y].mass > Threshold", "Liable(y) == years[y].mass >= Threshold"),
    ("holding share never rounds up", A,
     "THEN (e * HoldingShare + 99) \\div 100", "THEN (e * HoldingShare) \\div 100"),
    ("certificates last a year longer", A,
     "ExpiryLag       == 2 ", "ExpiryLag       == 3 "),
    ("sell-back has no cap", A,
     "ELSE n <= RepurchaseCap(b) - OrdinaryReturned(b)", "ELSE TRUE"),
    ("30 September check ignores X2", A,
     "AfterHoldingCheck(IF HoldingBeforeSurrender", "AfterHoldingCheck(IF FALSE"),
    ("late declaration may change the figure", A,
     "(period \\in {\"Q1\", \"Q2\", \"Q3\"} \\/ v = years[Prev].assessment)", "TRUE"),
    ("surrender more than is due", A,
     "/\\ n <= Due(y) - years[y].surrendered", "/\\ n <= Due(y)"),
    ("sales open in 2026", A,
     "authorised /\\ year >= SalesOpenYear", "authorised /\\ year >= FirstImportYear"),
    ("30 September adds back lots X1 does not count", A,
     "+ (IF CarryOverCounts \\/ Purchased(b) = year THEN n ELSE 0)", "+ n"),
    ("grace never cleared", A,
     "![year].holdingBreach = @ \\/ HoldingFails(extra), ![year].grace = FALSE]",
     "![year].holdingBreach = @ \\/ HoldingFails(extra), ![year].grace = @]"),
    ("grace set again in a year already liable", A,
     "!.grace = @ \\/ (~Liable(year) /\\ years[year].mass + m > Threshold)",
     "!.grace = @ \\/ (years[year].mass + m > Threshold)"),
    ("a crossing in the fourth quarter is not recorded", A,
     '/\\ period \\in {"Q4a", "Q4b"}),', '/\\ FALSE),'),
    ("the cap ignores a crossing in the fourth quarter", A,
     "IF years[y].lateCrossing THEN 0 ELSE Required(y)", "Required(y)"),
    ("no grace in the year the threshold is crossed", A,
     "!.grace = @ \\/ (~Liable(year) /\\ years[year].mass + m > Threshold)", "!.grace = @"),
    ("shortfall not recorded", A,
     "![Prev].shortfall = Due(Prev) - years[Prev].surrendered]", "![Prev].shortfall = 0]"),
    ("expired lots are counted but kept", A,
     "/\\ lots' = [l \\in LotIds |-> IF Expired(l[1]) THEN 0 ELSE lots[l]]", "/\\ lots' = lots"),
    ("unauthorised import not flagged", A,
     "!.flagged = @ \\/ (years[year].mass + m > Threshold /\\ ~authorised)]]", "!.flagged = @]]"),
    ("buying needs no authorisation", A,
     "BuyCond(k, n) == n >= 1 /\\ k \\in Keys /\\ authorised /\\", "BuyCond(k, n) == n >= 1 /\\ k \\in Keys /\\"),
    ("sell-back in November", A,
     "/\\ period # \"Q4b\" /\\ PrevOpen", "/\\ PrevOpen"),
    ("surrender before the year is declared", A,
     "/\\ years[y].declared \\/ years[y].settled", "/\\ TRUE"),
    ("2026 class bought after 2027", A,
     "Buy2026Cond(k, n) == BuyCond(k, n) /\\ year = 2027 /\\ period # \"Q4b\"",
     "Buy2026Cond(k, n) == BuyCond(k, n) /\\ year >= 2027 /\\ period # \"Q4b\""),
]

SETTINGS = ["CarryOverCounts", "HoldingBeforeSurrender", "RepurchaseBeforeSurrender"]


def runs():
    """(key, files it depends on, config text or file name, module, -deadlock)."""
    out = []
    smoke = (TLA / "AccountSmoke.cfg").read_text()
    for bits in range(8):
        text = smoke
        tag = ""
        for i, name in enumerate(SETTINGS):
            value = "TRUE" if (bits >> (2 - i)) & 1 == 0 else "FALSE"
            text = re.sub(rf"^    {name} = .*$", f"    {name} = {value}", text, flags=re.M)
            tag += value[0]
        out.append((f"AccountSmoke-{tag}", {A}, text, "AccountMC.tla", False))
    text = re.sub(r"^    RequiredRoundsUp = .*$", "    RequiredRoundsUp = FALSE", smoke, flags=re.M)
    out.append(("AccountSmoke-X4F", {A}, text, "AccountMC.tla", False))
    out.append(("AccountScenarios", {A}, "AccountScenarios.cfg", "AccountScenarios.tla", True))
    return out


def tlc(dest, key, config, module, deadlock):
    """(no error, distinct states) of one run in the copy at dest, by TLC."""
    if config.endswith(".cfg"):
        cfg = config
    else:
        cfg = f"{key}.cfg"
        (dest / cfg).write_text(config)
    args = ["java", "-XX:+UseParallelGC", "-cp", str(JAR), "tlc2.TLC", "-workers", "1",
            "-metadir", str(dest / "meta" / key), "-config", cfg, module]
    if deadlock:
        args.insert(5, "-deadlock")
    env = dict(os.environ, JAVA_TOOL_OPTIONS=os.environ.get("JAVA_TOOL_OPTIONS", "")
               + f" -Djava.io.tmpdir={dest}")
    out = subprocess.run(args, cwd=dest, capture_output=True, text=True, env=env).stdout
    return verdict(out)


def warpspec(dest, key, config, module, deadlock):
    """The same as tlc(), by warpspec's compiled engine: a fraction of a second a run, against
    seconds for a JVM. A model the compiler refuses is checked by its interpreter."""
    if config.endswith(".cfg"):
        cfg = config
    else:
        cfg = f"{key}.cfg"
        (dest / cfg).write_text(config)
    base = [str(WARPSPEC), "check", "--cpu", "--threads", "1", "--int-bits", "17",
            "--cache-dir", str(dest.parent / "warpspec-cache")]
    if deadlock:
        base.append("--no-deadlock")
    for backend in ("jit", "auto"):
        run = subprocess.run(base + ["--cpu-backend", backend, module, cfg], cwd=dest,
                             capture_output=True, text=True)
        if "warpspec: generation:" not in run.stderr:
            return verdict(run.stdout + run.stderr)
    return False, None


def verdict(out):
    # The final count, not one of the progress reports before it.
    found = re.search(r"states generated, ([\d,]+) distinct states found, 0 states left on queue", out)
    return "No error has been found" in out, int(found[1].replace(",", "")) if found else None


def copy(work, name):
    dest = work / name
    dest.mkdir()
    for p in TLA.glob("*.tla"):
        shutil.copy(p, dest)
    for p in TLA.glob("*.cfg"):
        shutil.copy(p, dest)
    return dest


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--jobs", type=int, default=os.cpu_count() or 1)
    parser.add_argument("--list", action="store_true", help="print the mistakes and stop")
    parser.add_argument("--tlc", action="store_true", help="check with TLC, not warpspec (minutes)")
    parser.add_argument("only", nargs="*", help="run only mistakes whose name contains one of these")
    args = parser.parse_args(argv)
    chosen = [m for m in MISTAKES if not args.only or any(o in m[0] for o in args.only)]
    if args.list:
        for name, file, *_ in chosen:
            print(f"{file}: {name}")
        return 0
    if not chosen:
        parser.error("no mistakes matched")
    global check
    # The scenario replay (an INSTANCE of the account, 289 states) is TLC's in any case:
    # warpspec does not expand it, and TLC takes a second.
    check = tlc if args.tlc else (
        lambda dest, key, config, module, deadlock:
        (tlc if module == "AccountScenarios.tla" else warpspec)(dest, key, config, module, deadlock))
    if not JAR.is_file():
        sys.exit(f"{JAR} is missing. Run scripts/fetch-tools.sh.")
    if not args.tlc and not WARPSPEC.exists():
        sys.exit(f"{WARPSPEC} is missing. Run scripts/fetch-tools.sh (needs npm), or use --tlc.")
    for name, file, right, wrong in chosen:
        if (TLA / file).read_text().count(right) != 1:
            sys.exit(f"{name}: the text to change must appear exactly once in {file}")

    plan = runs()
    with tempfile.TemporaryDirectory(prefix="break-specs-") as tmp, \
            concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        work = pathlib.Path(tmp)
        base = copy(work, "unchanged")
        baseline = dict(zip([r[0] for r in plan],
                            pool.map(lambda r: check(base, r[0], r[2], r[3], r[4]), plan)))
        broken = [k for k, (ok, n) in baseline.items() if not ok or n is None]
        if broken:
            sys.exit(f"the unchanged models do not pass: {', '.join(broken)}")

        def one(index, mistake):
            name, file, right, wrong = mistake
            dest = copy(work, f"mistake-{index}")
            path = dest / file
            path.write_text(path.read_text().replace(right, wrong))
            for key, files, config, module, deadlock in plan:
                if file not in files:
                    continue
                ok, n = check(dest, key, config, module, deadlock)
                if not ok:
                    return f"{key}: error found"
                if n != baseline[key][1]:
                    return f"{key}: {n} states, not {baseline[key][1]}"
            return None

        results = list(pool.map(lambda im: one(*im), enumerate(chosen, 1)))
    survived = 0
    for (name, file, *_), caught in zip(chosen, results):
        if caught:
            print(f"caught:   {file}: {name} ({caught})")
        else:
            survived += 1
            print(f"SURVIVED: {file}: {name}")
    if survived:
        print(f"{survived} of {len(chosen)} mistakes in the models not caught")
        return 1
    print(f"all {len(chosen)} mistakes in the models caught")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
