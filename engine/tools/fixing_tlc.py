"""Cache a complete TLC result, including the compact case dump when requested.

Only Java, the jar, the modules, configuration and dump reader determine this
cache. All expected counts, stored bytes and implementation checks stay live.
Run from engine/tla. CBAM_NO_CACHE=1 bypasses both reads and writes.
"""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import fixing_cases
import fixing_small_cases


def main(work, jar, module, name):
    cfg = Path(name + ".cfg")
    cases = name.startswith("FixingCases")
    # A small date model whose dump becomes a table: engine/crates/euets-fixing/tests/data/NAME.tsv.
    table = name in fixing_small_cases.TABLES
    work = Path(work)
    cache = Path("../target/check-cache/fixing")
    enabled = not os.getenv("CBAM_NO_CACHE")
    files = [Path(jar), cfg, Path(module), Path(__file__)]
    if module in ("IceCalendarMC.tla", "RuleVersions.tla"):
        files.extend([Path("Dates.tla"), Path("IceCalendarData.tla")])
        if module == "IceCalendarMC.tla":
            files.append(Path("IceCalendar.tla"))
    elif module in ("FixingInForceCases.tla", "FixingTiming.tla"):
        files.append(Path("FixingInForce.tla"))
    elif module not in ("FixingInForce.tla", "FixingLastWeek.tla"):
        files.extend([Path("Fixing.tla"), Path("FixingCalendar.tla")])
    if cases:
        files.extend([Path("FixingMC.tla"), Path(fixing_cases.__file__)])
    if table:
        files.extend([Path(fixing_cases.__file__), Path(fixing_small_cases.__file__)])
    outputs = [name + ".txt"] + ([name + ".gz"] if cases else []) + ([name + ".tsv"] if table else [])

    def fingerprint(paths):
        digest = hashlib.sha256()
        for p in paths:
            digest.update(p.name.encode() + b"\0" + hashlib.sha256(p.read_bytes()).digest())
        return digest.hexdigest()

    key = fingerprint(files)
    target = cache / key
    if enabled and (target / "digest").exists():
        try:
            if fingerprint([target / f for f in outputs]) == (target / "digest").read_text():
                for f in outputs:
                    shutil.copyfile(target / f, work / f)
                (work / (name + ".hit")).touch()
                return
        except OSError:
            pass  # a partial cache entry cannot count as a check
    args = ["java", "-XX:ActiveProcessorCount=2", "-Xmx640m", "-XX:+UseParallelGC",
            "-cp", jar, "tlc2.TLC", "-deadlock", "-workers", "1",
            "-metadir", str(work / ("meta-" + name)), "-config", str(cfg)]
    if cases or table:
        args.extend(["-dump", str(work / name)])
    log = work / outputs[0]
    with log.open("wb") as fh:
        code = subprocess.run(args + [module], stdout=fh, stderr=subprocess.STDOUT).returncode
    text = log.read_text(errors="replace")
    success = code == 0 and "No error has been found" in text
    if cases and success:
        data = fixing_cases.build([(cfg, work / (name + ".dump"))])
        count = len(data["configs"][0]["markets"])
        if f" {count} distinct states found, 0 states left" not in text:
            raise ValueError(f"{name} dump incomplete ({count} markets)")
        (work / outputs[1]).write_bytes(fixing_cases.dumps(data))
    if table and success:
        (work / outputs[1]).write_text(fixing_small_cases.build(name, cfg, work / (name + ".dump")))
    violation = "is violated" in text or "is equal to FALSE" in text
    if enabled and (success or (violation and not (cases or table))) and fingerprint(files) == key:
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=cache) as tmp:
            stage = Path(tmp) / "ready"
            stage.mkdir()
            for f in outputs:
                shutil.copyfile(work / f, stage / f)
            (stage / "digest").write_text(fingerprint([stage / f for f in outputs]))
            try:
                stage.rename(target)
            except OSError:
                if not target.is_dir():
                    raise


if __name__ == "__main__":
    main(*sys.argv[1:])
