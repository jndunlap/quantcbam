--------------------------- MODULE Prepared ---------------------------
EXTENDS Integers, Sequences
\* Days 1..2 and 3..4 are two quarters. 5 is a report after year end.
\* One unit per row. Include repeated imports and out-of-order appends.
Rows == { [day |-> d, known |-> k, plan |-> p] :
           d \in 1..4, k \in 1..5, p \in BOOLEAN }
Eligible == {r \in Rows : ~r.plan \/ r.known < r.day}
Opening(d) == IF d <= 2 THEN 1 ELSE 3
Max(a,b) == IF a > b THEN a ELSE b
Bit(b) == IF b THEN 1 ELSE 0
CONSTANT ExpireLate
VARIABLES log, delta, prior, annual
Zero == [d \in 1..5 |-> 0]
Init == /\ log = <<>>
        /\ delta = Zero /\ prior = Zero /\ annual = Zero
Add(r) ==
    LET seen == Max(r.day,r.known)
        start == IF r.plan THEN Max(Opening(r.day),r.known) ELSE seen
    IN /\ log' = Append(log,r)
       /\ delta' = [d \in 1..5 |-> delta[d] + Bit(d=start) - Bit(r.plan /\ d=r.day + (IF ExpireLate THEN 1 ELSE 0))]
       /\ prior' = [d \in 1..5 |-> prior[d] + Bit(~r.plan /\ r.day < 3 /\ d=Max(3,seen))]
       /\ annual' = [d \in 1..5 |-> annual[d] + Bit(~r.plan /\ d=seen)]
Next == Len(log) < 3 /\ \E r \in Eligible : Add(r)
RECURSIVE Sum(_,_)
Sum(f,n) == IF n=0 THEN 0 ELSE f[n]+Sum(f,n-1)
Actual(r,d) == ~r.plan /\ r.known <= d /\ r.day <= d
Expected(r,d) == Actual(r,d) \/ (r.plan /\ r.known <= d /\ d < r.day /\ Opening(d)=Opening(r.day))
Replay == /\ \A d \in 1..4 :
               /\ Sum(delta,d) = Sum([i \in DOMAIN log |-> Bit(Expected(log[i],d))],Len(log))
               /\ Sum(prior,d) = Sum([i \in DOMAIN log |-> Bit(Actual(log[i],d) /\ log[i].day < Opening(d))],Len(log))
          /\ \A d \in 1..5 :
               Sum(annual,d) = Sum([i \in DOMAIN log |-> Bit(Actual(log[i],d))],Len(log))
=======================================================================
