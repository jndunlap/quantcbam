"""Run the ICE and version invariants against isolated changes to their current inputs.

    python3 engine/tools/break_calendar.py

Run both controls first. Only a violation of the named invariant counts,
never a parse error, timeout or failed JVM. No calendar data is downloaded.
"""
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
TLA = ROOT / "engine/tla"
DATA = "IceCalendarData.tla"
CONTROLS = {"IceCalendar": "IceCalendarMC", "RuleVersions": "RuleVersions"}
# Module, file, exact substitution, property that must fail.
CASES = [
    ("IceCalendar", "IceCalendar.cfg", "Lookahead = 4", "Lookahead = 3", "I2_LastTradingDayValid"),
    ("IceCalendar", "IceCalendar.cfg", "OptionDays = 3", "OptionDays = 2", "I4_OptionExact"),
    ("IceCalendar", "IceCalendar.cfg", "StepRepeats = TRUE", "StepRepeats = FALSE", "I2_LastTradingDayValid"),
    ("RuleVersions", DATA, "to |-> <<2026, 12, 31>>", "to |-> <<2027, 1, 1>>", "V1_FixingOneVersion"),
    ("RuleVersions", DATA, "to |-> <<2026, 12, 31>>", "to |-> <<2026, 12, 30>>", "V1_FixingOneVersion"),
    ("RuleVersions", DATA, '<<2021, 1, 1, "published">>', '<<2021, 1, 1, "projected">>', "V2_HolidayOneSource"),
    ("RuleVersions", DATA, "<<2027, 9500>>, ", "", "V3_FactorOneVersion"),
    ("RuleVersions", DATA, "<<2027, 9500>>", "<<2027, 9500>>, <<2027, 9500>>", "V3_FactorOneVersion"),
]


def run(name, file=None, before=None, after=None, invariant=None):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        for module in ("IceCalendarMC", "IceCalendar", "RuleVersions", "Dates", "IceCalendarData"):
            shutil.copyfile(TLA / (module + ".tla"), work / (module + ".tla"))
        cfg = work / (name + ".cfg")
        shutil.copyfile(TLA / cfg.name, cfg)
        if file:
            target = work / file
            source = target.read_text()
            if source.count(before) != 1:
                raise ValueError(f"{file}: expected one match for {before!r}")
            target.write_text(source.replace(before, after))
            # Test this particular property independently of the composite Inv.
            cfg.write_text(cfg.read_text().replace("    Inv\n", f"    {invariant}\n"))
        result = subprocess.run(
            ["java", "-XX:ActiveProcessorCount=2", "-Xmx640m", "-cp", str(ROOT / "tools/tla2tools.jar"),
             "tlc2.TLC", "-workers", "1", "-config", cfg.name, CONTROLS[name] + ".tla"],
            cwd=work, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=150,
        )
        if invariant:
            passed = result.returncode != 0 and f"Invariant {invariant} is violated" in result.stdout
        else:
            passed = result.returncode == 0 and "No error has been found" in result.stdout
        if not passed:
            raise SystemExit(f"{name}: {before} -> {after}, expected {invariant or 'success'}\n{result.stdout[-1800:]}")
        print(f"caught: {invariant}: {before} -> {after}" if file else f"ok: unchanged {name}", flush=True)


if __name__ == "__main__":
    for control in CONTROLS:
        run(control)
    for case in CASES:
        run(*case)
    print(f"all {len(CASES)} calendar mistakes caught")
