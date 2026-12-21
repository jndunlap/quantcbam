"""price_in_force: the CBAM certificate price on sale on a day.

Run: PYTHONPATH=python python3 python/examples/price_in_force.py
"""

import quant_cbam as qc

# Auctions as you hold them: every platform, every week, the whole history.
auctions = [
    qc.Auction("2027-04-06", "80.00", 1000),  # week 2027-W14
    qc.Auction("2027-04-08", "84.00", 3000),
    qc.Auction("2027-04-13", "90.00", 2000),  # week 2027-W15
    qc.Auction("2027-04-20", None, 2000, cancelled=True),  # week 2027-W16: all cancelled
]

# Tuesday 2027-04-14: last week's volume-weighted average, (80*1000 + 84*3000) / 4000.
price = qc.price(auctions, "2027-04-14", typed=True)
print(price.value, price.status, price.week)  # 83.00 computed 2027-W14

# Monday 2027-04-19: still the week before last's price; this week's goes on sale Tuesday.
print(qc.price(auctions, "2027-04-19", typed=True).week)  # 2027-W14

# Tuesday 2027-04-27: W16's auctions were all cancelled, so W15's price carries.
price = qc.price(auctions, "2027-04-27", typed=True)
print(price.value, price.status, price.week, "from", price.source_week)  # 90.00 carried 2027-W16 from 2027-W15

# A week the price needs is missing from your data: refused by name, never a stale price.
try:
    qc.price(auctions[:2] + auctions[3:], "2027-04-27", typed=True)
except qc.MissingAuction as e:
    print("missing", e.detail["week"])  # missing 2027-W15

# No price on sale: wait on "holidays" or "before_weekly_pricing"; fix data on "auctions_missing".
try:
    qc.price(auctions, "2026-12-30", typed=True)
except qc.MissingFixing as e:
    print("no price:", e.detail["reason"])  # no price: before_weekly_pricing
