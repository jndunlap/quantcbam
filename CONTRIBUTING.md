# Contributing

How the code is laid out, how a change is checked, and how a release is cut. To use the
library, start at [README.md](README.md).

## What this computes

CBAM primitives: the rules of Regulation (EU) 2023/956 that no general quant
library has. The Python package `quant_cbam` (imported as `quant_cbam`) includes these rules:

| Function | Rule |
| --- | --- |
| `price_in_force` | Weekly price (optional hypothetical `as_if` replay), scheduled publication and inclusive sale dates (Art. 20, 21; `engine/reference/fixing.md`) |
| `working_day` | Commission calendar offset, zero retains the date |
| `order_valid` | Payment within the same price window (C(2026) 8367 Art. 13(1)) |
| `required_holding` | The 50% holding at a quarter end (Art. 22(2), 22(2a); account D3, R7) |
| `last_week_of_quarter` | The last weekly decision that can buy before that check (a convention) |
| `surrender_due` | What to surrender for a year, and by when (Art. 22(1); account D1, D2) |
| `repurchase_cap` | How many certificates of a purchase year may be sold back (Art. 23; account D4) |
| `holding_split` | What becomes of a lot: surrendered, refundable or at risk, with the dates (account section 11) |
| `split_lots` | The same for several lots, one obligation and one cap per purchase year; the caller names the choice of lots, which the law leaves open (account section 11) |

There are two interfaces to the same Rust library, `libeuets_c` (crate `engine/crates/euets-c`):
Python loads it with `ctypes` (read [python/README.md](python/README.md)), and C++ includes
the header-only `cpp/include/quant_cbam.hpp`, which wraps the C header
`cpp/include/quant_cbam.h` (read [cpp/README.md](cpp/README.md)). Both give the same
answers and the same errors; a change to one is a change to both. The C header is a copy of
the Rust structs: `engine/crates/euets-c/tests/header.rs` checks it. Add no other interface
without the maintainers' agreement.

**Out of scope, on purpose:** price simulation, futures, swaps, margin, cash, loans and
interest, option values, scenario sweeps. Every desk has those, usually better. The
functions return quantities and dates; the user prices them with their own curves and
models. Do not add general finance back.

`prepare(by=..., key=..., events=...)` and `qc::prepare_accounts` group dated records.
`Versions.tla` covers replacement and withdrawal isolation. Statements replay the
certificate account using the default settings in `cbam-engine`.

The calendar and import calculations also run on immutable snapshots built with `qc.prepare`
and `qc::prepare`. Test changes against replay and run the Prepared TLA+
checks in `scripts/check-engine.sh --smoke`. Date32 columns use signed days
since 1970-01-01. Standard query dates remain YYYYMMDD.

## The crates

| Crate | What it holds |
| --- | --- |
| `euets-fixing` | The rules the functions compute: the fixing, the holding, the obligation, the split |
| `euets-c` | The C boundary Python and C++ load; checks every pointer, contains every panic |
| `euets-rules` | Product-level CBAM cost data (default values, the CBAM factor) and the JSON reader |
| `cbam-engine` | The certificate account as a rule machine (`account.rs`): the reference the functions are checked against, state for state with its TLA+ model |

## Units

Money is `Decimal` EUR in Python. C fields ending in `_micros` use millionths of a euro and `_cents` use whole cents. Certificates are whole
tonnes CO2e. Mass is kg. Dates are `YYYY-MM-DD` in Python and `YYYYMMDD` at the boundary.
Every function takes the date it answers for and never reads the clock.

## Checks, and which tier when

| Tier | Command | Use it |
| --- | --- | --- |
| Smoke | `scripts/check-engine.sh --smoke` | While editing the model or the machine. Seconds. Needs Java, and npm unless `--tlc` is given |
| Fast | `scripts/check-engine.sh --fast` | After any Rust change, before reporting. No model checker |
| Full | `scripts/check-engine.sh` | Before handing over a change to a reference, the model, the machine or the tests. Cached: about 25 seconds after a Rust change, about 3 minutes after a change to a fixing model |

For the Python package, `scripts/check-python.sh` runs ruff, mypy --strict, the
tests under branch coverage (floor 90%) and the tests again under Python 3.9.
`--quick` runs only ruff and mypy. Its tools live in a venv
outside the repository: `uv venv /tmp/euets-tools && uv pip install --python
/tmp/euets-tools ruff mypy 'coverage>=7.10' hypothesis numpy pandas polars pyarrow`, then `EUETS_TOOLS=/tmp/euets-tools`.
For the C++ interface, `scripts/check-cpp.sh` builds the tests in C++17 and C++20 with
warnings as errors, under AddressSanitizer, UndefinedBehaviorSanitizer and ThreadSanitizer,
static and shared, and the C header as C89, C99 and C11. `--quick` runs only the C++17 tests;
`--bench` prints how long each call takes.
`scripts/install-hooks.sh` runs the quick checks before each commit and the
full Python and C++ gates before each push. Run the Rust, model and
[docs checks](docs/README.md#checks) separately. GitHub Actions runs the Rust, Python, C++
and docs checks on every push and pull request on Linux, macOS and Windows
(`.github/workflows/ci.yml`).
A change to `docs/` on `main` republishes the site at https://jndunlap.github.io/quantcbam/
(`.github/workflows/docs.yml`, a static export by the Mintlify CLI).

Also keep `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`
clean. Every library crate denies unchecked arithmetic, `unwrap`, `expect` and
lossy `as` casts outside tests; where one is needed, put
`#[cfg_attr(not(test), expect(clippy::...))]` on the smallest item that needs
it, with a one-line comment that proves it cannot fail. After a change to
`unsafe` code in `euets-c`, run its boundary tests under Miri
(nightly): `cargo +nightly miri test -p euets-c --test abi --test unwinding` (every boundary test: null and misaligned
arrays, a contained panic, per-thread errors). Change a rule in this order: reference, then
model, then Rust, then Python and C++ (see [Changing a rule](#changing-a-rule)).
Add no dependency to the Rust, and no TypeScript, JavaScript or HTML anywhere.

## Changing a rule

Each layer is built on the one before and checked against it; do not start a layer until the
one before passes its check.

1. **Reference** (`engine/reference/<machine>.md`): state the rule with the article quoted from
   EUR-Lex. Where the law is open, record the reading and give it the next R- number in
   [docs/readings.mdx](docs/readings.mdx).
2. **Model** (`engine/tla/`): add the state, action and definition, and a property the change
   could break, stated from the words rather than from the definition. Add a planted mistake
   (a configuration that must violate a named property, or an entry in
   `engine/tools/break_specs.py`) and check it is caught by name. Update
   `engine/tla/COVERAGE.md`.
3. **Rust**: mirror the model, replay its dump, and add a planted mistake to
   `engine/tools/break_primitives.py` or `break_on_purpose.py`.
4. **Python and C++**: bindings, docstrings quoting the article, and a test written from the
   reference rather than from the Rust. A new public function needs the maintainers' agreement.

A test written to pin old behaviour is changed with the rule, and says why.

## Do not assume

- **Check the scope.** The corrections cover the two-year expiry, the separate 2026 class,
  return eligibility and deadlines, holding basis, crossing-quarter grace and authority
  assessments. See [the evidence](engine/reference/account.md#6-rules). The engine's
  readings where the law is open are in section 10 of `engine/reference/account.md`.
- **Free allocation.** An import's certificates are net of free allocation: use [the product benchmark
  convention](engine/reference/account.md#free-allocation-before-r2-and-r4). Never multiply
  gross emissions by the CBAM factor.
- **Prices.** `price_in_force` computes from the auctions you give it. Nothing here forecasts
  or generates prices.
- **No look-ahead.** A strategy you write may use prices up to the current week
  and nothing later. A backtest that reads the future is wrong.
- **Report how many variants you tried.** "Best of N" with N stated. Keep
  held-out windows you did not tune on.

## Regulatory review

The release maintainer checks the [act register](engine/reference/acts.md)
monthly and before each release. Reopen it immediately on a new proposal,
adoption, OJ publication, amendment, correction or application date. Check
the Commission inventory, EUR-Lex and pending legislative files. Record
the review date, source, status and next action, even if nothing changed.

Follow each source name through both references, including derived rules,
OPEN points, calendars and caller inputs. Have a second reviewer check
the reading. Add the result for every affected rule to CHANGELOG.md under
Unreleased, including unchanged outcomes. If an answer changes, update the
reference first, then the model, Rust, Python and C++, replay the relevant
controls and cut a release with effective dates and before/after results.
Never apply a proposal solely because it appears in the register.

## Where the truth lives

| Question | Look in |
| --- | --- |
| What does a rule say? | `engine/reference/account.md`, `engine/reference/fixing.md` |
| What orderings were explored, and what was asked of the model? | `engine/tla/`, `engine/tla/COVERAGE.md`, `engine/tla/state-counts.txt` |
| What does the code do? | `engine/crates/euets-fixing/src/` (`holding.rs`, `market.rs`), `engine/crates/cbam-engine/src/account.rs` |
| What does the Python call? | `python/quant_cbam/__init__.py`, `engine/crates/euets-c/src/` |
| What does the C++ call? | `cpp/include/quant_cbam.hpp`, `cpp/include/quant_cbam.h`, `engine/crates/euets-c/src/` |
| What changed, and in which release? | `CHANGELOG.md` |

## Changelog and releases

The Python package, the C library and the C++ interface are released together, under one
version (`python/pyproject.toml` and `engine/Cargo.toml`), and recorded in
[CHANGELOG.md](CHANGELOG.md).

- **Every PR adds a line under `## [Unreleased]`**, in its section: Added, Changed,
  Deprecated, Removed, Fixed, or Readings of the law. A PR that changes a reading in
  `engine/reference/account.md` section 10 always lists it there, even when no function
  changes.
- **The ABI moves at a release, not per PR.** List a new C function under Unreleased; leave
  the version number alone. A test checks that the library's ABI is the latest release's.
  The version is `ETS_ABI_VERSION` in `engine/crates/euets-c/src/lib.rs`, copied in
  `cpp/include/quant_cbam.h` and `python/quant_cbam/_native.py`; tests keep the three equal,
  and no README or docs page states it. A library missing a function the package calls is
  refused when it loads, by name. A change that breaks callers (a removal, or a changed
  struct or signature) is released on its own with the major raised, since a library with
  the old layout and the same version would be misread.
- **To cut a release:** move the Unreleased lines under `## [X.Y.Z] - YYYY-MM-DD` with an
  `ABI: M.m` line, set the version in `python/pyproject.toml` and `engine/Cargo.toml` (and the
  ABI, if it moved), add the link references at the bottom, and merge. Then tag the merge
  commit and publish its notes from the changelog:

  ```sh
  git tag -a vX.Y.Z -m "quant_cbam X.Y.Z" <merge-commit> && git push origin vX.Y.Z
  gh release create vX.Y.Z --title "quant_cbam X.Y.Z" --notes "$(python3 scripts/release-notes.py X.Y.Z)"
  ```

  Publishing the GitHub release runs `.github/workflows/release.yml`: it builds the wheels for
  Linux, macOS and Windows (the targets in `python/pyproject.toml`) and the source archive,
  tests each in a clean environment, and uploads them to PyPI.
