"""last_week_of_quarter: whether a weekly decision on this day is the last that can buy before
the quarter-end check (31 March, 30 June, 30 September, 31 December).

Run: PYTHONPATH=python python3 python/examples/last_week_of_quarter.py
"""

import quant_cbam as qc

# With no holidays, the last 7 days of the quarter: 25 to 31 March.
print(qc.last_week("2027-03-24"), qc.last_week("2027-03-25"))  # False True

# A decision every Thursday lands there exactly once a quarter.
thursdays = ["2027-06-17", "2027-06-24", "2027-07-01"]
print([qc.last_week(day) for day in thursdays])  # [False, True, False]

# If next Friday is a Commission holiday, this Friday is the last chance.
print(qc.last_week("2027-12-24"))  # False
print(qc.last_week("2027-12-24", holidays=["2027-12-31"]))  # True
