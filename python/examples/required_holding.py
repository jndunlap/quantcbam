"""required_holding: whole certificates to hold at the next quarter end (the 50% rule).

Run: PYTHONPATH=python python3 python/examples/required_holding.py
"""

import quant_cbam as qc

# The year's imports: those booked, and those you plan up to the quarter end.
year = qc.Obligation(
    [
        qc.Import("2027-02-01", mass_kg=60_000, certificates=101),  # crosses 50,000 kg in Q1
        qc.Import("2027-05-01", mass_kg=10_000, certificates=20),
        qc.Import("2027-08-01", mass_kg=5_000, certificates=40),
    ]
)

# 31 March: zero, though 60 t is over the threshold: the first check is a quarter after it is crossed.
print(qc.holding(year, "2027-03-15", supplied=True))  # 0

# 30 June: half of the import certificates up to then, (101 + 20) / 2, rounded up.
print(qc.holding(year, "2027-05-02", supplied=True))  # 61

# 30 September: the August import counts too, (101 + 20 + 40) / 2, rounded up.
print(qc.holding(year, "2027-09-01", supplied=True))  # 81

# A small importer: 40 t in the year is under the threshold, so nothing to hold.
print(qc.holding([qc.Import("2027-02-01", mass_kg=40_000, certificates=70)], "2027-06-30", supplied=True))  # 0
