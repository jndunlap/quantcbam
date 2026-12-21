"""An immutable local book. The native snapshot owns totals, never Python input buffers."""

from __future__ import annotations

import ctypes
import datetime
import weakref
from array import array
from collections.abc import Iterable, Mapping
from decimal import Decimal
from typing import TYPE_CHECKING, Any, cast, overload

from . import (
    CertificatePrice,
    DateLike,
    HoldingSplit,
    InvalidInput,
    Refused,
    SurrenderDue,
    _auction_rows,
    _check,
    _date,
    _day,
    _days,
    _decode_due,
    _decode_split,
    _int32s,
    _native,
    _price_value,
    _replay,
    _ymd,
)
from ._arrays import _array
from ._buffers import _EPOCH, _prepare, _ptr, pointers, query_days
from ._workflow import Counts, Dates, Detail, _run

if TYPE_CHECKING:
    from ._portfolio import Portfolio


def _handle(
    imports: Any,
    forecast: Any,
    auctions: Any,
    holidays: Iterable[DateLike],
    quiet: Iterable[DateLike] | None,
    parent: Any = None,
    *,
    supplied: bool = False,
) -> ctypes.c_void_p:
    rows = _prepare(imports, "imports")
    if supplied:
        rows = rows._replace(known=None)
    plans = _prepare(forecast, "forecast")
    result = ctypes.c_void_p()
    if parent is not None:
        # Appending inherits the parent calendar and auctions.
        _check(_native.lib.ets_prepare(parent, *pointers(rows, plans), None, 0, None, 0, None, 0, ctypes.byref(result)))
        return result
    market = _auction_rows(auctions)
    closed = [_ymd(d) for d in _days(holidays, "holidays")]
    pauses = [] if quiet is None else [_ymd(d) for d in _days(quiet, "no_auction_weeks")]
    _check(
        _native.lib.ets_prepare(
            parent,
            *pointers(rows, plans),
            market,
            len(market),
            _int32s(closed),
            len(closed),
            None if quiet is None else _int32s(pauses or [0]),
            len(pauses),
            ctypes.byref(result),
        )
    )
    if hasattr(market, "known"):
        revised = ctypes.c_void_p()
        try:
            _check(_native.lib.ets_disclosures(result, market.known, len(market), ctypes.byref(revised)))
        finally:
            _native.lib.ets_prepared_free(result)
        return revised
    return result


class Prepared:
    """Daily import totals, auctions and calendar for one declarant. Use prepare() to build one.

    Experimental: may change in a minor release.
    """

    __slots__ = ("__weakref__", "_as_if", "_handle")

    def __init__(
        self,
        imports: Any = (),
        *,
        forecast: Any = (),
        auctions: Any = (),
        holidays: Iterable[DateLike] = (),
        no_auction_weeks: Iterable[DateLike] | None = None,
        as_if: bool = False,
    ) -> None:
        self._as_if = _replay(as_if)
        self._own(_handle(imports, forecast, auctions, holidays, no_auction_weeks))

    @classmethod
    def _supplied(cls, imports: Any) -> Prepared:
        book = object.__new__(cls)
        book._as_if = False
        book._own(_handle(imports, (), (), (), None, supplied=True))
        return book

    def _own(self, handle: ctypes.c_void_p) -> None:
        self._handle = handle
        weakref.finalize(self, _native.lib.ets_prepared_free, handle)

    def __copy__(self) -> Prepared:
        return self

    def __deepcopy__(self, memo: dict[int, Any]) -> Prepared:
        return self

    def append(self, imports: Any = (), *, forecast: Any = ()) -> Prepared:
        """Add new rows and return a new book. Repeated rows count again."""
        updated = object.__new__(Prepared)
        updated._as_if = self._as_if
        updated._own(_handle(imports, forecast, (), (), None, self._handle))
        return updated

    def price_array(self, as_of: Iterable[DateLike], *, strict: bool = False) -> Any:
        """Payable price in int64 euro cents; a date with no price is masked unless ``strict=True``."""
        return _array("price", dict(as_of=as_of, as_if=self._as_if), strict=strict, book=self._handle)

    def last_week_array(self, as_of: Iterable[DateLike], *, fill_lag: Counts = 0, strict: bool = False) -> Any:
        """Boolean decision flags from the prepared calendar."""
        return _array("last_week", dict(as_of=as_of, fill_lag=fill_lag), strict=strict, book=self._handle)

    def surrender_array(
        self, import_year: Counts, *, declared: Counts | None = None, as_of: Dates | None = None, strict: bool = False
    ) -> Any:
        """Packed obligations with YYYYMMDD deadlines."""
        return _array(
            "surrender",
            dict(import_year=import_year, declared=declared, as_of=as_of),
            strict=strict,
            book=self._handle,
        )

    def repurchase_array(
        self, purchase_year: Counts, *, purchased: Counts, as_of: Dates, repurchased: Counts = 0, strict: bool = False
    ) -> Any:
        """Remaining repurchase caps in whole certificates."""
        return _array(
            "repurchase",
            dict(purchase_year=purchase_year, purchased=purchased, repurchased=repurchased, as_of=as_of),
            strict=strict,
            book=self._handle,
        )

    def split_array(
        self,
        import_year: Counts,
        *,
        quantity: Counts,
        purchased_on: Dates,
        declared: Counts | None = None,
        repurchased: Counts = 0,
        as_of: Dates | None = None,
        strict: bool = False,
    ) -> Any:
        """Packed split records in certificates with YYYYMMDD dates."""
        return _array(
            "split",
            dict(
                import_year=import_year,
                quantity=quantity,
                purchased_on=purchased_on,
                declared=declared,
                repurchased=repurchased,
                as_of=as_of,
            ),
            strict=strict,
            book=self._handle,
        )

    def holding_array(self, as_of: Iterable[DateLike]) -> array[int]:
        """Contiguous signed int64 certificates in input order, owned by the caller."""
        if isinstance(as_of, (str, bytes, set, frozenset, Mapping)) or not isinstance(as_of, Iterable):
            raise InvalidInput("as_of requires an ordered column of dates.")
        days = query_days(as_of)
        out = array("q", [0]) * len(days)
        if len(days):
            _check(
                _native.lib.ets_prepared_holding(
                    self._handle, _ptr(days, ctypes.c_int32), len(days), _ptr(out, ctypes.c_int64)
                )
            )
        return out

    def holding(self, as_of: Dates, *, explain: bool = False) -> int | list[int] | Detail | list[Detail]:
        """Article 22(2) holdings from daily totals, including visible forecasts."""
        if explain is not False:
            # A holding has no refusal of its own for a valid date: strict, as the fast path below.
            report = _run(
                "holding", dict(as_of=as_of), lambda a: int(a.quantity), explain=explain, strict=True, book=self._handle
            )
            return cast("int | list[int] | Detail | list[Detail]", report)
        if isinstance(as_of, Iterable) and not isinstance(as_of, (str, bytes)) and type(as_of).__name__ != "datetime64":
            return self.holding_array(as_of).tolist()
        at = as_of if type(as_of) is datetime.date and as_of.year >= 1000 else _day(as_of, "as_of")
        day = ctypes.c_int32(at.toordinal() - _EPOCH)
        out = ctypes.c_int64()
        _check(_native.lib.ets_prepared_holding(self._handle, ctypes.byref(day), 1, ctypes.byref(out)))
        return out.value

    def price(
        self, as_of: Dates, *, explain: bool = False, strict: bool = False, typed: bool = False
    ) -> Decimal | CertificatePrice | Detail | list[Any]:
        """Certificate prices from this book's auction history and calendar. A column of dates gives a
        ``Refused`` for each date that has no price, unless ``strict=True``. ``typed=True`` gives each
        price as a ``CertificatePrice``, as ``qc.price`` does."""
        return _run(
            "price",
            dict(as_of=as_of, as_if=self._as_if),
            lambda a: _price_value(a.price.value_micros),
            explain=explain,
            strict=strict,
            typed=typed,
            book=self._handle,
        )

    def working_day(
        self, day: Dates, n: Counts, *, strict: bool = False
    ) -> datetime.date | list[datetime.date | Refused]:
        """Advance by n working days on this book's calendar."""
        return cast(
            "datetime.date | list[datetime.date | Refused]",
            _run(
                "working_day",
                dict(day=day, n=n),
                lambda a: _date(a.quantity),
                explain=False,
                strict=strict,
                book=self._handle,
            ),
        )

    def order_valid(
        self, placed_on: Dates, fill_on: Dates, *, explain: bool = False, strict: bool = False
    ) -> bool | list[bool | Refused] | Detail | list[Detail | Refused]:
        """Check Article 13(1) against this book's calendar."""
        return _run(
            "order_valid",
            dict(placed_on=placed_on, fill_on=fill_on, as_if=self._as_if),
            lambda a: bool(a.quantity),
            explain=explain,
            strict=strict,
            book=self._handle,
        )

    def last_week(
        self, as_of: Dates, *, fill_lag: Counts = 0, explain: bool = False, strict: bool = False
    ) -> bool | list[bool | Refused] | Detail | list[Detail | Refused]:
        """Last weekly decision before the quarter end."""
        return _run(
            "last_week",
            dict(as_of=as_of, fill_lag=fill_lag),
            lambda a: bool(a.quantity),
            explain=explain,
            strict=strict,
            book=self._handle,
        )

    def surrender(
        self,
        import_year: Counts,
        *,
        declared: Counts | None = None,
        as_of: Dates | None = None,
        explain: bool = False,
        strict: bool = False,
    ) -> SurrenderDue | list[SurrenderDue | Refused] | Detail | list[Detail | Refused]:
        """Annual obligation based only on actual imports."""
        return _run(
            "surrender",
            dict(import_year=import_year, declared=declared, as_of=as_of),
            lambda a: _decode_due(a.due),
            explain=explain,
            strict=strict,
            book=self._handle,
        )

    def repurchase(
        self,
        purchase_year: Counts,
        *,
        purchased: Counts,
        as_of: Dates,
        repurchased: Counts = 0,
        explain: bool = False,
        strict: bool = False,
    ) -> int | list[int | Refused] | Detail | list[Detail | Refused]:
        """Remaining repurchase cap, before eligibility checks."""
        return _run(
            "repurchase",
            dict(purchase_year=purchase_year, purchased=purchased, repurchased=repurchased, as_of=as_of),
            lambda a: int(a.quantity),
            explain=explain,
            strict=strict,
            book=self._handle,
        )

    def split(
        self,
        import_year: Counts,
        *,
        quantity: Counts,
        purchased_on: Dates,
        declared: Counts | None = None,
        repurchased: Counts = 0,
        as_of: Dates | None = None,
        explain: bool = False,
        strict: bool = False,
    ) -> HoldingSplit | list[HoldingSplit | Refused] | Detail | list[Detail | Refused]:
        """Split the remaining lot. Prior returns reduce its purchase year's cap.
        Without them, the refund is an upper bound for lots sharing a purchase year.
        """
        return _run(
            "split",
            dict(
                import_year=import_year,
                quantity=quantity,
                purchased_on=purchased_on,
                declared=declared,
                repurchased=repurchased,
                as_of=as_of,
            ),
            lambda a: _decode_split(a.split),
            explain=explain,
            strict=strict,
            book=self._handle,
        )


@overload
def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
) -> Prepared: ...


@overload
def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    by: str,
    key: str | None = None,
    events: Any = None,
    withdrawals: Any = None,
) -> Portfolio: ...


@overload
def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    by: str | None = None,
    key: str,
    events: Any = None,
    withdrawals: Any = None,
) -> Portfolio: ...


@overload
def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    by: str | None = None,
    key: str | None = None,
    events: Iterable[Any],
    withdrawals: Any = None,
) -> Portfolio: ...


@overload
def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    by: str | None = None,
    key: str | None = None,
    events: Any = None,
    withdrawals: Iterable[Any],
) -> Portfolio: ...


def prepare(
    imports: Any = (),
    *,
    forecast: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    by: str | None = None,
    key: str | None = None,
    events: Any = None,
    withdrawals: Any = None,
) -> Prepared | Portfolio:
    """Prepare daily totals for Article 22 and reuse the auction calendar across calls.
    as_if=True affects only weekly pricing and order validity, including after append.
    by identifies separate accounts and key identifies a replaceable record in each.
    events and withdrawals opt in to dated Article 22–24 account replay.

    Experimental: may change in a minor release.
    """
    if by is not None or key is not None or events is not None or withdrawals is not None:
        from ._portfolio import Portfolio

        base = Prepared(auctions=auctions, holidays=holidays, no_auction_weeks=no_auction_weeks, as_if=as_if)
        return Portfolio(base, by, key).append(
            imports,
            forecast=forecast,
            events=() if events is None else events,
            withdrawals=() if withdrawals is None else withdrawals,
        )
    return Prepared(
        imports, forecast=forecast, auctions=auctions, holidays=holidays, no_auction_weeks=no_auction_weeks, as_if=as_if
    )
