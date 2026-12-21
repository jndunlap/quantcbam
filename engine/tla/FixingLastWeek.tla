--------------------------- MODULE FixingLastWeek ---------------------------
(***************************************************************************)
(* The last week to buy before a quarter-end holding check, as             *)
(* euets-fixing's last_week_of_quarter has it (holding.rs): a decision     *)
(* taken once a week on day d is the last that can still buy before the    *)
(* check at the end of d's quarter when every later weekly decision day up *)
(* to the quarter end (d + 7, d + 14, ...) is a Commission holiday. With   *)
(* no holidays that is the quarter-end day and the six days before it.     *)
(* False before 2027, when there is no holding check (reference/account.md, *)
(* R7; Reg. Art. 22(2)). A convention for a weekly decision, not a rule    *)
(* of the regulation.                                                      *)
(*                                                                         *)
(* Days are numbered from 1; engine/tools/fixing_small_cases.py says which *)
(* real date each is and checks FirstDay2027 and QuarterEnds against them. *)
(* The holidays are the state; out is the flag for every day, and the      *)
(* properties read it there. The dump is replayed through the Rust by      *)
(* tests/tlc_cases.rs (replay_last_week).                                  *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
    NDays,              \* the timeline is days 1..NDays
    FirstDay2027,       \* the day that is 1 January 2027
    QuarterEnds,        \* the last day of every quarter that holds a day of the timeline
    HolidayCandidates   \* the days that may be holidays; every subset is a state

ASSUME /\ HolidayCandidates \subseteq 1..NDays
       /\ \A d \in 1..NDays : \E q \in QuarterEnds : q >= d

VARIABLES hol, out

Days == 1..NDays
\* The end of the quarter holding d.
QEnd(d) == CHOOSE q \in QuarterEnds : q >= d /\ \A r \in QuarterEnds : r >= d => q <= r

\* The rule.
LastWeek(d) ==
    /\ d >= FirstDay2027
    /\ \A k \in 1..((QEnd(d) - d) \div 7) : d + 7 * k \in hol

Init == hol \in SUBSET HolidayCandidates /\ out = [d \in Days |-> LastWeek(d)]
Next == UNCHANGED <<hol, out>>

----------------------------------------------------------------------------
\* Properties, stated from the words, not from LastWeek.

\* L1. Nothing before 2027: there is no holding check to buy for.
L1_NoneBefore2027 == \A d \in Days : d < FirstDay2027 => ~out[d]

\* L2. With no holiday between d and its quarter end, d is the last week
\* exactly when it is the quarter-end day or one of the six days before it.
L2_LastSevenDays ==
    \A d \in Days :
        (d >= FirstDay2027 /\ \A e \in hol : e <= d \/ e > QEnd(d)) =>
            (out[d] <=> QEnd(d) - d < 7)

\* L3. A desk that decides every seventh day and cannot decide on a holiday:
\* of its open decision days in a quarter, the flag is up on exactly one,
\* the latest. Checked for every such chain of days inside the timeline:
\* its first day is in the first seven days of a 2027 quarter.
Chain(s) == {e \in s..QEnd(s) : (e - s) % 7 = 0}
ChainStarts ==
    {s \in Days : /\ s >= FirstDay2027 /\ QEnd(s) <= NDays
                  /\ (s - 7 < FirstDay2027 \/ QEnd(s - 7) # QEnd(s))}
L3_FlagOnTheLastOpenDecision ==
    \A s \in ChainStarts :
        LET open == Chain(s) \ hol IN
        \A e \in open : out[e] <=> \A f \in open : f <= e

\* L4. Once up, the flag stays up for the rest of a decision chain.
L4_StaysUp ==
    \A d \in Days : (out[d] /\ d + 7 <= QEnd(d) /\ d + 7 <= NDays) => out[d + 7]
=============================================================================
