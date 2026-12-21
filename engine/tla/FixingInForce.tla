---------------------------- MODULE FixingInForce ----------------------------
(***************************************************************************)
(* When a weekly CBAM price is published, and on which days a purchase     *)
(* pays it. From reference/fixing.md, "Publication and the days a price    *)
(* applies" and OPEN 6:                                                    *)
(*                                                                         *)
(*   IR Art. 8(1): the weekly price is published "on the first working day *)
(*   ... of the calendar week which follows the relevant auctions."        *)
(*   Reg. Art. 21(2): "That price shall apply from the first working day   *)
(*   following that of its publication to the first working day of the     *)
(*   following calendar week."                                             *)
(*                                                                         *)
(* OPEN 6 has two separate choices, as euets-fixing has them:              *)
(*   ClosedWeek (WorkingDays::publication_day, ClosedWeek): when the whole *)
(*     publication week is closed, "raise" names no day, "roll_forward"    *)
(*     takes the next working day.                                         *)
(*   Reading (WorkingDays::in_force_week, Application): "strict" applies a *)
(*     price to the first working day of the next week, or to its Sunday   *)
(*     when that week has none, and never longer; "until_next" keeps it    *)
(*     until the next price applies. Both start from the scheduled         *)
(*     release (the first working day of the week after the auctions):     *)
(*     in_force_week does not roll a closed week forward.                  *)
(*                                                                         *)
(* The default returns a named refusal where an interval or working day   *)
(* cannot be identified. No calendar data is built into either library.   *)
(* This module checks the rule itself, for every set of Commission         *)
(* holidays within the bounds: the holidays are the state. The properties  *)
(* T1 to T4 and U1 are stated from the words above with quantifiers over   *)
(* days, not with the operators PubDay, From and To they check.            *)
(* FixingInForceCases.tla dumps Publication and Purchase for every holiday *)
(* set, and tests/tlc_cases.rs replays them through euets-fixing.          *)
(*                                                                         *)
(* Days are numbered from 1, a Monday. Week w holds days 7(w-1)+1 to 7w.   *)
(* A working day is Monday to Friday and not a holiday (Regulation         *)
(* 1182/71 Art. 2: the Commission publishes its holidays each year).       *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
    NWeeks,             \* weeks on the timeline
    HolidayCandidates,  \* the weekdays that may be holidays; every subset is a state
    ClosedWeek,         \* "raise" or "roll_forward": a publication week with no working day
    Reading             \* "strict" or "until_next": the days a price applies

ASSUME /\ ClosedWeek \in {"raise", "roll_forward"}
       /\ Reading \in {"strict", "until_next"}
       /\ NWeeks >= 5

VARIABLE hol    \* the Commission's holidays

Days == 1..(7 * NWeeks)
Never == 7 * NWeeks + 100           \* a day that does not come
WeekOf(d) == (d - 1) \div 7 + 1
Weekday(d) == (d - 1) % 7           \* 0 is Monday, 6 is Sunday
Working(d) == Weekday(d) < 5 /\ d \notin hol
Min(S) == IF S = {} THEN Never ELSE CHOOSE x \in S : \A y \in S : x <= y
Max(S) == CHOOSE x \in S : \A y \in S : x >= y

\* The first working day after d, or Never. Walked day by day: a minimum of a
\* set of days costs TLC the square of its size, every time it is used.
RECURSIVE FirstWorkingDayAfter(_)
FirstWorkingDayAfter(d) ==
    IF d >= 7 * NWeeks THEN Never
    ELSE IF Working(d + 1) THEN d + 1 ELSE FirstWorkingDayAfter(d + 1)
FirstWorkingDayOfWeek(w) ==
    LET x == FirstWorkingDayAfter(7 * (w - 1)) IN IF x <= 7 * w THEN x ELSE Never

\* IR Art. 8(1): the price of the auctions of week w is released on the
\* first working day of week w + 1. The application interval starts from it.
Release(w) == FirstWorkingDayOfWeek(w + 1)
\* The publication day the library names (publication_day).
PubDay(w) == IF ClosedWeek = "roll_forward" THEN FirstWorkingDayAfter(7*w) ELSE Release(w)
From(w) == FirstWorkingDayAfter(Release(w))
\* Never is a sentinel, not permission to apply a quote indefinitely.
\* Strict limits the old interval to the end of the following week.
To(w) ==
    LET last == FirstWorkingDayOfWeek(w + 2)
    IN IF Reading = "until_next" THEN Min({From(v) : v \in (w+1)..NWeeks}) - 1
       ELSE IF last = Never THEN 7 * (w + 2) ELSE last
InForce(d) == {w \in 1..NWeeks : From(w) <= d /\ d <= To(w)}
Publication(w) == IF PubDay(w) = Never THEN "MissingFixing" ELSE PubDay(w)
Purchase(d) == IF InForce(d) = {} THEN "MissingFixing"
               ELSE CHOOSE w \in InForce(d) : TRUE

\* In the strict replay day 1 is 11 January 2027. Art. 20(1) opens
\* sales on 1 February (day 22). A quote can predate the platform.
Opening == 22
\* As-if replay runs the same strict calendar on dates before 2027.
\* Its configuration replaces Opening with day 1, leaving live runs alone.
ReplayOpening == 1
SaleDates(w) ==
    [published |-> Release(w),
     first |-> IF To(w) < Opening THEN 0 ELSE Max({Opening, From(w)}),
     last |-> IF To(w) < Opening THEN 0 ELSE To(w)]

\* The days the properties speak of: weeks 3 to NWeeks - 1. A price is
\* published in the week after its own and replaced in the week after that,
\* so every day of these weeks has its price's whole life on the timeline.
Window == {d \in Days : 3 <= WeekOf(d) /\ WeekOf(d) <= NWeeks - 1}

Init == hol \in SUBSET HolidayCandidates
Next == UNCHANGED hol

----------------------------------------------------------------------------
\* The words, with quantifiers over days. IsFirstWorking(x, w): x is the
\* first working day of week w. ReleasedBy(w, d): the price of week w was
\* published before day d (on the first working day of week w + 1).
IsFirstWorking(x, w) ==
    /\ WeekOf(x) = w /\ Working(x)
    /\ \A y \in Days : (WeekOf(y) = w /\ y < x) => ~Working(y)
ReleasedBy(w, d) == \E x \in Days : WeekOf(x) = w + 1 /\ Working(x) /\ x < d
\* "From the first working day following that of its publication": a working
\* day after the publication and on or before d.
Started(w, d) ==
    \E x \in Days : IsFirstWorking(x, w + 1) /\ \E e \in Days : x < e /\ e <= d /\ Working(e)
\* d is the first working day of its week, and the week before has none.
AfterClosedWeek(d) ==
    IsFirstWorking(d, WeekOf(d)) /\ \A y \in Days : WeekOf(y) = WeekOf(d) - 1 => ~Working(y)

\* Properties.

\* T1. A purchase on a working day pays at most one price, and exactly one
\* unless the strict reading leaves it without: on the first working day of
\* a week that follows a week with no working day (no price was released in
\* it, and the price before it has run out).
T1_OnePriceEachWorkingDay ==
    \A d \in Window : Working(d) =>
        /\ Cardinality(InForce(d)) <= 1
        /\ (Reading = "until_next" \/ ~AfterClosedWeek(d)) => Cardinality(InForce(d)) = 1

\* T2. The price a purchase pays was published (on the first working day of
\* the week after its auctions) before the day of purchase, and a working
\* day after the publication has come: never on the day itself, never after.
T2_PublishedBeforeApplied ==
    \A d \in Window : \A w \in InForce(d) : Started(w, d)

\* T3. On a working day it is the latest price published before that day: no
\* later week's price was released before d. (On a holiday after a release
\* the new price has not started, as Art. 21(2) says.)
T3_LatestPublished ==
    \A d \in Window : Working(d) => \A w \in InForce(d) :
        ~\E v \in (w+1)..NWeeks : ReleasedBy(v, d)

\* T4. Where neither the week after the auctions nor the one after it holds a
\* holiday: published on that Monday, paid from the Tuesday to the next
\* Monday (what earliest_publication gives), and on no other day.
T4_NoHolidaysMondayToMonday ==
    \A w \in 1..(NWeeks - 2) :
        (\A d \in Days : WeekOf(d) \in {w + 1, w + 2} => d \notin hol) =>
            /\ PubDay(w) = 7 * w + 1
            /\ \A d \in Window : (w \in InForce(d)) <=> (7 * w + 2 <= d /\ d <= 7 * w + 8)

\* The strict reading's end: "to the first working day of the following
\* calendar week", and never past that week's Sunday.
T5_StrictEnd ==
    Reading = "strict" =>
        \A d \in Window : \A w \in InForce(d) :
            /\ WeekOf(d) <= w + 2
            /\ \A y \in Days : (WeekOf(y) = w + 2 /\ y < d) => ~Working(y)

----------------------------------------------------------------------------
\* Check both ends against working days, including a fully closed week.
\* A price expiring before opening has no payable days (both zero).
CorrectDates(w, dates) ==
    LET p == dates.published
        start == CHOOSE s \in Days : Working(s) /\ s > p /\
                   \A x \in (p+1)..(s-1) : ~Working(x)
        end == IF \E y \in Days : WeekOf(y) = w+2 /\ Working(y)
               THEN CHOOSE y \in Days : IsFirstWorking(y, w+2)
               ELSE 7 * (w+2)
    IN /\ IsFirstWorking(p, w+1)
       /\ IF end < Opening THEN dates.first = 0 /\ dates.last = 0
          ELSE /\ dates.last = end
               /\ dates.first = IF start < Opening THEN Opening ELSE start

T6_SaleDates ==
    \A d \in Window : \A w \in InForce(d) : CorrectDates(w, SaleDates(w))

\* The replay must never clip a payment window to the statutory opening.
T7_ReplayWindow ==
    \A d \in Window : \A w \in InForce(d) :
        /\ SaleDates(w).first <= d
        /\ d <= SaleDates(w).last
        /\ SaleDates(w).first > SaleDates(w).published

\* Deliberate mistake: offer a January quote before sales open.
T6_UnclippedStart ==
    \A d \in Window : \A w \in InForce(d) :
        CorrectDates(w, [SaleDates(w) EXCEPT !.first = From(w)])

\* A holiday calendar cannot guarantee the existence of a first working day.
\* (Never stands for the named refusal: Publication(w) is "MissingFixing".)
\* U1: the publication day is the first working day of the week after the
\* auctions, or under raise a named refusal exactly when that week has none;
\* under roll_forward it is the first working day after the week of the
\* auctions, whichever week that is.
U1_PublicationOrClosed ==
    \A w \in 1..(NWeeks - 1) : LET x == PubDay(w) IN
        IF ClosedWeek = "raise"
        THEN IF \E y \in Days : WeekOf(y) = w + 1 /\ Working(y)
             THEN x \in Days /\ IsFirstWorking(x, w + 1)
             ELSE x = Never
        ELSE IF \E y \in Days : y > 7 * w /\ Working(y)
             THEN /\ x \in Days /\ x > 7 * w /\ Working(x)
                  /\ \A y \in Days : (7 * w < y /\ y < x) => ~Working(y)
             ELSE x = Never
U2_PriceOrGap ==
    \A d \in Window :
        LET candidates == {w \in 1..NWeeks :
              /\ WeekOf(d) - w \in {1, 2}
              /\ \E x \in Days : Working(x) /\ Release(w) < x /\ x <= d
              /\ ~\E x \in Days : WeekOf(x) = w+2 /\ Working(x) /\ x < d}
        IN IF candidates = {} THEN Purchase(d) = "MissingFixing"
           ELSE candidates = {Purchase(d)} /\ candidates = InForce(d)

\* Stronger existence claims are false. Separate diagnostic configurations
\* keep their counterexamples.
\* U1. Every week's price gets a publication day. Fails under raise when the
\* holidays fill the working days of a whole week, as a year-end closure
\* from 24 December to 1 January can: "the first working day of the
\* calendar week" does not exist, and the text says nothing more.
U1_EveryPriceIsPublished == \A w \in 1..(NWeeks - 1) : PubDay(w) # Never

\* U2. Every day, working or not, has exactly one price. Fails under strict:
\* when the working day after a publication is not the next calendar day
\* (a publication on a Friday, or before a holiday), the days in between
\* are after the old price's last day and before the new price's first.
\* Holds under until_next.
U2_OnePriceEveryDay ==
    \A d \in Window : Cardinality(InForce(d)) = 1

\* U3. The price paid is never more than two weeks old: it is the price of
\* the week before the purchase or the one before that. Holds under strict;
\* fails under until_next, which keeps a price across a closed week.
U3_AtMostTwoWeeksOld ==
    \A d \in Window : \A w \in InForce(d) : WeekOf(d) - w \in {1, 2}
=============================================================================
