# The certificate account of the exposure engine: reference

**Scope.** The rules below track [Regulation (EU) 2023/956,
20 October 2025 consolidation](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)
and [Regulation (EU) 2025/2083](https://eur-lex.europa.eu/eli/reg/2025/2083/oj/eng).
Section 10 separates the assumptions from the statutory requirements.
The [act register](acts.md) gives dates, amendments and pending texts.
The source names below cover inputs as well as rules. The Base applies
throughout. Registry requirements govern evidence of account events.

This document describes the certificate account as a state machine in plain
words: the state it holds (S), the rules that change it (R) and the properties
it must keep (P). The TLA+ model and the Rust code are each written from this
document, use its field and rule names one for one, and state every property.
When either disagrees with this document, it is wrong, or this document is
changed first.

The worked scenarios in `engine/scenarios/account.json` are part of the
reference. Section 9 describes them.

## 1. Scope

One declarant, from 1 January 2026 onwards, over any number of years.

Out of scope, each a deliberate simplification:

- A representative acting for several importers.
- Hydrogen and electricity, which have no threshold.
- Product classification, selection of default values and benchmarks, and
  credits for carbon prices paid abroad. The caller [applies the free
  allocation](#free-allocation-before-r2-and-r4) before the account and the
  functions receive the net figures.
- Prices and money. A lot carries a price key and the account never reads it.
- Disputes, changed assessments and corrections to a declaration.
- Withdrawal of the authorisation.
- The period model cannot distinguish January 2027 from February. Dated purchases and lot splits enforce the 1 February opening separately.

## 2. Units and constants

[Sources](acts.md#published-acts) for C1–C6 and the clock in section 3
are Base, Scope and Price. See also the [platform dates](acts.md#platform).

| | Name | Value | Source |
| --- | --- | --- | --- |
| C1 | Threshold | 50,000 kg net mass per calendar year | Art. 2a |
| C2 | HoldingShare | 50 percent | Art. 22 |
| C3 | FirstImportYear | 2026 | |
| C4 | SalesOpenYear | 2027 | Art. 20: sales open on 1 February 2027 |
| C5 | HoldingFromYear | 2027 | Art. 22 |
| C6 | ExpiryLag [text](#cancellation-evidence-for-c6-r7-and-p4) | 2 years for ordinary lots. The 2026 class expires on 1 November 2027. | Art. 24 |

Mass is in whole kilograms. Emissions are counted in certificates: the number
of certificates the goods need, as worked out by the money layer. One
certificate covers one tonne of CO2e. Every quantity is a natural number with
no upper limit.

## 3. Time

Time is a calendar year and one of five periods within it, in this order:

| Period | Dates | What happens when it ends |
| --- | --- | --- |
| Q1 | 1 January to 31 March | Holding check |
| Q2 | 1 April to 30 June | Holding check |
| Q3 | 1 July to 30 September | Holding check. Surrender deadline for the previous year (Art. 6, 22) |
| Q4a | 1 to 31 October | On entry to Q4b on 1 November, cancel the expiring class (Art. 24) |
| Q4b | 1 November to 31 December | Holding check. The year turns |

"The previous year" always means the year before the current one. A year "is
open to settle" when it is 2026 or later and earlier than the current year.

## 4. Settings

[Sources](acts.md#published-acts) for X1–X4 are Base Arts. 22–23 and Registry.
These settings encode readings, not choices offered to a declarant.

X1, X2 and X4 support sensitivity tests. X3 is retained for old inputs only.

| | Name | If yes | Open question |
| --- | --- | --- | --- |
| X1 | CarryOverCounts | Every certificate held counts toward the holding check. If no, only certificates bought in the current year count. | Do certificates held for one year's surrender count toward the next year's holding checks? (R-25) |
| X2 | HoldingBeforeSurrender | The check at the end of Q3 also counts the certificates surrendered during Q3 that Counted (D6) would have counted had they still been held. | On 30 September, is the holding check taken before or after the surrender? (R-11) |
| X3 | RepurchaseBeforeSurrender [text](#repurchase-evidence-for-r6-d4-x3-and-p3) | Ignored. R6 always requires surrender where due. | Article 23(1) |
| X4 | RequiredRoundsUp | Half a certificate rounds up. If no, it rounds down. | How is a fractional holding requirement rounded? (R-12) |

Article 22(2) uses the import certificates in R2. The declarant supplies default
values without mark-up, or the prior surrender reference for the same goods
by CN code and country of origin. Both reflect the Article 31 adjustment.
This is separate from the estimated and declared net obligations.

### Free allocation before R2 and R4

[Sources](acts.md#published-acts) include Allocation and Emissions.

[Regulation (EU) 2023/956, Article 31(1) and (2), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> The CBAM certificates to be surrendered in accordance with Article 22 of this Regulation shall be adjusted to reflect the extent to which EU ETS allowances are allocated free of charge in accordance with Article 10a of Directive 2003/87/EC to installations producing, within the Union, the goods listed in Annex I to this Regulation.

> The Commission is empowered to adopt implementing acts laying down detailed rules for the calculation of the adjustment as referred to in paragraph 1 of this Article.

[Directive 2003/87/EC, Article 10a(1a), consolidated 1 March 2024](https://eur-lex.europa.eu/eli/dir/2003/87/2024-03-01/eng)

> Subject to the application of Regulation (EU) 2023/956, no free allocation shall be given in relation to the production of goods listed in Annex I to that Regulation.

> The CBAM factor shall be equal to 100 % for the period between the entry into force of that Regulation and the end of 2025 and, subject to the application of provisions referred to in Article 36(2), point (b), of that Regulation, shall be equal to 97,5 % in 2026, 95 % in 2027, 90 % in 2028, 77,5 % in 2029, 51,5 % in 2030, 39 % in 2031, 26,5 % in 2032 and 14 % in 2033. From 2034, no CBAM factor shall apply.

The engine expresses the remaining allocation share as zero from 2034.
This share multiplies a benchmark quantity. It is not a discount on all
of a shipment's embedded emissions.

[Commission Implementing Regulation (EU) 2025/2620, 16 December 2025, Articles 1–5 and Annex](https://eur-lex.europa.eu/eli/reg_impl/2025/2620/oj/eng),
applicable from 1 January 2026. Article 1(2) and Article 3 respectively state

> The free allocation adjustment for electrical energy (CN code 2716 00 00) shall be zero.

> By way of derogation from Article 2, the free allocation adjustment shall be calculated based on default values in accordance with point 4 of the Annex, if default values for the specific embedded emissions are used in the CBAM declaration.

Annex point 1(2) defines the reporting period

> ‘reporting period’ means the period corresponding to the calendar year during which the good or, where applicable, the precursor was produced and to be used as reference for the determination of embedded emissions;

Equations in the Annex, with subscripts written inline, use tonnes of
goods for mass and tonnes CO₂e per tonne of goods for the benchmarks.

| Provision | Calculation for good g and reporting period y |
| --- | --- |
| Point 2, Eq. 1 | Adjustment FAA = specific embedded free allocation (SEFA) × imported mass. |
| Points 3.1–3.2, Eqs. 2–3 | Actual data for a simple good give SEFA = CBAM factor × cross-sectoral correction factor (CSCF) × process benchmark from point 5, column A. |
| Point 3.3, Eqs. 4–5 | For a complex good add each precursor's specific mass per tonne of output × its own SEFA for its reporting period to the process amount. Article 4 addresses multiple installations. |
| Points 4 and 5.1, Eq. 6 | With default values, SEFA = CBAM factor × CSCF × default CBAM benchmark from column B. Select for the CN code, origin, applicable characteristics and default production route. Do not add precursors again. |

[Commission Implementing Decision (EU) 2026/1862, 23 July 2026, Article 1](https://eur-lex.europa.eu/eli/dec_impl/2026/1862/oj/eng)

> For each year in the allocation period 2026 to 2030, the uniform cross-sectoral correction factor for the adjustment of free allocations of emission allowances in accordance with Article 10a(5) and (5a) of Directive 2003/87/EC shall be 100 %.

**Convention.** Compute the free allocation as the eligible imported tonnes times the
appropriate product benchmark, times the CBAM factor of the year, and subtract it from the
import certificates before passing them to `required_holding`, `surrender_due`,
`repurchase_cap` or `holding_split`. The desk selects benchmarks and accounts for
precursors. For example, 1,000 t of goods at an illustrative 0.8 t CO₂e/t gives 800 t
CO₂e before the factor. Against 1,200 gross certificates that leaves 420 in 2026, 788 in
2030 and 1,200 in 2034, holding the benchmark constant for illustration. Pass a base
already net of any adjustment as it is. Never multiply gross emissions by the CBAM factor.
There is no universal benchmark for the desk.

## 5. State

[Sources](acts.md#published-acts) for D1 are Base and Scope. D2 draws on
Emissions, Allocation, Verification and Deduction. D3 and D4 use Base
Arts. 22–23, Allocation and Emissions. D5 and D6 use Base and Registry.
Each state field follows the rule that writes it.

General:

| | Field | Type | Meaning | Starts at |
| --- | --- | --- | --- | --- |
| S1 | year | year | The current calendar year | 2026 |
| S2 | period | period | The current period | Q1 |
| S3 | authorised | yes/no | The declarant is an authorised CBAM declarant | no |
| S14 | lots | table | Certificates held. For each pair of vintage and price key, a count of at least 1. A pair with nothing held is absent. | empty |
| S15 | surrenderedInPeriod | number | Certificates surrendered since the current period began from lots that Counted (D6) counts: any lot if X1 is yes, only lots bought in the current year if not | 0 |

For each calendar year y. Every field of a year that has not been touched is
at its starting value.

| | Field | Type | Meaning | Starts at |
| --- | --- | --- | --- | --- |
| S4 | mass[y] | number, kg | Net mass imported in y | 0 |
| S5 | emissions[y] | number | Estimated net certificates for the imports of y | 0 |
| S5a | holding[y] [text](#holding-evidence-for-r2-s5-d3-r7-and-p12) | number | Cumulative Article 22(2) base | 0 |
| S5b | assessment[y] [text](#declaration-and-assessment-evidence-for-d2-r4-and-r5) | number | Cumulative authority quantity for a missing declaration | 0 |
| S5c | grace[y] | yes/no | Threshold first exceeded this quarter | no |
| S5e | lateCrossing[y] [text](#repurchase-evidence-for-r6-d4-x3-and-p3) | yes/no | The threshold was first exceeded in October to December, so y has no holding check (R7 grace) | no |
| S5d | specialReturned[y] | number | S13c attributable to the 2026 class | 0 |
| S6 | declared[y] | yes/no | The declaration for y is submitted | no |
| S7 | verified[y] | number | Verified net certificates for y, from the declaration | 0 |
| S8 | surrendered[y] | number | Certificates surrendered for y | 0 |
| S9 | settled[y] | yes/no | The surrender deadline for y has passed | no |
| S10 | shortfall[y] | number | Certificates missing for y at its deadline. A deadline measure only. | 0 |
| S11 | flagged[y] | yes/no | The importer went above the threshold in y without authorisation | no |
| S12 | holdingBreach[y] | yes/no | Too few certificates were held at some check in y | no |
| S13a | bought[y] | number | Certificates bought in y | 0 |
| S13b | surrenderedFrom[y] | number | Certificates bought in y that have been surrendered, for any year | 0 |
| S13c | repurchased[y] | number | Certificates bought in y that have been sold back | 0 |
| S13d | cancelled[y] | number | Certificates bought in y that have been cancelled | 0 |

Worked out from the state:

| | Name | Definition | Source |
| --- | --- | --- | --- |
| D1 | Liable(y) | mass[y] is greater than C1. Exactly 50,000 kg is not liable. | Art. 2a |
| D2 | Due(y) [text](#declaration-and-assessment-evidence-for-d2-r4-and-r5) | 0 if not Liable(y). Otherwise verified[y] if declared[y], and assessment[y] otherwise. | Arts. 2a, 19, 22 |
| D3 | Required(y) [text](#holding-evidence-for-r2-s5-d3-r7-and-p12) | C2 percent of holding[y], rounded as X4 says | Art. 22 |
| D4 | RepurchaseCap(y) [text](#repurchase-evidence-for-r6-d4-x3-and-p3) | For ordinary lots, Required(y) if liable, except zero if lateCrossing[y]; all purchases for a closed exempt year; otherwise zero. See section 10. | Art. 23 |
| D5 | Held(y) | The total of all lots bought in y | |
| D6 | Counted | If X1: the total of all lots. If not: Held(year). | Art. 22 |

## 6. Rules

Each rule has a condition and an effect. A rule can be applied only when its
whole condition holds. Applying it changes exactly the fields its effect
names. When the condition does not hold the rule is rejected and the state
does not change. Quantities given to a rule are natural numbers. A price key
is a natural number.

**R1 Authorise** (Arts. 5, 17)
- [Sources](acts.md#published-acts) include Base, Authorisation, Registry.
- Condition: authorised is no.
- Effect: authorised becomes yes.

**R2 ImportBases(m, e, h, a)** (Arts. 2a, 19, 22, 26)
- [Sources](acts.md#published-acts) include Base, Scope, Emissions, Allocation, Registry.
- Add kilograms m, estimated certificates e, net import certificates h and authority
  figure a to S4, S5, S5a and S5b. Import(m,e) defaults h and a to e.
- When mass first exceeds C1 set grace, and set lateCrossing if the period is Q4a or Q4b. If over C1 without authorisation set flagged.

#### Holding evidence for R2, S5, D3, R7 and P12

[Regulation (EU) 2023/956, Article 22(2), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> 2. From 2027, the authorised CBAM declarant shall ensure that the number of CBAM certificates on its account in the CBAM registry at the end of each quarter corresponds to at least 50 % of the embedded emissions in all goods it has imported since the beginning of the calendar year determined by reference to either of the following:
>
> (a) default values in accordance with the methods set out in Annex IV without the mark-up as referred to in point 4.1 of that Annex; or
>
> (b) the number of CBAM certificates surrendered in accordance with paragraph 1 for the calendar year preceding the year of the surrender, provided that the customs declaration for the import of goods refers to the same goods by CN code and countries of origin as the CBAM declaration submitted in the calendar year preceding the current year.
>
> For the purpose of this paragraph, the adjustment for free allocation referred to in Article 31 shall be taken into account.

[Regulation (EU) 2023/956, Article 22(2a), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> 2a. The authorised CBAM declarant shall comply with the obligation laid down in paragraph 2 by the end of the quarter following that in which the single mass-based threshold is exceeded.

[Regulation (EU) 2025/2083, Article 1(18)(b)–(c)](https://eur-lex.europa.eu/eli/reg/2025/2083/oj/eng)
supplied these paragraphs. The two bases, the absence of mark-up on the
default basis, the adjustment and the following quarter are explicit.
**Interpretation.** The caller subtracts the adjustment before the base is halved, floored
at zero. The text does not specify that calculation. The caller checks eligibility and
avoids double deduction on prior surrender. Mass is tested anew each year, including after
a fourth-quarter crossing.

**R3 Buy(k, n)** and **Buy2026(k, n)** (Arts. 20, 21, 23, 24)
- [Sources](acts.md#published-acts) include Base, Price, Auctions, Registry and [Platform](acts.md#platform).
- Authorised, n positive, sales open. Buy2026 is only available during
  2027 before November. Ordinary vintage is the purchase year. Vintage
  2026 denotes the separate class purchased in 2027 for 2026 emissions.
- Add n to (vintage, k) and to bought[actual purchase year]. Class is
  independent of price even if two prices coincide.

[Regulation (EU) 2023/956, Article 21(1a), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> By way of derogation from paragraph 1, the Commission shall calculate the price of CBAM certificates that corresponds to the embedded emissions declared in respect of the year 2026 in accordance with Article 6(2), point (b), as the quarterly average of the closing prices of EU ETS allowances on the auction platform, in accordance with the procedures laid down in Delegated Regulation (EU) 2023/2830, of the quarter of importation of the goods in which those emissions are embedded.

Articles 23(2a) and 24(2) below distinguish this class even at the same
price. The key 2026, the pre-November purchase restriction and the priority
given to this class at surrender are implementation choices.

**R4 Declare(v)**, with v the verified net obligation of the previous year (Art. 6)
- [Sources](acts.md#published-acts) include Base, Emissions, Allocation, Verification, Deduction, Registry.
- Condition: authorised is yes. The previous year is 2026 or later. period is
  Q1, Q2 or Q3. A late filing for the previous year is also recorded if it confirms the assessed amount. No earlier declaration exists.
- Effect: declared[previous year] becomes yes. verified[previous year] becomes v.

**R5 Surrender(y, b, k, n)**, n certificates from lot (b, k) for year y (Art. 22)
- [Sources](acts.md#published-acts) include Base, Verification, Deduction, Registry.
- Condition: n is at least 1. y is earlier than year. declared[y] is yes or
  settled[y] is yes. The lot (b, k) holds at least n. n is at most Due(y)
  minus surrendered[y].
- Effect: the lot (b, k) decreases by n. surrendered[y] and surrenderedFrom[the purchase year of b]
  each increase by n. surrenderedInPeriod increases by n if X1 is yes or the purchase
  year of b is year, and is unchanged otherwise: it holds only what D6 would have counted.
- Surrender stays possible after the deadline, because the certificates are
  still owed (Art. 26). It does not change shortfall[y].

#### Declaration and assessment evidence for D2, R4 and R5

[Regulation (EU) 2023/956, Article 6(1), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> By 30 September of each year, and for the first time in 2027 for the year 2026, each authorised CBAM declarant shall use the CBAM registry referred to in Article 14 to submit a CBAM declaration for the preceding calendar year.

[Regulation (EU) 2023/956, Article 22(1), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> By 30 September of each year, and for the first time in 2027 for the year 2026, the authorised CBAM declarant shall surrender via the CBAM registry a number of CBAM certificates that corresponds to the embedded emissions declared in accordance with Article 6(2), point (c), and verified in accordance with Article 8, for the calendar year preceding the surrender.

[Regulation (EU) 2023/956, Article 19(4), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> … The Commission shall establish a preliminary calculation of the total number of CBAM certificates which should have been surrendered, at the latest by the 31 December of the year following that in which the CBAM declaration should have been submitted, or at the latest by 31 December of the fourth year following that in which the incorrect CBAM declaration has been submitted, as applicable. …

[Regulation (EU) 2023/956, Article 19(5), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> Where the competent authority concludes that the declared number of CBAM certificates to be surrendered is incorrect, or that no CBAM declaration has been submitted in accordance with Article 6, it shall determine the number of CBAM certificates which should have been surrendered by the authorised CBAM declarant, taking into account the information submitted by the Commission.
>
> The competent authority shall notify the authorised CBAM declarant of its decision on the number of CBAM certificates determined and shall request that the authorised CBAM declarant surrender the additional CBAM certificates within one month.

**Interpretation.** The authority determines the number. The account
takes that number as supplied at the deadline. Only a matching late
confirmation can be recorded, so the shortfall snapshot stays fixed.
The text does not prescribe this shortcut. Article 26(4a) applies to
penalties and does not supply a universal Article 19 formula.

**R6 Repurchase(b, k, n)** (Art. 23)
- [Sources](acts.md#published-acts) include Base, Price, Registry and [Platform](acts.md#platform).
- Until 31 October inclusive, after full surrender for the previous year
  (no surrender needed for an exempt year). X3 cannot override this rule.
- Request a positive quantity up to what is held. The ordinary cap D4 is
  reduced by prior ordinary repurchases of that purchase year. The 2026
  class may only be returned in 2027, separately under Article 23(2a).
- Remove n from the lot and add to repurchased[actual purchase year].
  Also add to specialReturned for the 2026 class.

#### Repurchase evidence for R6, D4, X3 and P3

[Regulation (EU) 2023/956, Article 23(1), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> Where an authorised CBAM declarant so requests, the Member State where that authorised CBAM declarant is established shall repurchase the excess CBAM certificates remaining on the account of the declarant in the CBAM registry after the certificates have been surrendered in accordance with Article 22.
>
> The Commission shall repurchase the excess CBAM certificates through the common central platform referred to in Article 20 on behalf of the Member State where the authorised CBAM declarant is established. The authorised CBAM declarant shall submit the repurchase request by 31 October of each year during which CBAM certificates were surrendered.

[Regulation (EU) 2023/956, Article 23(2), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> The number of CBAM certificates subject to repurchase as referred to in paragraph 1 shall be limited to the total number of CBAM certificates that the authorised CBAM declarant had an obligation to purchase pursuant to Article 22(2) during the calendar year of the purchase of the CBAM certificates.
>
> Where an authorised CBAM declarant who has been purchasing CBAM certificates in a calendar year on the basis of an expectation of exceeding the single mass-based threshold does not exceed such a threshold, all those CBAM certificates shall be repurchased upon request of the authorised CBAM declarant pursuant to paragraph 1 of this Article.

[Regulation (EU) 2023/956, Article 23(2a), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> 2a. By way of derogation from paragraph 2, CBAM certificates purchased in 2027 in respect of the embedded emissions for the year 2026 may only be repurchased in 2027.

[Regulation (EU) 2025/2083, Article 1(19)](https://eur-lex.europa.eu/eli/reg/2025/2083/oj/eng)
changes paragraph 1's second subparagraph and paragraph 2 and inserts 2a.
Section 10 records the assumptions on nil duties, purchase intent and caps.

**R7 Advance** ([Article 22](#holding-evidence-for-r2-s5-d3-r7-and-p12), [Article 24](#cancellation-evidence-for-c6-r7-and-p4), Article 26)
- [Sources](acts.md#published-acts) include Base, Scope, Emissions, Allocation, Registry.
- Condition: none.
- Effect, depending on the period being left:
  - Q1, Q2 or Q4b: the holding check.
  - Q3: the holding check, with surrenderedInPeriod added to Counted if X2
    is yes. Then, if the previous year is 2026 or
    later: settled[previous year] becomes yes, and shortfall[previous year]
    becomes Due(previous year) minus surrendered[previous year].
  - Q4a: remove each ordinary lot purchased two years ago and, in 2027, the
    remaining 2026 class. Increase cancelled[actual purchase year] accordingly.
- Then surrenderedInPeriod becomes 0, and period becomes the next period.
  Leaving Q4b, year increases by 1 and period becomes Q1.
- **The holding check**: if year is at least C5, and Liable(year), and grace is over, and Counted
  is less than Required(year), holdingBreach[year] becomes yes.

- **What X2 adds back.** X2 takes the 30 September check before that
  quarter's surrender, so it adds back only the certificates surrendered in
  Q3 that the check would have counted had they still been held: with X1 yes
  every certificate surrendered, with X1 no only those bought in the current
  year (the 2026 class counts as bought in 2027, as in D5). Until this
  version X2 added back every certificate surrendered in Q3, of any purchase
  year. With X1 no that let a lot bought in 2027 and surrendered late for 2026
  pass the 2028 check, although no certificate held then would count. The
  owner chose the narrower rule. Figures change only with X1 no and X2 yes.
- Clear grace **after** each quarter end. October and November–December
  form a single quarter. A new year starts its own mass test (Art. 2a).

#### Cancellation evidence for C6, R7 and P4

[Regulation (EU) 2023/956, Article 24(1), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> 1. On 1 November of each year, the Commission shall cancel any CBAM certificates that were purchased during the year before the previous calendar year and that remained in the account of an authorised CBAM declarant in the CBAM registry. Those CBAM certificates shall be cancelled without any compensation.

[Regulation (EU) 2023/956, Article 24(2), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> 2. By way of derogation from paragraph 1, on 1 November 2027, the Commission shall cancel any CBAM certificates purchased in respect of the embedded emissions for the year 2026. Those CBAM certificates shall be cancelled without any compensation.

**Why 1 November.** The [Irish EPA guidance](https://www.epa.ie/our-services/licensing/climate-change/eu-carbon-border-adjustment-mechanism/cbam-certificates/)
says July 1. That date matches the [original Article 24(1)](https://eur-lex.europa.eu/eli/reg/2023/956/oj/eng).
[Regulation (EU) 2025/2083, Article 1(20)](https://eur-lex.europa.eu/eli/reg/2025/2083/oj/eng)
replaced Article 24 in full. The amendment was published on 17 October
2025 and entered into force on 20 October under its Article 2. The amended
text above governs this model.

Ordinary cancellation occurs on one annual date by purchase year, so every
remaining ordinary 2027 purchase expires on 1 November 2029 regardless of its exact
purchase date (`account.rs` tests `vintage + EXPIRY_LAG <= year` at entry to Q4b).
From that date `repurchase_cap` returns zero for that purchase year. No certificates
remain to sell back. The account keeps D4 as the limit on past repurchases for P3.
Article 24(3) suspends cancellation for disputed amounts. Disputes remain
outside the model.

## 7. Properties

P1 to P8 hold in every state the account can reach. P9 to P12 hold for every
application of a rule, comparing the state before with the state after.

| | Name | Statement |
| --- | --- | --- |
| P1 | Conservation | For every year b: bought[b] = Held(b) + surrenderedFrom[b] + repurchased[b] + cancelled[b]. Every certificate is in exactly one place, so none is both surrendered and sold back. |
| P2 | SurrenderBounded | For every year y before the current one, surrendered[y] is at most Due(y). For the current year and later, surrendered, declared and settled are at their starting values. The total of surrendered over all years equals the total of surrenderedFrom. |
| P3 | RepurchaseBounded [text](#repurchase-evidence-for-r6-d4-x3-and-p3) | For every year b, repurchased[b] minus specialReturned[b] is at most RepurchaseCap(b). |
| P4 | NothingSurvivesExpiry [text](#cancellation-evidence-for-c6-r7-and-p4) | Ordinary lots are at most two years old, at most one in Q4b. The 2026 class exists only before November 2027 in 2027. |
| P5 | UnauthorisedIsFlagged | For every year y: if Liable(y) and authorised is no, flagged[y] is yes. |
| P6 | ShortfallBounded | settled[y] is yes exactly when y is 2026 or later and its deadline has passed. If settled[y] is no, shortfall[y] is 0. If yes, Due(y) minus surrendered[y] is at most shortfall[y], which is at most Due(y). |
| P7 | OnlyAuthorisedAct | If any bought[y] is more than 0 or any declared[y] is yes, authorised is yes. |
| P8 | NothingEarly | bought[y] is 0 for every y before C4. Every field of a year after the current one is at its starting value. |
| P9 | FlagsAreSticky | flagged[y] and holdingBreach[y] never go from yes to no. |
| P10 | NothingGoesBack | Time never moves backwards. authorised, declared[y] and settled[y] never go from yes to no. mass, emissions, surrendered, bought, surrenderedFrom, repurchased and cancelled never decrease. |
| P11 | ShortfallExact | When Advance leaves Q3, shortfall[previous year] becomes exactly Due minus surrendered. Once settled[y] is yes, shortfall[y] never changes. |
| P12 | HoldingCheckExact [text](#holding-evidence-for-r2-s5-d3-r7-and-p12) | When Advance leaves Q1, Q2, Q3 or Q4b and the holding check fails, holdingBreach[year] becomes yes. In every other step, and for every other year, holdingBreach[y] does not change. grace[y] becomes yes exactly in the step whose import takes mass[y] from at most to above 50,000 kg, becomes no exactly when Advance leaves Q1, Q2, Q3 or Q4b of y, and does not change otherwise. |

P12 is checked against the holding check written out a second time, from the
words and figures of sections 2, 4 and 6 and not from the definitions a
rule uses: year is at least 2027; mass[year] is more than 50,000 kg; and the
certificates counted are fewer than half of holding[year] after the crossing quarter, rounded up if
X4 is yes and down if no. The certificates counted are every lot if X1 is
yes, and the lots bought in the current year if no; leaving Q3 with X2 yes,
surrenderedInPeriod is added. Grace is not taken on trust: P12 states, step
by step, when grace starts (an import crosses 50,000 kg) and when it ends (a
checked quarter ends), so grace is yes exactly in the quarter of crossing. A
slip in C1, C2, C5, D1, D3, D6, in R2's grace or in R7's use of X1, X2, X4
and grace then disagrees with P12 and is reported. A further invariant,
NoOldVintageRescue (`engine/tla/AccountMC.tla`), checks R5's side of X2:
with X1 no, surrenderedInPeriod never exceeds surrenderedFrom[year], so no
certificate bought in another year can be added back at the Q3 check.

How these cover the properties of the design document:

| Design document | Here |
| --- | --- |
| Holdings are never negative | Every quantity is a natural number, and P1 |
| Surrendered certificates never exceed what was held | P1 |
| No certificate is both surrendered and sold back | P1 |
| After a cancellation date, nothing from the expired lots remains | P4 |
| A declarant over the threshold without authorisation is always flagged | P5 |
| A shortfall at the deadline always leads to the penalty state | P6, P11 |
| A declarant holding too little at a quarter end is always recorded | P12 |
| A declarant who follows every rule never has certificates cancelled that it still needed | Section 8 |

## 8. Questions for the model checker

These are questions about restricted declarants, not properties of the
account. The answers below are from the model checker at small bounds: three
years in the main K1 checks and four for ordinary cancellation in K1Long, K2 and K3,
one price key, up to 4 emissions and 4 certificates bought a year. They
say nothing about larger sizes.

The settings are covered in two parts. Emissions in these runs come in lots
of 2, so every figure is even and X4, which only rounds a half, cannot
change anything: the runs take the 8 combinations of X1 to X3 with X4 yes.
X4 is then run both ways with emissions of 1, 2 or 3 a year and up to 3
certificates bought, at X1 yes, X2 no, X3 no.

A declarant is **compliant** in a run when: it is authorised before its first
import; no holdingBreach ever becomes yes; every shortfall is 0; and it does
not let a certificate expire that the rules would still let it sell back.

Write Need for what the declarant must hold now: what is still due for the
previous year, once declared, plus Required(year) when the holding rule
applies. A compliant declarant is **minimal** when:

- it buys only while Counted stays at most Need, where in October the
  certificates to be cancelled on 1 November are not counted: it may buy
  their replacement and then sell them back, as compliance requires;
- it surrenders from the oldest purchase year first;
- it sells back only while the total held stays at least Need.

| | Question | Answer at small bounds |
| --- | --- | --- |
| K1 | Can a minimal compliant declarant lose a lot? | No loss found. The bounded minimal model buys the special class only against outstanding 2026 surrender and uses it first. AccountK1Long checks through 2029 with one import of 60,000 kg at most and up to three certificates bought per year, and is checked for deadlock: every minimal declarant reaches November 2029. |
| K2 | Can a compliant declarant lose a lot? | Yes, ordinary purchases beyond the cap can lapse two years later. |
| K3 | Can a cancellation leave too few for December? | Yes, a new holding purchase may be needed. Asked of ordinary lots cancelled on that 1 November only, not of the 2026 class cancelled in 2027. |
| K4 | Which settings matter? | X1, X2 and X4 can change holding compliance. X3 is inactive. |

## 9. Scenarios

`engine/scenarios/account.json` holds worked scenarios. Each gives the four
settings and a sequence of steps from the starting state. Each step names a
rule and its quantities, says whether it is applied or rejected, and gives the
whole state afterwards: the general fields, every per-year field for each year
from 2026 to the current one, and the lots in order of vintage and key.

Every implementation must reproduce every step exactly.

The TLA+ model replays every step (`engine/tla/AccountScenarios.tla`).

The file is written by `engine/tools/make_account_scenarios.py`, where each step's
applied or rejected is stated by hand, from `engine/tools/account.py`, a direct
transcription of section 6. Neither is part of the engine.
`engine/crates/cbam-engine/tests/random_runs.rs` tests P1 to P12 on random runs
under all sixteen combinations of settings.

## 10. Assumptions and limits

The readings below are numbered R-11 to R-25 in [the readings of open law](../../docs/readings.mdx),
with the alternative to each and what it would change; the rest are limits of scope.

Holding and assessment bases are whole certificates, net of the [annual
adjustment](#free-allocation-before-r2-and-r4). Import certificates use default values
without the mark-up (Art. 22(2)(a)); the assessment includes it (R-21).

The Article 19 decision is represented by an input available at settlement.
Actual Commission review and the month following notice are outside this clock.
Article 26(4a) addresses penalties and does not prescribe every Article 19 decision.
For Article 23(2) ordinary purchases are assumed to anticipate threshold
crossing. Exemption is final only once the purchase year closes (R-22). A nil duty is
treated as satisfied. Article 23(2a) is modelled as a separate entitlement (R-23).
The registry's method of selecting lots for surrender or sell-back is unspecified here; `split_lots` takes the caller's choice (section 11, R-15). Article 24(3) disputes are
out of scope. Exactly 50 tonnes remains exempt under Article 2a(1) (R-24).

- Art. 22(2) requires an adjustment for free allocation. Subtracting it before halving the annual base (R-20) and rounding up under X4 (R-12) are model choices.
- Art. 23(2) ordinary repurchases for liable years use the rounded holding requirement as a proxy for obligatory purchases. A year whose threshold is first exceeded in October to December has no holding check in that year: Art. 22(2a) defers the first to the end of the next quarter, in the next year, whose own mass test starts again (Art. 2a). Nothing was obliged under Art. 22(2) during the year of purchase, so its cap is zero (lateCrossing). The proxy is R-13; the yearly restart of the delay is R-16.
- Arts. 5 and 17 authorisation is one step without application, guarantee, provisional status or withdrawal.
- Art. 6 declarations contain only the supplied verified certificate quantity.
- Art. 26(4a) deadline shortfalls do not calculate an authority penalty assessment.
- Arts. 6, 9, 19, 22 and 31 use supplied bases without review or carbon price credits.

For a cap on a particular day, apply D4 to the account at the close of that
day (R-14). Include purchases and imports through that day only. An import after
the request cannot increase its cap. This differs from D3, where the caller
can supply planned imports through quarter end. D4 alone does not check
the request window or whether surrender is complete (R6).

## 11. What becomes of a lot

[Sources](acts.md#published-acts) for both lot rules are Base Arts. 22–24,
Registry and [Platform](acts.md#platform). Lot ordering is a caller choice.

`holding_split` adds no rule: it splits a lot with the account's own definitions. A lot of
n certificates bought on day d for the imports of year y (2027 or later, d no earlier than 1 February 2027 and from 1 January of
y to 30 September of y + 1):

| | Part | Certificates | Ends |
| --- | --- | --- | --- |
| H1 | Surrendered | min(n, Due(y)), D2 | 30 September of y + 1, the surrender deadline (R7) |
| H2 | Refundable | min(n − H1, RepurchaseCap(P)), D4, where P is the year of d | 31 October of y + 1, the last day to request the sell-back (Art. 23(1)) |
| H3 | At risk | n − H1 − H2 | 30 September of P + 2, the last surrender before cancellation on 1 November of P + 2 (Art. 24(1)) |

[Regulation (EU) 2023/956, Article 23(3), consolidated 20 October 2025](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng)

> The repurchase price for each CBAM certificate shall be the price paid by the authorised CBAM declarant for that certificate at the time of purchase.

So H2 costs only the funding of its price until the sell-back, and H3 is lost without
compensation unless a later year's surrender uses it. The split returns quantities and
dates, not money: the caller prices each part with its own funding curve.

- **Due(y)** is the declared figure if given, otherwise the year's import certificates
  (`surrender_due`), which errs low on default values.
- **RepurchaseCap(P)** is taken on 31 October of y + 1 for the imports of P
  (`repurchase_cap`), once: there is no second request window after it (R-17). A lot bought in y + 1 for the imports of y has the cap of y + 1: zero
  unless y + 1 is liable by then and crossed by September. November and December
  imports cannot change the October split.
- Both H3 dates follow the purchase year. A lot bought in 2028 for 2027 imports
  can still be surrendered on 30 September 2030 before cancellation on 1 November 2030.
- Lots for 2026 imports are the 2026 class (Art. 23(2a)) and are not split.
- The split assumes this lot is the first applied to Due(y). Combine purchases only within a
  single purchase year. Separate calls do not share a remaining obligation or cap.

### Several lots: `split_lots`

`split_lots` splits several lots for the imports of y at once, sharing one Due(y) and one
RepurchaseCap(P) for each purchase year P. It too adds no rule. Which lots the registry uses
for a surrender or a sell-back is not specified (section 10), so the caller names a choice;
none is assumed:

| Choice | H1, surrendered | H2, refundable within each P |
| --- | --- | --- |
| `fifo` | oldest purchase first | oldest of the rest first |
| `cheapest_surrendered` | lowest price paid first | highest price paid first |

Ties go to the earlier day, then to the lot given first. H1 hands out Due(y) across the
lots in that order; H2 hands out RepurchaseCap(P), taken on 31 October of y + 1 for the sum
of P's lots after H1, across P's lots in the second order; H3 is the rest of each lot. Each
lot's dates are those of the table above. One lot gives `holding_split`'s answer.


## Dated replay of D3

[Sources](acts.md#published-acts) for replay, prepared snapshots and
corrections follow D3 and the underlying R1–R7 event. Availability by
disclosure date is a research convention.

The compact holding call evaluates D3 on a snapshot. Actual rows enter on the
later of their import and reporting days. A report arriving in a later quarter
of that year also contributes to the mass before the new quarter. Reports after
the import year cannot retroactively change that year's snapshots. A forecast
enters on its reporting day or the first day of its import quarter, whichever
comes later. It leaves on the import day, whether or not an actual has arrived.
These are input conventions. They do not change the account or its model.

### Prepared snapshots

Preparing stores daily totals by import year. An append returns a new snapshot,
including late reports with their original reporting dates. A previous snapshot
never changes. Each row is an addition, including repeated rows. Callers replace
revised forecasts by preparing a new snapshot. Forecasts affect D3 only.
Annual queries retain reports received after year end and distinguish September
and October cutoffs. The auction history and holiday calendar are independent
of imports and remain the same across appends.

For a finite history, each report is the snapshot after the corresponding
batch, including empty batches. Concatenating the rows and reading the
visible totals at each batch boundary gives the same sequence of holdings.
A later row can affect later reports only, even when it has an earlier date.

## Dated books and corrections

This is a data convention around R1–R7. It introduces no statutory rule.
An omitted disclosure date on an actual import or instruction means the event
date. A supplied blank disclosure date is an error, including in grouped
books. A malformed query reports its position before grouping by account.

For ordinary vintage reports, bound D4 by ordinary purchases and deduct
ordinary returns. Report zero from cancellation onward. Exclude special
purchases and returns from the ordinary totals. For the special class only,
the balance remaining in that class limits the cap. Eligibility also checks
inventory, request date and prior surrender. These are reporting conventions
over existing transitions. They do not alter D4 or P3 in the period model.

The caller identifies each declarant explicitly. A registered account
with no events starts in the initial state, just as it does before the
first disclosure. Asking for an unregistered account is an input error.
Keep integer and text IDs distinct. Never pool their thresholds,
obligations or lots. Each record belongs to one account. A later disclosure
with the same record ID replaces the entire earlier record from that day,
including a forecast replaced by an actual. A withdrawal removes the record
until another version arrives. Two versions on the same disclosure date are
ambiguous and refused. Input order does not determine version precedence.
Unkeyed imports still add, even when their values match.

At a cutoff, select the latest version known by that day **before** testing
its event date. A future actual cannot contribute early. A forecast contributes
only before its event day and in its own quarter. Only actual imports enter
annual totals. A correction can change the event date or year. It cannot
change a snapshot before disclosure.

For an account statement, replay visible actual imports and visible actions
in event-date order from 2026. Advance through completed model periods before
the next event, retaining the statement day's period through that day.
Imports precede other same-day actions, which retain supplied order.
Authorisation is explicit. Sale events start on 1 February 2027 as in the
fixing reference. A lot key identifies a purchase within a vintage. The
special 2026 class remains separate. Statements report balance, outstanding
surrender, the remaining cap and what the machine would actually accept for
the selected vintage on that date. A positive cap alone does not permit a
return. A rejected action invalidates that statement. Forecasts never create
account events. A projected holding shortfall uses the prepared requirement
and the supplied or replayed balance.
