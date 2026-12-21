<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/logo/dark.svg">
  <img src="docs/logo/light.svg" alt="quantcbam" width="320">
</picture>

quantcbam is the EU CBAM Regulation (EU) 2023/956 as code: the certificate price, the quarterly
holding, the annual surrender and the sell-back cap, for Python and C++.

[![CI](https://github.com/jndunlap/quantcbam/actions/workflows/ci.yml/badge.svg)](https://github.com/jndunlap/quantcbam/actions/workflows/ci.yml)
[![PyPI](https://img.shields.io/pypi/v/quant_cbam)](https://pypi.org/project/quant_cbam/)
[![Docs](https://img.shields.io/badge/docs-jndunlap.github.io%2Fquantcbam-3a5ecc)](https://jndunlap.github.io/quantcbam/)
![Licence: MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-555555)
![Rust 1.82+](https://img.shields.io/badge/rust-1.82%2B-3a5ecc)
![Python 3.9+](https://img.shields.io/badge/python-3.9%2B-3a5ecc)
![C++17](https://img.shields.io/badge/C%2B%2B-17-3a5ecc)
![Rules model-checked with TLA+](https://img.shields.io/badge/rules-model--checked%20with%20TLA%2B-3a5ecc)

Built for importers, compliance teams and trading desks that buy CBAM certificates:

- **Every answer cites its article.** Ask for an explanation and you get the rule, a EUR-Lex
  link and the numbered [readings of open law](docs/readings.mdx) it depends on, for your
  compliance team to sign off.
- **The rules are model-checked.** The price and certificate-account rules are written as TLA+
  models, and the Rust is checked against every state the model checker explores.
- **Checked against the Commission's own figures.** The fixing reproduces the CBAM certificate
  prices the Commission published for 2026 Q1–Q3 (EUR 75.36, 75.28 and 82.32) on their
  publication days ([validation](docs/validation.mdx)).
- **One engine, two languages.** A Rust core with a Python package (`quant_cbam`) and a
  header-only C++17 interface that give the same answers and the same errors.
- **Local and deterministic.** Calculations run on the data you pass. Nothing is fetched, no
  clock is read, and no telemetry is sent.

```sh
pip install quant_cbam        # or: uv add quant_cbam
```

Live weekly prices start on 5 January 2027. To replay earlier auction weeks
on their own dates, use `qc.price(auctions, day, as_if=True)`. For historical decisions, use
[snapshots](docs/reference/batches.mdx) with the dates each import became known.
For independent accounts and revisions, use `qc.prepare(rows, by="account_id", key="record_id")`.
[Dated actions](python/README.md#certificate-account) track surrender, returns and expiry.

## Example

```python
import quant_cbam as qc

auctions = [
    qc.Auction("2027-04-06", "80.00", 1000),   # date, clearing price in EUR, volume
    qc.Auction("2027-04-08", "84.00", 3000),
]
imports = [
    qc.Import("2027-02-01", mass_kg=60_000, certificates=101),
    qc.Import("2027-05-01", mass_kg=10_000, certificates=20),   # planned
]
print(qc.price(auctions, "2027-04-14", typed=True).value)
print(qc.holding(imports, "2027-04-14", supplied=True))
print(qc.last_week("2027-06-24"))
due = qc.surrender(imports, 2027)
print(due.certificates, due.deadline)
```

```text
83.00
61
True
121 2028-09-30
```

- **83.00**: the price on 14 April 2027, last week's auctions weighted by volume.
- **61**: certificates to hold on 30 June, half of 101 + 20 rounded up.
- **True**: deciding on Thursdays, 24 June is the last chance to buy before that check.
- **121**: the estimate to surrender for 2027, by 30 September 2028.

Ask why, and the answer names its article and the readings of open law it rests on:

```python
why = qc.price(auctions, ["2027-04-14"], explain=True)[0]
print(why["rule"], "|", why["readings"])
print("on sale", why["on_sale_from"], "to", why["on_sale_until"])
print(why["rule_url"])
```

```text
Article 21(1) | R-1, R-2, R-3, R-4, R-5, R-6, R-8, R-9
on sale 2027-04-13 to 2027-04-19
https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_21
```

[Load your own data](docs/cookbook/load-your-data.mdx) from CSV or a DataFrame.
Keep auction prices as decimal text and give same-day auctions distinct labels.
C++ has the same calls in `quant_cbam.hpp` ([cpp/README.md](cpp/README.md)).

## The functions

| Question | Function |
| --- | --- |
| What is the average so far, and has a price been published? | [`fixing`](docs/reference/fixing.mdx) |
| What does a certificate cost, and when is that price payable? | [`price`](docs/reference/price-in-force.mdx) |
| When will payment clear after n working days? | [`working_day`](docs/reference/batches.mdx#working_day) |
| Does it clear under the same weekly price? | [`order_valid`](docs/reference/batches.mdx#order_valid) |
| How many certificates must I hold at the quarter end? | [`holding`](docs/reference/required-holding.mdx) |
| Is this weekly decision the last that can buy before that check? | [`last_week`](docs/reference/last-week-of-quarter.mdx) |
| How many must I surrender for a year, and by when? | [`surrender`](docs/reference/surrender-due.mdx) |
| How many certificates bought in a year can I still sell back? | [`repurchase`](docs/reference/repurchase-cap.mdx) |
| What becomes of a lot: surrendered, refundable or at risk, and until when? | [`split`](docs/reference/holding-split.mdx) |
| The same for several lots, with the choice of lots named | [`split_lots`](docs/reference/split-lots.mdx) |

In Python, `fixing` is scalar only. Each other function also has a snapshot call (`qc.price`, `qc.holding` and so on) that takes a
column of inputs and, with `explain=True`, cites the article
([Snapshots and batches](docs/reference/batches.mdx)).
For new rows in batches, [`qc.holding(batches, dates)`](docs/reference/batches.mdx#incoming-batches)
updates the totals automatically.

## Install

Python 3.9 or later, from PyPI. Wheels hold the compiled engine for Linux (x86_64 and ARM64,
glibc and musl), macOS (Apple silicon and Intel) and Windows (x86_64 and ARM64), so no Rust is
needed:

```sh
pip install quant_cbam        # or: uv add quant_cbam
```

On any other platform, the same command builds the engine from the source archive, given Rust
1.82 or later (https://rustup.rs). To install from a checkout instead:

```sh
git clone https://github.com/jndunlap/quantcbam && cd quantcbam
python -m pip install ./python
```

C++17, with CMake:

```cmake
add_subdirectory(path/to/quantcbam/cpp)
target_link_libraries(app PRIVATE quant_cbam::quant_cbam)
```

Without CMake: [cpp/README.md](cpp/README.md#build).

## Documentation

The documentation is online at **https://jndunlap.github.io/quantcbam/**, published from
[docs/](docs/) on every change to `main`:

- Quickstarts: [Python](docs/quickstart.mdx) and [C++](docs/quickstart-cpp.mdx)
- Concepts: [the price in force](docs/concepts/price-in-force.mdx),
  [the 50% rule](docs/concepts/fifty-percent-rule.mdx) and
  [the last week of the quarter](docs/concepts/last-week.mdx)
- [Reference](docs/reference/): every function, type and error
- [Rulebook](docs/rulebook.mdx): each rule with the article it comes from, and the open points
- [Readings of open law](docs/readings.mdx): R-1 to R-26, each with its alternative, for sign-off.
  If you advise on CBAM or run an ETS desk, please
  [confirm or question a reading](https://github.com/jndunlap/quantcbam/issues/new?template=reading.yml).
- [Validation](docs/validation.mdx): what the checks prove, and how to run them
- [Production review](docs/production.mdx) covers private reconciliation and compatibility.
- [Changelog](CHANGELOG.md): what changed in each release, including any changed reading of the law

See the [release checklist](RELEASING.md) for packages and installation tests.

## Local checks

Run `scripts/check-engine.sh` for the Rust and model checks.
`scripts/install-hooks.sh` installs local Git hooks that run the Python
and C++ checks before a push. CI runs the same checks on Linux, macOS and Windows. See
[CONTRIBUTING.md](CONTRIBUTING.md#checks-and-which-tier-when) and the
[documentation checks](docs/README.md#checks).

## What's in the repo

| Folder | What it holds |
| --- | --- |
| [python/](python/README.md) | The `quant_cbam` package, its examples and tests |
| [cpp/](cpp/README.md) | The C++ interface (`#include "quant_cbam.hpp"`), with CMake |
| [engine/](engine/README.md) | The Rust crates, the TLA+ models, and the rules quoted from the regulation |
| [docs/](docs/README.md) | The Mintlify documentation site |
| [scripts/](scripts/) | Build and check scripts. Each has `--help` |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How the code is laid out, checked and released |
| [CHANGELOG.md](CHANGELOG.md) | Changes by version, and how package versions relate to the ABI |
| [SECURITY.md](SECURITY.md) | Reporting a vulnerability, and what the library trusts |

## API stability and 1.0

Each public name is **stable** (no breaking change without a major version; before 1.0, the
minor) or **experimental** (may change in any minor release, and its docstring says so). The
single calculations, `price_in_force`, `required_holding`, `last_week_of_quarter`,
`surrender_due`, `repurchase_cap` and `holding_split`, are stable, with their types and errors.
Columns of questions, prepared books, replay, `split_lots` and the fixing are experimental. The
full list, for Python, C and C++, is in [API stability](docs/reference/stability.mdx), and
[CHANGELOG.md](CHANGELOG.md) records every change by release.

1.0 is released when:

1. **Every public name has a status**, and each experimental name is made stable or stays
   explicitly experimental.
2. **It ships like software a firm can buy:** tagged releases with a changelog, and wheels for
   Linux, macOS and Windows built and tested in CI.
3. **It handles change in the law without breaking callers:** one ABI version per release,
   numbered readings of open law that compliance can sign off, and the implementing acts each
   rule depends on tracked in the [act register](engine/reference/acts.md).
4. **No known wrong answer is open.**
5. **CI is green on `main`** for every check in [Local checks](#local-checks).

## What it does not do

- Supply market data. You pass the auctions and your imports.
- Forecast prices, value derivatives or fund a position. Use your own models for that.
- Return a stale price. A week missing from your auctions is refused by name.
- Compute the quarterly price of 2026 certificates.
- Cover electricity and hydrogen in `required_holding`.
- Give legal advice. `last_week_of_quarter` is a convention for a weekly decision, not a rule
  of the regulation.

## Licence

[Apache-2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your choice.
