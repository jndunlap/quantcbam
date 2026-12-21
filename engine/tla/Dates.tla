--------------------------------- MODULE Dates ---------------------------------
(***************************************************************************)
(* Calendar arithmetic, written here and not taken from any implementation: *)
(* a day is a whole number of days since 1970-01-01, a Thursday. Proleptic *)
(* Gregorian calendar (H. Hinnant, "chrono-compatible low-level date        *)
(* algorithms", days_from_civil).                                           *)
(***************************************************************************)
EXTENDS Integers

\* The day number of year y, month m (1 to 12), day d.
Day(y, m, d) ==
    LET yy  == IF m <= 2 THEN y - 1 ELSE y
        era == yy \div 400
        yoe == yy - era * 400
        mp  == IF m > 2 THEN m - 3 ELSE m + 9
        doy == (153 * mp + 2) \div 5 + d - 1
        doe == yoe * 365 + yoe \div 4 - yoe \div 100 + doy
    IN era * 146097 + doe - 719468

DayOf(t) == Day(t[1], t[2], t[3])           \* t = <<y, m, d>>

\* 0 is Monday, 6 is Sunday. Day 0 (1970-01-01) is a Thursday.
Weekday(n) == (n + 3) % 7

MonthStart(y, m) == Day(y, m, 1)
MonthEnd(y, m)   == IF m = 12 THEN Day(y + 1, 1, 1) - 1 ELSE Day(y, m + 1, 1) - 1

\* The year a day falls in, looked for among Ys.
YearOf(n, Ys) == CHOOSE y \in Ys : Day(y, 1, 1) <= n /\ n < Day(y + 1, 1, 1)
=============================================================================
