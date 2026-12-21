"""Column hand-off for holding snapshots. No runtime dependency on a table library."""

from __future__ import annotations

import ctypes
import datetime
import sys
from array import array
from collections.abc import Sized
from typing import Any, NamedTuple

from . import InvalidInput, Obligation, _check, _day, _imports, _native, _renamed, _Row, _table_fields

_EPOCH = datetime.date(1970, 1, 1).toordinal()


class _Buffers(NamedTuple):
    dates: Any
    known: Any
    mass: Any
    certificates: Any


def _datetime_days(values: Any, np: Any) -> Any:
    """Convert naive timestamps in bulk. Reject NaT and out-of-range days before narrowing."""
    if type(values) is not np.ndarray or values.ndim != 1 or values.dtype.kind != "M":
        return None
    unit, step = np.datetime_data(values.dtype)
    if step != 1 or unit not in ("D", "h", "m", "s", "ms", "us", "ns"):
        return None
    days = values.astype("datetime64[D]", copy=False).view(np.int64)
    if days.size and (
        days.min() < datetime.date(1000, 1, 1).toordinal() - _EPOCH
        or days.max() > datetime.date.max.toordinal() - _EPOCH
    ):
        return None
    result = days.astype(np.int32)
    result.setflags(write=False)
    return result


def _pandas_column(series: Any, date: bool) -> Any:
    np = sys.modules.get("numpy")
    # A column with a timezone takes the row path, where _day refuses it: its day depends on the timezone.
    if np is None or getattr(series.dtype, "tz", None) is not None:
        return None
    if getattr(series.dtype, "pyarrow_dtype", None) is not None:
        return _arrow_column(series.array.__arrow_array__(), date)
    values = series.to_numpy(copy=False)
    if date:
        return _datetime_days(values, np)
    return _integer_values(values, np)


def _integer_values(values: Any, np: Any) -> Any:
    if type(values) is not np.ndarray or values.ndim != 1 or values.dtype.kind not in "iu":
        return None
    if values.dtype.kind == "u" and values.itemsize >= 8:
        return None
    if values.dtype != np.int64 or not values.flags.c_contiguous or values.flags.writeable or not values.flags.aligned:
        values = np.array(values, dtype=np.int64, order="C", copy=True)
        values.setflags(write=False)
    return values


def _column(series: Any, date: bool) -> Any:
    """Use typed column operations. Preserve the row reader for nulls and coercions."""
    pd = sys.modules.get("pandas")
    if pd is not None and isinstance(series, (pd.Series, pd.DatetimeIndex)):
        return _pandas_column(series, date)
    np = sys.modules.get("numpy")
    if date and np is not None and type(series) is np.ndarray:
        return _datetime_days(series, np)
    pl = sys.modules.get("polars")
    if pl is not None and isinstance(series, pl.Series):
        return _polars_column(series, date, pl)
    return _arrow_column(series, date)


def _polars_column(series: Any, date: bool, pl: Any) -> Any:
    if series.null_count():
        return None
    dtype = series.dtype
    if date:
        if dtype != pl.Date:
            return None
        series = series.cast(pl.Int32)
    elif dtype != pl.Int64:
        if dtype not in (pl.Int8, pl.Int16, pl.Int32, pl.UInt8, pl.UInt16, pl.UInt32):
            return None
        series = series.cast(pl.Int64)
    if series.n_chunks() > 1:
        series = series.rechunk()
    try:
        return series.to_numpy(allow_copy=False)
    except (RuntimeError, TypeError, ImportError):
        # Polars can be used without NumPy. Copy columns, never build row objects.
        return array("i" if date else "q", series.to_list())


def _arrow_column(series: Any, date: bool) -> Any:
    if hasattr(series, "num_chunks") and series.num_chunks:
        if str(series.type) != ("date32[day]" if date else "int64") or series.null_count:
            return None
        chunk = series.chunk(0) if series.num_chunks == 1 else series.combine_chunks()
        physical = chunk.view("int32") if date else chunk
        try:
            return physical.to_numpy(zero_copy_only=True)
        except ImportError:
            return array("i" if date else "q", physical.to_pylist())
    return None


def _vector(series: Any, date: bool, size: int) -> Any:
    """Check every borrowed vector before passing its address to Rust."""
    return _checked(_column(series, date), date, size, sys.modules.get("numpy"))


def _checked(values: Any, date: bool, size: int, np: Any) -> Any:
    if values is None or len(values) != size:
        return None
    if type(values) is array:
        return values if values.typecode == ("i" if date else "q") and values.itemsize == (4 if date else 8) else None
    if (
        np is None
        or type(values) is not np.ndarray
        or values.dtype != (np.int32 if date else np.int64)
        or values.ndim != 1
        or not values.flags.c_contiguous
        or not values.flags.aligned
        or values.flags.writeable
    ):
        return None
    return values


def _pandas_values(data: Any, name: str, date: bool, np: Any) -> Any:
    """Skip Series construction on pandas versions with positional array access."""
    # This optional pandas hook is private. Only consume plain native arrays or
    # naive datetime arrays. Older pandas and extension types use the public path.
    getter = getattr(data, "_get_column_array", None)
    if getter is not None and np is not None:
        try:
            raw = getter(data.columns.get_loc(name))
        except (TypeError, AttributeError, NotImplementedError):
            pass
        else:
            if date and isinstance(raw.dtype, np.dtype) and raw.dtype.kind == "M":
                return _datetime_days(np.asarray(raw), np)
            if not date and type(raw) is np.ndarray:
                return _integer_values(raw, np)
    return _pandas_column(data[name], date)


def _borrow(data: Any, fields: list[str]) -> _Buffers | None:
    """Accept only native aligned vectors whose lengths match the source."""
    pl, pd, np = sys.modules.get("polars"), sys.modules.get("pandas"), sys.modules.get("numpy")
    polars = pl is not None and type(data) is pl.DataFrame
    pandas = pd is not None and type(data) is pd.DataFrame
    size = len(data)
    columns: dict[str, Any] = {}
    for name in fields:
        date = name in ("date", "known_on")
        if polars:
            raw = _polars_column(data.get_column(name), date, pl)
        elif pandas:
            raw = _pandas_values(data, name, date, np)
        else:
            raw = _column(data[name], date)
        values = _checked(raw, date, size, np)
        if values is None:
            return None
        columns[name] = values
    return _Buffers(columns["date"], columns.get("known_on"), columns["mass_kg"], columns["certificates"])


def numpy_table(data: Any) -> bool:
    np = sys.modules.get("numpy")
    return (
        np is not None
        and type(data) is dict
        and any(type(data.get(k)) is np.ndarray for k in ("date", "mass_kg", "certificates"))
    )


def _numpy_table(data: Any, table: str) -> _Buffers:
    """Validate before taking any address. Never reinterpret a wider integer as Date32."""
    np = sys.modules["numpy"]
    if "certificates" not in data and (hint := _renamed(data, "certificates")):
        raise InvalidInput(f"{table} lacks certificates.{hint}", {"table": table, "column": "certificates"})
    fields = ["date", "mass_kg", "certificates"]
    if "known_on" in data or table == "forecast":
        fields.append("known_on")
    values: dict[str, Any] = {}
    for name in fields:
        column = data.get(name)
        day = name in ("date", "known_on")
        value = None
        if type(column) is np.ndarray and column.ndim == 1:
            if day and column.dtype == np.int32:
                value = _checked(column, True, len(column), np)
                if value is None:
                    value = column.copy()
                    value.setflags(write=False)
            elif day:
                value = _datetime_days(column, np)
            else:
                value = _integer_values(column, np)
        if value is None or (name != "date" and len(value) != len(values["date"])):
            kind = (
                "datetime64 or int32 days since 1970-01-01"
                if day
                else "signed integers up to int64 or unsigned up to uint32"
            )
            raise InvalidInput(
                f"{table}.{name} must be a one-dimensional NumPy array of {kind} with the same length as date.",
                {"table": table, "column": name},
            )
        values[name] = value
    return _Buffers(values["date"], values.get("known_on"), values["mass_kg"], values["certificates"])


def _prepare(data: Any, table: str) -> _Buffers:
    if type(data) is tuple and not data:
        return _Buffers((), None, (), ())
    if numpy_table(data):
        return _numpy_table(data, table)
    fields = _table_fields(data, table)
    if fields and (table == "imports" or "known_on" in fields):
        borrowed = _borrow(data, fields)
        if borrowed is not None:
            return borrowed
    try:
        rows = data.imports if isinstance(data, Obligation) else _imports(data)
    except InvalidInput as exc:
        if table == "imports":
            raise
        raise InvalidInput(exc.message.replace("imports", table), {**exc.detail, "table": table}) from None
    if table == "forecast":
        for i, row in enumerate(rows):
            if row.known_on is None:
                raise InvalidInput(
                    f"forecast row {i} needs known_on, the date the forecast was made.",
                    {"table": table, "column": "known_on", "row": i},
                )
    return _Buffers(
        array("i", (r.date.toordinal() - _EPOCH for r in rows)),
        array("i", ((r.known_on or r.date).toordinal() - _EPOCH for r in rows))
        if any(r.known_on for r in rows)
        else None,
        array("q", (r.mass_kg for r in rows)),
        array("q", (r.certificates for r in rows)),
    )


def _ptr(values: Any, ctype: Any) -> Any:
    if values is None or not len(values):
        return None
    if isinstance(values, array):
        return (ctype * len(values)).from_buffer(values)
    return values.ctypes.data_as(ctypes.POINTER(ctype))


def query_days(source: Any) -> Any:
    """Preserve row numbers for invalid dates. Borrow typed date columns where possible."""
    if isinstance(source, (list, tuple)):
        if all(type(d) is datetime.date and d.year >= 1000 for d in source):
            return array("i", [d.toordinal() - _EPOCH for d in source])
    elif isinstance(source, Sized):
        column = _vector(source, True, len(source))
        if column is not None:
            return column
    days = array("i")
    for i, day in enumerate(source):
        try:
            days.append(_day(day, "as_of").toordinal() - _EPOCH)
        except InvalidInput as exc:
            raise InvalidInput(f"Batch row {i}: {exc.message}", {**exc.detail, "batch_index": i}) from None
    return days


def pointers(rows: _Buffers, plans: _Buffers) -> tuple[Any, ...]:
    return (
        _ptr(rows.dates, ctypes.c_int32),
        _ptr(rows.known, ctypes.c_int32),
        _ptr(rows.mass, ctypes.c_int64),
        _ptr(rows.certificates, ctypes.c_int64),
        len(rows.dates),
        _ptr(plans.dates, ctypes.c_int32),
        _ptr(plans.known, ctypes.c_int32),
        _ptr(plans.mass, ctypes.c_int64),
        _ptr(plans.certificates, ctypes.c_int64),
        len(plans.dates),
    )


def snapshots(imports: Any, forecast: Any, dates: Any) -> Any:
    """Keep all backing arrays alive until Rust returns, including any borrowed views."""
    rows = _prepare(imports, "imports")
    plans = _prepare(forecast, "forecast")
    out = (_native.Answer * len(dates))()
    _check(
        _native.lib.ets_holding_columns(
            *pointers(rows, plans),
            _ptr(dates, ctypes.c_int32),
            len(dates),
            out,
        )
    )
    return out


def quantities(answers: Any) -> list[int]:
    """Read the strided int64 field without allocating one ctypes structure per answer."""
    width = ctypes.sizeof(ctypes.c_int64)
    offset = _native.Answer.quantity.offset // width
    stride = ctypes.sizeof(_native.Answer) // width
    return list(memoryview(answers).cast("B").cast("q")[offset::stride])


def auction_columns(data: dict[str, Any]) -> Any:
    """Read exact prices and optional cancellation/label vectors without float coercion."""
    np = sys.modules.get("numpy")
    if np is None or not any(type(value) is np.ndarray for value in data.values()):
        return data
    fields = {}
    size = 0
    for name in ("date", "clearing_price", "volume", "auction", "cancelled", "known_on"):
        if name in ("auction", "cancelled", "known_on") and name not in data:
            continue
        col: Any = data.get(name)
        if type(col) is not np.ndarray or col.ndim != 1 or (name != "date" and len(col) != size):
            raise InvalidInput(
                f"auctions.{name} requires a one-dimensional NumPy array matching date.",
                {"table": "auctions", "column": name},
            )
        size = len(col)
        if name in ("date", "known_on") and col.dtype == np.int32:
            col = col.astype("datetime64[D]")
        if name in ("date", "known_on") and col.dtype.kind == "M":
            col = col.astype("datetime64[D]")
        fields[name] = col.tolist()
    return (_Row(fields, i) for i in range(size))


def ymd_column(dates: Any) -> Any:
    """Convert validated NumPy calendar days to the ABI's YYYYMMDD integers."""
    months = dates.astype("datetime64[M]")
    serial = months.astype("int64")
    days = (dates - months.astype("datetime64[D]")).astype("int64")
    return (1970 + serial // 12) * 10000 + (serial % 12 + 1) * 100 + days + 1


def priced_auctions(data: dict[str, Any]) -> Any:
    """Pack successful single-platform auctions from signed integer cents and volumes."""
    np: Any = sys.modules.get("numpy")
    if "known_on" in data:
        raise InvalidInput("Use clearing_price in EUR with known_on for auction revisions.")
    if np is None or any(k in data for k in ("clearing_price", "auction", "cancelled")):
        raise InvalidInput(
            "Use NumPy date, clearing_price_cents and volume for successful EU auctions. "
            "For labelled or cancelled auctions use clearing_price in EUR."
        )
    columns: dict[str, Any] = {}
    for key in ("date", "clearing_price_cents", "volume"):
        col: Any = data.get(key)
        if type(col) is not np.ndarray or col.ndim != 1 or (key != "date" and len(col) != len(columns["date"])):
            raise InvalidInput(
                f"auctions.{key} requires a NumPy vector matching date.", {"table": "auctions", "column": key}
            )
        if key == "date":
            dates = col.astype("datetime64[D]") if col.dtype == np.int32 else col
            if _datetime_days(dates, np) is None:
                raise InvalidInput(
                    "Use datetime64 or int32 days since 1970 for auctions.date.", {"table": "auctions", "column": key}
                )
            columns[key] = ymd_column(dates.astype("datetime64[D]", copy=False))
        else:
            if col.dtype.kind not in "iu":
                raise InvalidInput(f"auctions.{key} must contain integers.", {"table": "auctions", "column": key})
            values = col.astype("int64")
            invalid = (values <= 0) | (values > (10**14 - 1 if key == "clearing_price_cents" else 2**63 - 1))
            if invalid.any():
                raise InvalidInput(
                    f"auctions.{key} must be positive and fit the allowed range.",
                    {"table": "auctions", "column": key, "row": int(invalid.argmax())},
                )
            columns[key] = values
    rows = (_native.Auction * len(columns["date"]))()
    view = np.frombuffer(rows, dtype=_native.Auction)
    view["date"] = columns["date"]
    view["price_micros"] = columns["clearing_price_cents"] * 10_000
    view["volume_t"] = columns["volume"]
    view["platform"][:, :2] = [b"E", b"U"]
    return rows
