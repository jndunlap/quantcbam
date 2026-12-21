------------------------------- MODULE Account -------------------------------
(***************************************************************************)
(* The certificate account of engine/reference/account.md, written from    *)
(* that document. Names follow it one for one: constants C1 to C6,         *)
(* settings X1 to X4, state S1 to S15, derived D1 to D6, rules R1 to R7,   *)
(* properties P1 to P12.                                                   *)
(*                                                                         *)
(* Two things here are not in the reference. Both are horizons, needed     *)
(* because a model checker cannot hold a table with one row per year for   *)
(* every year there will ever be:                                          *)
(*   Years: the calendar years the model covers. Advance cannot leave the  *)
(*          last one.                                                      *)
(*   Keys:  the price keys a purchase may carry.                           *)
(***************************************************************************)
EXTENDS Integers

CONSTANTS
    Years,                      \* a set of consecutive years starting at FirstImportYear
    Keys,                       \* a set of price keys
    CarryOverCounts,            \* X1
    HoldingBeforeSurrender,     \* X2
    RepurchaseBeforeSurrender,  \* X3: kept for the reference's numbering; no rule reads it
                                \* (the legacy flag is ignored), and runs with it TRUE
                                \* and FALSE must find the same states (check-engine.sh)
    RequiredRoundsUp            \* X4

VARIABLES
    year,                 \* S1
    period,               \* S2
    authorised,           \* S3
    years,                \* S4 to S13: for each year, a record of its fields
    lots,                 \* S14: for each (vintage, key), the number held; 0 when absent
    surrenderedInPeriod   \* S15

vars == <<year, period, authorised, years, lots, surrenderedInPeriod>>

Threshold       == 50000   \* C1, kg
HoldingShare    == 50      \* C2, percent
FirstImportYear == 2026    \* C3
SalesOpenYear   == 2027    \* C4
HoldingFromYear == 2027    \* C5
ExpiryLag       == 2       \* Art. 24(1)
Special         == FirstImportYear  \* vintage for 2026 emissions, sold only in 2027
Purchased(b)    == IF b = Special THEN 2027 ELSE b

Periods == <<"Q1", "Q2", "Q3", "Q4a", "Q4b">>
PeriodIndex(p) == CHOOSE i \in 1..5 : Periods[i] = p

NewYear ==
    [mass |-> 0, emissions |-> 0, holding |-> 0, assessment |-> 0,
     grace |-> FALSE, lateCrossing |-> FALSE, specialReturned |-> 0, declared |-> FALSE, verified |-> 0,
     surrendered |-> 0, settled |-> FALSE, shortfall |-> 0, flagged |-> FALSE,
     holdingBreach |-> FALSE, bought |-> 0, surrenderedFrom |-> 0,
     repurchased |-> 0, cancelled |-> 0]

LotIds == Years \X Keys

RECURSIVE Sum(_, _)
Sum(f, S) == IF S = {} THEN 0
             ELSE LET x == CHOOSE x \in S : TRUE IN f[x] + Sum(f, S \ {x})

Prev     == year - 1
PrevOpen == Prev >= FirstImportYear   \* the previous year is 2026 or later

Liable(y) == years[y].mass > Threshold                             \* D1
Due(y) == IF ~Liable(y) THEN 0                                     \* D2
          ELSE IF years[y].declared THEN years[y].verified
          ELSE years[y].assessment
Share(e) == IF RequiredRoundsUp THEN (e * HoldingShare + 99) \div 100
            ELSE (e * HoldingShare) \div 100
Required(y)      == Share(years[y].holding)                      \* D3
RepurchaseCap(y) == IF Liable(y) THEN (IF years[y].lateCrossing THEN 0 ELSE Required(y))
                    ELSE IF y < year THEN years[y].bought ELSE 0
OrdinaryReturned(y) == years[y].repurchased - years[y].specialReturned
Held(b) == Sum([l \in LotIds |-> IF Purchased(l[1]) = b THEN lots[l] ELSE 0], LotIds)
Counted == IF CarryOverCounts THEN Sum(lots, LotIds) ELSE Held(year)  \* D6

Init ==
    /\ year = FirstImportYear
    /\ period = "Q1"
    /\ authorised = FALSE
    /\ years = [y \in Years |-> NewYear]
    /\ lots = [l \in LotIds |-> 0]
    /\ surrenderedInPeriod = 0

----------------------------------------------------------------------------
\* R1
AuthoriseCond == ~authorised
Authorise ==
    /\ AuthoriseCond
    /\ authorised' = TRUE
    /\ UNCHANGED <<year, period, years, lots, surrenderedInPeriod>>

\* R2. It refuses no import. The condition is kept so every rule has one: the
\* scenario replay (AccountScenarios.tla) asks each rule's condition in turn.
ImportCond(m, e) == TRUE
ImportBases(m, e, h, a) ==
    /\ ImportCond(m, e)
    /\ years' = [years EXCEPT ![year] =
                    [@ EXCEPT !.mass = @ + m,
                              !.emissions = @ + e,
                              !.holding = @ + h,
                              !.assessment = @ + a,
                              !.grace = @ \/ (~Liable(year) /\ years[year].mass + m > Threshold),
                              !.lateCrossing = @ \/ (~Liable(year) /\ years[year].mass + m > Threshold
                                                    /\ period \in {"Q4a", "Q4b"}),
                              !.flagged = @ \/ (years[year].mass + m > Threshold /\ ~authorised)]]
    /\ UNCHANGED <<year, period, authorised, lots, surrenderedInPeriod>>

Import(m, e) == ImportBases(m, e, e, e)

\* R3
BuyCond(k, n) == n >= 1 /\ k \in Keys /\ authorised /\ year >= SalesOpenYear
AddLot(b, k, n) ==
    /\ BuyCond(k, n)
    /\ years' = [years EXCEPT ![year].bought = @ + n]
    /\ lots' = [lots EXCEPT ![<<b, k>>] = @ + n]
    /\ UNCHANGED <<year, period, authorised, surrenderedInPeriod>>

Buy(k, n) == AddLot(year, k, n)
Buy2026Cond(k, n) == BuyCond(k, n) /\ year = 2027 /\ period # "Q4b"
Buy2026(k, n) == Buy2026Cond(k, n) /\ AddLot(Special, k, n)

\* R4
DeclareCond(v) ==
    /\ authorised
    /\ PrevOpen
    /\ (period \in {"Q1", "Q2", "Q3"} \/ v = years[Prev].assessment)
    /\ ~years[Prev].declared
Declare(v) ==
    /\ DeclareCond(v)
    /\ years' = [years EXCEPT ![Prev].declared = TRUE, ![Prev].verified = v]
    /\ UNCHANGED <<year, period, authorised, lots, surrenderedInPeriod>>

\* R5
SurrenderCond(y, b, k, n) ==
    /\ n >= 1
    /\ y \in Years /\ y < year
    /\ <<b, k>> \in LotIds
    /\ years[y].declared \/ years[y].settled
    /\ n <= lots[<<b, k>>]
    /\ n <= Due(y) - years[y].surrendered
Surrender(y, b, k, n) ==
    /\ SurrenderCond(y, b, k, n)
    /\ lots' = [lots EXCEPT ![<<b, k>>] = @ - n]
    /\ years' = [[years EXCEPT ![y].surrendered = @ + n]
                        EXCEPT ![Purchased(b)].surrenderedFrom = @ + n]
    \* S15 keeps only what D6 would have counted: the Q3 check adds it back under X2.
    /\ surrenderedInPeriod' = surrenderedInPeriod
                               + (IF CarryOverCounts \/ Purchased(b) = year THEN n ELSE 0)
    /\ UNCHANGED <<year, period, authorised>>

\* R6
RepurchaseCond(b, k, n) ==
    /\ n >= 1
    /\ <<b, k>> \in LotIds
    /\ n <= lots[<<b, k>>]
    /\ period # "Q4b" /\ PrevOpen
    /\ (~Liable(Prev) \/ (years[Prev].declared /\ years[Prev].surrendered = Due(Prev)))
    /\ IF b = Special THEN year = 2027
       ELSE n <= RepurchaseCap(b) - OrdinaryReturned(b)
Repurchase(b, k, n) ==
    /\ RepurchaseCond(b, k, n)
    /\ lots' = [lots EXCEPT ![<<b, k>>] = @ - n]
    /\ years' = [years EXCEPT ![Purchased(b)] =
                  [@ EXCEPT !.repurchased = @ + n,
                            !.specialReturned = @ + (IF b = Special THEN n ELSE 0)]]
    /\ UNCHANGED <<year, period, authorised, surrenderedInPeriod>>

\* R7
AdvanceCond == period # "Q4b" \/ year + 1 \in Years   \* the horizon, not a rule
HoldingFails(extra) ==
    /\ year >= HoldingFromYear
    /\ Liable(year)
    /\ ~years[year].grace
    /\ Counted + extra < Required(year)
AfterHoldingCheck(extra) ==
    [years EXCEPT ![year].holdingBreach = @ \/ HoldingFails(extra), ![year].grace = FALSE]
Expired(b) == IF b = Special THEN year >= 2027 ELSE b + ExpiryLag <= year
Advance ==
    /\ AdvanceCond
    /\ CASE period \in {"Q1", "Q2", "Q4b"} ->
              /\ years' = AfterHoldingCheck(0)
              /\ lots' = lots
         [] period = "Q3" ->
              LET checked == AfterHoldingCheck(IF HoldingBeforeSurrender
                                               THEN surrenderedInPeriod ELSE 0)
              IN /\ years' = IF PrevOpen
                             THEN [checked EXCEPT ![Prev].settled = TRUE,
                                                  ![Prev].shortfall = Due(Prev) - years[Prev].surrendered]
                             ELSE checked
                 /\ lots' = lots
         [] period = "Q4a" ->
              /\ years' = [y \in Years |->
                              [years[y] EXCEPT !.cancelled =
                                  @ + Sum([l \in LotIds |-> IF Purchased(l[1]) = y /\ Expired(l[1]) THEN lots[l] ELSE 0], LotIds)]]
              /\ lots' = [l \in LotIds |-> IF Expired(l[1]) THEN 0 ELSE lots[l]]
    /\ surrenderedInPeriod' = 0
    /\ IF period = "Q4b"
       THEN year' = year + 1 /\ period' = "Q1"
       ELSE year' = year /\ period' = Periods[PeriodIndex(period) + 1]
    /\ UNCHANGED authorised

Next ==
    \/ Authorise
    \/ \E m, e, h, a \in Nat : ImportBases(m, e, h, a)
    \/ \E k \in Keys, n \in Nat : Buy2026(k, n)
    \/ \E k \in Keys, n \in Nat : Buy(k, n)
    \/ \E v \in Nat : Declare(v)
    \/ \E y, b \in Years, k \in Keys, n \in Nat : Surrender(y, b, k, n)
    \/ \E b \in Years, k \in Keys, n \in Nat : Repurchase(b, k, n)
    \/ Advance

Spec == Init /\ [][Next]_vars

----------------------------------------------------------------------------
\* Properties of every reachable state.

Total(field) == Sum([y \in Years |-> years[y][field]], Years)

P1_Conservation ==
    \A b \in Years :
        years[b].bought = Held(b) + years[b].surrenderedFrom
                          + years[b].repurchased + years[b].cancelled

P2_SurrenderBounded ==
    /\ \A y \in Years : y < year => years[y].surrendered <= Due(y)
    /\ \A y \in Years : y >= year =>
           years[y].surrendered = 0 /\ ~years[y].declared /\ ~years[y].settled
    /\ Total("surrendered") = Total("surrenderedFrom")

P3_RepurchaseBounded ==
    \A b \in Years : OrdinaryReturned(b) <= RepurchaseCap(b)

P4_NothingSurvivesExpiry ==
    \A l \in LotIds : lots[l] > 0 =>
        IF l[1] = 2026 THEN year = 2027 /\ period # "Q4b"
        ELSE l[1] <= year /\ l[1] + 2 >= year /\ (period # "Q4b" \/ l[1] + 2 > year)

P5_UnauthorisedIsFlagged ==
    \A y \in Years : Liable(y) /\ ~authorised => years[y].flagged

DeadlinePassed(y) == y < year - 1 \/ (y = year - 1 /\ period \in {"Q4a", "Q4b"})
P6_ShortfallBounded ==
    \A y \in Years :
        /\ years[y].settled <=> DeadlinePassed(y)
        /\ ~years[y].settled => years[y].shortfall = 0
        /\ years[y].settled =>
               /\ Due(y) - years[y].surrendered <= years[y].shortfall
               /\ years[y].shortfall <= Due(y)

P7_OnlyAuthorisedAct ==
    (\E y \in Years : years[y].bought > 0 \/ years[y].declared) => authorised

P8_NothingEarly ==
    /\ \A y \in Years : y < SalesOpenYear => years[y].bought = 0
    /\ \A y \in Years : y > year => years[y] = NewYear

Inv ==
    /\ P1_Conservation /\ P2_SurrenderBounded /\ P3_RepurchaseBounded
    /\ P4_NothingSurvivesExpiry /\ P5_UnauthorisedIsFlagged
    /\ P6_ShortfallBounded /\ P7_OnlyAuthorisedAct /\ P8_NothingEarly

\* Properties of every step.

P9_FlagsAreSticky ==
    [][\A y \in Years :
          /\ years[y].flagged => years'[y].flagged
          /\ years[y].holdingBreach => years'[y].holdingBreach]_vars

P10_NothingGoesBack ==
    [][/\ year' > year \/ (year' = year /\ PeriodIndex(period') >= PeriodIndex(period))
       /\ authorised => authorised'
       /\ \A y \in Years :
             /\ years[y].declared => years'[y].declared
             /\ years[y].settled => years'[y].settled
             /\ years'[y].mass >= years[y].mass
             /\ years'[y].emissions >= years[y].emissions
             /\ years'[y].surrendered >= years[y].surrendered
             /\ years'[y].bought >= years[y].bought
             /\ years'[y].surrenderedFrom >= years[y].surrenderedFrom
             /\ years'[y].repurchased >= years[y].repurchased
             /\ years'[y].cancelled >= years[y].cancelled]_vars

P11_ShortfallExact ==
    [][/\ \A y \in Years : years[y].settled => years'[y].shortfall = years[y].shortfall
       /\ (period = "Q3" /\ period' = "Q4a" /\ PrevOpen) =>
              years'[Prev].shortfall = Due(Prev) - years[Prev].surrendered]_vars

\* P12 states the holding check a second time, from the reference's words
\* and figures and not from the definitions R7 uses (Counted, Required,
\* Liable, HoldingFails, the constants C1, C2 and C5). A slip in any one of
\* those then disagrees with this property and is reported. Grace is not
\* taken on trust either: the last clause pins it, step by step, to its
\* meaning (the threshold was crossed this quarter), so grace that is never
\* cleared, or is set again in a year already liable, is reported. So is
\* lateCrossing (S5e), which D4 reads: set only by a crossing in October to
\* December, and never cleared.
P12_HoldingCheckExact ==
    [][LET leavingChecked == period' # period /\ period \in {"Q1", "Q2", "Q3", "Q4b"}
           crosses(y) == y = year /\ years[y].mass <= 50000 /\ years'[y].mass > 50000
           counted == Sum([l \in LotIds |-> IF CarryOverCounts \/ Purchased(l[1]) = year THEN lots[l] ELSE 0], LotIds)
           added   == IF period = "Q3" /\ HoldingBeforeSurrender
                      THEN surrenderedInPeriod ELSE 0
           half    == IF RequiredRoundsUp THEN (years[year].holding + 1) \div 2
                      ELSE years[year].holding \div 2
           fails   == /\ year >= 2027
                      /\ years[year].mass > 50000
                      /\ ~years[year].grace
                      /\ counted + added < half
       IN \A y \in Years :
              /\ years'[y].holdingBreach =
                     (years[y].holdingBreach \/ (y = year /\ leavingChecked /\ fails))
              /\ years'[y].grace =
                     IF crosses(y) THEN TRUE
                     ELSE IF y = year /\ leavingChecked THEN FALSE
                     ELSE years[y].grace
              /\ years'[y].lateCrossing =
                     (years[y].lateCrossing \/ (crosses(y) /\ period \in {"Q4a", "Q4b"}))]_vars
=============================================================================
