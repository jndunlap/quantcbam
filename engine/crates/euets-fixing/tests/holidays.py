"""Enumerate the holiday bounds of FixingInForce.cfg and print the Article 21 intervals.

Written from the rule, independently of the Rust: a week's price is published on the first
Commission working day of the following week and is in force from the next working day to the
first working day of the week after. tests/tlc_cases.rs (commission_holidays) checks the Rust
against every line.
"""
from datetime import date, timedelta

if not __debug__:
    raise RuntimeError("Enable Python assertions.")
dates = {d: date(2027, 3, 1) + timedelta(days=d-1) for d in range(1, 43)}
candidates = [15, 16, 17, 18, 19, 22, 23, 29]
for mask in range(256):
    hol = [dates[d] for bit, d in enumerate(candidates) if mask & (1 << bit)]
    work = [d for d in dates if dates[d].weekday() < 5 and dates[d] not in hol]
    print("calendar", *hol)
    intervals = {}
    for w in range(1, 6):
        label = dates[7*w].strftime("%G-W%V")
        publication = next((d for d in work if 7*w < d <= 7*w+7), None)
        print("publication", label, dates[publication] if publication else "-")
        if publication:
            first = next((d for d in work if d > publication), 43)
            end = next((d for d in work if 7*w+7 < d <= 7*w+14), 7*w+14)
            intervals[label] = (first, end)
    for day in range(15, 36):
        matches = [label for label, (start, end) in intervals.items() if start <= day <= end]
        assert len(matches) <= 1
        print("purchase", dates[day], matches[0] if matches else "-")
