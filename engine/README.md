# The engine

The Rust behind quantcbam's Python and C++ interfaces: the CBAM rules, the certificate account
they are checked against, and the TLA+ models of both. For work on the engine; users start at
the [root README](../README.md), contributors at [CONTRIBUTING.md](../CONTRIBUTING.md).

## The parts

| Part | Reference | TLA+ model | Rust, under `crates/` |
| --- | --- | --- | --- |
| The certificate price in force | [fixing.md](reference/fixing.md) | `tla/Fixing*.tla`, `tla/IceCalendar*.tla`, `tla/RuleVersions.tla` | `euets-fixing/src/market.rs`, `calendar.rs` |
| The holding and annual obligation | [account.md](reference/account.md) D1 to D4, R7 | Through the account | `euets-fixing/src/holding.rs` |
| The split of a lot | [account.md](reference/account.md) section 11 | None. Rust and Python tests check it | `euets-fixing/src/holding.rs` |
| The certificate account, rules R1 to R7 | [account.md](reference/account.md) | `tla/Account.tla` | `cbam-engine/src/account.rs` |
| The C boundary that Python and C++ load | | | `euets-c/src/` |
| Product-level cost data (default values, the CBAM factor) | | | `euets-rules/src/` |

The account is a state and a `step` that returns the next state or a named rejection; `check`
and `check_step` name the first property violated. The public functions are checked against
it (`cbam-engine/tests/obligation.rs`). The crates have no external dependencies, and all but
`euets-c` forbid `unsafe`. Amounts are integers (cents, kg, whole certificates), and overflow
is refused even in a release build.

```mermaid
stateDiagram-v2
    direction LR
    state "Sold back" as SoldBack
    [*] --> Held: R3 Buy
    Held --> Surrendered: R5 Surrender
    Held --> SoldBack: R6 Repurchase, within the cap
    Held --> Cancelled: R7 Advance out of Q4a
    Surrendered --> [*]
    SoldBack --> [*]
    Cancelled --> [*]
```

A certificate is in exactly one of these places (P1). From 2027 the first quarterly check is
at the end of the quarter after the 50,000 kg threshold is crossed, for 50% of the holding
basis. Surrender is due on 30 September; eligible excess can be sold back by 31 October. On
1 November, ordinary certificates bought two years earlier are cancelled. The 2026 class can be
sold back only in 2027 and is cancelled on 1 November 2027. The rest is in
[account.md](reference/account.md).

## How it is checked

| Check | What it catches |
| --- | --- |
| 15 scenarios (274 steps), replayed by the model and by the Rust | A rule read differently from the hand-stated result |
| The same reachable states and steps as the model: 12 graphs at small bounds, 13 with `--deep`. Steps are compared by rule and by the rule's arguments | A state or rule one side has and the other lacks |
| Properties after every step of 2,000 random runs of 600 steps | A property that fails only at large numbers |
| 7,776 obligation checks and 720 lot histories against the account | A function that disagrees with the checked machine |
| `tools/account_cases.py`: every reachable state of `tla/AccountCases.tla`, with the machine's own answers, replayed against the public functions (`euets-fixing/tests/account_cases.rs`) | A function that disagrees with the model it implements |
| `tools/break_on_purpose.py`: 37 mistakes in the account, each alone in a copy | Tests too weak to notice a wrong rule |
| `tools/break_primitives.py`: 84 mistakes in the public functions' rules | Full line coverage that still misses a wrong threshold or date |
| `tools/break_specs.py`: 21 mistakes in the model; `tools/break_liveness.py`: 8 in its progress | Properties too weak to notice a wrong model |
| State counts of every clean model checker run, against `tla/state-counts.txt` | A model that has shrunk by accident |
| `scripts/check-fixing.sh`: the fixing against TLC and `tools/break_calendar.py`: 8 calendar mistakes | A price rule read differently or a calendar boundary missed |

The bounds and what the models leave out: [tla/COVERAGE.md](tla/COVERAGE.md).

## Running the checks

From the repository root, with Rust 1.82+ and Python 3. The model checkers, TLC and warpspec,
need Java 11 to 21 (and npm for warpspec); `scripts/fetch-tools.sh` downloads them. `--tlc` uses TLC alone and
skips the runs only warpspec can do.

| `scripts/check-engine.sh` | `--smoke` | `--fast` | No flag (full) |
| --- | --- | --- | --- |
| Rust tests, without the model comparison | Yes | Yes | Yes |
| The account in the model checker at tiny bounds | Yes | No | Yes |
| Generated scenario files are up to date | No | Yes | Yes |
| Properties, scenarios, progress and questions in the model checker | No | No | Yes |
| Rust compared with the model's states | No | No | Yes |
| Planted mistakes, in the Rust, the model and its progress | No | No | Yes |
| The fixing, the ICE calendar and the rule versions against TLC | No | No | Yes |

`--deep` adds larger bounds. Unchanged runs reuse cached passes. After a deliberate model
change, `--record-states` rewrites the state counts in `tla/` (fixing and calendar counts:
`scripts/check-fixing.sh --write`). `scripts/watch.sh` re-checks on save. Every script has
`--help`.

## Model questions

[account.md](reference/account.md) section 8 lists the questions put to the model checker, and
the answers at small bounds. K1 found no loss at the tested bounds. K2 and K3 found loss and a
need to buy again.

`tools/account.py` is scaffolding for writing the scenario file. Neither the model nor the Rust
is written from it.
