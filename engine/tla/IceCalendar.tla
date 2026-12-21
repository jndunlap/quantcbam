------------------------------ MODULE IceCalendar ------------------------------
(***************************************************************************)
(* The ICE Endex EUA contract dates, as a machine that works them out one  *)
(* step at a time, and the properties the dates must have, stated without  *)
(* the steps.                                                              *)
(*                                                                         *)
(* Futures (ICE Endex spec 197): "the last Monday of the contract month.   *)
(* However, if the last Monday is a UK Bank Holiday or there is a UK Bank  *)
(* Holiday in the 4 days following the last Monday, the last day of        *)
(* trading will be the penultimate Monday." ICE's published calendar takes *)
(* the step again while the Monday it reaches has the same problem (Mar27: *)
(* 15 March; Dec29: 17 December). StepRepeats = TRUE is that reading;      *)
(* FALSE is the spec's words taken literally, one step at most.            *)
(*                                                                         *)
(* Options (spec 71090500): expire three UK business days before the last  *)
(* trading day of the futures month of the same name.                      *)
(*                                                                         *)
(* The holidays are a frozen table, IceCalendarData.tla. The calendar      *)
(* arithmetic is Dates.                                                    *)
(***************************************************************************)
EXTENDS Integers, FiniteSets, Dates, IceCalendarData

CONSTANTS
    Months,       \* contract months to work out, as <<year, month>>
    Lookahead,    \* the spec's "4 days following"
    OptionDays,   \* the options' "three UK business days"
    StepRepeats   \* step back again while the rule still fails (ICE's calendar)

VARIABLES
    contract,     \* the contract month, <<year, month>>
    monday,       \* the candidate last trading day, then the last trading day
    steps,        \* weeks stepped back so far
    oe,           \* the option expiry, while it is worked out and after
    left,         \* business days still to count back
    phase         \* "futures", "option", "done"

vars == <<contract, monday, steps, oe, left, phase>>

HolidayDays == {Day(r[1], r[2], r[3]) : r \in HolidayRows}
Min(S) == CHOOSE x \in S : \A y \in S : x <= y
Max(S) == CHOOSE x \in S : \A y \in S : x >= y
TableFirst  == Day(Min(HolidayTableYears), 1, 1)
TableLast   == Day(Max(HolidayTableYears), 12, 31)

IsHoliday(n) == n \in HolidayDays
Business(n)  == Weekday(n) < 5 /\ ~IsHoliday(n)
LastMonday(c) == MonthEnd(c[1], c[2]) - Weekday(MonthEnd(c[1], c[2]))
Fails(n) == IsHoliday(n) \/ \E k \in 1..Lookahead : IsHoliday(n + k)

Init ==
    /\ contract \in Months
    /\ monday = LastMonday(contract)
    /\ steps = 0
    /\ oe = 0
    /\ left = OptionDays
    /\ phase = "futures"

StepBack ==
    /\ phase = "futures"
    /\ Fails(monday)
    /\ (StepRepeats \/ steps = 0)
    /\ monday' = monday - 7
    /\ steps' = steps + 1
    /\ UNCHANGED <<contract, oe, left, phase>>

Settle ==
    /\ phase = "futures"
    /\ ~(Fails(monday) /\ (StepRepeats \/ steps = 0))
    /\ phase' = "option"
    /\ oe' = monday
    /\ UNCHANGED <<contract, monday, steps, left>>

CountBack ==
    /\ phase = "option"
    /\ left > 0
    /\ oe' = oe - 1
    /\ left' = IF Business(oe - 1) THEN left - 1 ELSE left
    /\ UNCHANGED <<contract, monday, steps, phase>>

Finish ==
    /\ phase = "option"
    /\ left = 0
    /\ phase' = "done"
    /\ UNCHANGED <<contract, monday, steps, oe, left>>

Done == phase = "done" /\ UNCHANGED vars

Next == StepBack \/ Settle \/ CountBack \/ Finish \/ Done
Spec == Init /\ [][Next]_vars /\ WF_vars(Next)

----------------------------------------------------------------------------
\* What the dates must be, written from the contract specifications' words
\* and not from the steps above: four days after a Monday are Tuesday to
\* Friday; three business days.

MonthDays(c) == MonthStart(c[1], c[2])..MonthEnd(c[1], c[2])
Good(n) == \A k \in 0..4 : ~IsHoliday(n + k)
GoodMondays(c) == {n \in MonthDays(c) : Weekday(n) = 0 /\ Good(n)}

\* I1: every contract month has a Monday the rule can stop at.
I1_SomeGoodMonday == GoodMondays(contract) # {}

\* I2: the last trading day is a Monday of the contract month, a UK business
\* day, with no UK holiday in the four days after it.
I2_LastTradingDayValid ==
    phase = "done" =>
        /\ Weekday(monday) = 0
        /\ monday \in MonthDays(contract)
        /\ Business(monday)
        /\ Good(monday)

\* I3: it is the latest such Monday: every later Monday of the month fails.
\* With I2 this makes it the one last trading day of the month.
I3_LastTradingDayLatest ==
    phase = "done" => \A n \in GoodMondays(contract) : n <= monday

\* I4: the option expires on a business day with exactly three business
\* days from it up to the day before the last trading day.
I4_OptionExact ==
    phase = "done" =>
        /\ oe < monday
        /\ Business(oe)
        /\ Cardinality({n \in oe..(monday - 1) : Business(n)}) = 3

\* I5: every day looked at is inside the holiday table, so no answer rests on
\* a day the table does not cover.
I5_InsideTable ==
    /\ monday >= TableFirst /\ monday + 4 <= TableLast
    /\ (phase # "futures" => oe >= TableFirst)

\* I6: the dates ICE has published (ice.com, read 18 Dec 2026).
I6_AsPublished ==
    phase = "done" =>
        /\ contract \in DOMAIN PublishedFutures => monday = DayOf(PublishedFutures[contract])
        /\ contract \in DOMAIN PublishedOptions => oe = DayOf(PublishedOptions[contract])

Inv == I1_SomeGoodMonday /\ I2_LastTradingDayValid /\ I3_LastTradingDayLatest
       /\ I4_OptionExact /\ I5_InsideTable /\ I6_AsPublished

\* L1: every contract month's dates are worked out (the machine terminates).
L1_Terminates == <>(phase = "done")
=============================================================================
