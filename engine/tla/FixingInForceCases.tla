------------------------- MODULE FixingInForceCases -------------------------
(***************************************************************************)
(* Every holiday set of FixingInForce.tla within its bounds, with what the *)
(* rule gives under the configuration's choices of OPEN 6: the publication *)
(* day of every week's price, and the week whose price a purchase pays on  *)
(* every day of the window. FixingInForceCases.cfg (raise, strict) and     *)
(* FixingInForceCasesRoll.cfg (roll_forward, until_next) between them take *)
(* every value of both choices, and check the properties of their choice   *)
(* on the same states, so the values dumped are values that passed them.  *)
(* engine/tools/fixing_small_cases.py writes the dumps to                  *)
(* engine/crates/euets-fixing/tests/data/FixingInForceCases.tsv, and       *)
(* tests/tlc_cases.rs (replay_in_force) asks WorkingDays::publication_day  *)
(* and verifies in_force_week and the strict sale dates.                   *)
(***************************************************************************)
EXTENDS FixingInForce
VARIABLE out

Outcomes ==
    [pub |-> [w \in 1..(NWeeks - 1) |-> Publication(w)],
     dates |-> [d \in Window |-> IF Reading = "strict" /\ InForce(d) # {}
                                 THEN SaleDates(Purchase(d)) ELSE "MissingFixing"],
     buy |-> [d \in Window |-> Purchase(d)]]

CasesInit == Init /\ out = Outcomes
CasesNext == UNCHANGED <<hol, out>>
=============================================================================
