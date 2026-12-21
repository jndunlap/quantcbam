"""Turn TLC's dump of the fixing model's markets into the cases file the tests replay.

    python3 engine/tools/fixing_cases.py OUT.json.gz CONFIG.cfg=DUMP.dump [...]

Each CONFIG is one of the engine/tla/FixingCases*.cfg files, and DUMP is what
`java tlc2.TLC -dump DUMP -config CONFIG FixingMC.tla` wrote: every market
within that configuration's bounds, with the outcomes the rule gives for it
(FixingMC.tla, Results). The cases file holds, for each configuration, its
calendar, its readings of the OPEN points, and every market with its
outcomes, as plain JSON compressed with gzip. scripts/check-fixing.sh writes
it again from a fresh TLC run and fails if it differs from the one kept in
engine/crates/euets-fixing/tests/data/fixing_model_cases.json.gz.

Standard library only. Also importable: `parse_value` reads one TLC value.
"""
from functools import lru_cache
import gzip
import json
import pathlib
import re
import sys

_TOKEN = re.compile(r'\s*(<<|>>|\|->|:>|@@|\.\.|"(?:[^"\\]|\\.)*"|-?\d+|[A-Za-z_][A-Za-z0-9_]*|[\[\]{}(),])')

CAL_NAMES = {"CalYearEnd": "year_end", "CalQuarterEnd": "quarter_end", "CalQuarterEnd2027": "quarter_end_2027"}
OPTION_NAMES = ("Tie", "AllCancelledWeek", "BoundaryWeek", "CarrySource", "Finality", "AllowGaps")


def _tokens(text):
    pos, out = 0, []
    text = text.rstrip()
    while pos < len(text):
        m = _TOKEN.match(text, pos)
        if not m:
            raise ValueError("cannot read TLC value at %r" % text[pos:pos + 40])
        out.append(m.group(1))
        pos = m.end()
    return out


class _Parser:
    def __init__(self, toks):
        self.t, self.i = toks, 0

    def peek(self):
        return self.t[self.i] if self.i < len(self.t) else None

    def take(self, want=None):
        tok = self.t[self.i]
        if want is not None and tok != want:
            raise ValueError("expected %r, got %r" % (want, tok))
        self.i += 1
        return tok

    def items(self, close):
        out = []
        if self.peek() == close:
            self.take(close)
            return out
        while True:
            out.append(self.value())
            if self.take() == close:
                return out

    def value(self):
        tok = self.take()
        if tok.startswith('"'):
            return json.loads(tok)
        if tok == "TRUE":
            return True
        if tok == "FALSE":
            return False
        if re.fullmatch(r"-?\d+", tok):
            return int(tok)
        if tok == "<<":
            return self.items(">>")
        if tok == "{":
            return {"__set__": self.items("}")}
        if tok == "[":
            rec = {}
            if self.peek() == "]":
                self.take()
                return rec
            while True:
                name = self.take()
                self.take("|->")
                rec[name] = self.value()
                if self.take() == "]":
                    return rec
        if tok == "(":
            fn = {}
            while True:
                k = self.value()
                self.take(":>")
                fn[k] = self.value()
                nxt = self.take()
                if nxt == ")":
                    return fn
                if nxt != "@@":
                    raise ValueError("expected @@ or ), got %r" % nxt)
        raise ValueError("unexpected token %r" % tok)


def parse_value(text):
    p = _Parser(_tokens(text))
    v = p.value()
    if p.peek() is not None:
        raise ValueError("trailing text after a TLC value")
    return v


# TLC repeats outcome records verbatim across markets. Parse those once,
# keeping market inputs independent. Conversion below never mutates a record.
_parse_out = lru_cache(maxsize=2048)(parse_value)


def states(dump_text):
    """The states of a TLC dump, each a dict of variable -> value."""
    for block in re.split(r"\n\s*\n", dump_text.strip()):
        lines = block.strip().split("\n")
        if not lines or not lines[0].startswith("State"):
            continue
        body = "\n".join(lines[1:])
        st = {}
        for part in re.split(r"(?m)^/\\ ", body):
            part = part.strip()
            if not part:
                continue
            name, _, val = part.partition(" = ")
            st[name.strip()] = (_parse_out if name.strip() == "out" else parse_value)(val)
        yield st


def read_config(path):
    """The calendar and the readings of the OPEN points a configuration sets."""
    text = pathlib.Path(path).read_text()
    cal = re.search(r"^\s*Cal <- (\w+)", text, re.M).group(1)
    opts = {}
    for name in OPTION_NAMES:
        raw = re.search(r"^\s*%s = (.+)$" % name, text, re.M).group(1).strip()
        opts[name] = {"TRUE": True, "FALSE": False}.get(raw, raw.strip('"'))
    return CAL_NAMES[cal], opts


FIELDS = ("status", "value", "error", "why", "from", "num", "den", "used",
          "published", "computed", "hasDiff", "difference")   # FixingMC.tla, Brief


def _outcome(t):
    o = dict(zip(FIELDS, t))
    o["used"] = sorted([d, pl] for d, pl in (tuple(k) for k in o["used"]["__set__"]))
    return o


def _one(s):
    items = s["__set__"]
    # P1 fails if there is not exactly one; such a period is kept as a list, which the tests refuse.
    return [_outcome(o) for o in items] if len(items) != 1 else _outcome(items[0])


def case(st):
    """One state of the dump: the market and its outcomes, in readable form."""
    m = st["mkt"]
    rows = sorted(m["rows"]["__set__"], key=lambda r: (r["day"], r["plat"]))
    pubs = sorted(m["pubs"]["__set__"], key=lambda b: b["period"])
    out = st["out"]
    return {"market": {"asof": m["asof"], "rows": rows, "pubs": pubs},
            "cbam": {p: _one(s) for p, s in sorted(out["cbam"].items())},
            "auction": {p: _one(s) for p, s in sorted(out["auction"].items())},
            "dayPeriod": out["dayPeriod"]}


ROW = ("day", "plat", "status", "price", "vol")
PUB = ("period", "price", "on")


def _compact(cases):
    """The stored form: each distinct outcome once, and each market as lists."""
    cbam_p = sorted(cases[0]["cbam"])
    auction_p = sorted(cases[0]["auction"])
    table, index = [], {}

    def ref(o):
        k = tuple((name, tuple(map(tuple, v)) if name == "used" else v) for name, v in o.items())
        if k not in index:
            index[k] = len(table)
            table.append(o)
        return index[k]

    stored = []
    for c in sorted(cases, key=lambda c: json.dumps(c["market"], sort_keys=True)):
        assert c["dayPeriod"] == cases[0]["dayPeriod"], "the day to period map is the same for every market"
        m = c["market"]
        stored.append([m["asof"], [[r[k] for k in ROW] for r in m["rows"]], [[b[k] for k in PUB] for b in m["pubs"]],
                       [ref(c["cbam"][p]) for p in cbam_p], [ref(c["auction"][p]) for p in auction_p]])
    return {"cbamPeriods": cbam_p, "auctionPeriods": auction_p, "dayPeriod": cases[0]["dayPeriod"],
            "outcomes": table, "markets": stored}


def expand(config):
    """The cases of one configuration of the stored file, in readable form (as `case` gives them)."""
    t = config["outcomes"]
    for asof, rows, pubs, cb, au in config["markets"]:
        yield {"market": {"asof": asof, "rows": [dict(zip(ROW, r)) for r in rows],
                          "pubs": [dict(zip(PUB, b)) for b in pubs]},
               "cbam": {p: t[i] for p, i in zip(config["cbamPeriods"], cb)},
               "auction": {p: t[i] for p, i in zip(config["auctionPeriods"], au)},
               "dayPeriod": config["dayPeriod"]}


def build(pairs):
    configs = []
    for cfg, dump in pairs:
        cal, opts = read_config(cfg)
        cases = [case(st) for st in states(pathlib.Path(dump).read_text())]
        c = {"config": pathlib.Path(cfg).name, "calendar": cal, "options": opts}
        c.update(_compact(cases))
        configs.append(c)
    return {"about": "Every market TLC reached under engine/tla/FixingCases*.cfg, with the outcomes of "
                     "Fixing.tla. Written by engine/tools/fixing_cases.py; read it with fixing_cases.expand. "
                     "Do not edit.",
            "configs": configs}


def dumps(data):
    # mtime=0 so the same cases give the same bytes.
    return gzip.compress(json.dumps(data, sort_keys=True, separators=(",", ":")).encode(), mtime=0)


def main(argv):
    if argv[0:1] == ["--combine"]:
        # Each cached dump contains exactly one independently checked config.
        parts = [json.loads(gzip.decompress(pathlib.Path(f).read_bytes())) for f in argv[2:]]
        data = dict(parts[0], configs=[p["configs"][0] for p in parts])
        pathlib.Path(argv[1]).write_bytes(dumps(data))
        print("wrote %s: %d markets" % (argv[1], sum(len(c["markets"]) for c in data["configs"])))
        return
    if len(argv) < 2 or any("=" not in a for a in argv[1:]):
        sys.exit(__doc__)
    data = build([a.split("=", 1) for a in argv[1:]])
    pathlib.Path(argv[0]).write_bytes(dumps(data))
    print("wrote %s: %s" % (argv[0], ", ".join("%s %d markets" % (c["config"], len(c["markets"]))
                                               for c in data["configs"])))


if __name__ == "__main__":
    main(sys.argv[1:])
