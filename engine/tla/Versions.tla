-------------------------- MODULE Versions --------------------------
EXTENDS Integers, Sequences, FiniteSets
CONSTANT Fault
VARIABLE log
Rows == {[account |-> a, key |-> k, known |-> d, value |-> v] :
           a \in 1..2, k \in 1..2, d \in 1..2, v \in 0..1}
Init == log = <<>>
Same(i,j) == log[i].account = log[j].account /\ log[i].key = log[j].key
Next == /\ Len(log) < 3
        /\ \E r \in Rows :
            /\ \A i \in DOMAIN log :
                 <<r.account,r.key,r.known>> # <<log[i].account,log[i].key,log[i].known>>
            /\ log' = Append(log,r)
\* Cached interval ends when the next version becomes known, including
\* a tombstone (zero). Faults omit account identity or keep a stale row.
Later(i) == {j \in DOMAIN log : log[j].known > log[i].known
             /\ log[j].key = log[i].key
             /\ (Fault = 1 \/ log[i].account = log[j].account)
             /\ (Fault # 2 \/ log[j].value # 0)}
Visible(a,d) == {i \in DOMAIN log : log[i].account = a /\ log[i].value # 0
                /\ log[i].known <= d /\ \A j \in Later(i) : d < log[j].known}
\* Independent replay: select the maximum known date per account and key,
\* then apply a withdrawal.
Winner(a,k,d) ==
    LET pool == {i \in DOMAIN log : log[i].account=a /\ log[i].key=k /\ log[i].known<=d}
    IN {i \in pool : log[i].value=1 /\ \A j \in pool : log[j].known<=log[i].known}
Isolation == \A a,d \in 1..2 : Visible(a,d) = Winner(a,1,d) \cup Winner(a,2,d)
\* Day-level projections of C4 and D4. The underlying period machine
\* deliberately groups January and February together. Check the opening
\* independently and compare headroom with feasible whole returns.
CanBuy(d) == d >= (IF Fault = 3 THEN 20270131 ELSE 20270201)
Opening == log = <<>> => CanBuy(20270201) /\ CanBuy(20270202) /\ \neg CanBuy(20270131)
Room(b,c,r,d) == IF d >= 20291101 THEN 0
                  ELSE (IF Fault = 4 \/ c < b THEN c ELSE b) - r
Headroom == log = <<>> =>
    \A b,c \in 0..3 : \A r \in 0..b, d \in {20291031,20291101,20291102} :
        r <= c => Room(b,c,r,d) =
            Cardinality({n \in 1..b : n+r <= b /\ n+r <= c /\ d <= 20291031})
=====================================================================
