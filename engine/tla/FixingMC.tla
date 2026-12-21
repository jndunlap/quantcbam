------------------------------ MODULE FixingMC ------------------------------
(***************************************************************************)
(* Bounds for the model checker, and the properties of the fixing rule.    *)
(* The rule is Fixing.tla and is not changed here.                         *)
(*                                                                         *)
(* A state is one market and what the rule gives for it. Every market     *)
(* within the bounds is a first state: up to MaxRows auction rows on the   *)
(* days of AuctionDays, up to MaxPubs published prices, an as-of day of    *)
(* AsOfDays. The one step, Advance, is the same tables read a day later.   *)
(* The outcomes are worked out once per state, into the variable out, and  *)
(* the properties read them there: TLC does not remember an operator's     *)
(* value, and working Fix out again for every property made a run of a few *)
(* thousand markets take minutes.                                          *)
(*                                                                         *)
(* Properties P1 to P10 are expected to hold. X1 to X6 are each expected  *)
(* to hold under one reading of an OPEN point of reference/fixing.md,      *)
(* fail under another, or to fail as the code stands: the first line of   *)
(* each Fixing*.cfg says which, and scripts/check-fixing.sh checks that    *)
(* each comes out as written. FixingCases*.cfg dump every market with its  *)
(* outcomes for engine/crates/euets-fixing/tests/tlc_cases.rs.             *)
(***************************************************************************)
EXTENDS Fixing, FixingCalendar

CONSTANTS
    AuctionDays,    \* the days an auction row may be on
    Platforms,      \* the names that tell two auctions of one day apart
    PastHeld,       \* <<price, volume>> of a held auction on or before the as-of day
    FutureHeld,     \* the same for a row after the as-of day (the market must not see it)
    PastUnpriced,   \* TRUE: a row on or before the as-of day may lack its result
    AsOfDays,       \* the as-of days of the first states
    PubPrices,      \* prices a published row may carry
    PubDays,        \* publication days a published row may carry; 0 is "not given"
    MaxRows, MaxPubs, MaxSize   \* at most this many rows, published rows, and both together

VARIABLES
    mkt,    \* the market
    out     \* every outcome of the market: Results(mkt)

vars == <<mkt, out>>

\* Values for the constants. A configuration file cannot hold a tuple or a record.
ThreeLots == {<<8000, 11>>, <<8001, 9>>, <<8001, 11>>}
OneLot == {<<8001, 11>>}
NoLots == {}
\* The rule versions with a day left out, and with a day in two versions:
\* to show that P5 notices (FixingRulesGap.cfg, FixingRulesOverlap.cfg).
WithRules(c, from) ==
    [c EXCEPT !.rules = {IF r.granularity = "week" THEN [r EXCEPT !.from = from] ELSE r : r \in c.rules}]
CalYearEndGap == WithRules(CalYearEnd, 10)
CalYearEndOverlap == WithRules(CalYearEnd, 8)

----------------------------------------------------------------------------
\* The markets within the bounds.

Slots == AuctionDays \X Platforms
RowKinds(day, asof) ==
    IF day <= asof
    THEN {<<"held", h[1], h[2]>> : h \in PastHeld} \cup {<<"cancelled", 0, 0>>}
         \cup (IF PastUnpriced THEN {<<"scheduled", 0, 0>>} ELSE {})
    ELSE {<<"held", h[1], h[2]>> : h \in FutureHeld} \cup {<<"scheduled", 0, 0>>}
AllKinds == UNION {RowKinds(d, a) : d \in AuctionDays, a \in AsOfDays}

\* Only an official period can have a published row, and its day is after the
\* period's end (inputs.py refuses the rest as InvalidInput).
PubUniverse ==
    UNION {{[period |-> p, price |-> x, on |-> d] :
                x \in PubPrices, d \in {e \in PubDays : e = 0 \/ e > Cal.end[p]}} : p \in Official}

Market(a, S, f, P) ==
    [asof |-> a,
     rows |-> {[day |-> s[1], plat |-> s[2], status |-> f[s][1], price |-> f[s][2], vol |-> f[s][3]] : s \in S},
     pubs |-> P]

InBounds(a, S, f, P) ==
    /\ Cardinality(S) + Cardinality(P) <= MaxSize
    /\ \A s \in S : f[s] \in RowKinds(s[1], a)
    /\ \A b, c \in P : b.period = c.period => b = c

SlotSets == {T \in SUBSET Slots : Cardinality(T) <= MaxRows}
PubSets == {Q \in SUBSET PubUniverse : Cardinality(Q) <= MaxPubs}

Markets(m) ==
    \E a \in AsOfDays, S \in SlotSets, P \in PubSets :
    \E f \in [S -> AllKinds] :
        /\ InBounds(a, S, f, P)
        /\ m = Market(a, S, f, P)

\* Everything a caller can ask of the market: the outcomes of CBAM[p] for
\* every period asked, of AUCTION[p] for every period, and the period
\* CBAM[day] resolves to. Each is the set of outcomes the rule allows; P1
\* says it has one element. The cases file is these, for every market.
\* Valid(m) is the same for every period, so it is worked out once here.
DayPeriods == [d \in Days |-> DayPeriod(d)]
Results(m) ==
    LET valid == Valid(m) IN
    [cbam |-> [p \in Asked |-> Clauses(p, m, valid, Pub(p, m), Eligible(p, m), Complete(p, m))],
     auction |-> [p \in Periods |-> AuctionClauses(m, valid, Used(p, m), Complete(p, m))],
     dayPeriod |-> DayPeriods]

Init == Markets(mkt) /\ out = Results(mkt)
Advance == /\ mkt.asof < Cal.days
           /\ mkt' = [mkt EXCEPT !.asof = @ + 1]
           /\ out' = Results(mkt')
Spec == Init /\ [][Advance]_vars

\* For the cases file: every market with its outcomes, and no step. An
\* outcome is written as a tuple, in this order, so that TLC's dump of tens
\* of thousands of markets stays small (engine/tools/fixing_cases.py reads it).
Brief(o) == <<o.status, o.value, o.error, o.why, o.from, o.num, o.den, o.used,
              o.published, o.computed, o.hasDiff, o.difference>>
CasesOut(m) ==
    LET r == Results(m) IN
    [cbam |-> [p \in Asked |-> {Brief(o) : o \in r.cbam[p]}],
     auction |-> [p \in Periods |-> {Brief(o) : o \in r.auction[p]}],
     dayPeriod |-> r.dayPeriod]
CasesInit == Markets(mkt) /\ out = CasesOut(mkt)
CasesNext == UNCHANGED vars
\* P1 on the cases' form of the outcomes.
P1_CasesOneOutcome ==
    /\ \A p \in Asked : Cardinality(out.cbam[p]) = 1
    /\ \A p \in Periods : Cardinality(out.auction[p]) = 1

----------------------------------------------------------------------------
\* Helpers for the properties.

\* The one outcome of CBAM[p] and of AUCTION[p] in this state, and in the next.
F(p) == CHOOSE o \in out.cbam[p] : TRUE
A(p) == CHOOSE o \in out.auction[p] : TRUE
FNext(p) == CHOOSE o \in out'.cbam[p] : TRUE
Row(k) == CHOOSE r \in mkt.rows : <<r.day, r.plat>> = k
RowsOf(o) == {Row(k) : k \in o.used}
All == {F(p) : p \in Asked} \cup {A(p) : p \in Periods}
Abs(x) == IF x < 0 THEN -x ELSE x

TypeOK ==
    /\ mkt.asof \in Days
    /\ \A r \in mkt.rows :
        /\ r.day \in Days
        /\ r.status \in {"held", "cancelled", "scheduled"}
        /\ IF r.status = "held" THEN r.price > 0 /\ r.vol > 0 ELSE r.price = 0 /\ r.vol = 0
        /\ \A s \in mkt.rows : (s.day = r.day /\ s.plat = r.plat) => s = r
    /\ \A b \in mkt.pubs :
        /\ b.period \in Official /\ b.price > 0
        /\ b.on = 0 \/ b.on > Cal.end[b.period]
        /\ \A c \in mkt.pubs : c.period = b.period => c = b

----------------------------------------------------------------------------
\* P1. "Every week either has a defined fixing or raises a named error."
\* Exactly one clause of the rule applies: never two, never none.
P1_ExactlyOneOutcome ==
    /\ \A p \in Asked : Cardinality(out.cbam[p]) = 1
    /\ \A p \in Periods : Cardinality(out.auction[p]) = 1
\* The outcome is a price, or no fixing yet, or one named error: never a
\* price and an error together.
P1_ValueOrNamedError ==
    \A o \in All :
        /\ o.status \in {"published", "computed", "reconstructed", "carried", "forward", "error"}
        /\ (o.status \in {"published", "computed", "reconstructed", "carried"}) <=> (o.value > 0)
        /\ (o.status = "error") <=> (o.error \in {"MissingFixing", "MissingAuction"})
        /\ (o.status # "error") <=> (o.error = "")

\* P2. "Fixing weights in a week always sum to 1." The weight of an auction
\* is its volume over the denominator: every weight is above 0, and the
\* volumes add up to the denominator exactly.
P2_WeightsSumToWhole ==
    \A o \in All :
        /\ o.status \in {"computed", "reconstructed", "carried"} => o.used # {}
        /\ o.used # {} =>
            /\ o.den = Vol(RowsOf(o)) /\ o.num = PV(RowsOf(o)) /\ o.den > 0
            /\ \A r \in RowsOf(o) : r.vol > 0 /\ r.vol <= o.den
\* So the average lies between the lowest and the highest clearing price used.
P2_BetweenLowestAndHighest ==
    \A p \in Asked : LET o == F(p) IN
        o.computed # None =>
            /\ \E r \in RowsOf(o) : r.price <= o.computed
            /\ \E r \in RowsOf(o) : r.price >= o.computed

\* P3. Cancelled auctions, auctions after the as-of day and auctions outside
\* the period (for a carried price: outside the source week) never count.
P3_OnlyHeldKnownAuctionsCount ==
    /\ \A p \in Asked : LET o == F(p) IN
        \A r \in RowsOf(o) :
            /\ r.status = "held" /\ r.day <= mkt.asof
            /\ r \in In(IF o.from # "" THEN o.from ELSE p, mkt.rows)
    /\ \A p \in Periods : \A r \in RowsOf(A(p)) :
            r.status = "held" /\ r.day <= mkt.asof /\ r \in In(p, mkt.rows)

\* P4. "A market snapshot never uses data from after its as-of date." No
\* price, volume or status of a later auction, and no later publication,
\* changes any outcome.
P4_AsOfSafe ==
    LET h == Results(Hidden(mkt)) IN out.cbam = h.cbam /\ out.auction = h.auction

\* P5. "Changing rule versions never leaves a gap or an overlap in time."
P5_RulesCoverEveryDayOnce == \A d \in Days \cup {Horizon} : Cardinality(RulesAt(d)) = 1
\* A period is priced under the version in force on the day that picks it,
\* and a day resolves to a period with an official price that holds it.
P5_PeriodUsesVersionInForce ==
    /\ \A p \in Official : RulesAt(RuleDay(p)) = {RuleFor(p)} /\ RuleFor(p).granularity = Cal.kind[p]
    /\ \A p \in Asked : LET o == F(p) IN
        (o.status \in {"computed", "reconstructed", "carried", "published"}) => p \in Official
    /\ \A p \in Asked : (Valid(mkt) /\ p \notin Official) => F(p).error = "MissingFixing"

\* P6. The carry rule (Reg. Art. 21(1), second subparagraph). A carried
\* price comes from an earlier week that had auctions, the most recent one,
\* and is that week's own price. One step: the source week is never itself
\* carried, so there is no regress.
P6_CarryFromLastAuctionWeek ==
    \A p \in Asked : LET o == F(p) IN
        o.status \in {"carried", "reconstructed"} =>
            /\ Eligible(p, mkt) = {} /\ mkt.asof >= Cal.end[p]
            /\ o.from \in Weeks /\ Cal.end[o.from] < Cal.start[p]
            /\ Basis(o.from, mkt) # {}
            /\ \A r \in Known(mkt) :
                (r.status = "held" /\ r.day < Cal.start[p] /\ (CarrySource # "weekly_only" \/ (Cal.weekOf[r.day] \in Official /\ Applies(Cal.weekOf[r.day], r.day))))
                    => r.day <= Cal.end[o.from]
            /\ o.value = (IF SourcePub(o.from, mkt) # None THEN SourcePub(o.from, mkt) ELSE Cents(Basis(o.from, mkt)))
\* The first week without auctions, with none before it, is a named error and not a price.
P6_NothingToCarryIsNamed ==
    \A p \in Official :
        (/\ Valid(mkt) /\ Cal.kind[p] = "week" /\ Pub(p, mkt) = None /\ mkt.asof >= Cal.end[p]
         /\ ~\E r \in Known(mkt) : r.status = "held" /\ r.day <= Cal.end[p])
            => F(p).error = "MissingFixing"

\* P7. A published price that is out is the value.
P7_PublishedOverrides ==
    \A p \in Official :
        (Valid(mkt) /\ Pub(p, mkt) # None) =>
            /\ F(p).status = "published"
            /\ F(p).value = Pub(p, mkt)
\* When the period's own auctions are in the market too, the computed figure
\* and the difference are reported with it.
P7_MismatchWithOwnAuctionsReported ==
    \A p \in Official : LET o == F(p) IN
        (o.status = "published" /\ Eligible(p, mkt) # {}) =>
            /\ o.computed = Cents(Eligible(p, mkt))
            /\ o.hasDiff /\ o.difference = o.published - o.computed

\* P8. One rounding, to the nearest cent: the result is within half a cent
\* of the exact average, and exactly half way goes as Tie says.
P8_WithinHalfACent ==
    \A p \in Asked : LET o == F(p) IN
        o.computed # None =>
            /\ 2 * Abs(o.computed * o.den - o.num) <= o.den
            /\ 2 * (o.num % o.den) = o.den =>
                o.computed = (IF Tie = "half_up" \/ (o.num \div o.den) % 2 = 1
                              THEN o.num \div o.den + 1 ELSE o.num \div o.den)
\* Rounding keeps order, and is within a half: for every small fraction.
ASSUME P8_RoundingLemma ==
    \A d \in 1..9 : \A n \in 0..45 :
        /\ 2 * Abs(Round(n, d) * d - n) <= d
        /\ Round(n, d) <= Round(n + 1, d)

\* P9. Reading the same tables a day later never changes a price that was
\* fixed, except that a published price takes over from a computed or
\* carried one (for a carried price: the source week's), or the market is
\* refused as incomplete.
P9_Step ==
    \A p \in Asked : LET o == F(p)
                         n == FNext(p) IN
        (o.status \in {"published", "computed", "reconstructed", "carried"}) =>
            \/ n.error = "MissingAuction"
            \/ n.status = "published" /\ (o.status = "published" => n.value = o.value)
            \/ n.status = o.status /\ (n.value = o.value \/ (o.published = None /\ n.published # None))
P9_FixedStaysFixed == [][P9_Step]_vars

\* P10. Publication (IR Art. 4(1), 8(1); FIXING.md, "Publication and the days
\* a price applies"). A published price is the value only from its
\* publication day: the day the desk gave, or else the earliest lawful one,
\* which is after the period is over; for a week, the Monday after it.
P10_PublishedOnlyFromItsDay ==
    /\ \A p \in Asked : F(p).status = "published" =>
        \E b \in mkt.pubs : /\ b.period = p /\ b.price = F(p).value
                           /\ (IF b.on = 0 THEN Cal.pubDefault[p] ELSE b.on) <= mkt.asof
    /\ \A p \in Official : Cal.pubDefault[p] > Cal.end[p]
    /\ \A w \in Official \cap Weeks : Cal.pubDefault[w] <= Cal.days => Cal.pubDefault[w] = Cal.end[w] + 1

----------------------------------------------------------------------------
\* Properties that depend on the reading of an OPEN point, or that the code
\* does not have. Each configuration file says what is expected.

\* X1 (OPEN 9). Nothing dated after the as-of day matters at all, the
\* schedule of later auctions included. Fails under Finality = "calendar":
\* there the schedule decides whether a week is over.
X1_NothingLaterMatters ==
    LET h == Results(Past(mkt)) IN out.cbam = h.cbam /\ out.auction = h.auction

\* X2, X3, X4 (OPEN 3). Week 2026-W53 holds the last days of the quarterly
\* rule and the first days of the weekly rule.
\* Every day belongs to a period with an official price.
X2_EveryDayPriced == \A d \in Days : \E p \in Official : Applies(p, d)
\* No day belongs to two of them.
X3_NoDayPricedTwice ==
    \A d \in Days : \A p, q \in Official :
        (Applies(p, d) /\ Applies(q, d)) => p = q
\* No auction counts in two official prices.
X3_NoAuctionCountsTwice ==
    \A p, q \in Official : (p # q /\ F(p).from = "" /\ F(q).from = "")
        => F(p).used \cap F(q).used = {}
\* Every day of a period with an official price is under the version that prices it.
X4_PeriodUnderOneVersion ==
    \A p \in Official : \A d \in Days :
        (Applies(p, d)) => RulesAt(d) = {RuleFor(p)}

\* X5 (OPEN 3). A carried price is the price of a week that has an official
\* weekly price. Fails under CarrySource = "any_week": the first weeks of
\* January 2027 take the price of a week of December 2026, which never had one.
X5_CarriedFromOfficialWeek ==
    \A p \in Asked : LET o == F(p) IN
        /\ o.status = "carried" => o.from \in Official /\ Eligible(o.from, mkt) # {}
        /\ o.status = "reconstructed" =>
            /\ o.published = None /\ o.value = Cents(Used(o.from, mkt))
            /\ \A r \in RowsOf(o) : RuleAt(r.day).granularity = "quarter"

\* X6. Whenever a published figure is used and the rule gives a figure of its
\* own for the same price, the difference is reported. The former rule failed
\* because a published week with no auctions of its own hides the carried
\* figure, and a carried price taken from a published source week reports
\* both figures and no difference.
X6_EveryMismatchReported ==
    \A p \in Asked : LET o == F(p) IN
        o.published # None =>
            LET own == Fix(p, [mkt EXCEPT !.pubs = {}]) IN
            /\ o.hasDiff = (own.value # None)
            /\ o.hasDiff => o.computed = own.value /\ o.difference = o.published - own.value
=============================================================================
