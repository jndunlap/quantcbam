"""CBAM certificate calculations on local data.

Use price, holding, last_week, surrender, repurchase and split for snapshots or
equal-length query columns. Pass explain=True for JSON-ready evidence and links to
EUR-Lex. Use schema(name) for the input schema and serialize(result) for JSON values.

Use fixing for an observed period, including a running week or a published price.
The older scalar and top-level *_array names emit DeprecationWarning.
Use as_array=True for NumPy output from a column of queries.

>>> from quant_cbam import Auction, Import, Obligation, holding, last_week, price

- ``price(auctions, as_of)`` returns the certificate price in EUR. Set ``typed=True``
  for the full quote, including its period and status.
- ``holding(imports, as_of)`` counts imports known on the calculation date and takes
  forecasts separately. Set ``supplied=True`` to include all supplied imports through
  quarter end, including planned deliveries.
- ``last_week(as_of)`` checks whether this is the last weekly decision before quarter end.
- ``surrender(imports, import_year)`` returns the number to surrender and the deadline.
- ``repurchase(imports, purchase_year, purchased=, repurchased=, as_of=)`` returns
  how many certificates from a purchase year may still be sold back.
- ``split(imports, import_year, quantity=, purchased_on=)`` allocates one purchase to
  surrender, sell-back and cancellation risk.
- ``split_lots(obligation, year, lots=, choice=)`` shares the obligation and annual
  cap across lots in the chosen order.

Every call takes the date it answers for and never reads the clock, so any day can be replayed.
Money is ``Decimal`` EUR, never a float. The rules are computed by the Rust engine
(``engine/crates/euets-fixing``) through its native library (``engine/crates/euets-c``).

>>> auctions = [Auction("2027-01-06", "80.00", 1000), Auction("2027-01-11", "83.00", 1000)]
>>> price(auctions, "2027-01-12")
Decimal('80.00')
>>> obligation = Obligation([Import("2027-02-01", mass_kg=60_000, certificates=101),
...                          Import("2027-05-01", mass_kg=10_000, certificates=20)])
>>> holding(obligation, "2027-03-15"), holding(obligation, "2027-05-02")
(0, 61)
>>> last_week("2027-03-25"), last_week("2027-03-24")
(True, False)
"""

from __future__ import annotations

import ctypes
import datetime
import operator
import re
import warnings
from collections.abc import Iterable, Iterator, Mapping, Sequence
from dataclasses import dataclass
from decimal import Context, Decimal, InvalidOperation
from functools import cached_property
from typing import Any, ClassVar, Literal, SupportsIndex, Union, overload

from . import _native

__all__ = [
    "prepare",
    "Prepared",
    "price",
    "holding",
    "holding_array",
    "price_array",
    "last_week_array",
    "surrender_array",
    "repurchase_array",
    "split_array",
    "last_week",
    "order_valid",
    "working_day",
    "surrender",
    "repurchase",
    "split",
    "schema",
    "serialize",
    "fixing",
    "Published",
    "Fixing",
    "price_in_force",
    "required_holding",
    "last_week_of_quarter",
    "surrender_due",
    "repurchase_cap",
    "holding_split",
    "split_lots",
    "Auction",
    "CertificatePrice",
    "Import",
    "Obligation",
    "SurrenderDue",
    "HoldingSplit",
    "QuantCbamError",
    "InputError",
    "InvalidInput",
    "MissingAuction",
    "MissingFixing",
    "EngineError",
    "Refused",
]

# Regulation (EU) 2023/956 on EUR-Lex; an article number follows. The engine's refusals cite the
# same links (engine/crates/euets-c/src/cite.rs); a test checks they agree.
_LAW = "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:02023R0956-20251020#art_"

DateLike = Union[datetime.date, str]
"""A ``datetime.date``, a ``datetime.datetime`` without a timezone (its date is used) or text ``"YYYY-MM-DD"``."""

# ---- errors -------------------------------------------------------------------


class QuantCbamError(Exception):
    """Any refusal. ``detail`` always has ``code``, ``kind`` and ``message``; for a bad input row also its
    ``table`` (``"auctions"``, ``"imports"``, ``"holidays"`` or ``"no_auction_weeks"``), ``row``
    (its position in the list you passed) and ``column``."""

    def __init__(self, message: str, detail: Mapping[str, Any] | None = None) -> None:
        super().__init__(message)
        self.message = message
        self.detail: dict[str, Any] = {
            "code": self.code,
            "kind": type(self).__name__,
            **(detail or {}),
            "message": message,
        }

    code = 0


class InputError(QuantCbamError):
    """The inputs cannot give an answer. Fix them; the message says how."""


class InvalidInput(InputError, ValueError):
    """An input is malformed or out of range."""

    code = 1


class MissingAuction(InputError):
    """An auction dated before ``as_of`` has no price, or a week of the history has no auction."""

    code = 2


class MissingFixing(InputError):
    """No price is on sale on the day. ``detail["reason"]`` says why, for a strategy to tell apart:

    - ``"holidays"``: Commission holidays leave no working day to publish or sell a price, as
      over New Year. A real day with nothing on sale: wait.
    - ``"before_weekly_pricing"``: before 5 January 2027, when the first weekly price goes on
      sale. Nothing is on sale yet: wait.
    - ``"auctions_missing"``: the auctions given start too late, or none has a price. Your data
      is short: fix it, do not wait.
    """

    code = 3


class EngineError(QuantCbamError):
    """An internal fault of the engine. Please report it."""

    code = 201


@dataclass(frozen=True)
class Refused:
    """A row a batch call could not answer, in place of its result.

    Batch calls (a column of dates) answer each row on its own: a row that is refused, such as
    a day with no price on sale, gets a ``Refused`` and the other rows their results. Pass
    ``strict=True`` to raise on the first refused row instead, as a single date always does.

    ``error`` is the exception the call raises for that row alone, with ``detail["batch_index"]``
    its position. ``reason`` is ``detail["reason"]`` where the error gives one (``MissingFixing``
    does: ``"before_weekly_pricing"``, ``"holidays"`` and so on), otherwise its ``kind``.

    Experimental: may change in a minor release.
    """

    error: QuantCbamError

    @property
    def kind(self) -> str:
        """The exception class's name, such as ``"MissingFixing"``."""
        return type(self.error).__name__

    @property
    def message(self) -> str:
        return self.error.message

    @property
    def detail(self) -> dict[str, Any]:
        return self.error.detail

    @property
    def reason(self) -> str:
        return str(self.error.detail.get("reason", self.kind))


_ERRORS: dict[int, type[QuantCbamError]] = {1: InvalidInput, 2: MissingAuction, 3: MissingFixing}


def _raise(status: int, message: str | None = None, detail: Mapping[str, Any] | None = None) -> None:
    """Raises the error named for ``status``, with the engine's last error unless given."""
    engine_message, engine_detail = _native.last_error()
    engine_detail.pop("message", None)
    message = _label_text(engine_message if message is None else message)
    kind = f"{engine_detail.get('kind', '')}. "
    if message.startswith(kind):
        message = message[len(kind) :]
    # An unknown code below 100 is an input error a newer library added.
    error = _ERRORS.get(status, InputError if 0 < status < 100 else EngineError)
    raise error(
        message, {**engine_detail, **(detail or {}), "code": status, "kind": error.__name__, "message": message}
    )


def _check(status: int) -> None:
    if status != 0:
        _raise(status)


# ---- values -------------------------------------------------------------------


def _day(value: Any, what: str, detail: Mapping[str, Any] | None = None) -> datetime.date:
    """A date from a ``datetime.date``, a ``datetime`` without a timezone (pandas' ``Timestamp`` too),
    numpy's ``datetime64`` or ``"YYYY-MM-DD"``, from year 1000 to 9999. A datetime with a timezone
    is refused: its day depends on the timezone."""
    if type(value) is datetime.date and value.year >= 1000:
        return value
    if _missing(value):  # None, NaN, pandas' NaT or NA: a missing date, before any other check
        raise InvalidInput(f"{what} is missing (got {value!r}): give a date, or drop the row.", detail)
    if type(value).__name__ == "datetime64":  # numpy, without importing it
        value = value.astype("datetime64[D]").item()
    if isinstance(value, datetime.datetime):
        if value.utcoffset() is not None:
            # Its calendar day depends on the timezone: 23:30 in New York on 31 March is
            # already 1 April in Brussels. Make the caller choose the day.
            raise InvalidInput(
                f"{what} is a datetime with a timezone ({value.isoformat()}), so its day depends on "
                "where it is read. Convert it to the local date in Brussels first, for example "
                "value.astimezone(zoneinfo.ZoneInfo('Europe/Brussels')).date(), or pass a date.",
                detail,
            )
        value = value.date()
    if isinstance(value, str):
        try:
            value = datetime.date.fromisoformat(value.strip())
        except ValueError:
            raise InvalidInput(f"{what} must be a date written YYYY-MM-DD; got {value!r}.", detail) from None
    if not isinstance(value, datetime.date):
        raise InvalidInput(
            f"{what} must be a datetime.date, a datetime, numpy's datetime64 or 'YYYY-MM-DD'; "
            f"got {type(value).__name__}.",
            detail,
        )
    if value.year < 1000:
        raise InvalidInput(f"{what} must be a date from 1000-01-01 to 9999-12-31; got {value}.", detail)
    return value


def _ymd(day: datetime.date) -> int:
    return day.year * 10_000 + day.month * 100 + day.day


def _days(values: Any, table: str) -> list[datetime.date]:
    """A list of dates, each refused by its position in ``table``."""
    if isinstance(values, (str, bytes, datetime.date)) or not isinstance(values, Iterable):
        raise InvalidInput(
            f"{table} must be a list of dates, such as ['2027-04-05']; got {values!r}.", {"table": table}
        )
    return [_day(d, f"{table} row {i}", {"table": table, "row": i, "column": "date"}) for i, d in enumerate(values)]


def _whole(value: Any, what: str, least: int = 0) -> int:
    if type(value) is int and least <= value < 2**63:
        return value
    if _missing(value):
        raise InvalidInput(f"{what} is missing (got {value!r}): give a whole number, or drop the row.")
    if isinstance(value, bool) or not hasattr(value, "__index__") or isinstance(value, (float, Decimal)):
        raise InvalidInput(f"{what} must be a whole number such as 1000, not {type(value).__name__}; got {value!r}.")
    value = operator.index(value)  # int, or numpy's and pandas' integers
    if not least <= value < 2**63:
        raise InvalidInput(f"{what} must be from {least} to 2**63 - 1; got {value}.")
    return int(value)


def _missing(value: Any) -> bool:
    """None, or a blank cell from pandas or numpy: NaN and NaT are not equal to themselves, and
    pandas' NA cannot say whether it is."""
    if value is None or isinstance(value, str):
        return value is None
    try:
        return bool(value != value)
    except (TypeError, ValueError):
        return True


def _price(price: Any) -> Decimal | None:
    """A clearing price: positive EUR in whole cents, exactly, or None."""
    if _missing(price) or (isinstance(price, str) and not price.strip()):  # None, or a blank cell: no price
        return None
    if isinstance(price, (float, bool)):
        raise InvalidInput(
            f"clearing_price must be a Decimal or text such as '80.00', not the float {price!r}: a float is not "
            "exact cents, and Decimal(float) keeps its error. Read prices as text, as pandas does with "
            "read_csv(..., dtype={'clearing_price': str})."
        )
    # Validate both auctions and publications without changing the caller's decimal flags.
    context = Context(prec=28, traps=[InvalidOperation])
    try:
        exact = price if isinstance(price, Decimal) else Decimal(str(price).strip(), context=context)
    except InvalidOperation:
        raise InvalidInput(f"clearing_price {price!r} is not a number.") from None
    if not exact.is_finite() or exact <= 0:
        raise InvalidInput(
            f"clearing_price must be a positive EUR price; got {price!r}. Use None for an auction not held "
            "yet, and cancelled=True for a cancelled one."
        )
    if exact >= 10**12 or exact != exact.quantize(Decimal("0.01"), context=context):
        raise InvalidInput(f"clearing_price {price!r} must be EUR in whole cents, as auctions clear.")
    return exact


def _field(column: str, check: Any, *args: Any) -> Any:
    """``check(*args)``, its refusal naming ``column``."""
    try:
        return check(*args)
    except InvalidInput as e:
        raise InvalidInput(e.message, {"column": column}) from None


# ---- inputs -------------------------------------------------------------------


@dataclass(frozen=True, init=False)
class Auction:
    """One EU ETS auction, checked when made.

    ``date``: the auction day, kept as a ``datetime.date`` whatever form you give.
    ``clearing_price``: EUR per allowance in whole cents, kept as a ``Decimal``; ``None`` for an
    auction not held yet. ``volume``: allowances auctioned. ``auction``: any label, needed only
    to tell same-day auctions apart (``"EU"``, ``"DE"`` or EEX's ``"Auction 4. Period CAP3 EU"``);
    rows without one are labelled ``"EU"``.
    ``cancelled``: the auction did not take place; give no price. A week whose auctions were all
    cancelled carries the last price, as a week without auctions does.
    ``known_on`` dates a full replacement for the same date and auction label.
    Leave it out for a result known on the auction day.

    >>> Auction("2027-04-06", "80.00", 1000).date
    datetime.date(2027, 4, 6)
    """

    date: datetime.date
    clearing_price: Decimal | None
    volume: int
    auction: str
    cancelled: bool
    known_on: datetime.date | None

    def __init__(
        self,
        date: DateLike,
        clearing_price: Decimal | str | None,
        volume: SupportsIndex,
        auction: str = "EU",
        *,
        cancelled: bool = False,
        known_on: DateLike | None = None,
    ) -> None:
        price = _field("clearing_price", _price, clearing_price)
        if type(cancelled).__name__ == "bool_":  # numpy's bool
            cancelled = bool(cancelled)
        if not isinstance(cancelled, bool):
            raise InvalidInput(f"cancelled must be True or False; got {cancelled!r}.", {"column": "cancelled"})
        if cancelled and price is not None:
            raise InvalidInput(
                f"a cancelled auction has no clearing_price; got {clearing_price!r}.", {"column": "clearing_price"}
            )
        if not isinstance(auction, str) or not auction or "\0" in auction:
            raise InvalidInput(
                f"the auction label must be non-empty text without NUL, such as 'EU' or 'DE'; got {auction!r}.",
                {"column": "auction"},
            )
        object.__setattr__(self, "date", _field("date", _day, date, "date"))
        object.__setattr__(self, "clearing_price", price)
        object.__setattr__(self, "volume", _field("volume", _whole, volume, "volume (allowances)", 1))
        object.__setattr__(self, "auction", auction)
        object.__setattr__(self, "cancelled", cancelled)
        object.__setattr__(self, "known_on", None if known_on is None else _day(known_on, "known_on"))

    @cached_property
    def _packed(self) -> bytes:
        # Immutable row, local ABI only. Exact integer conversion is independent
        # of the caller's Decimal context, including on the first call.
        micros = 0
        if self.clearing_price is not None:
            numerator, denominator = self.clearing_price.as_integer_ratio()
            micros = numerator * 1_000_000 // denominator
        return bytes(
            _native.Auction(_ymd(self.date), 3 if self.cancelled else 0, micros, self.volume, _label_key(self.auction))
        )

    def __getstate__(self) -> dict[str, Any]:
        return {k: v for k, v in vars(self).items() if k != "_packed"}


@dataclass(frozen=True, init=False)
class Import:
    """One import of CBAM goods, checked when made.

    ``date``: kept as a ``datetime.date``. ``mass_kg``: net mass, kg. ``certificates``: the
    certificates the import counts for under Article 22(2): its embedded emissions on default
    values without the mark-up (or last year's surrendered figure), after any free allocation,
    in whole certificates (tonnes CO2e). Formerly ``holding_base``. Leave out electricity and
    hydrogen: the threshold does not apply to them (Art. 2a(4)), which ``required_holding`` does
    not model. ``known_on`` is the optional reporting date used by the compact snapshot calls,
    mandatory for forecasts.
    """

    date: datetime.date
    mass_kg: int
    certificates: int
    known_on: datetime.date | None

    def __init__(
        self, date: DateLike, mass_kg: SupportsIndex, certificates: SupportsIndex, *, known_on: DateLike | None = None
    ) -> None:
        object.__setattr__(
            self, "known_on", None if known_on is None else _field("known_on", _day, known_on, "known_on")
        )
        object.__setattr__(self, "date", _field("date", _day, date, "date"))
        object.__setattr__(self, "mass_kg", _field("mass_kg", _whole, mass_kg, "mass_kg"))
        object.__setattr__(self, "certificates", _field("certificates", _whole, certificates, "certificates"))

    @cached_property
    def _packed(self) -> bytes:
        return bytes(_native.Import(_ymd(self.date), 0, self.mass_kg, self.certificates))

    def __getstate__(self) -> dict[str, Any]:
        return {k: v for k, v in vars(self).items() if k != "_packed"}


@dataclass(frozen=True, init=False)
class Obligation:
    """A declarant's imports, as a list of ``Import``, copied to a tuple so one ``Obligation`` can
    serve every weekly decision.

    ``required_holding`` counts the imports from 1 January to the quarter end, including those
    dated after the decision day: list only what you knew or forecast on that day. In a backtest,
    build each week's ``Obligation`` from the imports booked by then, or the result sees the
    quarter's real volume in advance."""

    imports: Sequence[Import] = ()

    def __init__(self, imports: Iterable[Import | Mapping[str, Any]] = ()) -> None:
        object.__setattr__(self, "imports", _imports(imports))

    @cached_property
    def _index(self) -> Prepared:
        # These four original calls take all supplied rows. Snapshot calls
        # still use the original reporting dates in self.imports.
        return Prepared._supplied(self)

    def _query(self, query: _native.Query) -> _native.Answer | None:
        # Keep a strong reference across the GIL-releasing call even if two
        # threads build the first index concurrently.
        book = self._index
        answer = _native.Answer()
        status = _native.lib.ets_prepared_query(book._handle, ctypes.byref(query), 1, ctypes.byref(answer))
        if status == InvalidInput.code:
            # Repeat only a refusal through the scalar API for its precise
            # field name, overflow message and absence of a batch index.
            return None
        _check(status)
        return answer

    def __getstate__(self) -> dict[str, Any]:
        # Native handles only live in this process.
        return {k: v for k, v in vars(self).items() if k != "_index"}


@dataclass(frozen=True)
class CertificatePrice:
    """The price payable on a day, as ``price_in_force`` returns it.

    ``value``: EUR per certificate, to the cent. ``status``: ``"computed"`` (the week's
    volume-weighted auction average), ``"carried"`` (the week had no auctions, or all were
    cancelled, so it takes the price of the last week that had them) or ``"reconstructed"``
    (carried from 2026 auctions, before the weekly price began). ``week``: the ISO week whose
    price this is (``"2027-W05"``), ``week_start`` its first day (1 January 2027 for ``"2026-W53"``,
    the first weekly price, whose week is cut at the start of weekly pricing). ``source_week`` and
    ``source_week_start``: the auction week the value comes from, the same week when computed
    and an earlier one when carried. ``published_on`` is the scheduled Commission publication
    date for ``week``. ``on_sale_from`` and ``on_sale_until`` bound the inclusive payment window
    (Arts. 20 and 21). Both are None for quotes expiring before sales open on 1 February 2027.
    ``next_change`` starts the next weekly quote even if its price is carried forward.
    ``mode`` is ``"live"`` or ``"as_if"`` for a hypothetical weekly replay.
    ``rule`` and ``rule_url``: the article that sets the price in force, for a log to cite, and
    ``readings``: the ids of the readings of open law the price depends on (docs/readings.mdx).
    They belong to the type, so ``serialize`` leaves them out."""

    rule: ClassVar[str] = "Article 21(1)"
    rule_url: ClassVar[str] = _LAW + "21"
    readings: ClassVar[str] = "R-1, R-2, R-3, R-4, R-5, R-6, R-8, R-9"

    value: Decimal
    status: str
    week: str
    week_start: datetime.date
    source_week: str
    source_week_start: datetime.date
    published_on: datetime.date
    on_sale_from: datetime.date | None
    on_sale_until: datetime.date | None
    next_change: datetime.date
    mode: str = "live"


_STATUS = {1: "computed", 3: "carried", 6: "reconstructed"}


def _table_fields(data: Any, table: str) -> list[str] | None:
    """Project eager tables onto just the fields consumed by the calculation."""
    if hasattr(data, "column_names") and callable(getattr(data, "to_pylist", None)):
        columns = data.column_names
    elif hasattr(data, "columns") and (
        callable(getattr(data, "to_dicts", None)) or callable(getattr(data, "to_dict", None))
    ):
        columns = data.columns
        # Iterate a pandas Index once, including duplicate-name validation.
        if not isinstance(columns, list):
            columns = list(columns)
    else:
        return None
    if len(set(columns)) != len(columns):
        raise InvalidInput(f"{table} has duplicate column names.", {"table": table})
    required = ("date", "clearing_price", "volume") if table == "auctions" else ("date", "mass_kg", "certificates")
    for column in required:
        if column not in columns:
            raise InvalidInput(
                f"{table} lacks {column}.{_renamed(columns, column)}", {"table": table, "column": column}
            )
    optional = ("auction", "cancelled", "known_on") if table == "auctions" else ("known_on",)
    return [*required, *(k for k in optional if k in columns)]


class _Row(Mapping[str, Any]):
    """A view into selected columns, without allocating a dict per row."""

    def __init__(self, fields: dict[str, Any], index: int):
        self.fields = fields
        self.index = index

    def __getitem__(self, key: str) -> Any:
        return self.fields[key][self.index]

    def __len__(self) -> int:
        return len(self.fields)

    def __iter__(self) -> Iterator[str]:
        return iter(self.fields)


def _records(data: Any, table: str) -> Iterable[Any]:
    names = _table_fields(data, table)
    if names is None:
        if isinstance(data, Iterable) and not isinstance(data, (Mapping, str, bytes)):
            return data
        raise InvalidInput(f"{table} must be a table or sequence of rows, got {type(data).__name__}.", {"table": table})
    fields = {}
    for name in names:
        series = data[name]
        fields[name] = series.to_pylist() if hasattr(series, "to_pylist") else series.to_list()
    return (_Row(fields, i) for i in range(len(data)))


def _renamed(present: Any, missing: str) -> str:
    """A hint when a table still uses the old name of a column."""
    if missing == "certificates" and "holding_base" in present:
        return " The column holding_base is now called certificates: rename it."
    return ""


def _import_records(imports: Any) -> Iterable[Any]:
    if isinstance(imports, (Import, str, bytes)):
        raise InvalidInput(f"imports must be a list of Import; got {type(imports).__name__}.", {"table": "imports"})
    return _records(imports, "imports")


def _import_row(m: Any, i: int) -> Import:
    where = {"table": "imports", "row": i}
    if isinstance(m, Mapping):
        missing = [k for k in ("date", "mass_kg", "certificates") if k not in m]
        if missing:
            raise InvalidInput(f"imports row {i} lacks {', '.join(missing)}.{_renamed(m, missing[-1])}", where)
        try:
            reported = _field("known_on", _day, m["known_on"], "known_on") if "known_on" in m else None
            m = Import(m["date"], _cell(m["mass_kg"]), _cell(m["certificates"]), known_on=reported)
        except InvalidInput as e:
            raise InvalidInput(f"imports row {i}: {e.message}", {**where, **e.detail}) from None
    if not isinstance(m, Import):
        raise InvalidInput(
            f"imports row {i} must be an Import or a dict with date, mass_kg and certificates; "
            f"got {type(m).__name__}. From pandas, pass df.to_dict('records').",
            where,
        )
    return m


def _imports(imports: Any) -> tuple[Import, ...]:
    return tuple(m if type(m) is Import else _import_row(m, i) for i, m in enumerate(_import_records(imports)))


def _cell(value: Any) -> Any:
    """A whole number read from a table: pandas reads a column with a blank cell as floats, so
    80000.0 is 80000, and the csv module reads text, so "80000" is 80000. A blank is None. Any
    other value is left for the field's own check."""
    if isinstance(value, str):
        text = value.strip()
        if not text:
            return None
        try:
            number = Decimal(text)
        except InvalidOperation:
            return value
        return (
            int(number)
            if number.is_finite() and number == number.to_integral_value() and number.copy_abs() < 2**63
            else value
        )
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return value


def _flag(value: Any) -> Any:
    """``cancelled`` read from a table: blank is False; the csv module's text "True"/"False" (also
    "1"/"0", "yes"/"no") is the bool it names. Any other value is left for the field's check."""
    if _missing(value):
        return False
    if isinstance(value, str):
        text = value.strip().lower()
        if text in ("", "false", "0", "no"):
            return False
        if text in ("true", "1", "yes"):
            return True
    return value


def _auction(a: Any, row: int) -> Auction:
    """Row ``row`` of ``auctions`` as an ``Auction``: refusals name the table and row."""
    where = {"table": "auctions", "row": row}
    if isinstance(a, Auction):
        return a
    if not isinstance(a, Mapping):
        raise InvalidInput(
            f"auctions row {row} must be an Auction or a dict with date, clearing_price and volume; "
            f"got {type(a).__name__}. From pandas, pass df.to_dict('records').",
            where,
        )
    missing = [k for k in ("date", "clearing_price", "volume") if k not in a]
    if missing:
        raise InvalidInput(
            f"auctions row {row} has no {', '.join(missing)}: a dict needs date, clearing_price and volume "
            "(clearing_price None for an auction not held yet).",
            {**where, "column": missing[0]},
        )
    label: Any = a.get("auction")
    cancelled: Any = a.get("cancelled")
    try:
        return Auction(
            a["date"],
            a["clearing_price"],
            _cell(a["volume"]),
            "EU" if _missing(label) or (isinstance(label, str) and not label.strip()) else label,
            cancelled=_flag(cancelled),
            known_on=None if _missing(a.get("known_on")) else a["known_on"],
        )
    except InvalidInput as e:
        raise InvalidInput(f"auctions row {row}: {e.message}", {**where, "column": e.detail.get("column")}) from None


# The C struct holds 7 bytes of label. A longer label travels as "~" and six characters of
# its FNV-1a hash (36 bits), remembered here so errors can show the label given.
_LONG_LABELS: dict[str, str] = {}
_KEY_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_"


def _label_key(label: str) -> bytes:
    raw = label.encode("utf-8")
    if len(raw) <= 7:
        return raw
    h = 0xCBF29CE484222325
    for b in raw:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    key = "~" + "".join(_KEY_ALPHABET[(h >> (6 * i)) & 63] for i in range(6))
    if len(_LONG_LABELS) < 4096:
        _LONG_LABELS.setdefault(key, label)
    return key.encode()


def _label_text(message: str) -> str:
    """The engine's message with each long label's key shown as the label given."""
    for key in set(re.findall(r'"(~[A-Za-z0-9_-]{6})"', message)):
        if key in _LONG_LABELS:
            message = message.replace(f'"{key}"', repr(_LONG_LABELS[key]))
    return message


# The C struct's names for the columns Python names otherwise.
_C_COLUMNS = {"price_micros": "clearing_price", "volume_t": "volume", "platform": "auction"}


def _status(code: int) -> str:
    """The price status's name; a code this package does not know is an engine fault, not a KeyError."""
    if code not in _STATUS:
        raise EngineError(
            f"the library returned price status {code}, which this package does not know. Update the quant_cbam package."
        )
    return _STATUS[code]


def _int32s(values: Sequence[int]) -> Any:
    return (ctypes.c_int32 * len(values))(*values)


# ---- the functions ----------------------------------------------------------------


def _auction_rows(auctions: Any) -> Any:
    if isinstance(auctions, ctypes.Array) and auctions._type_ is _native.Auction:
        return auctions
    if isinstance(auctions, dict):
        from ._buffers import auction_columns, priced_auctions

        if "clearing_price_cents" in auctions:
            return priced_auctions(auctions)

        auctions = auction_columns(auctions)
    # Re-read the sequence every time. Only an immutable individual row can
    # reuse its encoding. Keep the caller's order for native diagnostics.
    rows = auctions if type(auctions) in (list, tuple) else _records(auctions, "auctions")
    sales = [a if type(a) is Auction else _auction(a, i) for i, a in enumerate(rows)]
    result: Any = (_native.Auction * len(sales)).from_buffer_copy(b"".join(a._packed for a in sales))
    if any(a.known_on is not None for a in sales):
        result.known = _int32s([_ymd(a.known_on) if a.known_on is not None else 0 for a in sales])
    return result


def _period(value: str) -> bytes:
    if not isinstance(value, str) or not value.isascii() or not 1 <= len(value) <= 15 or "\0" in value:
        raise InvalidInput(
            "Give a period such as '2027-W14' in 1 to 15 ASCII characters without NUL.", {"column": "period"}
        )
    return value.encode("ascii")


@dataclass(frozen=True, init=False)
class Published:
    """A CBAM price released after the stated week or quarter ended.

    Experimental: may change in a minor release.
    """

    period: str
    price: Decimal
    published_on: datetime.date

    def __init__(self, period: str, price: Decimal | str, published_on: DateLike) -> None:
        _period(period)
        try:
            amount = _price(price) if isinstance(price, (str, Decimal)) else None
        except InvalidInput:
            amount = None
        if amount is None:
            raise InvalidInput(
                "Give a positive published price in whole cents as Decimal or text.", {"column": "price"}
            )
        object.__setattr__(self, "period", period)
        object.__setattr__(self, "price", amount)
        object.__setattr__(self, "published_on", _field("published_on", _day, published_on, "published_on"))


@dataclass(frozen=True)
class Fixing:
    """One observed period. Value is EUR per tonne, including any release known by as_of.

    Experimental: may change in a minor release.
    """

    period: str
    value: Decimal
    status: str
    complete: bool
    carried_from: str | None
    computed_cents: int | None
    published_cents: int | None

    @property
    def difference_cents(self) -> int | None:
        """Published minus computed cents, when both are available."""
        if self.published_cents is None or self.computed_cents is None:
            return None
        return self.published_cents - self.computed_cents


@overload
def fixing(
    auctions: Iterable[Auction | Mapping[str, Any]],
    period: str,
    *,
    as_of: DateLike,
    strict: bool = False,
    partial: bool = False,
    published: Iterable[Published] = (),
    index: Literal["CBAM", "AUCTION"] = "CBAM",
) -> Fixing: ...


@overload
def fixing(
    auctions: Iterable[Auction | Mapping[str, Any]],
    period: str | Iterable[str],
    *,
    as_of: DateLike | Iterable[DateLike],
    strict: bool = False,
    partial: bool = False,
    published: Iterable[Published] = (),
    index: Literal["CBAM", "AUCTION"] = "CBAM",
) -> Fixing | list[Fixing | Refused]: ...


def fixing(
    auctions: Iterable[Auction | Mapping[str, Any]],
    period: str | Iterable[str],
    *,
    as_of: DateLike | Iterable[DateLike],
    strict: bool = False,
    partial: bool = False,
    published: Iterable[Published] = (),
    index: Literal["CBAM", "AUCTION"] = "CBAM",
) -> Fixing | Refused | list[Fixing | Refused]:
    """Observe a fixing through as_of. Allow partial for a running week or a mean of completed weeks.

    CBAM groups weeks by Monday and gives each rounded fixing equal weight.
    AUCTION weights clearing prices by volume and accepts no releases.
    Pair periods and as_of dates in caller order. Scalars broadcast. Batches
    retain row refusals unless strict=True. The latest visible publication wins.
    Use price_in_force for the certificate price payable on a particular day.

    Experimental: may change in a minor release.
    """
    if not isinstance(partial, bool):
        raise InvalidInput("partial must be True or False.")
    if not isinstance(index, str) or index not in ("CBAM", "AUCTION"):
        raise InvalidInput("index must be 'CBAM' or 'AUCTION'.")
    from ._workflow import _columns

    if not isinstance(strict, bool):
        raise InvalidInput("strict must be True or False.")
    many, queries = _columns(dict(period=period, as_of=as_of))
    rows = _auction_rows(auctions)
    releases = []
    for i, row in enumerate(_records(published, "published")):
        if not isinstance(row, Published):
            raise InvalidInput("Supply Published rows.", {"table": "published", "row": i})
        numerator, denominator = row.price.as_integer_ratio()
        releases.append(
            _native.Published(_period(row.period), _ymd(row.published_on), 0, numerator * 1_000_000 // denominator)
        )
    prices = (_native.Published * len(releases))(*releases)
    results: list[Fixing | Refused] = []
    for j, query in enumerate(queries):
        try:
            request = _native.FixingRequest(
                _period(query["period"]), _ymd(_day(query["as_of"], "as_of")), int(index == "AUCTION"), int(partial), 0
            )
            results.append(_observe(rows, prices, request))
        except InputError as error:
            if not many:
                raise
            error.detail["batch_index"] = j
            if strict:
                raise
            results.append(Refused(error))
    return results if many else results[0]


def _observe(rows: Any, prices: Any, request: _native.FixingRequest) -> Fixing:
    out = _native.FixingResult()
    args = (rows, len(rows), prices, len(prices), ctypes.byref(request), ctypes.byref(out))
    status = (
        _native.lib.ets_fixing_known(rows.known, *args) if hasattr(rows, "known") else _native.lib.ets_fixing(*args)
    )
    if status:
        text, detail = _native.last_error()
        if detail.get("table") == "auctions" and detail.get("column") in _C_COLUMNS:
            detail["column"] = _C_COLUMNS[detail["column"]]
        _raise(status, text, detail)
    name = {2: "published", 4: "partial"}.get(out.status) or _status(out.status)
    return Fixing(
        out.period.decode("ascii"),
        _price_value(out.value_micros),
        name,
        bool(out.complete),
        out.carried_from.decode("ascii") or None,
        None if out.computed_cents == -1 else out.computed_cents,
        None if out.published_cents == -1 else out.published_cents,
    )


def _deprecated(name: str, replacement: str) -> None:
    warnings.warn(f"{name} is deprecated. Use {replacement} instead.", DeprecationWarning, stacklevel=3)


def price_in_force(
    auctions: Iterable[Auction | Mapping[str, Any]],
    as_of: DateLike,
    *,
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
) -> CertificatePrice:
    """The CBAM certificate price payable on ``as_of``, in EUR per certificate.

    ``as_of`` is the date of purchase: the day the platform receives your full payment in cleared
    funds, not the day you decide or send it (Delegated Regulation C(2026) 8367 Art. 1(4), adopted
    25 November 2026). A payment that clears on or after the day the price changes is cancelled
    and returned (Art. 13(1)), so pass the day you expect the funds to clear.

    Supply Commission holidays through the following week for the inclusive end date.
    Dates describe the schedule. January quotes can precede the opening of sales (Art. 20).

    From 2027 the price is set for each calendar week, Monday to Sunday: the average of the
    clearing prices of that week's EU ETS auctions, weighted by volume and rounded to the cent. The
    Commission publishes it on the first working day of the following week, and it is on sale from
    the next working day to the first working day of the week after (Regulation (EU) 2023/956
    Art. 21(1) and (2); Implementing Regulation (EU) 2025/2548 Arts. 5 and 8(1)). So from Tuesday
    to Sunday you pay last week's average, and on Monday the week before last. A week without
    auctions, such as those over Christmas, takes the price of the last week that had them. The
    rule and its sources: ``engine/reference/fixing.md``.

    ``auctions``: the EU ETS auctions, as ``Auction`` or dicts with ``date``, ``clearing_price``,
    ``volume`` and optionally ``auction`` and ``cancelled``, in any order. Pass every platform
    (common and opt-out) and no ETS2 auctions. Auctions dated after ``as_of`` are ignored, so the
    whole history may be passed without look-ahead; so is an auction in the week of ``as_of`` with no
    price yet, since that week's price is not on sale.

    Every week you pass is taken as complete, the first one too: the library cannot tell a week
    you cut short from one with few auctions. So never trim the history to a rolling window by
    date (``a.date >= as_of - 7 days`` drops the Monday of the week the price comes from). Pass it
    all, or cut it at a Monday at least two weeks before ``as_of``.

    Because a week without auctions carries the last price, a week missing from your data would
    give a stale price. So every week the price can come from must have an auction, held or
    ``cancelled=True``, or be one of the ``no_auction_weeks``: last week, the week before, and back
    to the nearest week with a priced auction. Otherwise ``MissingAuction`` names the week. A gap
    further back cannot change the price and is not refused.

    ``as_of``: a date from 2027. ``holidays``: Commission holidays; none is assumed. A holiday on
    a Monday delays publication a day, so the old price stays on sale a day longer.
    With ``as_if=True`` the weekly rule runs on whole historical weeks,
    including before 2027. The quote and its sale dates are hypothetical.
    Supply complete auction weeks on their original dates.

    ``no_auction_weeks``: the weeks with no auction scheduled, each named by any day in it. Left
    out, the weeks holding 25 December and 1 January; a list, even empty, replaces that default.

    >>> week = [Auction("2027-04-06", "80.00", 1000), Auction("2027-04-08", "84.00", 3000)]
    >>> p = price_in_force(week, "2027-04-14")
    >>> p.value, p.status, p.week, p.source_week
    (Decimal('83.00'), 'computed', '2027-W14', '2027-W14')

    Raises ``MissingAuction`` when an auction dated before ``as_of`` has no price or a week has no
    auction; ``MissingFixing`` when no price is on sale on ``as_of``, before 5 January 2027 too (see its
    ``detail["reason"]``); ``InvalidInput`` when an input is malformed, with ``detail`` naming its ``table``, ``row`` and ``column``.
    """
    _deprecated("price_in_force", "price(..., typed=True)")
    day = _day(as_of, "as_of")
    rows = _auction_rows(auctions)
    if _replay(as_if) or hasattr(rows, "known"):
        from ._workflow import _answers

        requests = (_native.Query * 1)(_native.Query(9 if as_if else 1, _ymd(day)))
        timing = (_native.QuoteTiming * 1)()
        answers, _ = _answers(
            "price", requests, windows=timing, auctions=rows, holidays=holidays, no_auction_weeks=no_auction_weeks
        )
        return _decode_price(answers[0].price, timing[0], as_if=as_if)
    closed = _days(holidays, "holidays")
    quiet = None if no_auction_weeks is None else _days(no_auction_weeks, "no_auction_weeks")
    weeks = [_ymd(d) for d in quiet or ()]
    out = _native.CertificatePrice()
    calendar = _int32s([_ymd(d) for d in closed])
    status = _native.lib.ets_price_in_force(
        rows,
        len(rows),
        _ymd(day),
        calendar,
        len(closed),
        None if quiet is None else _int32s(weeks or [0]),
        len(weeks),
        ctypes.byref(out),
    )
    _check_price(status)
    dates = _native.QuoteTiming()
    query = _native.Query(1, _ymd(day))
    _check_price(_native.lib.ets_price_timing(None, ctypes.byref(query), 1, calendar, len(closed), ctypes.byref(dates)))
    return _decode_price(out, dates)


def _check_price(status: int) -> None:
    if status != 0:
        text, detail = _native.last_error()
        message: str | None = None
        if detail.get("column") in _C_COLUMNS:
            detail["column"] = _C_COLUMNS[detail["column"]]
        if detail.get("table") == "auctions" and detail.get("column") == "date" and "same date" in text:
            message = text.replace("platform (", "auction label (").replace("platform labels", "auction labels")
            message += " Rows without an auction label are labelled 'EU'; label each row by its auction, any length."
        elif status == 2 and detail.get("column") == "clearing_price":
            message = text.replace("mark it cancelled", "mark it cancelled=True")
        elif status == 2:
            message = (
                text + " In Python: Auction(date, None, volume, cancelled=True) for a cancelled auction, or "
                "no_auction_weeks=[...] for a week with none scheduled."
            )
        _raise(status, message, detail)


def _price_value(micros: int) -> Decimal:
    # The engine rounds once. Preserve cents or the four places of an index fixing.
    euros, fraction = divmod(micros, 1_000_000)
    if fraction % 10_000:
        return Decimal(f"{euros}.{fraction // 100:04d}")
    return Decimal(f"{euros}.{fraction // 10_000:02d}")


def _replay(as_if: bool) -> bool:
    if not isinstance(as_if, bool):
        raise InvalidInput("as_if must be True or False.")
    return as_if


def _decode_price(
    out: _native.CertificatePrice, dates: _native.QuoteTiming, *, as_if: bool = False
) -> CertificatePrice:
    return CertificatePrice(
        mode="as_if" if as_if else "live",
        value=_price_value(out.value_micros),
        status=_status(out.status),
        week=out.week.decode("ascii"),
        week_start=_date(out.week_start),
        source_week=out.source_week.decode("ascii"),
        source_week_start=_date(out.source_week_start),
        published_on=_date(dates.published_on),
        next_change=_date(dates.next_change),
        on_sale_from=_date(dates.on_sale_from) if dates.on_sale_from else None,
        on_sale_until=_date(dates.on_sale_until) if dates.on_sale_until else None,
    )


def _iso(ymd: int) -> str:
    return f"{ymd // 10_000:04d}-{ymd // 100 % 100:02d}-{ymd % 100:02d}"


def required_holding(obligation: Obligation | Iterable[Import | Mapping[str, Any]], as_of: DateLike) -> int:
    """Whole certificates to hold at the end of the quarter holding ``as_of`` (Art. 22(2), 22(2a)).

    From 2027, at the end of each quarter: 50% of the import certificates of the imports dated from
    1 January of ``as_of``'s year up to that quarter end, half a certificate rounded up. Imports
    of earlier years or after the quarter end are ignored.

    Every import you pass counts as already known on ``as_of``, including those dated after it
    within its quarter: they are your forecast. In a backtest, passing the whole year's actual
    imports leaks the rest of the quarter into each decision. Use ``qc.holding(imports, dates)``
    instead, which counts each import only from its ``known_on`` (its date when not given), and a
    forecast only as a row with its own ``known_on``.

    It is zero:

    - before 2027;
    - while the mass imported in the year up to that quarter end is 50,000 kg or less
      (exactly 50,000 kg is not liable);
    - at the end of the quarter in which the year's mass first exceeds 50,000 kg: the first check
      is at the end of the next quarter (Art. 22(2a)). The mass is counted per calendar year
      (Art. 2a(1)), so this applies again each year, and the 31 March check is always zero. A
      crossing in the fourth quarter has no check that year.

    Electricity and hydrogen are out of scope: the threshold does not apply to them (Art. 2a(4)),
    so their 50% is due at every quarter end, 31 March included. Leave them out of the imports.

    Compare the result with the certificates on your CBAM registry account. Those surrendered
    for the previous year's declaration leave it; the engine's reading (``account.md`` X2) still
    counts the ones surrendered during Q3 at the 30 September check. So from the fourth quarter,
    a running count of certificates bought overstates the holding.

    ``obligation``: an ``Obligation`` or a list of ``Import``. Raises ``InvalidInput`` for a bad
    import, with ``detail["table"] == "imports"`` and its ``row``, or a bad ``as_of``.

    >>> required_holding([Import("2027-01-15", 80_000, 4_000)], "2027-04-07")
    2000
    """
    _deprecated("required_holding", "holding(..., supplied=True)")
    return _supplied_holding(obligation, as_of)


def _supplied_holding(obligation: Obligation | Iterable[Import | Mapping[str, Any]], as_of: DateLike) -> int:
    if isinstance(obligation, Obligation):
        day = _day(as_of, "as_of")
        # Include caller-supplied plans through the last day of this quarter.
        end = day.year * 10000 + (331, 630, 930, 1231)[(day.month - 1) // 3]
        answer = obligation._query(_native.Query(2, end))
        if answer is not None:
            return int(answer.quantity)
    rows, count = _rows(obligation)
    out = ctypes.c_int64()
    _check(_native.lib.ets_required_holding(rows, count, _ymd(_day(as_of, "as_of")), ctypes.byref(out)))
    return out.value


def last_week_of_quarter(as_of: DateLike, *, holidays: Iterable[DateLike] = (), fill_lag: int = 0) -> bool:
    """Whether a decision taken once a week on ``as_of`` is the last that can buy before the
    quarter-end holding check (31 March, 30 June, 30 September, 31 December), from 2027.

    With zero lag, true when every later weekly decision day up to the quarter end (``as_of`` plus 7, 14, ...
    days) is one of the Commission ``holidays``. With none, that is the quarter-end day and the six
    days before it: a decision taken once a week, on any weekday, lands there exactly once a
    quarter. With 31 December a holiday, a Friday decision's last week is the 24th. False before
    2027.

    This is a convention for a weekly decision, not a rule of the regulation: a decision taken
    more often gets several True days in a quarter, and one taken less often can miss the week.

    With ``fill_lag`` Commission working days until payment clears, each decision's order is
    placed on its first valid day under C(2026) 8367 Art. 13(1) (reading R-26): the decision
    day, or the first later working day whose payment stays in the same weekly sale window
    (``order_valid``). Today's order must still clear by quarter end, and every later open
    decision's too late. With zero lag the order is placed and paid the same day, untested.

    >>> last_week_of_quarter("2027-12-24"), last_week_of_quarter("2027-12-24", holidays=["2027-12-31"])
    (False, True)
    """
    _deprecated("last_week_of_quarter", "last_week")
    day = _day(as_of, "as_of")
    lag = _whole(fill_lag, "fill_lag")
    if lag:
        return bool(last_week(day, holidays=holidays, fill_lag=lag))
    closed = [] if type(holidays) is tuple and not holidays else [_ymd(d) for d in _days(holidays, "holidays")]
    out = ctypes.c_int32()
    _check(
        _native.lib.ets_last_week_of_quarter(
            _ymd(day), _int32s(closed) if closed else None, len(closed), ctypes.byref(out)
        )
    )
    return bool(out.value)


@dataclass(frozen=True)
class SurrenderDue:
    """What to surrender for one year's imports, as ``surrender_due`` returns it.

    ``certificates``: whole certificates; 0 when not liable. ``deadline``: 30 September of the next
    year. ``liable``: the year's mass is above 50,000 kg. ``declared``: ``certificates`` is the
    declared figure; False when it is the estimate from import certificates. ``rule`` and
    ``rule_url`` cite the article, as on ``CertificatePrice``.
    """

    rule: ClassVar[str] = "Article 22(1)"
    rule_url: ClassVar[str] = _LAW + "22"
    readings: ClassVar[str] = "R-21, R-23, R-24"

    certificates: int
    deadline: datetime.date
    liable: bool
    declared: bool

    @property
    def quantity(self) -> int:
        """Whole certificates due."""
        return self.certificates

    @property
    def estimated(self) -> bool:
        """True when the annual figure is an estimate from import certificates."""
        return self.liable and not self.declared


def _rows(imports: Obligation | Iterable[Import | Mapping[str, Any]]) -> tuple[Any, int]:
    if isinstance(imports, Obligation):
        imports = imports.imports
    rows = imports if type(imports) in (list, tuple) else _import_records(imports)
    packed = [m._packed if type(m) is Import else _import_row(m, i)._packed for i, m in enumerate(rows)]
    return (_native.Import * len(packed)).from_buffer_copy(b"".join(packed)), len(packed)


def _import_year(year: Any, first: int) -> int:
    if isinstance(year, bool) or not hasattr(year, "__index__") or isinstance(year, (float, Decimal)):
        raise InvalidInput(f"year must be a whole year such as 2027; got {year!r}.")
    value = operator.index(year)
    if not first <= value <= 9998:
        raise InvalidInput(f"year must be from {first} to 9998; got {value}.")
    return int(value)


def surrender_due(
    obligation: Obligation | Iterable[Import | Mapping[str, Any]],
    year: SupportsIndex,
    *,
    declared: SupportsIndex | None = None,
) -> SurrenderDue:
    """Whole certificates to surrender for the imports dated in ``year``, and by when (Art. 22(1)).

    By 30 September of the next year, a declarant surrenders certificates for the embedded
    emissions it declared and had verified for ``year``. Pass that figure as ``declared`` (whole
    certificates, tonnes CO2e) once you have it. Without it the year's import certificates, the total of
    the imports' ``certificates``, stand in as an estimate and ``declared`` on the result is
    False: the declaration is what counts, and if none is made the authority's assessment does.

    The estimate tends to be low. Import certificates on default values leave out the mark-up
    (Art. 22(2)(a)), which a declaration or assessment on default values includes; a base taken
    from last year's surrender (Art. 22(2)(b)) is last year's figure, not this year's.

    ``deadline`` is the date as written, which can fall on a weekend (30 September 2028 is a
    Saturday). The certificates must be on the account to surrender them, and a purchase counts
    from the day its funds clear, so allow for that before the date.

    Nothing is due, whatever is declared, when the year's mass is 50,000 kg or less (Art. 2a). The
    mass is the imports dated in ``year``; others are ignored. ``year`` is 2026 or later: 2026
    imports are surrendered for by 30 September 2027.

    >>> surrender_due([Import("2027-02-01", 60_000, 101)], 2027)
    SurrenderDue(certificates=101, deadline=datetime.date(2028, 9, 30), liable=True, declared=False)
    """
    _deprecated("surrender_due", "surrender")
    figure = -1 if declared is None else _whole(declared, "declared")
    y = _import_year(year, 2026)
    if isinstance(obligation, Obligation):
        answer = obligation._query(_native.Query(4, 0, y, 0, 0, 0, figure))
        if answer is not None:
            return _decode_due(answer.due)
    array, count = _rows(obligation)
    out = _native.SurrenderDue()
    _check(_native.lib.ets_surrender_due(array, count, y, figure, ctypes.byref(out)))
    return _decode_due(out)


def _decode_due(out: _native.SurrenderDue) -> SurrenderDue:
    return SurrenderDue(
        certificates=out.certificates,
        deadline=_date(out.deadline),
        liable=bool(out.liable),
        declared=bool(out.declared),
    )


def repurchase_cap(
    obligation: Obligation | Iterable[Import | Mapping[str, Any]],
    year: SupportsIndex,
    *,
    bought: SupportsIndex,
    repurchased: SupportsIndex = 0,
    as_of: DateLike,
) -> int:
    """How many of the ``bought`` certificates bought in ``year`` may still be sold back on
    ``as_of`` (Art. 23(2)), less the ``repurchased`` of that year already sold back.

    Only imports in the purchase year through ``as_of`` count. Later imports cannot change a past cap.
    The Commission buys back at most what you had to buy that year under the 50% rule: half the
    year's import certificates, half a certificate rounded up, once the year's mass is above 50,000 kg,
    and zero if it first went above in October to December. When the year ends without the threshold being exceeded, all of them may be sold back: "Where
    an authorised CBAM declarant who has been purchasing CBAM certificates in a calendar year on
    the basis of an expectation of exceeding the single mass-based threshold does not exceed such
    a threshold, all those CBAM certificates shall be repurchased upon request" (Art. 23(2),
    second subparagraph). Before the year ends, none. Never more than are left of ``bought``.
    From 1 November of the second year after purchase, the cap is zero because any
    remaining certificates have been cancelled (Art. 24(1)).

    The cap is the engine's reading, ``account.md`` D4 and section 10: the year-end holding
    requirement stands in for what the declarant "had an obligation to purchase", and the year of
    purchase is matched with the imports of that year. A year whose threshold is first exceeded
    in October to December has a cap of zero: its first check falls in the next quarter, in the
    next year (Art. 22(2a)), so ``required_holding`` is zero at every quarter end of it and
    nothing was obliged during it. ``year`` is 2027 or later: certificates
    bought in 2027 for 2026 imports may be sold back only in 2027, up to those held (Art. 23(2a)).
    ``obligation`` is that year's imports, as for ``surrender_due``.

    Not checked: whether a request can be made on ``as_of``. It must be submitted by 31 October
    of a year in which certificates were surrendered (Art. 23(1)), after the previous year's
    surrender is complete. A cap on 15 November is how many could have been sold back, not a
    request you can still make.

    >>> repurchase_cap([Import("2027-02-01", 60_000, 101)], 2027, bought=80, as_of="2028-10-15")
    51
    >>> repurchase_cap([Import("2027-02-01", 60_000, 101)], 2027, bought=80, as_of="2029-11-01")
    0
    """
    _deprecated("repurchase_cap", "repurchase(..., purchased=...)")
    y = _import_year(year, 2027)
    quantity = _whole(bought, "bought")
    returned = _whole(repurchased, "repurchased")
    day = _ymd(_day(as_of, "as_of"))
    if isinstance(obligation, Obligation):
        answer = obligation._query(_native.Query(5, day, y, 0, quantity, returned))
        if answer is not None:
            return int(answer.quantity)
    array, count = _rows(obligation)
    out = ctypes.c_int64()
    _check(_native.lib.ets_repurchase_cap(array, count, y, quantity, returned, day, ctypes.byref(out)))
    return out.value


def _date(ymd: int) -> datetime.date:
    return datetime.date(ymd // 10000, ymd // 100 % 100, ymd % 100)


@dataclass(frozen=True)
class HoldingSplit:
    """What becomes of a lot, as ``holding_split`` returns it: ``surrendered`` by ``surrender_by``,
    ``refundable`` at the price paid if asked by ``sell_back_by``, and ``at_risk``, usable by a later
    surrender up to ``at_risk_until`` and cancelled without compensation on ``cancelled_on``.
    ``rule`` and ``rule_url`` cite the article, as on ``CertificatePrice``."""

    rule: ClassVar[str] = "Article 24(1)"
    rule_url: ClassVar[str] = _LAW + "24"
    readings: ClassVar[str] = "R-13, R-14, R-15, R-17, R-23, R-24"

    surrendered: int
    refundable: int
    at_risk: int
    surrender_by: datetime.date
    sell_back_by: datetime.date
    at_risk_until: datetime.date
    cancelled_on: datetime.date


def holding_split(
    obligation: Obligation | Iterable[Import | Mapping[str, Any]],
    year: SupportsIndex,
    *,
    quantity: SupportsIndex,
    bought: DateLike,
    declared: SupportsIndex | None = None,
    repurchased: SupportsIndex = 0,
) -> HoldingSplit:
    """What becomes of ``quantity`` certificates bought on ``bought`` for the imports of ``year``.

    The lot splits three ways (``engine/reference/account.md`` section 11):

    - ``surrendered``: as many as are due for ``year`` (``surrender_due``, with ``declared`` if
      given), by 30 September of the next year.
    - ``refundable``: of the rest, as many as the sell-back cap of the year of purchase allows
      (``repurchase_cap`` on 31 October of the next year). "The repurchase price for each CBAM
      certificate shall be the price paid by the authorised CBAM declarant for that certificate at
      the time of purchase" (Art. 23(3)).
    - ``at_risk``: a later surrender can use the remainder through ``at_risk_until``,
      30 September of the second year after purchase. On 1 November of that same year,
      the unused balance expires without compensation (Art. 24(1)).

    The dates are what a cost needs: price each part with your own funding curve, from ``bought`` to
    its date. Purchases run from 1 January of ``year`` through 30 September of the next year.
    The first purchase window opens on 1 February 2027. The purchase year must be at most 9997. The final surrender and cancellation
    dates both fall two years after purchase. The October cap excludes later imports.
    Give the remaining quantity and the number already sold back from this purchase year
    as ``repurchased``. It reduces the annual cap. Without it, ``refundable`` is an upper
    bound for a lot sharing its purchase year. Use ``split_lots`` for related outstanding lots.

    >>> h = holding_split([Import("2027-02-01", 60_000, 10)], 2027, quantity=18, bought="2027-03-01")
    >>> h.surrendered, h.refundable, h.at_risk, str(h.cancelled_on)
    (10, 5, 3, '2029-11-01')
    """
    _deprecated("holding_split", "split(..., purchased_on=...)")
    figure = -1 if declared is None else _whole(declared, "declared")
    y = _import_year(year, 2027)
    size = _whole(quantity, "quantity")
    day = _ymd(_day(bought, "bought"))
    prior = _whole(repurchased, "repurchased")
    if isinstance(obligation, Obligation):
        answer = obligation._query(_native.Query(6, 0, y, day, size, prior, figure))
        if answer is not None:
            return _decode_split(answer.split)
    array, count = _rows(obligation)
    out = _native.HoldingSplit()
    _check(_native.lib.ets_holding_split_with_repurchases(array, count, y, size, day, figure, prior, ctypes.byref(out)))
    return _decode_split(out)


_LOT_CHOICES = {"fifo": 1, "cheapest_surrendered": 2}


def split_lots(
    obligation: Obligation | Iterable[Import | Mapping[str, Any]],
    year: SupportsIndex,
    *,
    lots: Iterable[Sequence[Any] | Mapping[str, Any]],
    choice: str,
    declared: SupportsIndex | None = None,
) -> list[HoldingSplit]:
    """What becomes of each of several lots bought for the imports of ``year``: ``holding_split``
    across lots, sharing one obligation and one sell-back cap per purchase year
    (``engine/reference/account.md`` section 11). One ``HoldingSplit`` per lot, in the order given.

    ``lots``: ``(bought, quantity)`` or ``(bought, quantity, price)`` tuples, or mappings with
    those keys. ``price`` is the EUR paid per certificate, in whole cents, as for an auction.

    ``choice`` is required. The regulation does not say which lots the registry uses for a
    surrender or a sell-back, so none is assumed:

    - ``"fifo"``: the oldest lots are surrendered first; of the rest, the oldest are sold back
      first. Prices are not needed.
    - ``"cheapest_surrendered"``: the cheapest lots are surrendered first; of the rest, the
      dearest are sold back first, since a sell-back repays "the price paid by the authorised CBAM
      declarant for that certificate at the time of purchase" (Art. 23(3)). Every lot needs a price.

    Ties go to the earlier purchase, then to the lot given first. Certificates due for ``year``
    are surrendered in that order; each purchase year's cap on 31 October of the next year is
    refunded in the sell-back order; the rest of each lot is at risk. Lots bought in ``year`` and
    in the next year have separate caps and separate cancellation dates. One lot gives
    ``holding_split``'s answer.

    >>> lots = [("2027-03-01", 12, "80.00"), ("2027-06-01", 6, "70.00"), ("2028-02-01", 4, "90.00")]
    >>> h = split_lots([Import("2027-02-01", 60_000, 10)], 2027, lots=lots, choice="fifo")
    >>> [(p.surrendered, p.refundable, p.at_risk) for p in h]
    [(10, 2, 0), (0, 3, 3), (0, 0, 4)]
    >>> h = split_lots([Import("2027-02-01", 60_000, 10)], 2027, lots=lots, choice="cheapest_surrendered")
    >>> [(p.surrendered, p.refundable, p.at_risk) for p in h]
    [(4, 5, 3), (6, 0, 0), (0, 0, 4)]

    Experimental: may change in a minor release.
    """
    if not isinstance(choice, str) or choice not in _LOT_CHOICES:
        raise InvalidInput(
            f"choice must be 'fifo' or 'cheapest_surrendered'; got {choice!r}. The regulation does not "
            "say which lots are used, so none is assumed."
        )
    figure = -1 if declared is None else _whole(declared, "declared")
    y = _import_year(year, 2027)
    if isinstance(lots, (str, bytes, Mapping)):
        raise InvalidInput("lots must be a list of (bought, quantity[, price]) rows or mappings.")
    packed = []
    for i, row in enumerate(lots):
        where = {"table": "lots", "row": i}
        if isinstance(row, Mapping):
            fields = (row.get("bought"), row.get("quantity"), row.get("price"))
        elif isinstance(row, Sequence) and not isinstance(row, (str, bytes)) and len(row) in (2, 3):
            fields = (row[0], row[1], row[2] if len(row) == 3 else None)
        else:
            raise InvalidInput(
                f"lots row {i} must be (bought, quantity) or (bought, quantity, price); got {row!r}.", where
            )
        try:
            day = _ymd(_field("bought", _day, fields[0], "bought"))
            quantity = _field("quantity", _whole, fields[1], "quantity")
            price = _field("price", _price, fields[2])
        except InvalidInput as e:
            message = e.message.replace("clearing_price", "price")
            raise InvalidInput(f"lots row {i}: {message}", {**where, "column": e.detail.get("column")}) from None
        micros = -1
        if price is not None:
            numerator, denominator = price.as_integer_ratio()
            micros = numerator * 1_000_000 // denominator
        packed.append(_native.Lot(day, 0, quantity, micros))
    array, count = _rows(obligation)
    given = (_native.Lot * len(packed))(*packed)
    out = (_native.HoldingSplit * len(packed))()
    _check(_native.lib.ets_split_lots(array, count, y, given, len(packed), figure, _LOT_CHOICES[choice], out))
    return [_decode_split(h) for h in out]


def _decode_split(out: _native.HoldingSplit) -> HoldingSplit:
    return HoldingSplit(
        surrendered=out.surrendered,
        refundable=out.refundable,
        at_risk=out.at_risk,
        surrender_by=_date(out.surrender_by),
        sell_back_by=_date(out.sell_back_by),
        at_risk_until=_date(out.at_risk_until),
        cancelled_on=_date(out.cancelled_on),
    )


# The compact interface also uses the checked constructors and decoders above.
from ._arrays import last_week_array, price_array, repurchase_array, split_array, surrender_array  # noqa: E402
from ._prepared import Prepared, prepare  # noqa: E402
from ._schema import schema  # noqa: E402
from ._workflow import (  # noqa: E402
    holding,
    holding_array,
    last_week,
    order_valid,
    price,
    repurchase,
    serialize,
    split,
    surrender,
    working_day,
)
