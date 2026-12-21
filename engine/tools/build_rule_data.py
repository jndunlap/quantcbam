#!/usr/bin/env python3
"""Build the CBAM rule data of crate euets-rules from the Official Journal.

Reads the XHTML of two Commission Implementing Regulations, as served by the
Publications Office, and writes CSV files to the crate's data/ folder, which
the crate's build.rs compiles in: Annex I to
Implementing Regulation (EU) 2025/2621 as replaced by Implementing Regulation
(EU) 2026/1740 (default values; applies from 1 January 2026), and point 5.3 of
the Annex to Implementing Regulation (EU) 2025/2620 (CBAM benchmarks). Standard library
only. The library itself reads no file at run time: this tool is how its tables
are made, and how anyone can check them against the law.

Files written: default_values.csv (country, cn, sector, direct, indirect,
total, route; values in tCO2e/t with three decimals, or '-', 'N/A', 'see
below' as the act prints them; route as letters, e.g. 'CF'), countries.csv
(country, name: every country table, rows of default_values.csv grouped in
this order), benchmarks.csv (cn, sector, description, column_a, column_b;
each cell a list of values, each followed by its route letter and year
indicator in brackets when it has them: '1.460 (F) (1) 0.659 (G) (1)'), and
sources.csv (the SHA-256 of the act each file was read from).

Get the two acts (the same texts EUR-Lex shows):

    curl -sL -H 'Accept: application/xhtml+xml' -H 'Accept-Language: eng' \
        -o 32026R1740.xhtml http://publications.europa.eu/resource/celex/32026R1740
    curl -sL -H 'Accept: application/xhtml+xml' -H 'Accept-Language: eng' \
        -o 32025R2620.xhtml http://publications.europa.eu/resource/celex/32025R2620

Then, from the repository root:

    python3 engine/tools/build_rule_data.py --dv 32026R1740.xhtml --bm 32025R2620.xhtml          # write
    python3 engine/tools/build_rule_data.py --dv 32026R1740.xhtml --bm 32025R2620.xhtml --check  # compare

`--check` regenerates in memory and fails if the committed CSV files differ from
what the official files give. Nothing is invented: a cell the act leaves
empty ('-'), marks N/A or 'see below' is carried as exactly that, and the
engine applies what the act says to do with it. The mark-ups are not in the
tables since 2026/1740: they are a rule of the annex's opening paragraphs,
kept in the crate's hand-written rule data.

Shipped scope: every sector of Annex I (cement, fertilisers, iron and steel,
aluminium, hydrogen; every country table) and of point 5.3 of the Annex to
Regulation (EU) 2025/2620. `--sectors` narrows it. Electricity is not in
Annex I: its default values are Annex III to 2025/2621 (and the default
emission factors for indirect emissions are its Annex II). Both carry the
Official Journal's notice that they are International Energy Agency data
under CC BY-NC-SA 4.0, redistribution for non-commercial purposes only, so
this tool does not compile them (python/COST.md, "Electricity").
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import html.parser
import io
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "crates" / "euets-rules" / "data"

# Country tables of Annex I to 2025/2621, by the name printed in the act, to
# ISO 3166-1 alpha-2. 'Other Countries and Territories' is the act's fallback
# table and gets the code 'XX'.
ISO = {
    "Albania": "AL", "Algeria": "DZ", "Angola": "AO", "Argentina": "AR", "Armenia": "AM",
    "Australia": "AU", "Azerbaijan": "AZ", "Bangladesh": "BD", "Bahrain": "BH", "Belarus": "BY",
    "Benin": "BJ", "Bolivia": "BO", "Bosnia and Herzegovina": "BA", "Brazil": "BR", "Brunei": "BN",
    "Cambodia": "KH", "Cameroon": "CM", "Canada": "CA", "Chile": "CL", "China": "CN",
    "Colombia": "CO", "Congo": "CG", "Costa Rica": "CR", "Côte d'Ivoire": "CI", "Cuba": "CU",
    "Curaçao": "CW", "Democratic Republic of the Congo": "CD", "Dominican Republic": "DO",
    "Ecuador": "EC", "Egypt": "EG", "El Salvador": "SV", "Equatorial Guinea": "GQ",
    "Eritrea": "ER", "Eswatini": "SZ", "Ethiopia": "ET", "Gabon": "GA", "Georgia": "GE",
    "Ghana": "GH", "Guatemala": "GT", "Haiti": "HT", "Honduras": "HN", "Hong Kong": "HK",
    "India": "IN", "Indonesia": "ID", "Iran": "IR", "Iraq": "IQ", "Israel": "IL",
    "Jamaica": "JM", "Japan": "JP", "Jordan": "JO", "Kazakhstan": "KZ", "Kenya": "KE",
    "Kuwait": "KW", "Kyrgyzstan": "KG", "Laos": "LA", "Lebanon": "LB", "Libya": "LY",
    "Madagascar": "MG", "Malaysia": "MY", "Mali": "ML", "Mauritius": "MU", "Mauritania": "MR",
    "Mexico": "MX", "Moldova": "MD", "Mongolia": "MN", "Montenegro": "ME", "Morocco": "MA",
    "Mozambique": "MZ", "Myanmar/Burma": "MM", "Myanmar": "MM", "Namibia": "NA", "Nepal": "NP",
    "New Zealand": "NZ", "Nicaragua": "NI", "Niger": "NE", "Nigeria": "NG",
    "North Korea": "KP", "North Macedonia": "MK", "Oman": "OM", "Pakistan": "PK",
    "Papua New Guinea": "PG", "Panama": "PA", "Paraguay": "PY", "Peru": "PE",
    "Philippines": "PH", "Qatar": "QA", "Russia": "RU", "Rwanda": "RW", "Saudi Arabia": "SA",
    "Senegal": "SN", "Serbia": "RS", "Sierra Leone": "SL", "Singapore": "SG",
    "South Africa": "ZA", "South Korea": "KR", "Sri Lanka": "LK", "Sudan": "SD",
    "Suriname": "SR", "Syria": "SY", "Taiwan": "TW", "Tajikistan": "TJ", "Tanzania": "TZ",
    "Thailand": "TH", "Togo": "TG", "Trinidad and Tobago": "TT", "Tunisia": "TN",
    "Türkiye": "TR", "Turkmenistan": "TM", "Uganda": "UG", "Ukraine": "UA",
    "United Arab Emirates": "AE", "United Kingdom": "GB", "United States": "US",
    "Uruguay": "UY", "Uzbekistan": "UZ", "Venezuela": "VE", "Vietnam": "VN", "Yemen": "YE",
    "Zambia": "ZM", "Zimbabwe": "ZW", "Other Countries and Territories": "XX",
    # Spellings of Annex I as replaced by Implementing Regulation (EU) 2026/1740.
    "Congo, Democratic Republic of": "CD", "Iran, Islamic Republic of": "IR",
    "Ivory Coast": "CI", "Korea, Republic of (South Korea)": "KR", "Liberia": "LR",
    "Moldova, Republic of": "MD", "New Caledonia and dependencies": "NC",
    "North Korea (Democratic People’s Republic of Korea)": "KP", "Russian Federation": "RU",
    "Tanzania, United Republic of": "TZ", "Viet Nam": "VN",
}

# Section headings: Annex I and point 5.3 of 2025/2620 spell them differently.
SECTOR_DV = {"Iron and steel": "IronSteel", "Aluminium": "Aluminium", "Cement": "Cement",
             "Fertilisers": "Fertilisers", "Hydrogen": "Hydrogen"}
SECTOR_BM = {"Iron & Steel": "IronSteel", "Aluminium": "Aluminium", "Cement": "Cement",
             "Fertilisers": "Fertilisers", "Hydrogen": "Hydrogen"}
DEFAULT_SECTORS = ("IronSteel", "Aluminium", "Cement", "Fertilisers", "Hydrogen")
ROUTES = "ABCDEFGHJKL"
# The sector names the CSV files and results use (Sector::name in the crate).
SECTOR_NAME = {"IronSteel": "iron_and_steel", "Aluminium": "aluminium", "Cement": "cement",
               "Fertilisers": "fertilisers", "Hydrogen": "hydrogen"}

DV_ACT = "Annex I to Commission Implementing Regulation (EU) 2025/2621, as replaced by Implementing Regulation (EU) 2026/1740"
BM_ACT = "Point 5.3 of the Annex to Commission Implementing Regulation (EU) 2025/2620"
DV_HEADER = ("country", "cn", "sector", "direct", "indirect", "total", "route")
COUNTRY_HEADER = ("country", "name")
BM_HEADER = ("cn", "sector", "description", "column_a", "column_b")
SOURCE_HEADER = ("file", "act", "source_sha256")


class Tables(html.parser.HTMLParser):
    """Every table of class oj-table, nested or not, as rows of cell text."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.tables: list[list[list[str]]] = []
        self._stack: list = []
        self._t = None
        self._row = None
        self._cell = None

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "table":
            self._stack.append((self._t, self._row, self._cell))
            self._t = [] if "oj-table" in (a.get("class") or "") else None
            self._row = self._cell = None
        elif tag == "tr" and self._t is not None:
            self._row = []
        elif tag == "td" and self._row is not None:
            self._cell = []
        elif tag == "p" and self._cell:
            self._cell.append(" ")

    def handle_endtag(self, tag):
        if tag == "table":
            if self._t:
                self.tables.append(self._t)
            self._t, self._row, self._cell = self._stack.pop()
        elif tag == "tr" and self._row is not None and self._t is not None:
            self._t.append(self._row)
            self._row = None
        elif tag == "td" and self._cell is not None and self._row is not None:
            self._row.append(" ".join("".join(self._cell).split()))
            self._cell = None

    def handle_data(self, data):
        if self._cell is not None:
            self._cell.append(data)


def tables(path: Path):
    p = Tables()
    p.feed(path.read_text(encoding="utf-8"))
    return p.tables


def grams(text: str):
    """A value of the act in tCO2e/t, as whole grams CO2e a tonne; None if not a number."""
    m = re.fullmatch(r"(\d+),(\d{3})", text)
    if m:
        return int(m.group(1)) * 1_000_000 + int(m.group(2)) * 1_000
    if re.fullmatch(r"\d+", text):
        return int(text) * 1_000_000
    return None


def cell(text: str) -> str:
    """A cell of Annex I as the CSV carries it: tCO2e/t with three decimals, '-', 'N/A' or 'see below'."""
    g = grams(text)
    if g is not None:
        return tonnes(g)
    if text in ("-", "–"):
        return "-"
    if text in ("N/A", "see below"):
        return text
    raise SystemExit(f"a cell not understood: {text!r}")


def tonnes(g: int) -> str:
    """Whole grams a tonne as tonnes a tonne, three decimals: 1870000 -> '1.870'."""
    if g % 1_000:
        raise SystemExit(f"a value finer than the act's three decimals: {g} g")
    return f"{g // 1_000_000}.{(g // 1_000) % 1_000:03d}"


def cn_digits(text: str) -> str | None:
    d = text.replace(" ", "")
    return d if re.fullmatch(r"\d{4}(\d{2}){0,3}", d) else None


def route(text: str) -> str:
    """The route letters of a row, in the act's order: '(C) (F)' -> 'CF'."""
    return "".join(re.findall(r"\(([A-L])\)", text))


def default_values(path: Path, sectors):
    """Rows (country, cn, sector, direct, indirect, total, route) and the country index (iso, name)."""
    countries = []
    for t in tables(path):
        name = t[0][0] if t and len(t[0]) == 1 else None
        if name is None or len(t) < 2 or not t[1] or not t[1][0].startswith("Product CN Code"):
            continue
        if name not in ISO:
            raise SystemExit(f"a country table not in the ISO list: {name!r}")
        iso = ISO[name]
        sector = None
        rows = []
        for r in t[2:]:
            if len(r) != 6:
                raise SystemExit(f"{name}: a row of {len(r)} cells: {r}")
            cn = cn_digits(r[0])
            if cn is None:
                sector = SECTOR_DV.get(r[0])
                if sector is None:
                    raise SystemExit(f"{name}: unknown section {r[0]!r}")
                continue
            if sector not in sectors:
                continue
            rows.append((iso, cn, SECTOR_NAME[sector], cell(r[2]), cell(r[3]), cell(r[4]), route(r[5])))
        countries.append((iso, name, rows))
    countries.sort(key=lambda c: c[0])
    if len({c[0] for c in countries}) != len(countries):
        raise SystemExit("two country tables with one ISO code")
    body = [row for _, _, rows in countries for row in rows]
    index = [(iso, name) for iso, name, _ in countries]
    return body, index


def bm_values(text: str) -> str:
    """Point 5.3 cells as the CSV carries them: '1,370 (C) 0,481 (D)' -> '1.370 (C) 0.481 (D)'.

    Each value is followed by its route letter, then its production-years
    indicator (1: 2026-27, 2: 2028-30), each in brackets when the act gives one."""
    if text == "":
        return ""
    parts = re.findall(r"(\d+,\d{3})((?:\s*\([A-L12]\))*)", text)
    rebuilt = " ".join((v + (" " + ind.strip() if ind.strip() else "")) for v, ind in parts)
    if re.sub(r"\s+", "", rebuilt) != re.sub(r"\s+", "", text):
        raise SystemExit(f"benchmark cell not understood: {text!r}")
    items = []
    for v, ind in parts:
        tags = re.findall(r"\(([A-L12])\)", ind)
        rt = next((t for t in tags if t in ROUTES), None)
        yr = next((t for t in tags if t in "12"), None)
        items.append(tonnes(grams(v)) + (f" ({rt})" if rt else "") + (f" ({yr})" if yr else ""))
    return " ".join(items)


def benchmarks(path: Path, sectors):
    """Rows (cn, sector, description, column_a, column_b)."""
    t = max(tables(path), key=len)
    if t[0][:2] != ["CN code", "CN Description"]:
        raise SystemExit("point 5.3 table not found")
    sector, rows = None, []
    for r in t[1:]:
        cn = cn_digits(r[0])
        if cn is None:
            sector = SECTOR_BM.get(r[0])
            if sector is None:
                raise SystemExit(f"unknown benchmark section {r[0]!r}")
            continue
        if sector not in sectors:
            continue
        rows.append((cn, SECTOR_NAME[sector], r[1], bm_values(r[2]), bm_values(r[3])))
    return rows


def csv_text(header, rows) -> str:
    out = io.StringIO()
    w = csv.writer(out, lineterminator="\n")
    w.writerow(header)
    w.writerows(rows)
    return out.getvalue()


def render_rows(dv_rows, dv_index, bm_rows, sources):
    """The CSV files of the crate's data folder, from rows."""
    return {
        "default_values.csv": csv_text(DV_HEADER, dv_rows),
        "countries.csv": csv_text(COUNTRY_HEADER, dv_index),
        "benchmarks.csv": csv_text(BM_HEADER, bm_rows),
        "sources.csv": csv_text(SOURCE_HEADER, sources),
    }


def render(dv_path: Path, bm_path: Path, sectors):
    dv_rows, dv_index = default_values(dv_path, sectors)
    bm_rows = benchmarks(bm_path, sectors)
    sources = [
        ("default_values.csv", DV_ACT, hashlib.sha256(dv_path.read_bytes()).hexdigest()),
        ("countries.csv", DV_ACT, hashlib.sha256(dv_path.read_bytes()).hexdigest()),
        ("benchmarks.csv", BM_ACT, hashlib.sha256(bm_path.read_bytes()).hexdigest()),
    ]
    files = render_rows(dv_rows, dv_index, bm_rows, sources)
    return files, len(dv_rows), len(dv_index), len(bm_rows)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--dv", type=Path, required=True, help="XHTML of Implementing Regulation (EU) 2026/1740")
    ap.add_argument("--bm", type=Path, required=True, help="XHTML of Implementing Regulation (EU) 2025/2620")
    ap.add_argument("--sectors", default=",".join(DEFAULT_SECTORS),
                    help="comma-separated: IronSteel,Aluminium,Cement,Fertilisers,Hydrogen")
    ap.add_argument("--check", action="store_true", help="compare with the committed CSV files; write nothing")
    ap.add_argument("--out", type=Path, default=OUT)
    a = ap.parse_args(argv)
    files, n_dv, n_c, n_bm = render(a.dv, a.bm, set(a.sectors.split(",")))
    if a.check:
        bad = [n for n, text in files.items()
               if not (a.out / n).exists() or (a.out / n).read_text(encoding="utf-8") != text]
        if bad:
            print("DIFFERENT from the official text: " + ", ".join(bad))
            return 1
        print(f"same as the official text: {n_dv} default-value rows in {n_c} country tables, {n_bm} benchmark rows")
        return 0
    a.out.mkdir(parents=True, exist_ok=True)
    for n, text in files.items():
        with open(a.out / n, "w", encoding="utf-8", newline="\n") as f:  # Python 3.9: Path.write_text has no newline
            f.write(text)
    print(f"wrote {n_dv} default-value rows in {n_c} country tables, {n_bm} benchmark rows to {a.out}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
