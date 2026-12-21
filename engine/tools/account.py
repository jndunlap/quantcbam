"""The certificate account of engine/reference/account.md, written directly from its rules.

Used for two things only: to produce engine/scenarios/account.json, and to
test the reference's properties on random runs before any model exists. It is
not the engine. The TLA+ model and the Rust code are written from the
reference, not from this file.
"""
import copy

C1_THRESHOLD_KG = 50_000
C2_HOLDING_SHARE_PCT = 50
C3_FIRST_IMPORT_YEAR = 2026
C4_SALES_OPEN_YEAR = 2027
C5_HOLDING_FROM_YEAR = 2027
C6_EXPIRY_LAG_YEARS = 2

PERIODS = ["Q1", "Q2", "Q3", "Q4a", "Q4b"]
YEAR_FIELDS = {
    "mass": 0, "emissions": 0, "holding": 0, "assessment": 0, "grace": False, "lateCrossing": False, "specialReturned": 0, "declared": False, "verified": 0, "surrendered": 0,
    "settled": False, "shortfall": 0, "flagged": False, "holdingBreach": False,
    "bought": 0, "surrenderedFrom": 0, "repurchased": 0, "cancelled": 0,
}
DEFAULT_SETTINGS = {
    "CarryOverCounts": True, "HoldingBeforeSurrender": False,
    "RepurchaseBeforeSurrender": False, "RequiredRoundsUp": True,
}


def initial():
    return {"year": C3_FIRST_IMPORT_YEAR, "period": "Q1", "authorised": False,
            "surrenderedInPeriod": 0, "years": {}, "lots": {}}


def yr(s, y):
    return s["years"].get(y, YEAR_FIELDS)


def setyr(s, y, **kw):
    s["years"].setdefault(y, dict(YEAR_FIELDS)).update(kw)


def liable(s, y):
    return yr(s, y)["mass"] > C1_THRESHOLD_KG


def due(s, y):
    if not liable(s, y):
        return 0
    return yr(s, y)["verified"] if yr(s, y)["declared"] else yr(s, y)["assessment"]


def required(x, s, y):
    n = yr(s, y)["holding"] * C2_HOLDING_SHARE_PCT
    return -(-n // 100) if x["RequiredRoundsUp"] else n // 100


def purchase(b):
    return 2027 if b == 2026 else b


def cap(x, s, b):
    if liable(s, b):
        return 0 if yr(s, b)["lateCrossing"] else required(x, s, b)
    return yr(s, b)["bought"] if b < s["year"] else 0


def held(s, b=None):
    return sum(n for (lb, _), n in s["lots"].items() if b is None or purchase(lb) == b)


def counted(x, s):
    return held(s) if x["CarryOverCounts"] else held(s, s["year"])


def holding_check(x, s, extra=0):
    y = s["year"]
    if y >= C5_HOLDING_FROM_YEAR and liable(s, y) and not yr(s, y)["grace"] and counted(x, s) + extra < required(x, s, y):
        setyr(s, y, holdingBreach=True)


def take(s, lot, n):
    s["lots"][lot] -= n
    if s["lots"][lot] == 0:
        del s["lots"][lot]


def step(x, s0, rule, **a):
    """Returns the next state, or None when the rule is rejected."""
    s = copy.deepcopy(s0)
    y = s["year"]
    if rule == "Authorise":
        if s["authorised"]:
            return None
        s["authorised"] = True
    elif rule in ("Import", "ImportBases"):
        mass = yr(s, y)["mass"] + a["m"]
        r = yr(s, y)
        setyr(s, y, mass=mass, emissions=r["emissions"] + a["e"],
              holding=r["holding"] + a.get("h", a["e"]),
              assessment=r["assessment"] + a.get("a", a["e"]),
              grace=r["grace"] or r["mass"] <= C1_THRESHOLD_KG < mass,
              lateCrossing=r["lateCrossing"] or (r["mass"] <= C1_THRESHOLD_KG < mass and s["period"] in ("Q4a", "Q4b")))
        if mass > C1_THRESHOLD_KG and not s["authorised"]:
            setyr(s, y, flagged=True)
    elif rule in ("Buy", "Buy2026"):
        if rule == "Buy2026" and (y != 2027 or s["period"] == "Q4b"):
            return None
        b = 2026 if rule == "Buy2026" else y
        if not (a["n"] >= 1 and s["authorised"] and y >= C4_SALES_OPEN_YEAR):
            return None
        setyr(s, y, bought=yr(s, y)["bought"] + a["n"])
        s["lots"][(b, a["k"])] = s["lots"].get((b, a["k"]), 0) + a["n"]
    elif rule == "Declare":
        p = y - 1
        if not (s["authorised"] and p >= C3_FIRST_IMPORT_YEAR
                and (s["period"] in ("Q1", "Q2", "Q3") or a["v"] == yr(s, p)["assessment"]) and not yr(s, p)["declared"]):
            return None
        setyr(s, p, declared=True, verified=a["v"])
    elif rule == "Surrender":
        t, lot, n = a["y"], (a["b"], a["k"]), a["n"]
        if not (n >= 1 and t < y and (yr(s, t)["declared"] or yr(s, t)["settled"])
                and n <= s["lots"].get(lot, 0) and n <= due(s, t) - yr(s, t)["surrendered"]):
            return None
        take(s, lot, n)
        setyr(s, t, surrendered=yr(s, t)["surrendered"] + n)
        setyr(s, purchase(a["b"]), surrenderedFrom=yr(s, purchase(a["b"]))["surrenderedFrom"] + n)
        # S15 keeps only what D6 would have counted: X2 adds it back at the Q3 check.
        if x["CarryOverCounts"] or purchase(a["b"]) == y:
            s["surrenderedInPeriod"] += n
    elif rule == "Repurchase":
        b, lot, n = a["b"], (a["b"], a["k"]), a["n"]
        p = y - 1
        clear = not liable(s, p) or (yr(s, p)["declared"] and yr(s, p)["surrendered"] == due(s, p))
        r = yr(s, purchase(b))
        allowed = y == 2027 if b == 2026 else n <= cap(x, s, b) - r["repurchased"] + r["specialReturned"]
        if not (n >= 1 and n <= s["lots"].get(lot, 0) and allowed and clear and s["period"] != "Q4b"):
            return None
        take(s, lot, n)
        setyr(s, purchase(b), repurchased=r["repurchased"] + n,
              specialReturned=r["specialReturned"] + (n if b == 2026 else 0))
    elif rule == "Advance":
        per = s["period"]
        if per in ("Q1", "Q2"):
            holding_check(x, s)
        elif per == "Q3":
            holding_check(x, s, s["surrenderedInPeriod"] if x["HoldingBeforeSurrender"] else 0)
            p = y - 1
            if p >= C3_FIRST_IMPORT_YEAR:
                setyr(s, p, settled=True, shortfall=due(s, p) - yr(s, p)["surrendered"])
        elif per == "Q4a":
            for (b, k), n in list(s["lots"].items()):
                if b == 2026 or b + C6_EXPIRY_LAG_YEARS <= y:
                    setyr(s, purchase(b), cancelled=yr(s, purchase(b))["cancelled"] + n)
                    del s["lots"][(b, k)]
        else:
            holding_check(x, s)
        if per != "Q4a" and yr(s, y)["grace"]:
            setyr(s, y, grace=False)
        s["surrenderedInPeriod"] = 0
        if per == "Q4b":
            s["year"], s["period"] = y + 1, "Q1"
        else:
            s["period"] = PERIODS[PERIODS.index(per) + 1]
    else:
        raise ValueError(rule)
    return s


def check_state(x, s):
    """P1 to P8. Returns the names of the properties that fail."""
    bad = []
    y, per = s["year"], s["period"]
    years = range(C3_FIRST_IMPORT_YEAR, max([y] + list(s["years"])) + 1)
    for b in years:
        r = yr(s, b)
        if r["bought"] != held(s, b) + r["surrenderedFrom"] + r["repurchased"] + r["cancelled"]:
            bad.append("P1")
        if r["repurchased"] - r["specialReturned"] > cap(x, s, b):
            bad.append("P3")
        if liable(s, b) and not s["authorised"] and not r["flagged"]:
            bad.append("P5")
        past_deadline = b < y - 1 or (b == y - 1 and per in ("Q4a", "Q4b"))
        if r["settled"] != past_deadline:
            bad.append("P6")
        if not r["settled"] and r["shortfall"] != 0:
            bad.append("P6")
        if r["settled"] and not (due(s, b) - r["surrendered"] <= r["shortfall"] <= due(s, b)):
            bad.append("P6")
        if (r["bought"] > 0 or r["declared"]) and not s["authorised"]:
            bad.append("P7")
        if b < C4_SALES_OPEN_YEAR and r["bought"] != 0:
            bad.append("P8")
        if b < y and r["surrendered"] > due(s, b):
            bad.append("P2")
        if b >= y and (r["surrendered"] or r["declared"] or r["settled"]):
            bad.append("P2")
        if b > y and r != YEAR_FIELDS:
            bad.append("P8")
    if sum(yr(s, b)["surrendered"] for b in years) != sum(yr(s, b)["surrenderedFrom"] for b in years):
        bad.append("P2")
    for (b, _), n in s["lots"].items():
        if n < 1 or b > y or b < y - 2 or (b == y - 2 and per == "Q4b") or (b == 2026 and (y != 2027 or per == "Q4b")):
            bad.append("P4")
    return sorted(set(bad))


def check_step(x, s, t, rule):
    """P9 to P12, for one applied rule from s to t."""
    bad = []
    if (t["year"], PERIODS.index(t["period"])) < (s["year"], PERIODS.index(s["period"])):
        bad.append("P10")
    if s["authorised"] and not t["authorised"]:
        bad.append("P10")
    for y in set(s["years"]) | set(t["years"]):
        a, b = yr(s, y), yr(t, y)
        for f in ("flagged", "holdingBreach"):
            if a[f] and not b[f]:
                bad.append("P9")
        for f in ("declared", "settled"):
            if a[f] and not b[f]:
                bad.append("P10")
        for f in ("mass", "emissions", "surrendered", "bought", "surrenderedFrom", "repurchased", "cancelled"):
            if b[f] < a[f]:
                bad.append("P10")
        if a["settled"] and b["shortfall"] != a["shortfall"]:
            bad.append("P11")
    if rule == "Advance" and s["period"] == "Q3" and s["year"] - 1 >= C3_FIRST_IMPORT_YEAR:
        p = s["year"] - 1
        if yr(t, p)["shortfall"] != due(s, p) - yr(s, p)["surrendered"]:
            bad.append("P11")
    # P12: the holding check written out a second time, from the reference's
    # words and figures and not through the functions the rule uses.
    left = s["year"]
    fails = False
    if (t["year"], t["period"]) != (left, s["period"]) and s["period"] in ("Q1", "Q2", "Q3", "Q4b"):
        r = yr(s, left)
        count = sum(n for (b, _), n in s["lots"].items() if x["CarryOverCounts"] or purchase(b) == left)
        if s["period"] == "Q3" and x["HoldingBeforeSurrender"]:
            count += s["surrenderedInPeriod"]
        half = (r["holding"] + 1) // 2 if x["RequiredRoundsUp"] else r["holding"] // 2
        fails = left >= 2027 and r["mass"] > 50000 and not r["grace"] and count < half
    leaving = (t["year"], t["period"]) != (left, s["period"]) and s["period"] in ("Q1", "Q2", "Q3", "Q4b")
    for y in set(s["years"]) | set(t["years"]):
        if yr(t, y)["holdingBreach"] != (yr(s, y)["holdingBreach"] or (y == left and fails)):
            bad.append("P12")
        # Grace, pinned to its meaning: set by the import that crosses 50,000 kg,
        # cleared when a checked quarter of the year ends.
        crosses = y == left and yr(s, y)["mass"] <= 50000 < yr(t, y)["mass"]
        grace = True if crosses else False if (y == left and leaving) else yr(s, y)["grace"]
        if yr(t, y)["grace"] != grace:
            bad.append("P12")
        late = yr(s, y)["lateCrossing"] or (crosses and s["period"] in ("Q4a", "Q4b"))
        if yr(t, y)["lateCrossing"] != late:
            bad.append("P12")
    return sorted(set(bad))


def to_json(s):
    return {
        "year": s["year"], "period": s["period"], "authorised": s["authorised"],
        "surrenderedInPeriod": s["surrenderedInPeriod"],
        "years": {str(y): dict(yr(s, y)) for y in range(C3_FIRST_IMPORT_YEAR, s["year"] + 1)},
        "lots": [{"bought": b, "key": k, "held": n} for (b, k), n in sorted(s["lots"].items())],
    }
