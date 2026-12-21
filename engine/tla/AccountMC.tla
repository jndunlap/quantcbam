------------------------------ MODULE AccountMC ------------------------------
(***************************************************************************)
(* Bounds for the model checker, and the restricted declarants of section  *)
(* 8 of the reference. The machine is Account.tla and is not changed       *)
(* here: every step below is one of its rules.                             *)
(***************************************************************************)
EXTENDS Account

CONSTANTS
    MassLots,       \* masses of one import, in kilograms
    EmissionLots,   \* estimated emissions of one import
    MaxMass,        \* bound on a year's mass
    MaxEmissions,   \* bound on a year's estimated emissions, and on a verified figure
    MaxBought,      \* bound on the certificates bought in one year
    HoldingLots,    \* Article 22 holding bases of one import that differs from its estimate ({} for none)
    AssessmentLots  \* Article 19 assessment bases of the same ({} for none)

ImportSome ==
    \E m \in MassLots, e \in EmissionLots :
        /\ years[year].mass + m <= MaxMass
        /\ years[year].emissions + e <= MaxEmissions
        /\ Import(m, e)
\* R2 with bases other than the estimate (S5a, S5b). An import whose bases
\* both equal the estimate is ImportSome's, so it is not offered twice.
ImportBasesSome ==
    \E m \in MassLots, e \in EmissionLots, h \in HoldingLots, a \in AssessmentLots :
        /\ years[year].mass + m <= MaxMass
        /\ years[year].emissions + e <= MaxEmissions
        /\ (h # e \/ a # e)
        /\ ImportBases(m, e, h, a)
BuySome == \E k \in Keys, n \in 1..(MaxBought - years[year].bought) : Buy(k, n)
SpecialSome == \E k \in Keys, n \in 1..(MaxBought - years[year].bought) : Buy2026(k, n)
DeclareSome == \E v \in 0..MaxEmissions : Declare(v)
SurrenderSome ==
    \E y \in Years, l \in LotIds : \E n \in 1..lots[l] : Surrender(y, l[1], l[2], n)
RepurchaseSome == \E l \in LotIds : \E n \in 1..lots[l] : Repurchase(l[1], l[2], n)

\* The last period of the last year.
Horizon == CHOOSE y \in Years : \A z \in Years : z <= y
\* At the horizon nothing can happen: the run rests there. Without this step
\* the model checker would report the horizon as a deadlock, so every run
\* would need -deadlock, and a state stuck before the horizon would go unseen.
Rest == year = Horizon /\ period = "Q4b" /\ UNCHANGED vars

MCNext ==
    Rest \/ Authorise \/ ImportSome \/ ImportBasesSome \/ BuySome \/ SpecialSome \/ DeclareSome \/ SurrenderSome
    \/ RepurchaseSome \/ Advance
MCSpec == Init /\ [][MCNext]_vars

----------------------------------------------------------------------------
\* Section 8: the compliant declarant and the minimal declarant.

\* Compliant: authorised before the first import, no holding breach, no shortfall.
\* It also sells back what the rules allow before certificates expire.
CompliantImport == authorised /\ (ImportSome \/ ImportBasesSome)
CanStillSellBack ==
    \E l \in LotIds : Expired(l[1]) /\ RepurchaseCond(l[1], l[2], 1)
CompliantAdvance ==
    /\ Advance
    /\ years'[year].holdingBreach = years[year].holdingBreach
    /\ (period = "Q3" /\ PrevOpen) => years'[Prev].shortfall = 0
    /\ period = "Q4a" => ~CanStillSellBack

CompliantNext ==
    Authorise \/ CompliantImport \/ BuySome \/ SpecialSome \/ DeclareSome \/ SurrenderSome
    \/ RepurchaseSome \/ CompliantAdvance
CompliantSpec == Init /\ [][CompliantNext]_vars

\* Minimal: buys only up to what the next check and the declared surrender
\* need, and surrenders from the oldest lot first. In October the lots to be
\* cancelled on 1 November are not counted toward that need: the declarant
\* may buy their replacement and then sell them back, as compliance asks
\* (CompliantAdvance). Counting them, a declarant whose only counted lot
\* expires could neither buy, sell back nor move on.
Outstanding ==
    IF PrevOpen /\ years[Prev].declared THEN Due(Prev) - years[Prev].surrendered ELSE 0
HoldingNeed ==
    IF year >= HoldingFromYear /\ Liable(year) /\ ~years[year].grace THEN Required(year) ELSE 0
ExpiringCounted ==
    IF period # "Q4a" THEN 0
    ELSE Sum([l \in LotIds |-> IF Expired(l[1]) /\ (CarryOverCounts \/ Purchased(l[1]) = year)
                               THEN lots[l] ELSE 0], LotIds)
MinimalBuy ==
    \E k \in Keys, n \in 1..(MaxBought - years[year].bought) :
        /\ Counted - ExpiringCounted + n <= Outstanding + HoldingNeed
        /\ (Buy(k, n) \/ (n + Sum(lots, {Special} \X Keys) <= Outstanding /\ Buy2026(k, n)))
OldestFirstSurrender ==
    \E y \in Years, l \in LotIds : \E n \in 1..lots[l] :
        /\ \A o \in LotIds : lots[o] > 0 => o[1] >= l[1]
        /\ Surrender(y, l[1], l[2], n)

\* Sells back only what is surplus to the same two needs.
SurplusRepurchase ==
    \E l \in LotIds : \E n \in 1..lots[l] :
        /\ Sum(lots, LotIds) - n >= Outstanding + HoldingNeed
        /\ Repurchase(l[1], l[2], n)

MinimalNext ==
    Authorise \/ CompliantImport \/ MinimalBuy \/ DeclareSome
    \/ OldestFirstSurrender \/ SurplusRepurchase \/ CompliantAdvance
MinimalSpec == Init /\ [][MinimalNext]_vars
\* The same declarant resting at the horizon, so that a run checked for
\* deadlock reports any minimal declarant stranded before it (AccountK1Long).
MinimalRestSpec == Init /\ [][MinimalNext \/ Rest]_vars

\* K1 and K2 ask whether this can be violated.
NothingCancelled == \A y \in Years : years[y].cancelled = 0

\* K3: ordinary certificates are cancelled on 1 November and the declarant
\* must buy again before the year ends. Stated of the step into Q4b, so that
\* only what is cancelled on this 1 November counts: years[2027].cancelled
\* also holds the 2026 class cancelled in 2027, which is not the question.
NoCancelThenRebuy ==
    [][(period = "Q4a" /\ period' = "Q4b" /\ year >= 2029) =>
          ~(/\ years'[year - 2].cancelled > years[year - 2].cancelled
            /\ Counted' < HoldingNeed')]_vars

\* X2 adds back at the Q3 check only what D6 would have counted. With X1 no
\* that is the current year's purchases, so what is added back can never
\* exceed what was surrendered from them: a lot bought in another year and
\* surrendered late cannot rescue this year's check. (Not stated through R5's
\* own condition: surrenderedFrom is kept by purchase year whatever X1 says.)
NoOldVintageRescue ==
    ~CarryOverCounts => surrenderedInPeriod <= years[year].surrenderedFrom

\* Violated when a restricted declarant can get through the whole horizon
\* having had something to settle. Shows the restriction is not empty.
LastYear == Horizon
NeverFinishes ==
    ~(year = LastYear /\ period = "Q4b" /\ \E y \in Years : years[y].surrendered > 0)
=============================================================================
