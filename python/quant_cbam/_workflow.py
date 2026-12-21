"""Scalar and column calls over one local set of auction or import rows."""

from __future__ import annotations

import calendar
import ctypes
import datetime
import sys
from array import array
from collections import UserDict
from collections.abc import Callable, Iterable, Iterator, Mapping, Sized
from dataclasses import asdict, is_dataclass
from decimal import Decimal
from itertools import chain, zip_longest
from typing import Any, SupportsIndex, TypeVar, Union, cast

from . import (
    _LAW,
    CertificatePrice,
    DateLike,
    EngineError,
    HoldingSplit,
    InvalidInput,
    Obligation,
    QuantCbamError,
    Refused,
    SurrenderDue,
    _check,
    _check_price,
    _date,
    _day,
    _decode_due,
    _decode_price,
    _decode_split,
    _deprecated,
    _import_year,
    _iso,
    _native,
    _price_value,
    _replay,
    _supplied_holding,
    _whole,
    _ymd,
)

Dates = Union[DateLike, Iterable[DateLike]]
Counts = Union[SupportsIndex, Iterable[SupportsIndex]]
Detail = dict[str, Any]
_PRICE_RULE = "https://eur-lex.europa.eu/legal-content/EN/TXT/HTML/?uri=CELEX:32025R2548#art_5"
_RULES = {
    "price": (1, "21(1)"),
    "holding": (2, "22(2)"),
    "last_week": (3, "22(2)"),
    "working_day": (7, "2"),
    "order_valid": (8, "13(1)"),
    "surrender": (4, "22(1)"),
    "repurchase": (5, "23(2)"),
    "split": (6, "24(1)"),
}
# The readings of open law each answer depends on: the ids of docs/readings.mdx, as the
# engine's refusals give them (engine/crates/euets-c/src/cite.rs); a test checks they agree.
_READINGS = {
    "price": "R-1, R-2, R-3, R-4, R-5, R-6, R-8, R-9",
    "holding": "R-12, R-16, R-20, R-21, R-24",
    "last_week": "R-18, R-19, R-26",
    "working_day": "",
    "order_valid": "R-6, R-18",
    "surrender": "R-21, R-23, R-24",
    "repurchase": "R-13, R-14, R-22",
    "split": "R-13, R-14, R-15, R-17, R-23, R-24",
}


class _AccountHoldings(UserDict[Any, Any]):
    """Keep typed IDs out of JSON object keys, even for a single account."""


def _serialize_array(value: Any) -> Any:
    names = value.dtype.names
    if names is None:
        if value.dtype.kind in "iub":
            return value.tolist()
    elif value.ndim == 1 and all(value.dtype[name].kind in "iub" for name in names):
        # Each native refusal masks every field. Preserve the original row position.
        return [None if row is None or all(x is None for x in row) else dict(zip(names, row)) for row in value.tolist()]
    raise InvalidInput("Expected an integer, Boolean or structured calculation array.")


def serialize(value: Any) -> Any:
    """Convert results to JSON-ready values. EUR amounts are exact strings, days are ISO dates."""
    np: Any = sys.modules.get("numpy")
    if isinstance(value, Refused):
        return {"error": serialize({"reason": value.reason, **value.detail})}
    if isinstance(value, _AccountHoldings):
        return [{"account_id": account, "holding": serialize(holding)} for account, holding in value.items()]
    if isinstance(value, array) and value.typecode == "q":
        return value.tolist()
    if np is not None and isinstance(value, np.ndarray):
        return _serialize_array(value)
    if isinstance(value, datetime.date):
        return value.isoformat()
    if isinstance(value, Decimal):
        return format(value, "f")
    if is_dataclass(value) and not isinstance(value, type):
        return serialize(asdict(value))
    if isinstance(value, Mapping):
        if any(not isinstance(k, str) for k in value):
            raise InvalidInput("JSON object keys must be strings. Pass holding_all results directly to serialize.")
        return {k: serialize(v) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [serialize(v) for v in value]
    if isinstance(value, (str, int)) or value is None:
        return value
    raise InvalidInput(f"Cannot serialize {type(value).__name__} as a calculation result.")


def _columns(params: Detail) -> tuple[bool, list[Detail]]:
    """Zip columns, broadcasting scalars only. Never silently truncate or reorder."""
    columns: dict[str, list[Any]] = {}
    size = None
    for key, value in params.items():
        if isinstance(value, (set, frozenset, Mapping)):
            raise InvalidInput(f"{key} requires a scalar or ordered column.", {"column": key})
        if isinstance(value, Iterable) and not isinstance(value, (str, bytes)) and type(value).__name__ != "datetime64":
            column = list(value)
            if size is None:
                size = len(column)
            if len(column) != size:
                raise InvalidInput(
                    f"{key} has {len(column)} rows, expected {size}. Pass equal-length columns or a scalar.",
                    {"column": key},
                )
            columns[key] = column
    if size is None:
        return False, [params]
    return True, [{**params, **{k: v[i] for k, v in columns.items()}} for i in range(size)]


def _request(name: str, params: Detail) -> _native.Query:
    if name == "working_day":
        return _native.Query(7, _ymd(_day(params["day"], "day")), 0, 0, _whole(params["n"], "n", -(2**32 - 1)))
    if name == "order_valid":
        return _native.Query(
            10 if params.get("as_if") else 8,
            _ymd(_day(params["placed_on"], "placed_on")),
            0,
            _ymd(_day(params["fill_on"], "fill_on")),
        )
    year_key = "purchase_year" if name == "repurchase" else "import_year"
    year = _import_year(params[year_key], 2026 if name == "surrender" else 2027) if year_key in params else 0
    at = params.get("as_of")
    day = 0 if at is None and name in ("surrender", "split") else _ymd(_day(at, "as_of"))
    when = _ymd(_day(params["purchased_on"], "purchased_on")) if name == "split" else 0
    qty = {"repurchase": "purchased", "last_week": "fill_lag"}.get(name, "quantity")
    declared = params.get("declared")
    return _native.Query(
        9 if name == "price" and params.get("as_if") else _RULES[name][0],
        day,
        year,
        when,
        _whole(params.get(qty, 0), qty),
        _whole(params.get("repurchased", 0), "repurchased"),
        -1 if declared is None else _whole(declared, "declared"),
    )


def _daily(name: str, params: Detail) -> Any:
    """Broadcast one validated request across a column of dates, in input order."""
    dates: Any = params.get("as_of")
    np: Any = sys.modules.get("numpy")
    if np is not None and type(dates) is np.ndarray and dates.ndim == 1 and dates.dtype.kind == "M":
        from ._buffers import _datetime_days

        if _datetime_days(dates, np) is None:
            return None
        dates = dates.astype("datetime64[D]", copy=False)
    elif type(dates) not in (tuple, list) or not all(type(d) is datetime.date and d.year >= 1000 for d in dates):
        return None
    for key, value in params.items():
        if key != "as_of" and isinstance(value, Iterable) and not isinstance(value, (str, bytes)):
            return None
    if not len(dates):
        return None
    try:
        first = _request(name, {**params, "as_of": dates[0]})
    except InvalidInput:
        return None  # Preserve the usual error with its row number.
    requests = (_native.Query * len(dates)).from_buffer_copy(bytes(first) * len(dates))
    if type(dates) in (list, tuple):
        for request, day in zip(requests, dates):
            request.as_of = _ymd(day)
    else:
        from ._buffers import ymd_column

        np.frombuffer(requests, dtype=_native.Query)["as_of"] = ymd_column(dates)
    return requests


def _requests(name: str, params: Detail) -> tuple[bool, Any]:
    requests = _daily(name, params)
    if requests is not None:
        return True, requests
    many, rows = _columns(params)
    requests = (_native.Query * len(rows))()
    for index, row in enumerate(rows):
        try:
            requests[index] = _request(name, row)
        except InvalidInput as exc:
            if not many:
                raise
            raise InvalidInput(f"Batch row {index}: {exc.message}", {**exc.detail, "batch_index": index}) from None
    return many, requests


def _answers(
    name: str,
    requests: Any,
    book: Any = None,
    *,
    windows: Any = None,
    strict: bool = True,
    scalar: bool = False,
    imports: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
) -> tuple[Any, dict[int, Refused]]:
    """The answers, and the refused rows by position: none when strict, which raises instead."""
    from ._prepared import Prepared

    if book is None:
        # Keep the owner alive through the native call, including when the GIL is released.
        owner = Prepared(imports, auctions=auctions, holidays=holidays, no_auction_weeks=no_auction_weeks)
        book = owner._handle
    check = _check_price if name == "price" else _check
    out = (_native.Answer * len(requests))()
    refused: dict[int, Refused] = {}
    if strict:
        try:
            check(_native.lib.ets_prepared_query(book, requests, len(requests), out))
        except QuantCbamError as error:
            # Even a scalar goes through the batch ABI. Keep position 0 for a one-row column.
            if scalar:
                error.detail.pop("batch_index", None)
            raise
    else:
        status = (ctypes.c_int32 * len(requests))()
        check(_native.lib.ets_prepared_query_rows(book, requests, len(requests), out, status))
        refused = {i: _refusal(book, requests[i], i, check) for i, code in enumerate(status) if code}
    if windows is not None:
        if not refused:
            _check_price(_native.lib.ets_price_timing(book, requests, len(requests), None, 0, windows))
        else:
            # Sale dates only for the rows answered: a refused row has none.
            kept = [i for i in range(len(requests)) if i not in refused]
            if kept:
                sub = (_native.Query * len(kept))(*(requests[i] for i in kept))
                dates = (_native.QuoteTiming * len(kept))()
                _check_price(_native.lib.ets_price_timing(book, sub, len(kept), None, 0, dates))
                for j, i in enumerate(kept):
                    windows[i] = dates[j]
    return out, refused


def _refusal(book: Any, query: _native.Query, index: int, check: Callable[[int], None]) -> Refused:
    """The error the strict call raises for this query alone, at its position in the batch."""
    one = _native.Answer()
    try:
        check(_native.lib.ets_prepared_query(book, ctypes.byref(query), 1, ctypes.byref(one)))
    except QuantCbamError as error:
        error.detail["batch_index"] = index
        return Refused(error)
    raise EngineError(f"Query {index} was refused in a batch but answered alone. Please report it.")


def _explain(name: str, q: _native.Query, a: _native.Answer, dates: _native.QuoteTiming | None = None) -> Detail:
    if name == "order_valid":
        return dict(
            order_valid=bool(a.quantity),
            **({"mode": "as_if"} if q.kind == 10 else {}),
            placed_on=_iso(q.as_of),
            fill_on=_iso(q.purchased_on),
            rule="Article 13(1)",
            regulation="C(2026) 8367",
            rule_url="https://data.consilium.europa.eu/doc/document/ST-16474-2026-INIT/en/pdf#page=20",
            readings=_READINGS["order_valid"],
            convention="Both days must fall in the same weekly sale window.",
        )
    article = _RULES[name][1]
    info: Detail = {"rule": f"Article {article}", "rule_url": _LAW + article.split("(")[0]}
    if _READINGS[name]:
        info["readings"] = _READINGS[name]
    if q.as_of:
        info["as_of"] = _iso(q.as_of)
    if name == "price":
        assert dates is not None
        info.update(
            serialize(_decode_price(a.price, dates, as_if=q.kind == 9)),
            unit="EUR per certificate",
            calculation_url=_PRICE_RULE,
        )
    elif name == "holding":
        crossed = a.mass_kg > a.threshold_kg
        info.update(
            quantity=a.quantity,
            unit="certificates",
            mass_kg=a.mass_kg,
            prior_quarters_kg=a.prior_kg,
            certificates=a.certificates,
            percentage=a.percentage,
            threshold_kg=a.threshold_kg,
            threshold_met=crossed,
            grace_quarter=crossed and a.prior_kg <= a.threshold_kg,
            checks_from=a.first_year,
            rounding="ceiling",
            threshold_url=_LAW + "2a",
        )
    elif name == "last_week":
        info.update(
            last_week=bool(a.quantity),
            fill_lag=q.quantity,
            convention="Weekly decisions seven days apart. Article 22 sets the holding check, not the trading schedule.",
        )
    elif name == "surrender":
        info.update(serialize(_decode_due(a.due)), import_year=q.year, unit="certificates")
    elif name == "repurchase":
        info.update(
            quantity=a.quantity,
            unit="certificates",
            purchase_year=q.year,
            purchased=q.quantity,
            repurchased=q.repurchased,
            scope="Remaining cap only. Check surrender and the request window separately.",
        )
    else:
        info.update(
            serialize(_decode_split(a.split)),
            import_year=q.year,
            purchased_on=_iso(q.purchased_on),
            quantity=q.quantity,
            repurchased=q.repurchased,
            unit="certificates",
            surrender_url=_LAW + "22",
            repurchase_url=_LAW + "23",
        )
    if name in ("holding", "last_week"):
        day = datetime.date.fromisoformat(info["as_of"])
        month = ((day.month - 1) // 3 + 1) * 3
        info["quarter_start"] = datetime.date(day.year, month - 2, 1).isoformat()
        info["quarter_end"] = datetime.date(day.year, month, calendar.monthrange(day.year, month)[1]).isoformat()
    return info


def _quarter_start(quarter_end: str | None) -> str | None:
    """The first day of the quarter that ends on ``quarter_end``."""
    if quarter_end is None:
        return None
    end = datetime.date.fromisoformat(quarter_end)
    return datetime.date(end.year, end.month - 2, 1).isoformat()


_T = TypeVar("_T")


def _output_flags(*, explain: bool, as_array: bool, typed: bool = False, strict: bool = False) -> None:
    for name, value in (("explain", explain), ("strict", strict), ("typed", typed), ("as_array", as_array)):
        if not isinstance(value, bool):
            raise InvalidInput(f"{name} must be True or False.")
    if typed and explain:
        raise InvalidInput("Pass explain=True or typed=True, not both: typed results carry rule and rule_url.")
    if as_array and (typed or explain):
        raise InvalidInput("Use as_array=True without typed=True or explain=True.")


def _run(
    name: str,
    params: Detail,
    decode: Callable[[_native.Answer], _T],
    *,
    explain: bool,
    strict: bool = False,
    typed: bool = False,
    as_array: bool = False,
    book: Any = None,
    imports: Any = (),
    auctions: Any = (),
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
) -> _T | list[_T | Refused] | Detail | list[Detail | Refused]:
    _output_flags(explain=explain, strict=strict, typed=typed, as_array=as_array)
    if as_array:
        from ._arrays import _array

        return cast(
            _T,
            _array(
                name,
                params,
                strict=strict,
                book=book,
                imports=imports,
                auctions=auctions,
                holidays=holidays,
                no_auction_weeks=no_auction_weeks,
            ),
        )
    many, requests = _requests(name, params)
    windows = (_native.QuoteTiming * len(requests))() if name == "price" and (explain or typed) else None
    if explain and name in ("order_valid", "last_week") and book is None:
        from ._prepared import Prepared

        owner = Prepared(holidays=holidays)
        book = owner._handle
    out, refused = _answers(
        name,
        requests,
        book,
        windows=windows,
        strict=strict or not many,
        scalar=not many,
        imports=imports,
        auctions=auctions,
        holidays=holidays,
        no_auction_weeks=no_auction_weeks,
    )
    if explain:
        details: list[Any] = [
            refused[i] if i in refused else _explain(name, q, a, windows[i] if windows is not None else None)
            for i, (q, a) in enumerate(zip(requests, out))
        ]
        if name in ("order_valid", "last_week"):

            def extra(kind: int) -> Any:
                qs = (_native.Query * len(requests))(
                    *(_native.Query(kind, q.as_of, 0, 0, q.quantity) for q in requests)
                )
                answers, failures = _answers(name, qs, book, strict=False)
                return [None if i in failures or not a.quantity else _iso(a.quantity) for i, a in enumerate(answers)]

            if name == "order_valid":
                last = extra(14 if params.get("as_if") else 11)
                for i, info in enumerate(details):
                    if i not in refused:
                        info.update(
                            last_valid_fill=last[i],
                            reason="valid"
                            if info["order_valid"]
                            else "outside_window"
                            if last[i]
                            else "no_sale_window",
                        )
            else:
                end, latest, fill = extra(13), extra(12), extra(7)
                for i, info in enumerate(details):
                    if i not in refused:
                        info.update(
                            quarter_start=_quarter_start(end[i]),
                            quarter_end=end[i],
                            latest_decision=latest[i],
                            estimated_fill=fill[i],
                        )
        return details if many else details[0]
    if typed:
        assert windows is not None
        values: list[Any] = [
            refused[i] if i in refused else _decode_price(answer.price, windows[i], as_if=requests[i].kind == 9)
            for i, answer in enumerate(out)
        ]
        return values if many else values[0]
    values = [refused[i] if i in refused else decode(answer) for i, answer in enumerate(out)]
    return values if many else values[0]


def price(
    auctions: Any,
    as_of: Dates,
    *,
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    explain: bool = False,
    strict: bool = False,
    typed: bool = False,
    as_array: bool = False,
) -> Decimal | CertificatePrice | Detail | list[Any]:
    """Payable EUR per certificate on each payment date. Use explain=True for source week, publication and
    sale dates as a JSON-ready dict, or typed=True for the same as a CertificatePrice, with rule and rule_url.
    Use as_array=True for NumPy results in cents. Set as_if=True to replay the weekly rule hypothetically on the original dates.

    Experimental: may change in a minor release.
    """
    return _run(
        "price",
        dict(as_of=as_of, as_if=_replay(as_if)),
        lambda a: _price_value(a.price.value_micros),
        explain=explain,
        strict=strict,
        typed=typed,
        as_array=as_array,
        auctions=auctions,
        holidays=holidays,
        no_auction_weeks=no_auction_weeks,
    )


_Report = Union[int, Detail, list[int], list[Detail]]


def _batches(data: Any) -> tuple[bool, Any]:
    """Look at the first item without losing a row from a CSV reader or generator."""
    if isinstance(data, (list, tuple)) and data:
        first = data[0]
    elif isinstance(data, Iterator):
        try:
            first = next(data)
        except StopIteration:
            return False, ()
        data = chain((first,), data)
    else:
        return False, data
    from ._buffers import numpy_table

    grouped = (
        numpy_table(first)
        or isinstance(first, (list, tuple, Obligation))
        or hasattr(first, "columns")
        or hasattr(first, "column_names")
    )
    return grouped, data


def _pairs(actual: Any, plans: Any, grouped: bool, planned: bool) -> Iterator[tuple[Any, Any]]:
    if grouped and planned:
        missing = object()
        for i, (rows, forecast) in enumerate(zip_longest(actual, plans, fillvalue=missing)):
            if rows is missing or forecast is missing:
                table = "imports" if rows is missing else "forecast"
                raise InvalidInput(
                    f"Missing {table} batch {i}. Use an empty batch when there are no new rows.",
                    {"table": table, "update_index": i},
                )
            yield rows, forecast
    elif grouped:
        for i, rows in enumerate(actual):
            yield rows, plans if i == 0 else ()
    else:
        for i, forecast in enumerate(plans):
            yield actual if i == 0 else (), forecast


def _reports(batches: Iterable[tuple[Any, Any]], days: Any, many: bool, explain: bool) -> Iterator[_Report]:
    from ._buffers import _EPOCH, _ptr
    from ._prepared import Prepared

    if explain:
        dates = [datetime.date.fromordinal(_EPOCH + int(d)) for d in days]
    else:
        # One query buffer and one scratch output for the lifetime of this
        # stream. Copy out a list before yielding so earlier reports stay valid.
        values = array("q", [0]) * len(days)
        query = _ptr(days, ctypes.c_int32), len(days), _ptr(values, ctypes.c_int64)
    book = Prepared()
    for i, (rows, plans) in enumerate(batches):
        try:
            book = book.append(rows, forecast=plans)
            if explain:
                result = book.holding(dates if many else dates[0], explain=True)
            else:
                if len(days):
                    _check(_native.lib.ets_prepared_holding(book._handle, *query))
                result = values.tolist() if many else values[0]
        except InvalidInput as exc:
            raise InvalidInput(f"Update {i}: {exc.message}", {**exc.detail, "update_index": i}) from None
        yield result


def _rows_present(rows: Any) -> bool:
    """Avoid truth-testing tables. Only inspect iterators when plans are forbidden."""
    if rows is None:
        return False
    if isinstance(rows, Sized):
        return len(rows) != 0
    if isinstance(rows, Iterator):
        return any(True for _ in rows)
    return True


def holding(
    imports: Any,
    as_of: Dates,
    *,
    forecast: Any = (),
    explain: bool = False,
    supplied: bool = False,
    as_array: bool = False,
) -> _Report | list[_Report] | Iterator[_Report]:
    """Holdings by date. A list or stream of batches gives one cumulative report per batch.
    Use supplied=True for one date with all rows already known. Use as_array=True for NumPy results.

    Experimental: may change in a minor release.
    """
    from ._buffers import _EPOCH, quantities, query_days, snapshots

    _output_flags(explain=explain, as_array=as_array)
    if not isinstance(supplied, bool):
        raise InvalidInput("supplied must be True or False.")
    if supplied:
        if explain or as_array or _rows_present(forecast):
            raise InvalidInput("supplied=True takes a single date and all plans in imports.")
        return _supplied_holding(imports, cast(DateLike, as_of))
    if as_array:
        if explain or isinstance(as_of, str) or not isinstance(as_of, Iterable):
            raise InvalidInput("as_array=True needs a date column and explain=False.")
        return cast(_Report, _holding_array(imports, as_of, forecast=forecast))
    if isinstance(as_of, (set, frozenset, Mapping)):
        raise InvalidInput("as_of requires a scalar or ordered column.", {"column": "as_of"})
    many = isinstance(as_of, Iterable) and not isinstance(as_of, (str, bytes)) and type(as_of).__name__ != "datetime64"
    days = query_days(as_of) if many else query_days([_day(as_of, "as_of")])
    grouped, imports = _batches(imports)
    planned, forecast = _batches(forecast)
    if grouped or planned:
        from ._updates import matrix

        if not explain and not isinstance(imports, Iterator) and not isinstance(forecast, Iterator):
            packed = matrix(imports, forecast, grouped, planned, days, many, None)
            if packed is not None:
                return cast(list[_Report], packed)
        updates = _pairs(imports, forecast, grouped, planned)
        reports = _reports(updates, days, many, explain)
        if (grouped and isinstance(imports, Iterator)) or (planned and isinstance(forecast, Iterator)):
            return reports
        return list(reports)
    out = snapshots(imports, forecast, days)
    if explain:
        details = [
            _explain("holding", _native.Query(2, _ymd(datetime.date.fromordinal(_EPOCH + int(d)))), a)
            for d, a in zip(days, out)
        ]
        return details if many else details[0]
    return quantities(out) if many else int(out[0].quantity)


def holding_array(imports: Any, as_of: Iterable[DateLike], *, forecast: Any = ()) -> Any:
    """Return a contiguous NumPy int64 vector, or a batch-by-date matrix for finite batch lists.

    Experimental: may change in a minor release.
    """
    _deprecated("holding_array", "holding(..., as_array=True)")
    return _holding_array(imports, as_of, forecast=forecast)


def _holding_array(imports: Any, as_of: Iterable[DateLike], *, forecast: Any = ()) -> Any:
    from importlib import import_module

    from ._buffers import query_days
    from ._updates import matrix

    if isinstance(as_of, (str, bytes, set, frozenset, Mapping)) or not isinstance(as_of, Iterable):
        raise InvalidInput("as_of requires an ordered column of dates.")
    if isinstance(imports, Iterator) or isinstance(forecast, Iterator):
        raise InvalidInput("Use holding for streams, or pass a finite list for array output.")
    np = import_module("numpy")
    grouped, imports = _batches(imports)
    planned, forecast = _batches(forecast)
    days = query_days(as_of)
    result = matrix(imports, forecast, grouped, planned, days, True, np)
    if result is not None:
        return result
    reports = _reports(_pairs(imports, forecast, grouped, planned), days, True, False)
    return np.asarray(list(reports), dtype=np.int64)


def working_day(
    day: Dates, n: Counts, *, holidays: Iterable[DateLike] = (), strict: bool = False
) -> datetime.date | list[datetime.date | Refused]:
    """Advance by n Commission working days, excluding the starting day. Zero keeps the date.

    Experimental: may change in a minor release.
    """
    return cast(
        "datetime.date | list[datetime.date | Refused]",
        _run(
            "working_day",
            dict(day=day, n=n),
            lambda a: _date(a.quantity),
            explain=False,
            strict=strict,
            holidays=holidays,
        ),
    )


def order_valid(
    placed_on: Dates,
    fill_on: Dates,
    *,
    holidays: Iterable[DateLike] = (),
    as_if: bool = False,
    explain: bool = False,
    strict: bool = False,
) -> bool | Detail | list[bool | Refused] | list[Detail | Refused]:
    """C(2026) 8367 Article 13(1). Payment must clear during the same weekly sale window.
    A new quote is a cutoff even at the same amount. No prices or future auctions are needed.
    With as_if=True, apply hypothetical weekly windows without the 2027 opening.
    A gap or placement before sales open gives False. A reversed pair raises InvalidInput.

    Experimental: may change in a minor release.
    """
    return _run(
        "order_valid",
        dict(placed_on=placed_on, fill_on=fill_on, as_if=_replay(as_if)),
        lambda a: bool(a.quantity),
        explain=explain,
        strict=strict,
        holidays=holidays,
    )


def last_week(
    as_of: Dates,
    *,
    holidays: Iterable[DateLike] = (),
    fill_lag: Counts = 0,
    explain: bool = False,
    strict: bool = False,
    as_array: bool = False,
) -> bool | Detail | list[bool | Refused] | list[Detail | Refused]:
    """Last weekly decision clearing by quarter end after fill_lag Commission working days,
    each order placed on its first valid day under Art. 13(1) (reading R-26).

    Experimental: may change in a minor release.
    """
    return _run(
        "last_week",
        dict(as_of=as_of, fill_lag=fill_lag),
        lambda a: bool(a.quantity),
        explain=explain,
        strict=strict,
        as_array=as_array,
        holidays=holidays,
    )


def surrender(
    imports: Any,
    import_year: Counts,
    *,
    declared: Counts | None = None,
    as_of: Dates | None = None,
    explain: bool = False,
    strict: bool = False,
    as_array: bool = False,
) -> SurrenderDue | Detail | list[SurrenderDue | Refused] | list[Detail | Refused]:
    """Annual certificates and deadline. Pass as_of to limit actual imports to a historical snapshot.

    Experimental: may change in a minor release.
    """
    return _run(
        "surrender",
        dict(import_year=import_year, declared=declared, as_of=as_of),
        lambda a: _decode_due(a.due),
        explain=explain,
        strict=strict,
        as_array=as_array,
        imports=imports,
    )


def repurchase(
    imports: Any,
    purchase_year: Counts,
    *,
    purchased: Counts,
    as_of: Dates,
    repurchased: Counts = 0,
    explain: bool = False,
    strict: bool = False,
    as_array: bool = False,
) -> int | Detail | list[int | Refused] | list[Detail | Refused]:
    """Remaining certificate cap at each request date, before checking request eligibility.

    Experimental: may change in a minor release.
    """
    return _run(
        "repurchase",
        dict(purchase_year=purchase_year, purchased=purchased, repurchased=repurchased, as_of=as_of),
        lambda a: int(a.quantity),
        explain=explain,
        strict=strict,
        as_array=as_array,
        imports=imports,
    )


def split(
    imports: Any,
    import_year: Counts,
    *,
    quantity: Counts,
    purchased_on: Dates,
    declared: Counts | None = None,
    repurchased: Counts = 0,
    as_of: Dates | None = None,
    explain: bool = False,
    strict: bool = False,
    as_array: bool = False,
) -> HoldingSplit | Detail | list[HoldingSplit | Refused] | list[Detail | Refused]:
    """Split the remaining quantity into surrender, refund and cancellation risk.
    Pass repurchased for earlier sell-backs across the purchase year. Without it,
    refundable is an upper bound for a lot sharing its year. Rows are independent.

    Experimental: may change in a minor release.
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
        as_array=as_array,
        imports=imports,
    )
