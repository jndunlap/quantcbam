----------------------------- MODULE IceCalendarMC -----------------------------
(***************************************************************************)
(* The contract months the model works out. IceCalendar.tla is the machine. *)
(***************************************************************************)
EXTENDS IceCalendar

\* Every month of the holiday table's years.
TableMonths == {<<y, m>> : y \in HolidayTableYears, m \in 1..12}
\* The same without the last December, whose rule looks at days after the table ends.
MonthsInTable == TableMonths \ {<<Max(HolidayTableYears), 12>>}
=============================================================================
