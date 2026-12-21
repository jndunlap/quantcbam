import quant_cbam as qc

# The importer's 2027 imports: date, net mass in kg, import certificates.
imports = [
    qc.Import("2027-02-01", 60_000, 101),
    qc.Import("2027-05-01", 10_000, 20),
    qc.Import("2027-08-01", 5_000, 40),
    qc.Import("2027-11-01", 8_000, 14),
]
# EU ETS auctions: date, clearing price in EUR, volume.
auctions = [
    qc.Auction("2027-04-06", "80.00", 1000),
    qc.Auction("2027-04-08", "84.00", 3000),
    qc.Auction("2027-04-13", "90.00", 2000),
    qc.Auction("2027-04-20", None, 2000, cancelled=True),
    qc.Auction("2027-06-15", "86.00", 2000),
    qc.Auction("2027-06-17", "88.00", 2000),
    qc.Auction("2027-09-14", "92.00", 2000),
    qc.Auction("2027-09-16", "94.00", 2000),
    qc.Auction("2027-12-06", "90.00", 1000),
    qc.Auction("2027-12-08", "91.00", 1000),
    qc.Auction("2027-12-13", "92.00", 1000),
]
# Commission holidays in 2027 for staff in Brussels, Commission Decision C/2025/4102
# (OJ C, 24.7.2025): http://data.europa.eu/eli/C/2025/4102/oj
holidays = [
    "2027-01-01", "2027-03-25", "2027-03-26", "2027-03-29", "2027-05-06", "2027-05-07",
    "2027-05-17", "2027-07-21", "2027-11-01", "2027-11-02", "2027-12-23", "2027-12-24",
    "2027-12-27", "2027-12-28", "2027-12-29", "2027-12-30", "2027-12-31",
]
declared = 80  # the verified 2027 declaration, in certificates
