----------------------------- MODULE AccountLive -----------------------------
(***************************************************************************)
(* Progress of the certificate account: what must happen eventually, not   *)
(* only what must never happen. The machine is Account.tla, with the       *)
(* bounds and the restricted declarants of AccountMC.tla, unchanged. Only   *)
(* fairness is added, and each assumption is stated:                       *)
(*                                                                         *)
(*   Any declarant (LiveSpec): time passes. Advance is weakly fair: it is   *)
(*   always enabled before the horizon, so a run cannot stall in one       *)
(*   period for ever. Nothing is assumed of the declarant: it may never    *)
(*   declare, buy or surrender.                                            *)
(*                                                                         *)
(*   The minimal compliant declarant of section 8 (MinimalLive): it keeps  *)
(*   acting (MinimalNext weakly fair), and if it is able to move on        *)
(*   compliantly without a break, it does (CompliantAdvance weakly fair).  *)
(*   Weak fairness is enough: purchases are bounded by MaxBought, so it    *)
(*   cannot buy and sell back for ever and disable the step in between.    *)
(*                                                                         *)
(* The horizon is the last period of the last year: nothing after it.      *)
(***************************************************************************)
EXTENDS AccountMC

LiveSpec    == MCSpec /\ WF_vars(Advance)
MinimalLive == MinimalSpec /\ WF_vars(MinimalNext) /\ WF_vars(CompliantAdvance)

End == year = LastYear /\ period = "Q4b"

\* A1: no reachable state stops the year from turning; the run reaches the horizon.
A1_TimeTurns == <>End

\* A2: every liable year whose deadline falls inside the horizon closes: its
\* deadline passes, with the shortfall recorded equal to what is still due.
\* Asked from every state before the deadline: a surrender after it (R5)
\* leaves the shortfall as it was, so the two need not agree later. Not an
\* invariant of settled years: a run that stalls before the deadline, or
\* settles with another figure and is not then made to agree, fails it.
A2_LiableYearsClose ==
    \A y \in Years :
        y < LastYear =>
            (Liable(y) /\ ~years[y].settled
                ~> (years[y].settled /\ years[y].shortfall = Due(y) - years[y].surrendered))

\* A3: every certificate held from a lot that expires inside the horizon
\* leaves the account: surrendered, sold back or cancelled.
InHorizon(b) == IF b = Special THEN 2027 \in Years ELSE b + ExpiryLag <= LastYear
A3_LotsLeave ==
    \A l \in LotIds : InHorizon(l[1]) => (lots[l] > 0 ~> lots[l] = 0)

\* A4: the minimal compliant declarant settles every liable year in full,
\* and never gets stuck where it cannot move on compliantly (A1 under MinimalLive).
\* Stated of what was surrendered, not of the shortfall field that
\* CompliantAdvance itself constrains: a settlement that records no shortfall
\* while certificates are still due fails it.
A4_MinimalSettlesInFull ==
    \A y \in Years :
        y < LastYear =>
            (Liable(y) /\ ~years[y].settled ~> (years[y].settled /\ years[y].surrendered = Due(y)))
=============================================================================
