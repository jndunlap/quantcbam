"""Writes engine/scenarios/account.json from the steps below.

Each step says by hand whether the rule is applied (+) or rejected (-). The
script fails if tools/account.py disagrees, or if any property of the
reference fails. `expect` lines are further hand-written expectations.
"""
import json, pathlib
from account import *

SCENARIOS = []
A, I, B, D, S, R, ADV = "Authorise", "Import", "Buy", "Declare", "Surrender", "Repurchase", "Advance"


def scenario(name, steps, **settings):
    x = dict(DEFAULT_SETTINGS, **settings)
    s, out = initial(), []
    for i, item in enumerate(steps, 1):
        if callable(item):
            assert item(s), f"{name}: expectation before step {i} failed: {to_json(s)}"
            continue
        want, rule, args, *note = item
        t = step(x, s, rule, **args)
        got = "+" if t is not None else "-"
        assert got == want, f"{name}: step {i} {rule} {args}: expected {want}, got {got}"
        if t is not None:
            bad = check_state(x, t) + check_step(x, s, t, rule)
            assert not bad, f"{name}: step {i} {rule}: {bad}"
            s = t
        rec = {"rule": rule, **args, "result": "applied" if got == "+" else "rejected"}
        if note:
            rec["note"] = note[0]
        rec["state"] = to_json(s)
        out.append(rec)
    SCENARIOS.append({"name": name, "settings": x, "steps": out})


def adv(n):
    return [("+", ADV, {})] * n


Y = lambda s, y: yr(s, y)

scenario("2026 imports settled in 2027, nothing left over", [
    ("+", A, {}),
    ("+", I, {"m": 40000, "e": 30}),
    ("-", B, {"k": 1, "n": 5}, "Sales are not open in 2026"),
    ("-", D, {"v": 30}, "No year before 2026 to declare"),
    ("+", I, {"m": 40000, "e": 50}, "Mass is now 80,000 kg: liable"),
    *adv(5),
    lambda s: (s["year"], s["period"]) == (2027, "Q1") and not Y(s, 2026)["holdingBreach"],
    ("-", S, {"y": 2026, "b": 2027, "k": 1, "n": 1}, "Not declared and nothing held"),
    ("+", B, {"k": 1, "n": 40}),
    ("+", B, {"k": 2, "n": 35}),
    ("+", D, {"v": 75}, "Verified emissions are lower than the 80 estimated"),
    ("-", D, {"v": 80}, "Already declared"),
    ("-", S, {"y": 2026, "b": 2027, "k": 1, "n": 41}, "More than the lot holds"),
    ("+", S, {"y": 2026, "b": 2027, "k": 1, "n": 40}),
    ("-", S, {"y": 2026, "b": 2027, "k": 2, "n": 36}, "More than is still due"),
    ("+", S, {"y": 2026, "b": 2027, "k": 2, "n": 35}),
    ("-", S, {"y": 2027, "b": 2027, "k": 2, "n": 1}, "2027 is not over"),
    *adv(3),
    lambda s: Y(s, 2026)["settled"] and Y(s, 2026)["shortfall"] == 0,
    *adv(2),
    lambda s: s["year"] == 2028 and s["lots"] == {} and Y(s, 2027)["cancelled"] == 0,
])

scenario("Below the threshold: nothing is due", [
    ("+", I, {"m": 50000, "e": 60}, "Exactly 50,000 kg is not liable"),
    lambda s: not Y(s, 2026)["flagged"],
    *adv(5),
    ("-", D, {"v": 60}, "Not authorised"),
    *adv(3),
    lambda s: Y(s, 2026)["settled"] and Y(s, 2026)["shortfall"] == 0,
])

scenario("Unauthorised importer crosses the threshold", [
    ("+", I, {"m": 50000, "e": 10}),
    ("+", I, {"m": 1, "e": 0}, "50,001 kg without authorisation"),
    lambda s: Y(s, 2026)["flagged"],
    ("+", A, {}),
    ("-", A, {}, "Already authorised"),
    lambda s: Y(s, 2026)["flagged"],
    *adv(5),
    ("+", I, {"m": 60000, "e": 4}, "Authorised now: 2027 is not flagged"),
    lambda s: not Y(s, 2027)["flagged"],
    *adv(2),
    ("+", ADV, {}, "Deadline passes with 2026 undeclared: assessment equals the estimate"),
    lambda s: Y(s, 2026)["shortfall"] == 10 and Y(s, 2027)["holdingBreach"],
    ("-", D, {"v": 3}, "Late declaration disagrees with assessment"),
    ("+", B, {"k": 1, "n": 10}),
    ("+", S, {"y": 2026, "b": 2027, "k": 1, "n": 4}, "Late surrender: still owed after the deadline"),
    lambda s: Y(s, 2026)["shortfall"] == 10 and Y(s, 2026)["surrendered"] == 4,
    ("-", S, {"y": 2026, "b": 2027, "k": 1, "n": 7}, "Only 6 still due"),
    ("+", S, {"y": 2026, "b": 2027, "k": 1, "n": 6}),
    lambda s: Y(s, 2026)["shortfall"] == 10,
])

scenario("2027 quarterly holding: met, then missed", [
    ("+", A, {}),
    *adv(5),
    ("+", I, {"m": 60000, "e": 21}),
    ("+", B, {"k": 1, "n": 10}, "Required is 10.5, rounded up to 11"),
    ("+", ADV, {}, "Grace in the crossing quarter"),
    lambda s: not Y(s, 2027)["holdingBreach"],
    ("+", ADV, {}, "10 held, 11 required"),
    lambda s: Y(s, 2027)["holdingBreach"],
    ("+", B, {"k": 2, "n": 1}),
    ("+", ADV, {}),
    ("+", I, {"m": 0, "e": 1}, "Emissions 22, required 11"),
    *adv(2),
    lambda s: s["year"] == 2028 and held(s) == 11 and Y(s, 2027)["holdingBreach"],
])

scenario("Rounding down: the same purchases pass", [
    ("+", A, {}),
    *adv(5),
    ("+", I, {"m": 60000, "e": 21}),
    ("+", B, {"k": 1, "n": 10}, "Required is 10.5, rounded down to 10"),
    *adv(2),
    lambda s: not Y(s, 2027)["holdingBreach"],
], RequiredRoundsUp=False)

FULL_COVER = [
    ("+", A, {}),
    *adv(5),
    ("+", I, {"m": 90000, "e": 100}),
    ("+", B, {"k": 1, "n": 100}, "Buys the whole estimate at once"),
    *adv(5),
    lambda s: s["year"] == 2028 and not Y(s, 2027)["holdingBreach"],
    ("+", I, {"m": 90000, "e": 40}, "2028 imports"),
    ("-", R, {"b": 2027, "k": 1, "n": 1}, "2027 is not declared yet"),
    ("+", D, {"v": 30}, "Verified emissions come in far below the estimate"),
    ("-", R, {"b": 2027, "k": 1, "n": 1}, "2027 is not surrendered yet"),
    ("+", S, {"y": 2027, "b": 2027, "k": 1, "n": 30}),
    ("-", R, {"b": 2027, "k": 1, "n": 51}, "The cap is 50"),
    ("+", R, {"b": 2027, "k": 1, "n": 50}),
    ("-", R, {"b": 2027, "k": 1, "n": 1}, "The cap is used up"),
    *adv(2),
    ("+", ADV, {}, "Q3 ends: the 20 left over still count for 2028's holding of 20"),
    lambda s: not Y(s, 2028)["holdingBreach"] and Y(s, 2027)["shortfall"] == 0,
    *adv(5),
    lambda s: held(s) == 20 and s["year"] == 2029,
    ("+", ADV, {}, "1 November 2029: the 20 are cancelled"),
    lambda s: Y(s, 2027)["cancelled"] == 20 and held(s) == 0,
    lambda s: not Y(s, 2028)["holdingBreach"],
]
scenario("Stranded certificates: full cover bought, verified emissions lower", FULL_COVER)

scenario("Carry-over does not count: the same run breaches earlier", [
    *FULL_COVER[:16],
    *adv(1),
    ("+", ADV, {}, "Q2 2028 ends: only certificates bought in 2028 count, and there are none"),
    lambda s: Y(s, 2028)["holdingBreach"],
], CarryOverCounts=False)

SEPT = [
    ("+", A, {}),
    *adv(5),
    ("+", I, {"m": 90000, "e": 40}),
    ("+", B, {"k": 1, "n": 40}),
    *adv(5),
    ("+", I, {"m": 90000, "e": 40}, "2028 imports: 20 required"),
    ("+", D, {"v": 40}),
    *adv(2),
    ("+", S, {"y": 2027, "b": 2027, "k": 1, "n": 40}, "Surrendered in Q3, leaving nothing held"),
    ("+", ADV, {}, "30 September: deadline and Q3 holding check"),
]
scenario("30 September: holding checked after the surrender", [
    *SEPT, lambda s: Y(s, 2028)["holdingBreach"] and s["surrenderedInPeriod"] == 0])
scenario("30 September: holding checked before the surrender", [
    *SEPT, lambda s: not Y(s, 2028)["holdingBreach"]], HoldingBeforeSurrender=True)
# X1 no: the September check, taken before the surrender, adds back only
# what X1 would have counted, the certificates bought in 2028.
SEPT_X1 = [
    ("+", A, {}),
    *adv(5),
    ("+", I, {"m": 90000, "e": 40}),
    ("+", B, {"k": 1, "n": 40}),
    *adv(5),
    ("+", I, {"m": 90000, "e": 40}, "2028 imports: 20 required"),
    ("+", B, {"k": 2, "n": 20}, "Bought in 2028: these count toward 2028"),
    ("+", D, {"v": 40}),
    *adv(2),
    lambda s: s["period"] == "Q3" and not Y(s, 2028)["holdingBreach"],
]
scenario("30 September before the surrender, X1 no: a lot bought in 2027 is not added back", [
    *SEPT_X1,
    ("+", I, {"m": 0, "e": 40}, "More 2028 imports: 40 required"),
    ("+", S, {"y": 2027, "b": 2027, "k": 1, "n": 40}, "Surrendered from 2027 purchases, which do not count in 2028"),
    lambda s: s["surrenderedInPeriod"] == 0,
    ("+", ADV, {}, "30 September: 20 counted, nothing added back, 40 required"),
    lambda s: Y(s, 2028)["holdingBreach"]], CarryOverCounts=False, HoldingBeforeSurrender=True)
scenario("30 September before the surrender, X1 no: a lot bought in 2028 is added back", [
    *SEPT_X1,
    ("+", S, {"y": 2027, "b": 2028, "k": 2, "n": 20}, "Surrendered from 2028 purchases"),
    ("+", S, {"y": 2027, "b": 2027, "k": 1, "n": 20}, "Surrendered from 2027 purchases"),
    lambda s: s["surrenderedInPeriod"] == 20,
    ("+", ADV, {}, "30 September: nothing held from 2028, the 20 surrendered from it are added back"),
    lambda s: not Y(s, 2028)["holdingBreach"]], CarryOverCounts=False, HoldingBeforeSurrender=True)

scenario("Surrender first even with the legacy override, and request by October", [
    ("+", A, {}), ("+", I, {"m": 60000, "e": 1}), *adv(5),
    ("+", I, {"m": 90000, "e": 10}), ("+", B, {"k": 1, "n": 8}),
    ("-", R, {"b": 2027, "k": 1, "n": 1}),
    ("+", D, {"v": 1}), ("+", S, {"y": 2026, "b": 2027, "k": 1, "n": 1}),
    *adv(3), ("+", R, {"b": 2027, "k": 1, "n": 1}),
    *adv(1), ("-", R, {"b": 2027, "k": 1, "n": 1}),
], RepurchaseBeforeSurrender=True)

scenario("Both classes at the same price and the exempt purchase year", [
    ("+", A, {}), *adv(5),
    ("+", "Buy2026", {"k": 1, "n": 3}), ("+", B, {"k": 1, "n": 4}),
    *adv(3), ("+", R, {"b": 2026, "k": 1, "n": 1}), *adv(1),
    lambda s: held(s) == 4 and Y(s, 2027)["cancelled"] == 2,
    ("-", "Buy2026", {"k": 1, "n": 1}), *adv(1),
    ("-", R, {"b": 2026, "k": 1, "n": 1}),
    ("+", R, {"b": 2027, "k": 1, "n": 4}),
    lambda s: held(s) == 0,
])

scenario("Separate bases, missing declaration and a late confirmation", [
    ("+", A, {}), *adv(5),
    ("+", "ImportBases", {"m": 60000, "e": 2, "h": 8, "a": 11}),
    ("+", B, {"k": 1, "n": 1}), *adv(1),
    lambda s: not Y(s, 2027)["holdingBreach"], *adv(1),
    lambda s: Y(s, 2027)["holdingBreach"], *adv(6),
    lambda s: Y(s, 2027)["shortfall"] == 11,
    ("+", D, {"v": 11}),
])

scenario("Threshold first exceeded in the fourth quarter: no check that year, and a cap of zero", [
    ("+", A, {}), *adv(5),
    ("+", I, {"m": 40000, "e": 6}, "40,000 kg: not liable yet"),
    ("+", B, {"k": 1, "n": 15}, "Bought in expectation of exceeding the threshold"),
    *adv(4),
    ("+", I, {"m": 20000, "e": 4}, "60,000 kg in November: liable, first crossed in the fourth quarter"),
    lambda s: Y(s, 2027)["lateCrossing"] and Y(s, 2027)["grace"],
    *adv(1),
    lambda s: not Y(s, 2027)["holdingBreach"] and Y(s, 2027)["lateCrossing"],
    ("+", D, {"v": 10}),
    ("+", S, {"y": 2027, "b": 2027, "k": 1, "n": 10}),
    ("-", R, {"b": 2027, "k": 1, "n": 1}, "No check in 2027, so nothing was obliged under Art. 22(2): the cap is 0, not 5"),
    lambda s: held(s) == 5,
])

doc = {
    "reference": "engine/reference/account.md",
    "about": "Worked scenarios. Every implementation of the account must reproduce every step: "
             "whether the rule is applied or rejected, and the whole state afterwards. "
             "Written by engine/tools/make_account_scenarios.py.",
    "scenarios": SCENARIOS,
}
out = pathlib.Path(__file__).resolve().parent.parent / "scenarios" / "account.json"
out.write_text(json.dumps(doc, indent=1) + "\n")
print(len(SCENARIOS), "scenarios,", sum(len(s["steps"]) for s in SCENARIOS), "steps")
