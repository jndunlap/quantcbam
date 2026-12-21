--------------------------- MODULE FixingCases -------------------------------
EXTENDS FixingMC

\* A published-only snapshot is valid. Reject only two empty input tables.
\* Keep this boundary separate from Fix: for X1 projecting a validated
\* snapshot down to its past may leave zero known auctions.
Empty == {Brief(Error("InvalidInput", "empty"))}
TableInit ==
    /\ Markets(mkt)
    /\ out = IF mkt.rows # {} \/ mkt.pubs # {} THEN CasesOut(mkt)
             ELSE [cbam |-> [p \in Asked |-> Empty],
                   auction |-> [p \in Periods |-> Empty],
                   dayPeriod |-> DayPeriods]
=============================================================================
