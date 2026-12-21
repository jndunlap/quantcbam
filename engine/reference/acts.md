# Acts behind the CBAM rules

Checked 20 December 2026 against the [Commission inventory](https://taxation-customs.ec.europa.eu/carbon-border-adjustment-mechanism/cbam-legislation-and-guidance_en),
EUR-Lex and the legislative files below. Dates beside published acts are adoption
dates. Application can start later or in stages. Use the applicable Official
Journal text and corrigenda for the date of a decision. Consolidations aid
navigation. This register records engineering dependencies, not legal approval.

## Published acts

The names in the first column link the [account](account.md) and
[fixing](fixing.md) rules to these sources. A change to a supplied quantity,
calendar or eligibility filter can affect an answer even if the engine never
performs that upstream calculation. R1–R7 are account transitions. The
hyphenated [readings R-1 to R-25](../../docs/readings.mdx) identify the
interpretations to revisit in the affected sections.

| Source | Published instruments and adoption dates | What to recheck |
| --- | --- | --- |
| Base | [2023/956](https://eur-lex.europa.eu/eli/reg/2023/956/oj/eng) (10 May 2023), amended by [2025/2083](https://eur-lex.europa.eu/eli/reg/2025/2083/oj/eng) (8 Oct 2025). [20 Oct 2025 text](https://eur-lex.europa.eu/eli/reg/2023/956/2025-10-20/eng) | All rules. Check Art. 36 separately for each start date. The 2026 import year, 1 Jan 2027 holding obligation and 1 Feb 2027 sales opening are distinct. |
| Authorisation | [2025/486](https://eur-lex.europa.eu/eli/reg_impl/2025/486/oj/eng) (17 Mar 2025), amended and corrected by [2025/2549](https://eur-lex.europa.eu/eli/reg_impl/2025/2549/oj/eng) (10 Dec 2025) | R1 accepts a status. Review effective dates, exceptions and eligibility before relying on that input. |
| Registry | [2024/3210](https://eur-lex.europa.eu/eli/reg_impl/2024/3210/oj/eng) (18 Dec 2024), amended and corrected by [2025/2550](https://eur-lex.europa.eu/eli/reg_impl/2025/2550/oj/eng) (10 Dec 2025) | R1–R7 account events, corrections, evidence of completion and permissions. Local replay cannot confirm a registry transaction. |
| Scope | [2025/2210](https://eur-lex.europa.eu/eli/reg_impl/2025/2210/oj/eng) (31 Oct 2025) and [2025/2619](https://eur-lex.europa.eu/eli/reg_impl/2025/2619/oj/eng) (16 Dec 2025) | R2, D1. Review offshore scope and customs data before grouping eligible imports by declarant. No customs classification here. |
| Emissions | [2025/2547](https://eur-lex.europa.eu/eli/reg_impl/2025/2547/oj/eng) (10 Dec 2025), [2025/2621](https://eur-lex.europa.eu/eli/reg_impl/2025/2621/oj/eng) (16 Dec 2025), corrected by [2026/1740](https://eur-lex.europa.eu/eli/reg_impl/2026/1740/oj/eng) (20 Jul 2026) | R2, R4, D2–D3. Recheck methods, product codes, defaults and mark-ups. The holding and assessment inputs differ. Check [compiled table sources](../crates/euets-rules/data/sources.csv). |
| Verification | [2025/2546](https://eur-lex.europa.eu/eli/reg_impl/2025/2546/oj/eng) (10 Dec 2025) and delegated [2025/2551](https://eur-lex.europa.eu/eli/reg_del/2025/2551/oj/eng) (20 Nov 2025) | R4–R5, D2. Verify evidence, accreditation and which declaration or assessment supplies the obligation. |
| Allocation | [ETS Directive 2003/87/EC](https://eur-lex.europa.eu/eli/dir/2003/87/2024-03-01/eng) (13 Oct 2003, Art. 10a), [2025/2620](https://eur-lex.europa.eu/eli/reg_impl/2025/2620/oj/eng) (16 Dec 2025) and [Decision 2026/1862](https://eur-lex.europa.eu/eli/dec_impl/2026/1862/oj/eng) (23 Jul 2026) | R2, R4, D2–D3. Review annual factor, benchmark, production route and cross-sectoral correction. The account takes adjusted quantities. |
| Deduction | [2026/2498](https://eur-lex.europa.eu/eli/reg_impl/2026/2498/oj/eng) (5 Nov 2026) | R4–R5, D2. Review Art. 7 conversion of the carbon price paid abroad. Do not deduct twice from a supplied net quantity. |
| Price | [2025/2548](https://eur-lex.europa.eu/eli/reg_impl/2025/2548/oj/eng) (10 Dec 2025) | Arts. 1–4 for 2026, Arts. 5–8 for weekly prices from 2027. Recheck R3, R6 and every fixing period, publication and sale window. |
| Auctions | Delegated [2023/2830](https://eur-lex.europa.eu/eli/reg_del/2023/2830/oj/eng) (17 Oct 2023), amended by [2026/787](https://eur-lex.europa.eu/eli/reg_del/2026/787/oj/eng) (8 Apr 2026). [16 Jun 2026 text](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:02023R2830-20260616) | Recheck platforms, eligible allowances, timing, volumes, cancellations and quiet weeks. Filter the feed before pricing. |

## Platform

The Commission adopted [C(2026) 8367 final](https://data.consilium.europa.eu/doc/document/ST-16474-2026-INIT/en/pdf)
on 25 Nov 2026. [Procedure 2026/3004(DEA)](https://oeil.europarl.europa.eu/oeil/en/procedure-file?reference=2026%2F3004%28DEA%29)
records Council non-objection on 14 Dec and Parliament's decision on 15 Dec.
Scrutiny is complete. Article 27 makes entry into force depend on OJ
publication. The OJ number and publication date were not confirmed in this
review. Check them before operational use. Article 27 specifies application
from 1 Feb 2027 except Art. 6, which applies from entry into force.

Recheck R3 and R6 against Arts. 1–3, 8–9, 13 and 15. Confirm the cleared
funds date, price change cutoff, incident handling, refunds and fees. R3
and R6 record successful events. The calendar test cannot establish bank
settlement, availability or fees. Review the separate last-week convention
even when the weekly price is unchanged.

## Watch list

- **Scope proposal.** [COM(2025) 989](https://eur-lex.europa.eu/legal-content/EN/TXT/?uri=CELEX:52025PC0989)
  of 17 Dec 2025 reached [provisional agreement on 1 Dec 2026](https://www.consilium.europa.eu/en/press/press-releases/2026/12/01/carbon-border-adjustment-mechanism-council-and-parliament-strike-deal-on-stronger-rules/).
  Check final adoption and application dates before changing R2, R4,
  D1–D3, eligible goods or the compiled tables. No proposal values applied.
- **Declaration and holding.** Follow Art. 6 declaration procedures,
  Art. 19 assessment and Art. 22 compliance measures. This review found
  no separate published calculation rule in the Commission inventory
  resolving fractional holdings, September ordering or the ordinary
  repurchase proxy. Keep X1–X4, D3–D4 and the lot choices under review.
  Absence from the inventory is not confirmation of a reading.
- **Calendar.** Check the Commission's annual holiday decisions, the
  [publication calendar](https://taxation-customs.ec.europa.eu/carbon-border-adjustment-mechanism/price-cbam-certificates_en)
  and auction schedules separately. Later releases can change a control
  without amending the law.

## Review record

On 20 Dec 2026 the initial review traced the 2026 default-value correction
to the compiled data, the carbon deduction to `euets-rules/src/cost.rs`,
and the auction amendment to feed scheduling. The weekly filter still uses
Art. 10 and 11 auctions. The platform text is the existing basis for the
payment test. No formula, input, ABI or historical result changed. Publication
of the platform act and final scope legislation remain follow-ups.

Follow the [review process](../../CONTRIBUTING.md#regulatory-review) on adoption,
amendment, correction and application. Record every reviewed reading and
the outcome in the release changelog, including unchanged outcomes.
