------------------------------ MODULE RuleVersions ------------------------------
(***************************************************************************)
(* Rule versions over time. A clock walks every day from the first to the  *)
(* last of the horizon, and on each day the version tables the library     *)
(* ships (IceCalendarData.tla, a frozen table) must name exactly           *)
(* one version in force, with no gap and no overlap:                       *)
(*   - the CBAM fixing rule (euets-fixing Rule::for_period): none before   *)
(*     1 January 2026, then one on every day;                              *)
(*   - the source of the UK holiday table (IceCalendarData, frozen):       *)
(*     one source a year, published years before projected ones;          *)
(*   - the CBAM factor of Directive 2003/87/EC Art. 10a(1a), in the      *)
(*     shared Rust rules and simulation table: one row in force each      *)
(*     year from 2026, equal to the Directive's figure for that year.      *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, Dates, IceCalendarData

CONSTANTS FirstYear, LastYear   \* the horizon the clock walks

VARIABLE day
vars == <<day>>

Init == day = Day(FirstYear, 1, 1)
Tick == day < Day(LastYear, 12, 31) /\ day' = day + 1
Stop == day = Day(LastYear, 12, 31) /\ UNCHANGED day
Spec == Init /\ [][Tick \/ Stop]_vars /\ WF_vars(Tick)

Year == YearOf(day, (FirstYear - 1)..(LastYear + 1))

\* The fixing versions in force on a day.
FixingFrom(v) == DayOf(v.from)
Covers(v, d) == FixingFrom(v) <= d /\ (v.to = "open" \/ d <= DayOf(v.to))
FixingInForce(d) == {i \in DOMAIN FixingVersions : Covers(FixingVersions[i], d)}

\* V1: no fixing rule before 1 January 2026, and exactly one on every day after.
V1_FixingOneVersion ==
    Cardinality(FixingInForce(day)) = IF day >= Day(2026, 1, 1) THEN 1 ELSE 0

\* V2: each year of the holiday table has holidays from one source, and no
\* published year comes after a projected one.
SourcesOf(y) == {r[4] : r \in {r \in HolidayRows : r[1] = y}}
V2_HolidayOneSource ==
    Year \in HolidayTableYears =>
        /\ Cardinality(SourcesOf(Year)) = 1
        /\ SourcesOf(Year) \subseteq {"published", "projected"}
        /\ "projected" \in SourcesOf(Year) =>
               \A z \in HolidayTableYears : z > Year => SourcesOf(z) = {"projected"}

\* V3: a factor table's rows in force in a year. A row applies from its year
\* to the year before the next row's; the last row has no end.
RowsInForce(T, y) ==
    {i \in 1..Len(T) : T[i][1] <= y /\ (i = Len(T) \/ y < T[i + 1][1])}
\* The CBAM factor of Directive 2003/87/EC Art. 10a(1a), in basis points:
\* 97.5 % in 2026, 95 % in 2027, 90 % in 2028, 77.5 % in 2029, 51.5 % in 2030,
\* 39 % in 2031, 26.5 % in 2032 and 14 % in 2033. From 2034 none applies (0).
Directive(y) ==
    CASE y = 2026 -> 9750 [] y = 2027 -> 9500 [] y = 2028 -> 9000
      [] y = 2029 -> 7750 [] y = 2030 -> 5150 [] y = 2031 -> 3900
      [] y = 2032 -> 2650 [] y = 2033 -> 1400 [] y >= 2034 -> 0
\* Rows strictly in order of year: two rows for one year would overlap.
OneRowAsDirective(T) ==
    /\ \A i \in 1..(Len(T) - 1) : T[i][1] < T[i + 1][1]
    /\ IF Year < 2026 THEN RowsInForce(T, Year) = {}
       ELSE /\ Cardinality(RowsInForce(T, Year)) = 1
            /\ \A i \in RowsInForce(T, Year) : T[i][2] = Directive(Year)
V3_FactorOneVersion == OneRowAsDirective(FactorRules)

Inv == V1_FixingOneVersion /\ V2_HolidayOneSource /\ V3_FactorOneVersion

\* L1: the clock reaches the end of the horizon.
L1_ReachesEnd == <>(day = Day(LastYear, 12, 31))
=============================================================================
