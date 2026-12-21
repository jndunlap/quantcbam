---------------------------- MODULE FixingTiming ----------------------------
\* Day 1 is Monday 1 March 2027. Sales have opened throughout this replay.
\* The same decision on each day, clearing after 0, 1 or 2 working days.
\* With a lag, the order waits for the first day it is valid under C(2026) 8367
\* Art. 13(1): placed and paid in one sale window (R-26).
EXTENDS FixingInForce

VARIABLE answers
Decisions == 15..31
Lags == 0..2
QuarterEnd == 31

RECURSIVE Fill(_, _)
Fill(d, n) == IF n = 0 THEN d ELSE FirstWorkingDayAfter(Fill(d, n-1))

\* A later quote might never start if a publication week is closed.
Change(w) == Min({From(v) : v \in {i \in (w+1)..(NWeeks-2) : From(i) <= To(i)}})
Order(d, f) == \E w \in InForce(d) : f <= To(w)
\* The day decision d's order goes in: d, or the first later working day whose
\* fill is in its sale window; 0 if none by quarter end. Lag 0 is the same-day
\* convention, without the test.
Placed(d, n) ==
    LET ok == {p \in d..QuarterEnd : (p = d \/ Working(p)) /\ Order(p, Fill(p, n))}
    IN IF n = 0 THEN d ELSE IF ok = {} THEN 0 ELSE Min(ok)
CanBuy(d, n) == Placed(d, n) # 0 /\ Fill(Placed(d, n), n) <= QuarterEnd
Last(d, n) ==
    /\ CanBuy(d, n)
    /\ \A k \in 1..((QuarterEnd-d) \div 7) :
         d+7*k \in hol \/ ~CanBuy(d+7*k, n)

TimingInit ==
    /\ Init
    /\ answers = [d \in Decisions |->
        [change |-> IF InForce(d) = {} THEN 0 ELSE Change(Purchase(d)),
         lag |-> [n \in Lags |->
           [fill |-> Fill(d,n), valid |-> Order(d, Fill(d,n)),
            placed |-> Placed(d,n), last |-> Last(d,n)]]]]
TimingNext == UNCHANGED <<hol, answers>>

\* Independent checks count open days, compare prices in force at the two
\* endpoints and look for any earlier replacement or later feasible decision.
Count(d, f) == Cardinality({x \in (d+1)..f : Working(x)})
\* An order placed on p (d itself or a later working day) whose payment, n open
\* days on, is paid at a price in force on p as well.
Good(d, p, n) ==
    /\ p = d \/ Working(p)
    /\ \E x \in (p+1)..(p+14) : Working(x) /\ Count(p, x) = n /\ InForce(p) \cap InForce(x) # {}
\* Decision d can still buy: some such order is paid by quarter end.
Buys(d, n) ==
    n = 0 \/ \E p \in d..QuarterEnd : \E x \in (p+1)..QuarterEnd :
        (p = d \/ Working(p)) /\ Working(x) /\ Count(p, x) = n /\ InForce(p) \cap InForce(x) # {}
T7_Clearing ==
    \A d \in Decisions : \A n \in Lags :
        LET a == answers[d].lag[n] IN
        /\ IF n = 0 THEN a.fill = d
           ELSE a.fill > d /\ Working(a.fill) /\ Count(d, a.fill) = n
        /\ a.valid = (InForce(d) \cap InForce(a.fill) # {})
        /\ IF n = 0 THEN a.placed = d
           ELSE IF a.placed = 0 THEN ~\E p \in d..QuarterEnd : Good(d, p, n)
           ELSE /\ a.placed \in d..QuarterEnd /\ Good(d, a.placed, n)
                /\ \A p \in d..(a.placed - 1) : ~Good(d, p, n)
        /\ a.last = (Buys(d,n) /\ ~\E e \in (d+1)..QuarterEnd :
                     (e-d) % 7 = 0 /\ e \notin hol /\ Buys(e,n))

T8_FirstChange ==
    \A d \in Decisions :
        LET c == answers[d].change
            different(x) == InForce(x) \ InForce(d) # {}
        IN IF InForce(d) = {} THEN c = 0
           ELSE /\ c > d /\ c \in Days /\ different(c)
                /\ \A x \in (d+1)..(c-1) : ~different(x)

\* A tempting mistake: the last week's order goes in on the decision
\* day. Violated: with no holidays, Monday 22nd's order waits for Tuesday 23rd.
T10_PlaceOnDecisionDay ==
    \A d \in Decisions : \A n \in Lags :
        answers[d].lag[n].last => answers[d].lag[n].placed = d

\* A tempting mistake: a payment on the change day is still timely.
T9_AllowChangeDay ==
    \A d \in Decisions : \A n \in Lags :
        answers[d].lag[n].fill = answers[d].change => answers[d].lag[n].valid
=============================================================================
