# The CBAM certificate price: the rule

This page states the legal rule for the price of a CBAM certificate, quotes
the operative words with their article, lists what the text leaves OPEN, and
reports the check against the prices the Commission published for 2026. The
rule is implemented in the `euets-fixing` crate; `price_in_force` (Python)
applies its weekly rule to the auctions you pass.

Read on 17 December 2026. Not legal advice.

```python
import quant_cbam as qc
qc.price_in_force(auctions, "2027-01-12")   # last week's auction average, Decimal EUR
```

## Sources

The [act register](acts.md) tracks status and amendments. Base means
Regulation 2023/956 as amended. Price means Implementing Regulation
2025/2548. The OPEN points inherit the sources of the corresponding rules.

| Text | Where read |
| --- | --- |
| Regulation (EU) 2023/956, Articles 20 and 21, consolidated version of 20 October 2025 (base act plus Regulation (EU) 2025/2083) | `http://publications.europa.eu/resource/celex/02023R0956-20251020` |
| Commission Implementing Regulation (EU) 2025/2548 of 10 December 2025 "as regards the calculation and publication of the price of CBAM certificates", OJ L, 22.12.2025. Read in full | `http://publications.europa.eu/resource/celex/32025R2548` |
| Commission Delegated Regulation (EU) 2023/2830 of 17 October 2023 (auctioning), Articles 3, 7 to 13, amended by 2026/787 | [16 June 2026 text](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:02023R2830-20260616) |
| Commission page "Price of CBAM certificates" (the published prices) | `https://taxation-customs.ec.europa.eu/carbon-border-adjustment-mechanism/price-cbam-certificates_en` |
| EEX, "Emission Spot Primary Market Auction Report 2026" (auction results) | `https://public.eex-group.com/eex/eua-auction-report/emission-spot-primary-market-auction-report-2026-data.xlsx`, linked from `https://www.eex.com/en/market-data/market-data-hub/environmentals/eex-eua-primary-auction-spot-download` |

Rechecked on 18 December 2026 against EUR-Lex,
[Article 21 as amended by Regulation 2025/2083](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)
and [Implementing Regulation 2025/2548](https://eur-lex.europa.eu/eli/reg_impl/2025/2548/oj/eng).
The consolidated text of 20 October 2025 is a documentation tool.

## The rule, point by point

"Reg." is Regulation (EU) 2023/956. "IR" is Implementing Regulation (EU)
2025/2548. "DR" is Delegated Regulation (EU) 2023/2830.

### Period

[Sources](acts.md#published-acts) include Base and Price.

- From 2027, a calendar week. Reg. Art. 21(1): "the average of the closing
  prices of EU ETS allowances on the auction platform, in accordance with the
  procedures laid down in Delegated Regulation (EU) 2023/2830, for each
  calendar week." IR Art. 5(1): "From 1 January 2027, the Commission shall
  calculate the price of CBAM certificates every calendar week".
- For 2026, a calendar quarter. Reg. Art. 21(1a): "the quarterly average of
  the closing prices ... of the quarter of importation of the goods in which
  those emissions are embedded." IR Art. 1(1): "For each quarter in 2026".
  IR Art. 1(6): the quarterly price applies to certificates "that correspond
  to the embedded emissions declared ... in respect of the year 2026 for the
  quarter of importation".
- IR recital 6: "the calculation of weekly and quarterly averages should be
  based respectively on calendar weeks and calendar quarters and rounded to
  two decimals only."

Implemented as two effective-dated rule versions inside one index:
`cbam-quarterly-2026` (1 January to 31 December 2026) and `cbam-weekly-2027`
(from 1 January 2027). `CBAM` selects by the period's last day and clips the first
weekly calculation to days on or after 1 January 2027 (OPEN 3).

### Which price

[Sources](acts.md#published-acts) include Base, Price and Auctions.

IR Art. 1(1) and 5(1): "the auction clearing prices of allowances as
determined in accordance with Article 7 of Delegated Regulation (EU)
2023/2830." IR recital 4: "the auction clearing price which corresponds to
the price that successful bidders pay for each EU ETS allowance upon closure
of the bidding window". This is the primary-auction price, not a futures or
secondary-market price.

### Which auctions

[Sources](acts.md#published-acts) include Base, Price and Auctions.

IR Art. 1(3) (2026) and 5(2) (from 2027), same words: "The auction clearing
prices of all allowances auctioned pursuant to Articles 10 and 11 of
Delegated Regulation (EU) 2023/2830 on the common auction platform as defined
in Article 3, point (18), of that Regulation and on the opt-out auction
platforms, as defined in Article 3, point (19), of that Regulation since the
last calculation shall be taken into account. However, auctions which have
been cancelled shall not be taken into account".

IR recital 2: "the calculation of the average price should be based on all
auctions under the EU ETS. This covers the allowances auctioned on the common
auction platform by all auctioneers, thus including the Union funds and third
countries as well as those auctioned by Member States using an opt-out
platform while excluding the cancelled auctions and the auctions of
allowances in respect of buildings, road transport and additional sectors."

| Question | Answer from the text |
| --- | --- |
| Aviation allowances | Count. DR Art. 11 is "Annual volumes of auctioned allowances in respect of aviation", and IR Art. 1(3) names Articles 10 and 11. Since 2025 they are not separate auctions: DR Art. 8(1), "From 1 January 2025, the allowances referred to in Articles 10 and 11 shall be auctioned in the same bidding windows." |
| Germany's auctions | Count: an "opt-out auction platform" (DR Art. 3(19)), named in IR Art. 1(3). |
| Poland's and Northern Ireland's separate auctions | Count. They are held on the common platform (EEX lists them as "CAP3 PL" and "CAP3 NIR"), so they are "auctioned on the common auction platform" whichever way their status is read. |
| Innovation Fund, Modernisation Fund, RRF, Social Climate Fund volumes | Count. Recital 2: "by all auctioneers, thus including the Union funds". DR recital: those volumes "should be auctioned at the same auctions as the volumes auctioned by the Member States", so they are part of the common-platform auction volume already. |
| Iceland, Liechtenstein, Norway | Count: "third countries" in recital 2; part of the common-platform auctions. |
| ETS2 (buildings, road transport, additional sectors) | Do not count. They are DR Art. 13 auctions, not Articles 10 or 11, and recital 2 excludes them. They start in 2027 in separate bidding windows (DR Art. 8(1)). |
| Cancelled auctions | Do not count (IR Art. 1(3), 5(2)). Their volume returns in later auctions (DR Art. 7(9): "distributed evenly over the next four auctions scheduled on the same auction platform") and counts there. |

Implemented: every row of the `auctions` table counts unless its `status` is
`cancelled`. The desk must pass all platforms and no ETS2 auctions; the
library cannot tell an ETS2 row from an ETS1 row (see OPEN 8).

### Weighting

[Sources](acts.md#published-acts) include Base, Price and Auctions.

IR Art. 1(4): "For each auction, the auction clearing price shall be weighted
by the volume of the auctioned allowances." Art. 5(3) says the same for the
weekly price. Recital 3: "a weight proportional to the volume of all
allowances auctioned in that auction."

Implemented: sum of (clearing price x auction volume) over sum of auction
volume, in `Decimal` at 50 significant digits.

### Rounding

[Sources](acts.md#published-acts) include Base and Price.

IR Art. 1(5) and 5(4): "shall be calculated in euro and rounded up or down to
the nearest cent." Recital 6: "rounded to two decimals only."

Implemented: one rounding, of the final average, to two decimals. No
per-auction or per-week rounding. Clearing prices enter as published (whole
cents). The tie rule is OPEN 1.

### Publication and the days a price applies

[Sources](acts.md#published-acts) include Base and Price, with [Platform](acts.md#platform) for payment timing.

- 2026. IR Art. 1(2): "The Commission shall calculate the price of a quarter
  during the first calendar week of the following quarter." IR Art. 4(1):
  published "on the first working day, designated as such by the Commission
  pursuant to Article 2 of Regulation (EEC, Euratom) No 1182/71, of the
  calendar week following the week of calculation".
- From 2027. IR Art. 8(1): published "on the first working day ... of the
  calendar week which follows the relevant auctions." Reg. Art. 21(2): "That
  price shall apply from the first working day following that of its
  publication to the first working day of the following calendar week."

Reg. Art. 20(1) starts sales "From 1 February 2027". Under Art. 20(4)
certificates sell "at the price calculated in accordance with Article 21".

For each weekly quote, report the scheduled `published_on` of its **own**
week, even when an older auction week supplies its value. Intersect the
inclusive Art. 21(2) interval above (OPEN 6, strict) with dates from
1 February 2027. Report its first and last dates as `on_sale_from` and
`on_sale_until`. Both are absent for a price that expires before sales
open. January quotes remain available for analysis. With no holidays,
2027-W03 is published on 25 January and payable only on 1 February.
2027-W04 is published on 1 February and payable 2–8 February. Include
holidays through the following week when computing the last day.

`earliest_publication(period)` is a Monday lower bound. A supplied price
without `published_on` is visible from that Monday. Supply the real release
date for as-of work. For example, the first Monday was 6 April 2026 but the
Commission published on 7 April after Easter Monday.

Pass the Commission holidays explicitly: `holidays=` to `price_in_force`
(Python), or in Rust a `WorkingDays` built from them, whose
`publication_day`, `in_force_week` and `price_in_force` give the scheduled
date, the applicable weekly label and the price on sale. These use a Monday
to Friday working week and assume scheduled publication. The calendar cannot
attest to an actual release, a delay or permission to trade.

### Historical weekly replay (explicit as-if mode)

[Sources](acts.md#published-acts) include Base and Price, with [Platform](acts.md#platform) for payment timing.

This is a counterfactual use of the weekly rule quoted above, never a
historical statutory price. Live mode retains the 2026 quarterly regime,
the split first week and the sales opening. With `as_if=True`:

- Apply the weekly formula to whole Monday–Sunday periods on the original
  dates. Only a completed week can supply a quote. Start with the first
  supplied auction week. As in live pricing, supply every auction of that
  week, even when its first sale is midweek. There is no earlier seed.
- Use the same holiday calendar, publication lag, strict gaps, inclusive
  payment window and next change, without the 2027 cutoffs. A payment must
  stay in one such window. The calendar alone does not attest to a sale.
- Default quiet weeks follow 25 December and 1 January of the actual years.
  Explicit quiet weeks replace those defaults. Refuse unexplained gaps.
  Carry only a successful earlier week's value. Ignore statutory releases.
- Label the typed quote and every price explanation `mode="as_if"`.
  Value-only calls keep their usual units. The opt-in changes no holding,
  surrender, repurchase or observed fixing rule.

### Clearing, order validity and the next change

[Sources](acts.md#published-acts) include Base and Price, with [Platform](acts.md#platform) for payment timing.

[Commission Delegated Regulation C(2026) 8367, Article 13(1)](https://data.consilium.europa.eu/doc/document/ST-16474-2026-INIT/en/pdf#page=20)
in the adopted text requires payment "before the applicable price of CBAM certificate changes"
and states that "the purchase request shall be cancelled" for a late payment.
Article 1(4) uses receipt of the full amount in cleared funds. This is a
calendar test. It cannot confirm bank settlement.

- `next_change` is the first effective day of the next applicable Art. 21
  weekly quote. Skip closed publication weeks and quotes with no effective
  day before expiry (OPEN 6). A gap may separate the two intervals. For
  example, a Monday publication followed by a Tuesday holiday starts on
  Wednesday, even though the old price ended on Monday.
- `order_valid(placed_on, fill_on)` requires both days in one inclusive
  sale interval. Reversed dates are invalid input. A day before sales open
  or without a price fails the timing test. Our reading uses a new weekly
  pricing period as the cutoff even for equal or carried prices (R-18). The
  calendar predicts that scheduled boundary without future auction data.
  It cannot predict a change in the numerical price or the source auction.
- `working_day(day, n)` advances by n Commission working days, excluding
  the starting date. Zero leaves the date unchanged. Use whole nonnegative
  offsets and supply holidays covering the whole calculation.
- `last_week(..., fill_lag=n)` is a decision convention (R-19). Each weekly
  decision places its order on the first day it is valid under C(2026) 8367
  Art. 13(1) (R-26): the decision day itself, or the first later working day
  whose fill, n working days on, falls in the same sale window
  (`order_valid`). A decision can still buy when that fill is on or before
  the end of its quarter. It is the last week when it can still buy and no
  later decision seven, fourteen or more days ahead on that weekday,
  excluding supplied holidays, can. Count the lag in working days. Zero
  retains the same-day convention: the order is placed and paid on the
  decision day, without the Art. 13(1) test. As before, callers skip closed
  decision days.

  Placing the order on the decision day instead names a week too
  late: with no holidays, a Monday 29 March 2027 decision paid two working
  days later crosses Tuesday's new quote, so the order waits for Tuesday 30th
  and clears Thursday 1 April, after the 31 March check. The last decision
  that can still buy is Monday 22nd, held to Tuesday 23rd.

### A period with no auctions

[Sources](acts.md#published-acts) include Base, Price and Auctions.

Reg. Art. 21(1), second subparagraph: "For those calendar weeks in which no
auctions are scheduled on the auction platform, the price of CBAM
certificates shall be the average of the closing prices of EU ETS allowances
of the last week in which auctions on the auction platform took place."

This always happens at year end. DR Art. 8(2): "No auctions shall be held in
the two weeks over Christmas and New Year of each year." In 2026 the weeks
without auctions were 2026-W01, W52 and W53.

A weekly carry reports `carried_from` and its auction rows. A basis
from before the weekly rule is labelled `reconstructed` (OPEN 3).
A 2026 quarter without auctions or a publication raises `MissingFixing`.

The interface (`price_in_force` in Python) does not take a week
absent from the caller's auctions for a week without auctions: a gap in the
data would otherwise carry a stale price. Every week the price on the
purchase date can come from must have an auction row, held, scheduled or
cancelled, or be named a week without auctions: the two weeks before the
purchase date's week, and back from there to the nearest week with a priced
auction. A gap further back cannot change the price and is not refused. The default
names the ISO weeks holding 25 December and 1 January, the "two weeks over
Christmas and New Year" of DR Art. 8(2); the
caller can give the auction calendar's own list instead. A week of cancelled
auctions only carries, as OPEN 2's default reads Art. 21(1). This is an input
check in `euets-fixing/src/coverage.rs`, not part of the rule the models check.

### Calendar week

[Sources](acts.md#published-acts) include Base and Price.

Neither regulation defines "calendar week"; Regulation 1182/71 does not
either. `quant_cbam` uses the ISO 8601 week, Monday to Sunday. The 2026 publication
days fit Monday-first weeks. Auctions are held Monday to Friday, so a
Sunday-first week would group them identically: only a week's label could
differ, never a price.

## OPEN points

Each is numbered R-1 to R-10 in [the readings of open law](../../docs/readings.mdx), which a
compliance team signs off and every dependent answer names. Each is implemented by its most literal reading. Where there is an
alternative, the `euets-fixing` crate takes it as an option
(`euets_fixing::Options`, and the `WorkingDays` arguments for 6). The option
names below are those of the earlier Python index, removed with the package
in commit cd66727; the Rust names follow them (`half_even`,
`reject_cancelled`, `BoundaryWeek::ByEnd`, `CarrySource::WeeklyOnly`, ...).
`price_in_force` in Python always uses the defaults, with the
strict reading of 6.

1. **R-1. A result exactly on half a cent.** "Rounded up or down to the nearest
   cent" does not say which way. Default `tie="half_up"`; alternative
   `tie="half_even"`. None of the three published 2026 prices is near a tie.
2. **R-2. A week whose auctions were all cancelled.** Art. 21(1) speaks of weeks
   "in which no auctions are scheduled", not of weeks in which they were
   scheduled and cancelled. Default `all_cancelled_week="carry"` (treated as
   a week without auctions, with the reason recorded); alternative `"raise"`.
3. **R-3. The first weekly calculation and its source.** IR Art. 5(1) starts
   on 1 January, and Art. 1(6) still covers December. Neither says how to
   label a cut week. `boundary_week="split"` uses only 1–3 January in
   2026-W53 for CBAM. A 28 December sale belongs to Q4 alone. AUCTION
   still measures a full ISO week. `"by_end"` includes December twice,
   `"by_start"` omits the first three days of January. Neither is the default.
   Reg. Art. 21(1) refers to the last week's allowance prices without a
   cutoff. `carry_source="reconstruct"` uses those auctions, identifies
   their week and marks the result `reconstructed` when there was no weekly
   regime. It claims no official December weekly price. `"weekly_only"`
   refuses that source and `"any_week"` permits the old carry.

4. **R-4. "Since the last calculation."** IR Art. 1(3) and 5(2) take auctions
   "since the last calculation", not "in the period". The engine takes the
   auctions dated inside the calendar quarter or week. The two agree unless a
   result reaches the Commission late.
5. **R-5. The base act against the implementing act.** Reg. Art. 21(1) says "the
   average of the closing prices ... on the auction platform": singular
   platform, no weighting. The IR adds volume weighting and the opt-out
   platforms. The engine follows the IR, and only that reading reproduces the
   published prices (table below).
6. **R-6. Price in force.** IR Art. 8(1) designates a day within the next week
   but supplies no fallback if it has no working day. `closed_week="raise"`
   returns `MissingFixing` for publication. `"roll_forward"` defers the date.
   Reg. Art. 21(2) gives inclusive working-day endpoints. Under
   `reading="strict"` a holiday between the old endpoint and the next start
   has no applicable price. If the following week has no endpoint we limit
   validity to its Sunday, never extend it into a third week, and return
   `MissingFixing` for gaps. That bound is an interpretation. `"until_next"`
   keeps the previous price up to the next effective one and can be stale.

7. **R-7. Averages over longer periods.** `CBAM["2027Q1"]` is the simple average
   of the weekly prices of the weeks whose Monday falls in the quarter
   (`week_assignment="monday"`; alternative `"any_day"`). The regulation
   defines no such average: this is a product convention for swaps, to be
   confirmed by the desk. A period across 1 January 2027 is refused.
8. **R-8. ETS2 rows.** From 2027 the common platform also holds ETS2 auctions.
   They must not be in the `auctions` table. The library has no column to
   detect them.
9. **R-9. When the table is complete.** Reg. Art. 21(1), (1a) and IR Arts. 1,
   5 define periods, not a private feed's completeness. `finality="period_end"`
   waits for the last day. Adding a later auction cannot make Friday final.
   With `"calendar"` both indices can trust a later schedule to imply closure.
   Use `partial=True` for observations so far.
10. **R-10. Reconciliation.** Reg. Art. 21(2) and IR Arts. 4 and 8 deal with
    publication. Neither prescribes an audit receipt. Whenever the auction
    basis is available, report `difference = published - computed`, including
    a published target with no auctions of its own and carry from a published
    source. Recompute from raw auctions independently of publication.

## Check against the published 2026 prices

Published prices, from the Commission's page on 17 December 2026: Q1 EUR
75.36 (7 April 2026), Q2 EUR 75.28 (6 July 2026), Q3 EUR 82.32 (5 October
2026). Q4 is due on 4 January 2027 and its row is blank.

Auction results: the EEX report for 2026, downloaded on 17 December 2026
(215 rows, 7 January to 14 December: 142 common platform "EU", 46 Germany,
25 Poland, 1 Northern Ireland, and 1 cancelled, on 24 November).

| Quarter | Auctions | Allowances | Average before rounding | Engine | Published | Difference |
| --- | --- | --- | --- | --- | --- | --- |
| 2026 Q1 | 54 | 119,928,500 | 75.364077 | 75.36 | 75.36 | 0.00 |
| 2026 Q2 | 53 | 123,871,000 | 75.276574 | 75.28 | 75.28 | 0.00 |
| 2026 Q3 | 59 | 123,869,500 | 82.318475 | 82.32 | 82.32 | 0.00 |
| 2026 Q4, to 14 December, not final | 48 | 116,714,500 | 85.492743 | 85.49 | not published | |

Other inclusion rules do not reproduce them:

| Auctions counted | Q1 | Q2 | Q3 |
| --- | --- | --- | --- |
| All platforms, volume-weighted (the rule) | 75.36 | 75.28 | 82.32 |
| Common platform "EU" auctions only | 75.23 | 75.21 | 82.27 |
| Common platform with Poland and Northern Ireland, without Germany | 75.29 | 75.20 | 82.29 |
| "EU" and Germany, without Poland | 75.32 | 75.30 | 82.31 |
| All platforms, simple average of auctions | 75.47 | 75.31 | 82.18 |

### Why the EEX file is not in this repository

EEX's website terms say its contents, databases included, may not be "copied,
reprinted, published, transmitted, transferred, disseminated or distributed
in any manner without the prior written approval of EEX AG", allow "a single
copy for exclusive personal, non-commercial use", and add: "Any commercial
use shall only be permitted with the express written approval of EEX AG"
(`https://www.eex.com/en/disclaimer`, read 17 December 2026). The
workbook is marked "Public", which is a classification, not a licence. So the
file is not shipped.

The normal tests use invented auctions. To check the published 2026 Q1–Q3
prices, sale counts and volumes, supply a local UTF-8 file with the header
`date,auction,status,clearing_price,volume` and five unquoted fields per row.
Run the opt-in integration test from the repository root.

```sh
cd engine
EUETS_EEX_AUCTIONS_2026=/path/to/eex_auctions_2026.csv \
  cargo test --locked -p euets-fixing --test eex -- --ignored reproduce_published_2026
```

To reconcile hypothetical weekly prices on their original dates, use a
2013–2026 export in the same format. Give successful prices with two
decimal places, positive whole volumes and distinct labels within each
date. Cancelled rows have an empty price. The test groups by seven days
from Monday 31 December 2012 and checks volumes and half-up cents against
the following Tuesday, assuming no holidays. It requires all fourteen
years and at least the 693 priced weeks of the original comparison.
Empty weeks are outside this average check.

```sh
# From engine/
EUETS_EEX_AUCTIONS_2013_2026=/path/to/history.csv \
  cargo test --locked -p euets-fixing --test eex -- --ignored reconcile_historical --nocapture
```

No ICE or other licensed data is used anywhere.

## What is formally checked

`scripts/check-engine.sh` includes `scripts/check-fixing.sh` in its full
run. The latter uses TLC on `engine/tla/Fixing.tla` and `FixingInForce.tla`.
The checker caches each result and compact market dump by content (modules,
configuration, TLC jar and runner, plus the case reader for dumps). Checks of
counts, expected violations, archive bytes, both implementations and planted
mistakes run again. Set `CBAM_NO_CACHE=1` for a fresh model run.

**Bounds.** The three calendars cover the 2026 quarter end in September,
the transition into 2027, and the 2027 quarter end on 31 March under the
weekly rule, where weeks are carried. They use three model days per week. Normal runs
have at most three auction and publication rows combined, prices including
80.00 and 80.01 and volumes including 9 and 11. `--large` adds four-row
runs. Per-run counts are in `engine/tla/fixing-state-counts.txt`.

**Default properties.** P1–P10 check unique outcomes and named errors,
volume weights and price bounds, auction eligibility, as-of filtering,
rule coverage, carry, published overrides, rounding, stability and publication
dates. X1–X6 check independence of later rows, coverage without double
counting, one applicable rule per period, official carry sources distinct
from reconstructions, and reconciliation. Separate negative configurations
retain counterexamples for calendar finality, whole boundary weeks, unmarked
December carry and broken rule dates. X6 also has its own positive run.

**Dates.** `FixingInForce.tla` models both choices of OPEN 6 as the crate
has them: `ClosedWeek` (raise, roll_forward) for the publication day and
`Application` (strict, until_next) for the days a price applies, both from
the scheduled release. T1–T5 and U1 are stated from the words, with
quantifiers over days, not from the operators they check: one price on a
working day (none only on the first working day after a closed week, under
strict), publication before application, the latest release, Monday
publication and Tuesday-to-Monday application wherever two weeks hold no
holiday, the strict end, and an exact publication day or named closure.
U2 checks an applicable interval or named gap. U3 excludes a price three
weeks old under strict; under until_next it fails, as it should. An actual
publication every week under raise and an actual price every day under
strict are impossible guarantees; those counterexamples remain required
diagnostic runs. `FixingInForceCases.tla` dumps the publication day and the
week in force for all 256 holiday subsets under each choice, and Rust
replays them (`replay_in_force`). The as-if configuration adds 64 holiday
sets starting 7 January 2013. T7 requires each applicable day to fall
inside the hypothetical payment window. The live opening date would
violate T7. A separate Python oracle
(`crates/euets-fixing/tests/holidays.py`) checks the defaults again.

`FixingLastWeek.tla` models `last_week_of_quarter` (the last weekly decision
before a quarter-end holding check) over 21 December 2026 to 10 April 2027
for all 1,024 subsets of ten holidays: false before 2027, the last seven days
of the quarter without holidays, and the flag on exactly the latest open
decision day of every weekly chain. Rust replays the dump
(`replay_last_week`).

**Implementation comparison.** `FixingCases.tla` enumerates 249,593 markets
in six runs: the defaults across both 2026 quarter ends and 31 March 2027,
the other value of each option, and the `by_start` and `weekly_only`
readings of OPEN 3. A finished 2026 quarter without auctions or a
publication is `MissingFixing` in the model as in the crate; only a period
that is not over is "no fixing yet", which the crate refuses with a request
for a later as-of date. Every Rust refusal is matched by its message to the
model's name for it, and an unnamed one fails the test. `engine/tools/fixing_cases.py`
writes `crates/euets-fixing/tests/data/fixing_model_cases.json.gz`. Rust
replays all of them (`crates/euets-fixing/tests/tlc_cases.rs`), comparing
values, statuses, errors and receipt details.

This is bounded agreement. The proof does not extend to arbitrary markets,
legal interpretation, longer product averages, forward curves or options.

### Dated observations and calendar details

[Sources](acts.md#published-acts) include Base, Price and Auctions, with [Platform](acts.md#platform) for payment timing.

For corrections, the latest disclosed version of each auction identity as
of the query day supplies the observation. Exclude later corrections. A
revision is distinct from a cancellation. Multiple periods or cutoffs are
independent observations in caller order. A negative calendar offset walks
backward, excluding the starting day, using the same Commission working days
as a forward offset. Zero keeps the original date. The latest weekly
decision follows the supplied weekday in seven-day steps through quarter
end with the given clearing lag. It is a planning convention. The sale
window still determines whether a particular payment is valid.
