--------------------------- MODULE AccountScenarios ---------------------------
(***************************************************************************)
(* Replays every scenario of engine/scenarios/account.json against the     *)
(* rules of Account.tla. The model checker follows one behaviour per       *)
(* scenario and checks, at every step:                                     *)
(*   ResultMatches: the rule's condition holds exactly when the scenario   *)
(*                  says the rule is applied;                              *)
(*   StateMatches:  the whole state equals the scenario's state.           *)
(* 14 scenarios and 257 steps give 271 distinct states when every step     *)
(* is reached.                                                             *)
(***************************************************************************)
EXTENDS Integers, Sequences, AccountScenarioData

VARIABLES year, period, authorised, years, lots, surrenderedInPeriod,
          sc,   \* the scenario being replayed
          i     \* how many of its steps have been taken

acctVars == <<year, period, authorised, years, lots, surrenderedInPeriod>>

Acct(x) == INSTANCE Account
           WITH Years <- ScenarioYears, Keys <- ScenarioKeys,
                CarryOverCounts <- x.CarryOverCounts,
                HoldingBeforeSurrender <- x.HoldingBeforeSurrender,
                RepurchaseBeforeSurrender <- x.RepurchaseBeforeSurrender,
                RequiredRoundsUp <- x.RequiredRoundsUp

Indices == 1..Len(Scenarios)
Steps == Scenarios[sc].steps

Cond(x, st) ==
    \/ st.rule = "Authorise"  /\ Acct(x)!AuthoriseCond
    \/ st.rule = "Import"     /\ Acct(x)!ImportCond(st.m, st.e)
    \/ st.rule = "ImportBases" /\ Acct(x)!ImportCond(st.m, st.e)
    \/ st.rule = "Buy2026" /\ Acct(x)!Buy2026Cond(st.k, st.n)
    \/ st.rule = "Buy"        /\ Acct(x)!BuyCond(st.k, st.n)
    \/ st.rule = "Declare"    /\ Acct(x)!DeclareCond(st.v)
    \/ st.rule = "Surrender"  /\ Acct(x)!SurrenderCond(st.y, st.b, st.k, st.n)
    \/ st.rule = "Repurchase" /\ Acct(x)!RepurchaseCond(st.b, st.k, st.n)
    \/ st.rule = "Advance"    /\ Acct(x)!AdvanceCond

Rule(x, st) ==
    \/ st.rule = "Authorise"  /\ Acct(x)!Authorise
    \/ st.rule = "Import"     /\ Acct(x)!Import(st.m, st.e)
    \/ st.rule = "ImportBases" /\ Acct(x)!ImportBases(st.m, st.e, st.h, st.a)
    \/ st.rule = "Buy2026" /\ Acct(x)!Buy2026(st.k, st.n)
    \/ st.rule = "Buy"        /\ Acct(x)!Buy(st.k, st.n)
    \/ st.rule = "Declare"    /\ Acct(x)!Declare(st.v)
    \/ st.rule = "Surrender"  /\ Acct(x)!Surrender(st.y, st.b, st.k, st.n)
    \/ st.rule = "Repurchase" /\ Acct(x)!Repurchase(st.b, st.k, st.n)
    \/ st.rule = "Advance"    /\ Acct(x)!Advance

ReplayInit ==
    \E k \in Indices :
        /\ sc = k
        /\ i = 0
        /\ Acct(Scenarios[k].settings)!Init

ReplayNext ==
    /\ i < Len(Steps)
    /\ IF Steps[i + 1].applied
       THEN \E k \in Indices : k = sc /\ Rule(Scenarios[k].settings, Steps[i + 1])
       ELSE UNCHANGED acctVars
    /\ i' = i + 1
    /\ sc' = sc

FirstYear == CHOOSE y \in ScenarioYears : \A z \in ScenarioYears : y <= z
State ==
    [year |-> year, period |-> period, authorised |-> authorised,
     surrenderedInPeriod |-> surrenderedInPeriod,
     years |-> [n \in 1..Len(Steps[1].state.years) |-> years[FirstYear + n - 1]],
     lots |-> {<<l[1], l[2], lots[l]>> : l \in {m \in ScenarioYears \X ScenarioKeys : lots[m] > 0}}]

ResultMatches ==
    \A k \in Indices :
        (k = sc /\ i < Len(Steps)) =>
            (Cond(Scenarios[k].settings, Steps[i + 1]) <=> Steps[i + 1].applied)

StateMatches == i > 0 => State = Steps[i].state
=============================================================================
