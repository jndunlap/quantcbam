------------------------------- MODULE Fixing -------------------------------
(***************************************************************************)
(* The price of a CBAM certificate as a rule, from reference/fixing.md     *)
(* (Regulation (EU) 2023/956 Article 21; Implementing Regulation (EU)      *)
(* 2025/2548, "IR"; Delegated Regulation (EU) 2023/2830, "DR"). It is what *)
(* engine/crates/euets-fixing computes, stated without                     *)
(* dates, decimals or floats: days are numbers, prices are whole cents,    *)
(* volumes are whole allowances, and the average is an exact fraction      *)
(* rounded once.                                                           *)
(*                                                                         *)
(* There is no machine here. A market is a value, and the fixing of a      *)
(* period under a market is an operator on it: Fix(p, m). FixingMC.tla     *)
(* lets the model checker walk every market within small bounds.           *)
(*                                                                         *)
(* A market m is a record:                                                 *)
(*   asof   the as-of day, end of day                                      *)
(*   rows   the auctions table the desk passes, whole history and          *)
(*          schedule: [day, plat, status, price, vol], status one of       *)
(*          "held" (has a clearing price), "cancelled", "scheduled"        *)
(*   pubs   official prices the desk passes: [period, price, on]; on = 0   *)
(*          means no publication day was given                             *)
(*                                                                         *)
(* An outcome is a record. status is "published", "computed", "carried",   *)
(* "forward" (no fixing yet: the period is not over, so the forward curve *)
(* is needed, which is not modelled; euets-fixing refuses it with          *)
(* MissingFixing and a "later as-of date" message) or "error", and then    *)
(* error is the name of the Rust ErrorKind.                                *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
    Cal,                \* the calendar: FixingCalendar.tla says what is in it
    Tie,                \* OPEN 1. "half_up" or "half_even": an average exactly on half a cent
    AllCancelledWeek,   \* OPEN 2. "carry" or "raise": a week whose auctions were all cancelled
    BoundaryWeek,       \* OPEN 3. "split", "by_end" or "by_start": which day of a period picks its rule version
    CarrySource,        \* OPEN 3. "reconstruct", "any_week" or "weekly_only": may a week of the quarterly era be carried from
    Finality,           \* OPEN 9. "calendar" or "period_end": when a period counts as over
    AllowGaps           \* Market(allow_gaps=...): TRUE skips the check for weeks with no auction row

ASSUME /\ Tie \in {"half_up", "half_even"}
       /\ AllCancelledWeek \in {"carry", "raise"}
       /\ BoundaryWeek \in {"split", "by_end", "by_start"}
       /\ CarrySource \in {"reconstruct", "any_week", "weekly_only"}
       /\ Finality \in {"calendar", "period_end"}
       /\ AllowGaps \in BOOLEAN

Days == 1..Cal.days
Horizon == Cal.days + 1          \* stands for any date after the timeline
Periods == DOMAIN Cal.kind
Weeks == {p \in Periods : Cal.kind[p] = "week"}
None == -1                       \* no price. Every price is above 0

----------------------------------------------------------------------------
\* Rule versions. FIXING.md, "Period": IR Art. 1(1) for 2026 (a quarter),
\* IR Art. 5(1) from 2027 (a week).

Covers(r, d) == r.from <= d /\ d <= r.to
RulesAt(d) == {r \in Cal.rules : Covers(r, d)}
RuleAt(d) == CHOOSE r \in RulesAt(d) : TRUE

\* The day of a period that picks its rule version. euets-fixing: the last day.
RuleDay(p) == IF BoundaryWeek = "by_start" THEN Cal.start[p] ELSE Cal.end[p]
RuleFor(p) == RuleAt(RuleDay(p))

\* The periods that have an official price: a quarter under the quarterly
\* version, a week under the weekly version.
Official == {p \in Periods : RulesAt(RuleDay(p)) # {} /\ RuleFor(p).granularity = Cal.kind[p]}

\* The periods a caller may ask CBAM for in this model: every week, and the
\* quarters with an official price. (A later quarter is an average of weekly
\* prices, OPEN 7, which is not modelled.)
Asked == Weeks \cup {p \in Official : Cal.kind[p] = "quarter"}

\* CBAM["2027-01-03"]: the quarter or week that holds the day, by the version in force on it.
DayPeriod(d) == IF RuleAt(d).granularity = "quarter" THEN Cal.quarterOf[d] ELSE Cal.weekOf[d]

----------------------------------------------------------------------------
\* What the market knows. market.py: the as-of day is end of day; a row dated
\* after it keeps only its day and volume.

Known(m) == {r \in m.rows : r.day <= m.asof}
Scheduled(m) == {r \in m.rows : r.day > m.asof}
In(p, S) == {r \in S : Cal.start[p] <= r.day /\ r.day <= Cal.end[p]}

\* IR Art. 1(3) and 5(2): "auctions which have been cancelled shall not be taken into account".
Used(p, m) == {r \in In(p, Known(m)) : r.status = "held"}
Cancelled(p, m) == {r \in In(p, Known(m)) : r.status = "cancelled"}

\* The ISO label stays fixed. Only days under the weekly version contribute
\* to the first weekly fixing. AUCTION always uses the whole ISO week.
Applies(p, d) ==
    /\ Cal.start[p] <= d /\ d <= Cal.end[p]
    /\ (BoundaryWeek # "split" \/ Cal.kind[p] # "week" \/ RuleAt(d).granularity = "week")
Eligible(p, m) == {r \in Used(p, m) : Applies(p, r.day)}
Excluded(p, m) == {r \in Cancelled(p, m) : Applies(p, r.day)}

\* The official price the desk supplied for p, if it is out by the as-of day.
\* With no day given it is out on the earliest lawful day (IR Art. 4(1), 8(1)).
PubRows(p, m) == {b \in m.pubs : b.period = p /\ (IF b.on = 0 THEN Cal.pubDefault[p] ELSE b.on) <= m.asof}
Pub(p, m) == IF PubRows(p, m) = {} THEN None ELSE (CHOOSE b \in PubRows(p, m) : TRUE).price

\* inputs.py, check_auction_coverage. First: an auction on or before the
\* as-of day with no clearing price that is not marked cancelled.
Unpriced(m) == {r \in Known(m) : r.status = "scheduled"}
\* Second: a week inside the history with no auction row at all, outside the
\* year-end pause (DR Art. 8(2), 8(4)).
KnownWeeks(m) == {Cal.weekOf[r.day] : r \in Known(m)}
GapWeeks(m) ==
    IF Cardinality(Known(m)) < 2 THEN {}
    ELSE {w \in Weeks \ (KnownWeeks(m) \cup Cal.pause) :
             /\ \E a \in KnownWeeks(m) : Cal.start[a] < Cal.start[w]
             /\ \E b \in KnownWeeks(m) : Cal.start[w] < Cal.start[b]}

\* OPEN 9. A period is over on its last day. the calendar option also takes it as over
\* when it has auctions, the schedule runs past it and nothing more is
\* scheduled inside it.
Complete(p, m) ==
    \/ m.asof >= Cal.end[p]
    \/ /\ Finality = "calendar"
       /\ Used(p, m) # {}
       /\ m.asof >= Cal.start[p]
       /\ \E r \in Scheduled(m) : r.day > Cal.end[p]
       /\ In(p, Scheduled(m)) = {}

----------------------------------------------------------------------------
\* The average. IR Art. 1(4) and 5(3): "the auction clearing price shall be
\* weighted by the volume of the auctioned allowances". It is the fraction
\* PV(S) / Vol(S), in cents.

RECURSIVE PV(_), Vol(_)
PV(S) == IF S = {} THEN 0 ELSE LET r == CHOOSE x \in S : TRUE IN r.price * r.vol + PV(S \ {r})
Vol(S) == IF S = {} THEN 0 ELSE LET r == CHOOSE x \in S : TRUE IN r.vol + Vol(S \ {r})

\* IR Art. 1(5) and 5(4): "rounded up or down to the nearest cent". The
\* fraction n / d, d > 0, to the nearest whole number. Exactly half way
\* (2 * remainder = d) is OPEN 1: up, or to the even neighbour.
RoundTie(n, d, tie) ==
    LET q == n \div d
        r == n % d
    IN  IF 2 * r > d THEN q + 1
        ELSE IF 2 * r < d THEN q
        ELSE IF tie = "half_up" THEN q + 1
        ELSE IF q % 2 = 0 THEN q ELSE q + 1
Round(n, d) == RoundTie(n, d, Tie)

\* Recital 6: "rounded to two decimals only". One rounding, of the final average.
Cents(S) == Round(PV(S), Vol(S))

Keys(S) == {<<r.day, r.plat>> : r \in S}
LastDay(S) == CHOOSE d \in {r.day : r \in S} : \A r \in S : r.day <= d

----------------------------------------------------------------------------
\* Outcomes. Every outcome has the same fields; an absent price is None.
\*   num, den, used   the average before rounding is num / den; used are the auctions in it
\*   from             for a carried price, the week it comes from
\*   published, computed, hasDiff, difference
\*                    both figures when both exist; their difference when it is reported

Blank == [status |-> "error", value |-> None, error |-> "", why |-> "", from |-> "",
          num |-> 0, den |-> 0, used |-> {}, published |-> None, computed |-> None,
          hasDiff |-> FALSE, difference |-> 0]

Error(name, why) == [Blank EXCEPT !.error = name, !.why = why]
Forward(why) == [Blank EXCEPT !.status = "forward", !.why = why]
Averaged(o, S) == [o EXCEPT !.num = PV(S), !.den = Vol(S), !.used = Keys(S)]

\* Reg. Art. 21(1), second subparagraph: a week with no auctions takes the
\* price "of the last week in which auctions on the auction platform took
\* place". OPEN 3: the text sets no limit on how far back, and euets-fixing
\* prices a source week of December 2026 by the weekly method.
Earlier(p, m) ==
    {r \in Known(m) : /\ r.status = "held"
                      /\ r.day < Cal.start[p]
                      /\ CarrySource = "weekly_only" => Cal.weekOf[r.day] \in Official /\ Applies(Cal.weekOf[r.day], r.day)}
SourceWeek(p, m) == Cal.weekOf[LastDay(Earlier(p, m))]

\* Does the rule carry for p under m? No auction counted, the week is over,
\* and the version says carry. OPEN 2: a week whose auctions were all
\* cancelled is carried like a week with none scheduled, or refused.
Carries(p, m) ==
    /\ Eligible(p, m) = {}
    /\ m.asof >= Cal.end[p]
    /\ RuleFor(p).noAuctions = "carry"
    /\ ~(Excluded(p, m) # {} /\ AllCancelledWeek = "raise")

\* The price of source week w, carried.
Rebuild(w, m) ==
    CarrySource = "reconstruct" /\ (w \notin Official \/ Eligible(w, m) = {})
Basis(w, m) == IF Rebuild(w, m) THEN Used(w, m) ELSE Eligible(w, m)
SourcePub(w, m) == IF Rebuild(w, m) THEN None ELSE Pub(w, m)
Carried(w, m) ==
    LET s == Basis(w, m)
        wpub == SourcePub(w, m)
        x == Cents(s)
    IN Averaged([Blank EXCEPT !.status = IF Rebuild(w, m) THEN "reconstructed" ELSE "carried",
                 !.from = w, !.value = IF wpub # None THEN wpub ELSE x,
                 !.published = wpub, !.computed = x, !.hasDiff = wpub # None,
                 !.difference = IF wpub # None THEN wpub - x ELSE 0], s)

\* Compare a target publication against auctions with all releases removed.
Published(p, m, used, pub) ==
    LET w == IF Carries(p, m) /\ Earlier(p, m) # {} THEN SourceWeek(p, m) ELSE ""
        s == IF w = "" THEN used ELSE Basis(w, m)
        x == IF s = {} THEN None ELSE Cents(s)
    IN Averaged([Blank EXCEPT !.status = "published", !.from = w, !.value = pub,
                 !.published = pub, !.computed = x, !.hasDiff = x # None,
                 !.difference = IF x # None THEN pub - x ELSE 0], s)

\* A clause of the rule: its outcome when its condition holds, else nothing.
When(condition, o) == IF condition THEN {o} ELSE {}

\* Is the market accepted at all (inputs.py)?
Valid(m) == Unpriced(m) = {} /\ (AllowGaps \/ GapWeeks(m) = {})

\* Every outcome the rule allows for CBAM[p] under m: one clause for each
\* case of the rule, each with its own condition. Totality says the
\* conditions never overlap and never leave a case out. The arguments are
\* named parts of the market, worked out once in Outcomes below:
\*   valid  the market is accepted      pub   the official price that is out, or None
\*   used   the auctions that count     over  the period is over
Clauses(p, m, valid, pub, used, over) ==
    \* the market itself is refused (inputs.py)
         When(Unpriced(m) # {}, Error("MissingAuction", "unpriced"))
    \cup When(Unpriced(m) = {} /\ ~valid, Error("MissingAuction", "gap"))
    \* a week of the quarterly era has no price of its own (IR Art. 1(1), 5(1))
    \cup When(valid /\ p \notin Official, Error("MissingFixing", "no_weekly_price"))
    \cup IF ~(valid /\ p \in Official) THEN {}
         ELSE IF pub # None THEN
    \* an official price that is out is the value; the computed figure and the difference go with it
         {Published(p, m, used, pub)}
         ELSE
    \* the period is over and has auctions: the volume-weighted average, rounded once
         When(used # {} /\ over,
              Averaged([Blank EXCEPT !.status = "computed", !.value = Cents(used), !.computed = Cents(used)], used))
    \* it has auctions and is not over: no fixing yet
    \cup When(used # {} /\ ~over, Forward("not_final"))
    \* no auction counted and the period is not over: no fixing yet
    \cup When(used = {} /\ m.asof < Cal.end[p], Forward("not_fixed"))
    \* no auction counted, the period is over and the version does not carry (a 2026
    \* quarter): no price at all, a named error (fixing.md, "A period with no auctions")
    \cup When(used = {} /\ m.asof >= Cal.end[p] /\ RuleFor(p).noAuctions # "carry",
              Error("MissingFixing", "no_auctions"))
    \* OPEN 2, the reading that refuses
    \cup When(/\ used = {} /\ m.asof >= Cal.end[p]
              /\ RuleFor(p).noAuctions = "carry"
              /\ Excluded(p, m) # {} /\ AllCancelledWeek = "raise",
              Error("MissingFixing", "all_cancelled"))
    \* nothing to carry from: the first week without auctions and none before it
    \cup When(Carries(p, m) /\ Earlier(p, m) = {}, Error("MissingFixing", "nothing_to_carry"))
    \* the carried price: the source week's official price if it is out, else its own average
    \cup When(Carries(p, m) /\ Earlier(p, m) # {},
              Carried(SourceWeek(p, m), m))

Outcomes(p, m) == Clauses(p, m, Valid(m), Pub(p, m), Eligible(p, m), Complete(p, m))

\* The fixing: the one outcome. Evaluating it fails if there is none.
Fix(p, m) == CHOOSE o \in Outcomes(p, m) : TRUE

----------------------------------------------------------------------------
\* AUCTION[p]: the plain volume-weighted average of any period. No legal
\* rounding (the value is in hundredths of a cent, half to even), no
\* published price, no carry.
AuctionClauses(m, valid, used, over) ==
         When(Unpriced(m) # {}, Error("MissingAuction", "unpriced"))
    \cup When(Unpriced(m) = {} /\ ~valid, Error("MissingAuction", "gap"))
    \cup When(valid /\ used # {} /\ over,
              Averaged([Blank EXCEPT !.status = "computed",
                                     !.value = RoundTie(100 * PV(used), Vol(used), "half_even")], used))
    \cup When(valid /\ used # {} /\ ~over, Forward("not_final"))
    \cup When(valid /\ used = {} /\ ~over, Forward("not_fixed"))
    \cup When(valid /\ used = {} /\ over, Error("MissingFixing", "no_auctions"))

AuctionOutcomes(p, m) == AuctionClauses(m, Valid(m), Used(p, m), Complete(p, m))

AuctionFix(p, m) == CHOOSE o \in AuctionOutcomes(p, m) : TRUE

----------------------------------------------------------------------------
\* The same market with everything after the as-of day made plain: a later
\* auction is scheduled, with no price, status or volume, and a price
\* published later is absent. Two markets that agree up to the as-of day and
\* on the days of the later auctions have the same Hidden.
Hidden(m) ==
    [m EXCEPT !.rows = Known(m) \cup {[r EXCEPT !.status = "scheduled", !.price = 0, !.vol = 0] : r \in Scheduled(m)},
              !.pubs = UNION {PubRows(p, m) : p \in Periods}]
\* The same market with nothing after the as-of day at all.
Past(m) == [Hidden(m) EXCEPT !.rows = Known(m)]

=============================================================================
