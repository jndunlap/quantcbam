# Changelog

All notable changes to `quant_cbam`: the Python package, the C library (`euets-c`) and the C++
interface, which are released together under one version. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

Each release gives its C ABI version and lists:

- **Added**, **Changed**, **Deprecated**, **Removed** and **Fixed**: functions, types and behaviour;
- **Readings of the law**: any change to how the engine reads an open point of the regulation,
  as recorded in [account.md section 10](engine/reference/account.md#10-assumptions-and-limits).
  A changed reading can change an answer without any change to the API, so it is always listed.

Every pull request adds its line under **Unreleased**. See
[CONTRIBUTING.md](CONTRIBUTING.md#changelog-and-releases) for how a release is cut and tagged.

## [Unreleased]

### Added

- The local portfolio reconciliation accepts `--register` to detect missing
  imports and compare dates, masses and certificate counts with an independent snapshot.
- CI checks synthetic benchmark inputs and answers against the recorded run.
  Timings are informational.

### Changed

- The six recommended Python calls (`price`, `holding`, `last_week`, `surrender`,
  `repurchase`, `split`) and `Refused` now carry the stable compatibility guarantee.
  Signatures, results and deprecated aliases are unchanged.

### Fixed

- Correct the count of planted errors in the public functions and the description of
  2026 quarterly fixings.
- Compare decompressed fixing cases byte for byte so gzip metadata differences
  between Python versions cannot fail the model check.

## [0.1.3] - 2026-12-21

ABI: 4.13

### Added

- **Packaging**: wheels for musl Linux (Alpine; x86_64 and ARM64) and Windows on ARM64. With
  0.1.2's, PyPI holds eight wheels and the source archive.
- **Reviews of the readings**: an issue form to confirm or question a reading, and a record of
  reviews on the readings page. None has been made yet.
- Issue forms for a wrong answer and a feature, and `CITATION.cff`.
- The README shows an explained answer: the article, its EUR-Lex link and the readings it rests on.

No function, reading or result changed.

## [0.1.2] - 2026-12-21

ABI: 4.13

### Added

- **Packaging**: a wheel for Linux on ARM64 (manylinux aarch64), and a source archive on PyPI.
  On a platform without a wheel, `pip install quant_cbam` builds the engine from it with Rust
  1.82 or later. Each release installs the archive from scratch and tries it before publishing.
  No function, reading or result changed.

## [0.1.1] - 2026-12-20

ABI: 4.13

### Changed

- Documentation only: the READMEs give `uv add quant_cbam` beside `pip install quant_cbam`,
  and the fixing reference uses the current function name, `qc.price`. No function, reading or
  result changed.

## [0.1.0] - 2026-12-20

ABI: 4.13

The first public release.

### Added

- **Price in force** (Implementing Regulation (EU) 2025/2548, Regulation (EU) 2023/956 Arts. 20
  and 21): `price_in_force` and `CertificatePrice`, with the source week, the scheduled
  publication date, the sale window and the next change; `price` and `price_array` for columns
  of dates; `as_if=True` to replay the weekly rule on historical auction dates; `typed=True` for
  `CertificatePrice` results.
- **Quarterly holding** (Art. 22(2)): `required_holding`, `holding` and `holding_array`, with
  `known_on` for late reports and `forecast` for planned imports.
- **Weekly decisions**: `last_week_of_quarter`, `last_week` and `last_week_array` (a convention,
  not a rule of the regulation), `working_day`, and `order_valid` (C(2026) 8367 Art. 13(1)).
- **Annual obligation**: `surrender_due`, `surrender` and `surrender_array` (Art. 22(1));
  `repurchase_cap`, `repurchase` and `repurchase_array` (Art. 23(2)).
- **What becomes of a lot** (Art. 24(1)): `holding_split`, `split`, `split_array` and
  `split_lots`, with `HoldingSplit`.
- **The weekly fixing**: `fixing`, `Fixing` and `Published`.
- **Prepared books**: `prepare` and `Prepared`, for many questions on the same imports, auctions
  and calendar, and dated account replay with corrections.
- **Batches**: a column of dates gives one answer per row; a refused row gets a `Refused` in its
  place unless `strict=True`. `explain=True` gives each answer's rule, link and calculation.
- **Errors**: `QuantCbamError`, `InputError`, `InvalidInput`, `MissingAuction`, `MissingFixing`
  (with `reason`) and `EngineError`. A refusal from a rule cites the article in `rule` and
  `rule_url`.
- **Inputs and outputs**: `Auction`, `Import`, `Obligation`, `schema` and `serialize`.
- **C library**: `ets_price_in_force`, `ets_price_windows`, `ets_price_timing`,
  `ets_required_holding`, `ets_last_week_of_quarter`, `ets_surrender_due`, `ets_repurchase_cap`,
  `ets_holding_split`, `ets_split_lots`, `ets_fixing`, `ets_fixing_known`, `ets_batch`,
  `ets_batch_rows`, `ets_prepare`, `ets_prepared_query`, `ets_prepared_query_rows`,
  `ets_prepared_holding`, `ets_prepared_free`, `ets_holding_columns`, `ets_holding_updates`,
  `ets_history`, `ets_disclosures`, `ets_statement`, `ets_abi_version`, `ets_engine_version`,
  `ets_last_error` and `ets_last_error_json`.
- **C++**: `quant_cbam.hpp`, the same calculations under `qc::`, with typed exceptions and
  `qc::Row<T>` for batch rows.
- **Readings of open law**, numbered R-1 to R-26 for compliance sign-off
  ([docs/readings.mdx](docs/readings.mdx)): each with the reading, the article, the alternative
  and what would change under it. Explanations, refusals' error `detail`, and
  `CertificatePrice`, `SurrenderDue`, `HoldingSplit` (and `qc::OrderValidity` in C++) name the
  readings they depend on in `readings`.
- **API stability**: every public name in Python, C and C++ is marked stable or experimental
  ([API stability](docs/reference/stability.mdx)). A test fails if a stable name disappears or a
  stable C struct changes layout.
- **Act register** ([engine/reference/acts.md](engine/reference/acts.md)): the CBAM acts each
  rule depends on, with amendments and pending reviews.
- **Java and .NET** ([Java and .NET](docs/reference/java-dotnet.mdx)): how to call the C library
  from Java (Foreign Function and Memory API) and C# (P/Invoke). A test checks the page's
  layouts and signatures against the header.
- **Prepared handles are checked**: the C library rejects unknown and released handles with
  `ETS_E_INVALID_INPUT`, including repeated frees.
- **Earlier sell-backs in lot splits**: `split` and `holding_split` accept `repurchased`; C
  callers use `ets_holding_split_with_repurchases` or set `repurchased` on a kind 6 query.
- **Arrays and known rows**: `as_array=True` on `price`, `holding`, `last_week`, `surrender`,
  `repurchase` and `split`; `holding(..., supplied=True)` for a single date with every supplied
  import already known.
- **Time zones are refused**: a `datetime` with a timezone, as a value or in a pandas, Polars
  or Arrow column, is `InvalidInput`, since its day depends on the zone. Convert to the local
  date in Brussels first.
- **Published 2026 prices**: a test checks the Commission's published 2026 prices (Q1 75.36,
  Q2 75.28, Q3 82.32) from each quarter's auction totals.
- **Packaging**: wheels for Linux (x86_64), macOS (arm64 and x86_64) and Windows (x86_64), built
  and tested in CI
  and published to PyPI; source archives include the Rust workspace. A
  [release checklist](RELEASING.md) and [security policy](SECURITY.md), with
  `QUANT_CBAM_LIBRARY` documented as a trust boundary.

### Deprecated

- The six older Python scalar names and their top-level NumPy counterparts still work and emit
  `DeprecationWarning`. See the [migration table](python/README.md#the-functions).

### Readings of the law

The readings in force at this release are R-1 to R-26 in
[docs/readings.mdx](docs/readings.mdx), recorded in `engine/reference/fixing.md` (OPEN points
and payment timing) and `engine/reference/account.md` (sections 4 and 10). Among them:

- Holding and assessment bases are whole certificates, net of the annual adjustment for free
  allocation, which is subtracted before halving the annual base and rounding up (R-12, R-20).
- Import certificates use default values without the mark-up (R-21).
- Ordinary repurchases for liable years use the rounded holding requirement as a proxy for
  obligatory purchases; a year first over the threshold in October to December has a cap of
  zero (R-13).
- Exactly 50 tonnes remains exempt (R-24).
- The registry's choice of lots for surrender or sell-back is the caller's (R-15).
- With a payment lag, a weekly decision's order is placed on its first day valid under
  C(2026) 8367 Art. 13(1) (R-26).

[Unreleased]: https://github.com/jndunlap/quantcbam/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/jndunlap/quantcbam/releases/tag/v0.1.3
[0.1.2]: https://github.com/jndunlap/quantcbam/releases/tag/v0.1.2
[0.1.1]: https://github.com/jndunlap/quantcbam/releases/tag/v0.1.1
[0.1.0]: https://github.com/jndunlap/quantcbam/releases/tag/v0.1.0
