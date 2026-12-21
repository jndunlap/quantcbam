"""Writes the account model's answers to the public functions' questions as test cases.

    python3 engine/tools/account_cases.py [--check]

warpspec explores engine/tla/AccountCases.tla within AccountCases.cfg (imports in 2027) and
AccountCases2026.cfg (imports in 2026) and writes its state
distinct states. Each state holds the imports so far by year and period (log) and the machine's own
answers (answers): the holding the quarter's check asks for, and per year whether it is
liable, what is due, its import certificates, whether it is declared, the sell-back cap, what was
bought and what was sold back. Each distinct (year, period, log, answers) becomes one case
in engine/crates/euets-fixing/tests/data/account_model_cases.json.gz, which
tests/account_cases.rs replays through required_holding, surrender_due, repurchase_cap and
holding_split. --check writes nothing and fails unless the file kept is what the model gives.
"""
import functools
import gzip
import json
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
TLA = ROOT / "engine/tla"
OUT = ROOT / "engine/crates/euets-fixing/tests/data/account_model_cases.json.gz"
WARPSPEC = ROOT / "tools/warpspec/node_modules/.bin/warpspec"
PERIODS = ["Q1", "Q2", "Q3", "Q4a", "Q4b"]
# The variables a case is made of, in the order warpspec writes them: answers comes last.
WANTED = ("year", "period", "log", "answers")
CONFIGS = ("AccountCases.cfg", "AccountCases2026.cfg")


@functools.lru_cache(maxsize=None)
def value(text):
    """Parses the TLA+ values in a state: integers, booleans, strings, records,
    sequences and functions written with :> and @@."""
    tokens = re.findall(r'\d+|"[^"]*"|TRUE|FALSE|\|->|:>|@@|<<|>>|[\[\](),]|\w+', text)
    pos = 0

    def take():
        nonlocal pos
        pos += 1
        return tokens[pos - 1]

    def one():
        t = take()
        if t == "(":
            v = one()
            if tokens[pos] == ":>":  # a function: k :> v @@ ...
                f = {}
                while True:
                    take()
                    f[v] = one()
                    if take() == ")":
                        return f
                    v = one()
            take()
            return v
        if t == "[":
            r = {}
            while True:
                name = take()
                take()  # |->
                r[name] = one()
                if take() == "]":
                    return r
        if t == "<<":
            items = []
            while tokens[pos] != ">>":
                items.append(one())
                if tokens[pos] == ",":
                    take()
            take()
            return items
        if t in ("TRUE", "FALSE"):
            return t == "TRUE"
        if t.startswith('"'):
            return t[1:-1]
        return int(t)

    return one()


def cases(dump):
    seen = {}
    fields = {}
    with open(dump, encoding="utf-8") as lines:
        for line in lines:
            if not line.startswith("/\\ "):
                continue
            name, _, text = line[3:].rstrip("\n").partition(" = ")
            if name not in WANTED:
                continue
            fields[name] = text
            if name != WANTED[-1]:
                continue
            key = tuple(fields[n] for n in WANTED)
            if key not in seen:
                seen[key] = case(fields)
    return sorted(seen.values(), key=lambda c: json.dumps(c, sort_keys=True))


def case(fields):
    log = value(fields["log"])  # cached: many states share a log or answers
    imports = [[y, PERIODS[i], cell["mass"], cell["holding"]]
               for y, cells in sorted(log.items()) for i, cell in enumerate(cells)
               if cell["mass"] or cell["holding"]]
    answers = value(fields["answers"])
    return {
        "year": int(fields["year"]),
        "period": value(fields["period"]),
        "imports": imports,
        "need": answers["need"],
        "years": {str(y): {k: answers[k][y] for k in
                           ("liable", "due", "holding", "declared", "verified", "cap", "bought", "returned")}
                  for y in sorted(answers["due"])},
    }


def main():
    check = sys.argv[1:] == ["--check"]
    with tempfile.TemporaryDirectory(prefix="account-cases-") as work:
        found = {}
        for config in CONFIGS:
            dump = pathlib.Path(work) / f"{config}.dump"
            run = subprocess.run([str(WARPSPEC), "check", "--cpu", "--cpu-backend", "jit", "--threads", "auto",
                                  "--int-bits", "17", "--no-deadlock", "--quiet", "--dump-states", str(dump),
                                  "AccountCases.tla", config],
                                 cwd=TLA, capture_output=True, text=True)
            if run.returncode or "No error has been found" not in run.stdout:
                sys.exit(f"warpspec failed on AccountCases.tla with {config}:\n{run.stdout}{run.stderr}")
            for c in cases(dump):
                found[json.dumps(c, sort_keys=True)] = c
        found = [found[k] for k in sorted(found)]
    text = json.dumps(found, sort_keys=True, separators=(",", ":")).encode()
    data = gzip.compress(text, mtime=0)
    if check:
        kept = gzip.decompress(OUT.read_bytes()) if OUT.exists() else b""
        if kept != text:
            sys.exit(f"{OUT.relative_to(ROOT)} is not what AccountCases.tla gives: run engine/tools/account_cases.py")
        print(f"ok: {len(found)} account cases are what the model gives")
        return
    OUT.write_bytes(data)
    print(f"wrote {len(found)} account cases to {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
