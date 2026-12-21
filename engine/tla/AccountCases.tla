----------------------------- MODULE AccountCases -----------------------------
(***************************************************************************)
(* The account's answers to the questions the public functions answer,     *)
(* at every reachable state within the bounds of AccountCases.cfg. It adds *)
(* two variables to AccountMC and changes none of its steps. It leaves out *)
(* the steps no function reads (surrender, the 2026 class, authorisation): *)
(* only imports,                                                            *)
(* purchases, declarations, sell-backs and time move the answers.           *)
(*                                                                         *)
(*   log      the mass and holding base imported in each year and period   *)
(*            so far: the dated imports a function is given;               *)
(*   answers  what the machine says after the step, evaluated by the       *)
(*            machine's own definitions (Account.tla):                      *)
(*              need   the holding the check at the end of this quarter     *)
(*                     asks for (D3, R7): required_holding                  *)
(*              liable, due, holding  per year (D1, D2): surrender_due      *)
(*              cap, bought, returned  per purchase year (D4):              *)
(*                     repurchase_cap, and through due and cap,             *)
(*                     holding_split (section 11)                           *)
(*                                                                         *)
(* engine/tools/account_cases.py dumps the graph with warpspec and writes   *)
(* each state as a case; euets-fixing's tests/account_cases.rs replays     *)
(* every case through the functions. The answers are functions of the      *)
(* state, so they add no state; the log adds the period of each import.     *)
(***************************************************************************)
EXTENDS AccountMC

CONSTANT ImportYear  \* the one year with imports

VARIABLES log, answers

Answers ==
    [need     |-> HoldingNeed,
     liable   |-> [y \in Years |-> Liable(y)],
     due      |-> [y \in Years |-> Due(y)],
     holding  |-> [y \in Years |-> years[y].holding],
     declared |-> [y \in Years |-> years[y].declared],
     verified |-> [y \in Years |-> years[y].verified],
     cap      |-> [y \in Years |-> RepurchaseCap(y)],
     bought   |-> [y \in Years |-> years[y].bought],
     returned |-> [y \in Years |-> OrdinaryReturned(y)]]

NoImports == [y \in Years |-> [i \in 1..5 |-> [mass |-> 0, holding |-> 0]]]

Imported ==
    [log EXCEPT ![year][PeriodIndex(period)] =
        [mass |-> @.mass + years'[year].mass - years[year].mass,
         holding |-> @.holding + years'[year].holding - years[year].holding]]

\* Authorised from the start: authorisation changes no answer, only the flags.
CasesInit ==
    /\ year = FirstImportYear /\ period = "Q1" /\ authorised = TRUE
    /\ years = [y \in Years |-> NewYear] /\ lots = [l \in LotIds |-> 0]
    /\ surrenderedInPeriod = 0
    /\ log = NoImports /\ answers = Answers
\* Imports in ImportYear only: each function's answer for a year reads that year's imports
\* alone (euets-fixing's answers_for_a_year_ignore_imports_of_other_years). One configuration
\* for each import year, so the years' choices do not multiply.
CasesSteps == Rest \/ (year = ImportYear /\ ImportSome) \/ BuySome \/ DeclareSome \/ RepurchaseSome \/ Advance
CasesNext == CasesSteps /\ log' = Imported /\ answers' = Answers'
CasesSpec == CasesInit /\ [][CasesNext]_<<vars, log, answers>>
=============================================================================
