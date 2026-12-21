# What the TLA+ models cover

One row per rule of `engine/reference/*.md`. **Model** is the spec and property; **Tie to
code** is what makes the Rust answer to the model, and the planted mistakes that prove the
tie bites (`break_on_purpose.py` (BoP), `break_liveness.py` (BL)). Run `python3 engine/tools/break_primitives.py fixing:` for the Rust fixing
and `python3 engine/tools/break_calendar.py` for the frozen ICE tables and calendar.
Both start with unchanged controls. A build or tool failure earns no credit. `break_specs.py` (BS) plants mistakes in the models themselves: each
must fail a property, a scenario replay, a deadlock check or a state count.
Bounds are small throughout: see `state-counts.txt` and "Why these bounds"
below. A **gap** has no formal check.

"Graph" means graph equality: `tests/model.rs` requires the Rust step functions
to reach exactly the states and transitions the model checker reaches, within the bounds
of the configuration named. warpspec writes the graphs (`CBAM_GRAPH_CHECKER=tlc` has TLC
write them instead). The five graph tests are listed as ignored by `cargo test --locked`. After `scripts/fetch-tools.sh`, run `cargo test --profile model --test model -- --ignored --nocapture` in `engine/` to include them. Every full check compares the 12 graphs at the small bounds of
`Cmp*.cfg`, one certificate bought a year, in about 15 seconds; `--deep` compares the 13
below at the bounds the properties are checked at, with the counts in
[state-counts.txt](state-counts.txt).

The small bounds miss, through the comparison alone, six of the 37 planted account
mistakes (`break_on_purpose.py --model-only`): liable at exactly the threshold, a year's
longer life, a 40% share, grace set twice, P4 refusing a second year, and the holding
using the estimate. The scenario replay catches all six, so the full check does.

| Graph | Configuration | Bounds | States |
| --- | --- | --- | --- |
| Account, 8 settings | AccountMC.cfg with X1, X2, X3 each TRUE and FALSE | 2026 to 2028, one price key, emissions 2, up to 2 bought a year | 1,151,471 (X1 TRUE) or 1,100,989 (X1 FALSE) |
| Account, rounding | AccountOdd.cfg with X4 TRUE and FALSE | an odd emission | 406,592 and 215,868 |
| Account, separate bases | AccountBases.cfg | holding base 1, assessment base 3, estimate 2 | 872,934 |
| Account, two lots a vintage | AccountKeys.cfg | price keys 1 and 2 | 2,474,047 |
| Account, ordinary expiry | AccountExpiry.cfg | 2026 to 2029, emission 1, 1 bought a year | 4,061,708 |

`break_on_purpose.py --model-only` (with `--deep`) runs each Rust mistake through these
graphs alone and reports any the graphs miss.

## Certificate account (account.md)

| Rule | Model | Tie to code |
| --- | --- | --- |
| C1 threshold, D1 liable | Account.tla, P5, P12 (stated twice) | All 13 account graphs. BoP and BS both test "liable at exactly the threshold". |
| C2, D3, X4 holding share and rounding | P12; AccountOdd under X4 both ways | graph, AccountOdd both ways; BoP "rounds down", "share is 40%"; BS "never rounds up" |
| C4 sales open 2027 | P8 | graph, scenarios; BoP "sales open in 2026" |
| C5, R7 holding check, grace (22(2a)) | P12, which also pins grace step by step from imports (set only by the import that crosses 50,000 kg, cleared when a checked quarter ends) | graph; BoP 7 holding mistakes, "no grace", "grace never cleared", "grace set again in a year already liable"; BS the same two |
| C6, R7 cancellation, P4 | P4; AccountLive A3 (every lot leaves) | graph: the 2026 class in every account graph, an ordinary lot in AccountExpiry; BoP 4 cancellation mistakes; BS "expired lots are counted but kept", "last a year longer" |
| X1 carry-over counts | 8 settings runs | graph under X1 both ways; BoP "carried-over certificates always count" |
| X2 check before surrender | as X1. R7 adds back only what D6 counts (owner's decision, December 2026): R5 keeps S15 to counted lots, so with X1 off a lot of an earlier year surrendered late cannot rescue a later check; NoOldVintageRescue in AccountMC and AccountSmoke; 2 scenarios | graph under X2 both ways; BoP "30 September check ignores the setting", "adds back lots X1 does not count"; BS "ignores X2", "adds back lots X1 does not count" |
| X3 legacy flag (ignored) | runs with X3 both ways must record equal counts (check-engine.sh enforces it) | graph under X3 both ways; BoP "legacy override allows premature sale" |
| R1 authorise, P5, P7 | P5, P7 | graph; BoP "unauthorised import not flagged" |
| R2 import and bases (S5a, S5b) | R2; AccountBases (ImportBasesSome); scenarios with unequal bases | graph, AccountBases; BoP "holding uses the estimate", "assessment follows the estimate" |
| R3 buy, 2026 class | P1, P4, P8 | graph; BoP "two classes merge", "2026 purchase after expiry" |
| R4 declare, late confirmation | P2, P6 | BoP "late declaration changes the assessed amount", "refuse a late confirmation" |
| R5 surrender | P1, P2; A2 (every liable year settles, with the shortfall exactly Due less surrendered) | graph, including two lots of a vintage (AccountKeys); BoP "surrender without a declaration", "more than is due"; BS 2 |
| R6 sell-back, D4 cap, 2026 class | P1, P3; P12 pins lateCrossing (S5e) step by step: set only by a crossing in October to December, never cleared. P3 reads the same cap as R6, so it cannot see a wrong D4; the fourth-quarter scenario and the graph can | graph, including AccountKeys; scenario "Threshold first exceeded in the fourth quarter"; BoP "no cap", "November sell-back", "fourth-quarter crossing keeps a cap", "fourth-quarter crossing never recorded", 3 more; BS "no cap", "in November", "a crossing in the fourth quarter is not recorded", "the cap ignores a crossing in the fourth quarter" |
| R7 deadline, shortfall | P6, P11; A2 | BoP "shortfall not recorded"; BL "the deadline records no shortfall" |
| Year turning | AccountLive A1 (no state stops time); deadlock checked in every plain MC run (Rest at the horizon) | BL "no fairness: time may stop" |
| Progress | AccountLive A1 to A3, AccountMinimalLive A1, A4 | BL 8 mistakes, each named by the property it breaks |
| `required_holding`, `surrender_due`, `repurchase_cap`, `holding_split` against the model itself | `AccountCases.tla` (AccountCases.cfg, AccountCases2026.cfg): the machine's own `HoldingNeed`, `Liable`, `Due` and `RepurchaseCap` at every reachable state, with the imports so far by period | euets-fixing tests/account_cases.rs replays all 122,715 distinct cases through the four functions; `account_cases.py --check` (smoke and full) fails unless the cases file is what the model gives. The separate date and pricing tests also cover inputs outside these cases. The model counts in periods, not days |
| `surrender_due`, `repurchase_cap` (euets-fixing) | through D1, D2, D4 of the account | cbam-engine tests/obligation.rs: each function against the account machine at every period through the following September, 7,776 cases |
| H1 to H3, what becomes of a lot (section 11, `holding_split`) | no model: it adds no rule, only splits by D2 and D4 | cbam-engine tests/obligation.rs: 720 lifecycles in the account machine (bought, declared, surrendered, sold back, cancelled) check the split against accepted and refused quantities, exclude later imports from the October refund and replay a final surrender or cancellation; euets-fixing unit tests; the Python tests against a model of section 11 written apart from the Rust, on 300 random lots |
| H1 to H3 across several lots (section 11, `split_lots`) | no model: it adds no rule; the choice of lots is the caller's, since the law leaves it open | cbam-engine tests/obligation.rs: 160 lifecycles of three lots in two purchase years under both choices, each lot's parts accepted by the machine and one more sell-back refused where the cap is used up; euets-fixing unit tests worked from section 11 (both orders, ties, the cap taken on 31 October, one lot equal to `holding_split`); break_primitives.py: 7 mistakes. The machine accepts any order, so only the unit tests pin the choice |
| Every threshold and date of the public functions | | euets-fixing unit tests worked by hand: each threshold below, on and above, each date the day before, on and after; answers for a year unchanged by other years' imports. `break_primitives.py` (BPr): 82 mistakes caught, including 24 for the fixing |
| K1 to K4 questions | AccountK1*, K2, K3 (NoCancelThenRebuy is an action property on the November step, ordinary lots only); AccountK1Long checked for deadlock through November 2029 (the minimal declarant may replace a lot cancelled on 1 November, reference section 8); AccountMinimalLive A1, A4 (A4: every liable year settles with surrendered = Due, under WF only) | (questions, no code) |

## Fixing (rulebook: CBAM fixing)

| Rule | Model | Tie to code |
| --- | --- | --- |
| Counterfactual weekly replay | FixingInForceCasesAsIf uses the same published-week and price intervals with no statutory opening floor. T7 catches clipping (FixingInForceClipped). | 64 calendars starting 7 January 2013. No historical price claims. |
| Payment timing, C(2026) 8367 Art. 13(1), working days and lagged weekly decisions | FixingTiming T7 and T8 check cleared dates, applicable quote identity, first replacement, the held-back placement of each order (R-26) and last feasible decision. T9 catches a fill on change day; T10 (FixingTimingDecisionDay) a last week whose order is placed on the decision day. | 128 March calendars × 17 days × lags 0–2. Calendar changes are scheduled weekly resets, including equal values. |
| Reg. 21(1), 21(1a), IR 2025/2548 | Fixing.tla P1 to P10, X1 to X6; FixingQuarterEnd2027 puts 31 March 2027 inside a weekly-rule week, so carry and published-carry outcomes are reached | 249,593 TLC markets in six runs against Rust (defaults at both 2026 quarter ends and 31 March 2027, the other options, by_start, weekly_only; euets-fixing tests/tlc_cases.rs), every Rust refusal named; 24 Rust mutations caught, including publication cutoffs, weighting, carry, half-cent ties and strip membership |
| Price in force, 21(2), OPEN 6 (ClosedWeek raise or roll_forward; reading strict or until_next) | FixingInForce.tla T1 to T6 (strict sale dates from Art. 20 opening, planted unclipped January start), U1 to U3, stated over days rather than through the definitions they test (planted: release always Monday, silent roll, applies from publication day, strict end a day early or a week late, oldest price chosen) | FixingInForceCases and FixingInForceCasesRoll: 2 × 256 holiday sets replayed (`replay_in_force`); planted Rust mistakes fail it |
| `last_week_of_quarter` (holding.rs) | FixingLastWeek.tla L1 to L4, 21 Dec 2026 to 10 Apr 2027 (planted: no 2027 cutoff, every day not every decision day, holidays ignored, one week ahead only, never on a holiday) | 1,024 holiday sets replayed (`replay_last_week`); a planted `next < end` fails it |
| Rule versions 2026 quarterly, 2027 weekly | Fixing P5 (gap and overlap planted: FixingRulesGap, FixingRulesOverlap); RuleVersions V1 | |
| Year-end pause (DR Art. 8(2)): the ISO weeks holding 25 December and 1 January | FixingCalendar `pause`, written by tools/fixing_calendar.py `in_pause` | one definition in Rust, `Day::pause`, for Market and coverage; test "the pause is the weeks of 25 December and 1 January only" (2028, where 24 December is a Sunday in W51) |

## ICE calendar and rule versions (rulebook: ICE)

| Rule | Model | Tie to code |
| --- | --- | --- |
| EUA futures last trading day (last Monday; step back a week again and again while it or the next 4 days hold a UK holiday) and option expiry 3 UK business days before | IceCalendar.tla I1 to I6, L1; IceCalendarSpecWords.cfg (ICE's one-step wording fails at Dec24); IceCalendarTableEnd.cfg (Dec35 runs past the holiday table) | Model only. I2 and I4 catch all three mutations to lookahead, repeated stepping and expiry offset. I6 checks published dates. |
| Rule versions over time: fixing rule, holiday-table source, shared CBAM factor table | RuleVersions.tla V1 to V3, L1, every day 2021 to 2050 | Five mutations caught in the frozen IceCalendarData.tla inputs. V1 rejects a gap and overlap, V2 mixed holiday sources, V3 a missing and a duplicate factor row. This checks consistency, not freshness. |

## Not covered by anything formal

- The free-allocation arithmetic (benchmark × factor × correction, rounding): the caller
  supplies net bases; only the factor table's shape is checked (RuleVersions V3).
- Prices, funding and hedging: out of scope on purpose (CONTRIBUTING.md).
- MSR intake (not modelled), ICE settlement prices (an input).
- Whether a rule reads the law right: review, with the article quoted.

## Why these bounds

Each bound is the smallest that lets every rule it is there for act, and
act more than once where a second time behaves differently.

- **Years 2026 to 2028** (the account): 2026 is the first import year and
  its emissions are covered by the special class, cancelled in November
  2027; 2027 opens sales and the holding check; 2028 settles 2027, the first
  ordinary year. An ordinary lot (2027) first expires in 2029, so ordinary
  expiry needs a fourth year: AccountExpiry.cfg (a graph, at the smallest
  emission and purchase), AccountK2, AccountK3, and AccountDeep and
  AccountLiveLong in `--deep`.
- **Emissions 2, buying up to 2**: half of 2 is a whole certificate, so the
  holding check passes and fails; two certificates can be split between
  surrender and sell-back. The odd emission (AccountOdd) is what makes
  rounding (X4) visible.
- **One mass of 60,000 kg**: above the 50,000 kg threshold in one import, so
  a year is either liable or not and the grace year is reached.
- **Two price keys** (AccountKeys): one vintage held as two lots,
  so a surrender or sell-back chooses between them and costs differ.
- **Separate bases** (AccountBases): a holding base below and an assessment
  base above the estimate, so neither can be mistaken for the estimate.

Prepared.tla checks daily totals against replay of every sequence of up to
three unit imports or forecasts across two quarters and one later reporting
day (18,279 states). PreparedLate keeps forecasts one day too long and must fail Replay. Replay checks the visible import certificates, prior-quarter
mass and actuals for annual queries after every append. It does not model
machine arithmetic, physical storage, threads or the auction calendar.
A finite holdings replay observes this same invariant at selected prefixes
of the log. Repeated boundaries observe the same state. Tests compare each
such result with a fresh calculation, including empty and unordered inputs.

Versions.tla checks the first sale date and remaining ordinary headroom
against feasible return quantities at expiry. VersionsEarly and VersionsOver
break these projections. These checks supplement the period machine, whose
D4 is a lifetime limit. Actual inventory and request eligibility are separate.

Versions.tla checks account and record isolation for all histories of up to
three versions across two accounts, keys and disclosure days, including
withdrawals and out-of-order arrivals. VersionsPooled and VersionsStale must
violate Isolation. Prepared checks event-day eligibility separately. Account
checks the action transitions. These models do not attest to the completeness
of a supplied history or to a caller's choice of account IDs.
