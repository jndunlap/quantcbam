"""The three small calendars the fixing model is checked on, with real dates.

The model (engine/tla/Fixing.tla) counts days 1..N. This file says which real
date each model day is, and writes engine/tla/FixingCalendar.tla from that, so
the model and the tests that replay its cases agree on the calendar.

Each model week has three days: its Monday, one day in between, its Sunday.
The day in between is chosen so that every period end and every rule change
inside the timeline falls on a model day. Then every comparison the rule makes
between two dates (on or before the as-of date, inside the period, before the
period starts) gives the same answer on model days as on real dates.

    year_end     2026-W51 .. 2027-W02: the quarterly rule ends on Thursday
                 31 December 2026, inside week 2026-W53, and the weekly rule
                 starts. Weeks 52 and 53 are the year-end pause.
    quarter_end  2026-W39 .. 2026-W41: 2026Q3 ends on Wednesday 30 September,
                 inside week 2026-W40.
    quarter_end_2027
                 2027-W12 .. 2027-W14: 2027Q1 ends on Wednesday 31 March, inside
                 week 2027-W13, under the weekly rule: weeks are carried there.

Standard library only. It does not import the quant_cbam package: the tests compare
what is computed here (weeks, quarters, publication days, the pause, the rule
versions) with what the package computes.

    python3 engine/tools/fixing_calendar.py           writes FixingCalendar.tla
    python3 engine/tools/fixing_calendar.py --check   fails if the file would change
"""
import datetime
import pathlib
import sys

TLA = pathlib.Path(__file__).resolve().parent.parent / "tla" / "FixingCalendar.tla"

# Rule versions, from engine/reference/fixing.md, "Period": id, granularity, first day,
# last day (None: open-ended), what a period with no auctions does.
RULES = [
    ("cbam-quarterly-2026", "quarter", datetime.date(2026, 1, 1), datetime.date(2026, 12, 31), "raise"),
    ("cbam-weekly-2027", "week", datetime.date(2027, 1, 1), None, "carry"),
]

# name -> list of (ISO year, ISO week, offset in days of the middle model day from Monday)
CALENDARS = {
    "year_end": [(2026, 51, 3), (2026, 52, 3), (2026, 53, 3), (2027, 1, 3), (2027, 2, 3)],
    "quarter_end": [(2026, 39, 3), (2026, 40, 2), (2026, 41, 3)],
    "quarter_end_2027": [(2027, 12, 3), (2027, 13, 2), (2027, 14, 3)],
}
TLA_NAMES = {"year_end": "CalYearEnd", "quarter_end": "CalQuarterEnd", "quarter_end_2027": "CalQuarterEnd2027"}


def monday(iso_year, week):
    jan4 = datetime.date(iso_year, 1, 4)  # always in ISO week 1
    return jan4 - datetime.timedelta(days=jan4.weekday()) + datetime.timedelta(weeks=week - 1)


def quarter_label(d):
    return "%04dQ%d" % (d.year, (d.month - 1) // 3 + 1)


def quarter_bounds(label):
    year, q = int(label[:4]), int(label[5])
    start = datetime.date(year, 3 * q - 2, 1)
    nxt = datetime.date(year + (q == 4), q % 4 * 3 + 1, 1)
    return start, nxt - datetime.timedelta(days=1)


def in_pause(mon):
    """Delegated Regulation (EU) 2023/2830 Art. 8(2): the two weeks over Christmas and New Year,
    the ISO weeks holding 25 December and 1 January (fixing.md)."""
    days = [mon + datetime.timedelta(days=k) for k in range(7)]
    return any((d.month, d.day) in ((12, 25), (1, 1)) for d in days)


def build(name):
    """The calendar as plain data. Days are numbered from 1; `horizon` (days + 1)
    stands for any date after the timeline and `never` (days + 2) for a day that
    does not come."""
    return _build(name, [(y, w, (0, middle, 6)) for y, w, middle in CALENDARS[name]])


def build_weeks(iso_year, week, count):
    """A calendar of `count` whole weeks from ISO week `week` of `iso_year`,
    every day a model day. For the random markets of the tests, which are
    larger than the model checker can walk."""
    mon = monday(iso_year, week)
    spec = []
    for k in range(count):
        y, w, _ = (mon + datetime.timedelta(weeks=k)).isocalendar()
        spec.append((y, w, tuple(range(7))))
    return _build("weeks_%04d_W%02d_%d" % (iso_year, week, count), spec)


def _build(name, spec):
    dates, week_of, weeks = [], [], []
    for iso_year, week, offsets in spec:
        mon = monday(iso_year, week)
        label = "%04d-W%02d" % (iso_year, week)
        weeks.append((label, mon))
        for off in offsets:
            dates.append(mon + datetime.timedelta(days=off))
            week_of.append(label)
    for (_, a), (_, b) in zip(weeks, weeks[1:]):
        assert b - a == datetime.timedelta(days=7), "the weeks of a calendar must follow one another"
    n = len(dates)
    horizon, never = n + 1, n + 2

    def first_on_or_after(d):
        return next((i + 1 for i, x in enumerate(dates) if x >= d), never)

    def last_on_or_before(d, what):
        if d > dates[-1]:
            return horizon
        if d < dates[0]:
            return 0   # ended before the timeline: covers no model day
        assert d in dates, "%s: %s (%s) must be a model day" % (name, what, d)
        return dates.index(d) + 1

    kind, start, end, pub_default = {}, {}, {}, {}
    for label, mon in weeks:
        kind[label] = "week"
        start[label] = dates.index(mon) + 1
        end[label] = dates.index(mon + datetime.timedelta(days=6)) + 1
        # IR 2025/2548 Art. 8(1): the first working day of the following calendar week.
        pub_default[label] = first_on_or_after(mon + datetime.timedelta(days=7))
    quarter_of = [quarter_label(d) for d in dates]
    for q in sorted(set(quarter_of)):
        q_start, q_end = quarter_bounds(q)
        kind[q] = "quarter"
        start[q] = first_on_or_after(q_start)
        end[q] = last_on_or_before(q_end, "the end of " + q)
        # IR Art. 1(2) and 4(1): calculated in the first calendar week of the next
        # quarter, published on the first working day of the week after that.
        nxt = q_end + datetime.timedelta(days=1)
        pub_default[q] = first_on_or_after(nxt - datetime.timedelta(days=nxt.weekday()) + datetime.timedelta(days=7))
    rules = []
    for rid, granularity, first, last, no_auctions in RULES:
        rules.append({"id": rid, "granularity": granularity, "from": first_on_or_after(first),
                      "to": never if last is None else last_on_or_before(last, "the end of " + rid),
                      "noAuctions": no_auctions})
    return {"name": name, "days": n, "dates": [d.isoformat() for d in dates], "weekOf": week_of,
            "quarterOf": quarter_of, "kind": kind, "start": start, "end": end,
            "pubDefault": pub_default, "pause": sorted(w for w, mon in weeks if in_pause(mon)),
            "rules": rules}


def _fn(d, value):
    return "(" + " @@ ".join('"%s" :> %s' % (k, value(v)) for k, v in sorted(d.items())) + ")"


def _seq(items):
    return "<<" + ", ".join('"%s"' % i for i in items) + ">>"


def tla(name):
    c = build(name)
    q = lambda s: '"%s"' % s  # noqa: E731
    rules = ",\n".join(
        '        [id |-> "%(id)s", granularity |-> "%(granularity)s", from |-> %(from)d, to |-> %(to)d, '
        'noAuctions |-> "%(noAuctions)s"]' % r for r in c["rules"])
    lines = ["\\* %s. Model day: real date." % name]
    for i in range(0, c["days"], 3):
        lines.append("\\*   " + "   ".join("%2d: %s" % (j + 1, c["dates"][j]) for j in range(i, i + 3))
                     + "   " + c["weekOf"][i])
    lines += [
        "%s == [" % TLA_NAMES[name],
        "    days |-> %d," % c["days"],
        "    weekOf |-> %s," % _seq(c["weekOf"]),
        "    quarterOf |-> %s," % _seq(c["quarterOf"]),
        "    kind |-> %s," % _fn(c["kind"], q),
        "    start |-> %s," % _fn(c["start"], str),
        "    end |-> %s," % _fn(c["end"], str),
        "    pubDefault |-> %s," % _fn(c["pubDefault"], str),
        "    pause |-> {%s}," % ", ".join(q(w) for w in c["pause"]),
        "    rules |-> {\n%s}]" % rules,
    ]
    return "\n".join(lines)


def module():
    return "\n".join([
        "--------------------------- MODULE FixingCalendar ---------------------------",
        "\\* GENERATED by engine/tools/fixing_calendar.py from real dates. Do not edit.",
        "\\* A period that starts before the timeline starts on day 1. A period or rule",
        "\\* that ends after it ends on day days + 1 (any later date). days + 2 is a day",
        "\\* that never comes: an open-ended rule's last day, a publication after the timeline.",
        "EXTENDS TLC",
        "",
        tla("year_end"),
        "",
        tla("quarter_end"),
        "",
        tla("quarter_end_2027"),
        "=============================================================================",
        ""])


if __name__ == "__main__":
    text = module()
    if sys.argv[1:] == ["--check"]:
        if not TLA.is_file() or TLA.read_text() != text:
            sys.exit("engine/tla/FixingCalendar.tla is stale. Run: python3 engine/tools/fixing_calendar.py")
    elif sys.argv[1:]:
        sys.exit(__doc__)
    else:
        TLA.write_text(text)
        print("wrote", TLA)
