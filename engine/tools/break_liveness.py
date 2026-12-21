"""Plants mistakes in the account's progress properties, one at a time, and requires the
model checker to catch each.

    python3 engine/tools/break_liveness.py [--jobs N] [--only NAME]

Each property AccountLive.tla adds must be violated by a mistake made for it, in the model
or in the fairness it assumes, and warpspec must name that property (it names temporal
properties; TLC does not). First every check runs on an unchanged copy and must pass, so a
mistake is caught by the check and not by a broken copy. The repository is never written
to. Needs tools/ (scripts/fetch-tools.sh).
"""
import argparse
import concurrent.futures
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = pathlib.Path(__file__).resolve().parents[2]
WARPSPEC = ROOT / "tools" / "warpspec" / "node_modules" / ".bin" / "warpspec"

# Small configurations, so that each planted mistake takes seconds.
ACCOUNT_BOUNDS = """CONSTANTS
    Years = {2026, 2027, 2028}
    Keys = {1}
    CarryOverCounts = TRUE
    HoldingBeforeSurrender = FALSE
    RepurchaseBeforeSurrender = FALSE
    RequiredRoundsUp = TRUE
    MassLots = {%(mass)s}
    EmissionLots = {%(e)s}
    MaxMass = 60000
    MaxEmissions = %(maxe)s
    MaxBought = %(maxb)s
    HoldingLots = {}
    AssessmentLots = {}
"""
ACCOUNT_LIVE_CFG = ("SPECIFICATION LiveSpec\n"
                    + ACCOUNT_BOUNDS % {"mass": "60000", "e": "1", "maxe": "1", "maxb": "1"}
                    + "PROPERTIES\n    A1_TimeTurns\n    A2_LiableYearsClose\n    A3_LotsLeave\n")
MINIMAL_LIVE_CFG = ("SPECIFICATION MinimalLive\n"
                    + ACCOUNT_BOUNDS % {"mass": "0, 60000", "e": "1", "maxe": "2", "maxb": "3"}
                    + "PROPERTIES\n    A1_TimeTurns\n    A4_MinimalSettlesInFull\n")

CFGS = {
    "accountlive": ACCOUNT_LIVE_CFG,
    "minimallive": MINIMAL_LIVE_CFG,
    "minimallive4": MINIMAL_LIVE_CFG.replace("    A1_TimeTurns\n", ""),
}

# name, file under engine/tla, text, replacement, configuration, what must be reported
MODEL = [
    ("no fairness: time may stop", "AccountLive.tla",
     "LiveSpec    == MCSpec /\\ WF_vars(Advance)", "LiveSpec    == MCSpec",
     "accountlive", "A1_TimeTurns"),
    ("the deadline never settles the year", "Account.tla",
     "THEN [checked EXCEPT ![Prev].settled = TRUE,", "THEN [checked EXCEPT ![Prev].settled = FALSE,",
     "accountlive", "A2_LiableYearsClose"),
    ("the 2026 class is never cancelled", "Account.tla",
     "Expired(b) == IF b = Special THEN year >= 2027", "Expired(b) == IF b = Special THEN FALSE",
     "accountlive", "A3_LotsLeave"),
    ("the minimal declarant may stop acting", "AccountLive.tla",
     "MinimalSpec /\\ WF_vars(MinimalNext) /\\ WF_vars(CompliantAdvance)", "MinimalSpec /\\ WF_vars(CompliantAdvance)",
     "minimallive", "A1_TimeTurns"),
    ("the minimal declarant may stop acting before it settles", "AccountLive.tla",
     "MinimalSpec /\\ WF_vars(MinimalNext) /\\ WF_vars(CompliantAdvance)", "MinimalSpec /\\ WF_vars(CompliantAdvance)",
     "minimallive4", "A4_MinimalSettlesInFull"),
    ("the deadline records no shortfall", "Account.tla",
     "![Prev].shortfall = Due(Prev) - years[Prev].surrendered]", "![Prev].shortfall = 0]",
     "accountlive", "A2_LiableYearsClose"),
    ("the deadline records no shortfall, so a minimal declarant need not surrender", "Account.tla",
     "![Prev].shortfall = Due(Prev) - years[Prev].surrendered]", "![Prev].shortfall = 0]",
     "minimallive4", "A4_MinimalSettlesInFull"),
    ("a compliant declarant may leave a shortfall", "AccountMC.tla",
     "    /\\ (period = \"Q3\" /\\ PrevOpen) => years'[Prev].shortfall = 0\n", "",
     "minimallive4", "A4_MinimalSettlesInFull"),
]

PATTERNS = [
    (re.compile(r"Invariant (\w+) is violated"), "%s"),
    (re.compile(r"Action property (\w+) is violated"), "%s"),
    (re.compile(r"Temporal property (\w+) was violated"), "%s"),
    (re.compile(r"[Dd]eadlock reached"), "deadlock"),
]


def outcome(text):
    if "No error has been found" in text:
        found = re.findall(r"(\d+) distinct states found", text)
        return "ok" if found and int(found[-1]) > 1 else "empty"
    for pat, form in PATTERNS:
        m = pat.search(text)
        if m:
            return form % m.group(1) if "%s" in form else form
    return "error"


def check_model(work, cfg_name):
    cfg = work / ("break-" + cfg_name + ".cfg")
    cfg.write_text(CFGS[cfg_name])
    args = [str(WARPSPEC), "check", "--cpu", "--threads", "1", "--no-deadlock", "--quiet",
            "AccountLive.tla", cfg.name]
    run = subprocess.run(args, cwd=work, capture_output=True, text=True, timeout=900)
    return outcome(run.stdout + run.stderr), run.stdout + run.stderr


def fresh_tla(base):
    work = pathlib.Path(tempfile.mkdtemp(dir=base))
    for f in (ROOT / "engine" / "tla").iterdir():
        if f.suffix in (".tla", ".cfg"):
            shutil.copyfile(f, work / f.name)
    return work


def plant(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise SystemExit("%s: the text to change occurs %d times, not once: %r" % (path, text.count(old), old))
    path.write_text(text.replace(old, new))


def model_job(base, item):
    name, file, old, new, cfg_name, want = item
    work = fresh_tla(base)
    if isinstance(old, str):
        old, new = [old], [new]
    for o, n in zip(old, new):
        plant(work / file, o, n)
    got, text = check_model(work, cfg_name)
    shutil.rmtree(work, ignore_errors=True)
    return name, cfg_name, want, got, text


def baseline_job(base, cfg_name):
    work = fresh_tla(base)
    got, text = check_model(work, cfg_name)
    shutil.rmtree(work, ignore_errors=True)
    return cfg_name, got, text


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--jobs", type=int, default=2)
    ap.add_argument("--only", help="only the mistakes whose name contains this")
    args = ap.parse_args()
    model = [m for m in MODEL if not args.only or args.only in m[0]]
    started, failures = time.time(), 0
    with tempfile.TemporaryDirectory() as tmp:
        base = pathlib.Path(tmp)
        with concurrent.futures.ThreadPoolExecutor(max(1, args.jobs)) as pool:
            for cfg_name, got, text in pool.map(lambda c: baseline_job(base, c), sorted({m[4] for m in model})):
                if got != "ok":
                    print("FAILED: the unchanged copy does not pass %s: %s\n%s" % (cfg_name, got, text[-1500:]))
                    return 1
                print("ok: unchanged copy passes %s" % cfg_name)
            for name, cfg_name, want, got, text in pool.map(lambda m: model_job(base, m), model):
                if got == want:
                    print("ok: caught (%s, %s): %s" % (cfg_name, want, name))
                else:
                    failures += 1
                    print("FAILED: not caught: %s: wanted %s, got %s\n%s" % (name, want, got, text[-800:]))
    if failures:
        print("%d of %d mistakes not caught, %.0fs" % (failures, len(model), time.time() - started))
        return 1
    print("all %d progress mistakes caught, %.0fs" % (len(model), time.time() - started))
    return 0


if __name__ == "__main__":
    sys.exit(main())
