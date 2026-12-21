"""Pack finite column batches once. Streaming sources retain one-at-a-time semantics."""

from __future__ import annotations

import ctypes
import sys
from array import array
from collections.abc import Sequence
from itertools import accumulate, chain
from typing import Any

from . import InvalidInput, _check, _native, _table_fields
from ._buffers import _Buffers, _prepare, _ptr, pointers


def _numpy_batches(batches: Sequence[Any], np: Any) -> Any:
    # Validate every boundary before joining. Equal final column lengths alone
    # could conceal rows migrating from one update to another.
    keys = ["date", "mass_kg", "certificates"]
    if "known_on" in batches[0]:
        keys.append("known_on")
    if any(("known_on" in b) != ("known_on" in keys) for b in batches):
        return None
    result = {}
    sizes = None
    for key in keys:
        columns = [b.get(key) for b in batches]
        if not all(type(v) is np.ndarray and v.ndim == 1 for v in columns):
            return None
        lengths = list(map(len, columns))
        if sizes is None:
            sizes = lengths
        if lengths != sizes:
            return None
        dtype = columns[0].dtype
        if any(v.dtype != dtype for v in columns):
            return None
        joined = np.concatenate(columns)
        joined.setflags(write=False)
        result[key] = joined
    return result, sizes


def _pandas_batches(batches: Sequence[Any], pd: Any, np: Any) -> Any:
    # Use the same positional access as _pandas_values. Concatenating whole
    # frames can merge incompatible schemas or discard timezone information.
    first = batches[0]
    if not callable(getattr(first, "_get_column_array", None)):
        return None
    if not all(type(b) is pd.DataFrame and b.columns.equals(first.columns) for b in batches):
        return None
    fields = _table_fields(first, "imports")
    if not fields:
        return None
    result = {}
    lengths = list(map(len, batches))
    for name in fields:
        pos = first.columns.get_loc(name)
        try:
            raw = [b._get_column_array(pos) for b in batches]
        except (TypeError, AttributeError, NotImplementedError):
            return None
        if name in ("date", "known_on"):
            if not all(isinstance(c.dtype, np.dtype) and c.dtype.kind == "M" for c in raw):
                return None
            # Avoid building thousands of temporary Series. Only unwrap naive
            # datetimes, retaining the original dtype and unit exactly.
            views = [getattr(c, "_ndarray", c) for c in raw]
            if not all(v.dtype == c.dtype for v, c in zip(views, raw)):
                return None
            raw = views
        if not all(type(c) is np.ndarray and c.ndim == 1 and c.dtype == raw[0].dtype for c in raw):
            return None
        if lengths != list(map(len, raw)):
            return None
        joined = np.concatenate(raw)
        joined.setflags(write=False)
        result[name] = joined
    return result, lengths


def _join(batches: Sequence[Any]) -> Any:
    pl, pd, np = sys.modules.get("polars"), sys.modules.get("pandas"), sys.modules.get("numpy")
    first = batches[0]
    if isinstance(first, (list, tuple)) and all(isinstance(b, (list, tuple)) for b in batches):
        return chain.from_iterable(batches), list(map(len, batches))
    if pl is not None and type(first) is pl.DataFrame and all(type(b) is pl.DataFrame for b in batches):
        try:
            return pl.concat(batches, rechunk=True), list(map(len, batches))
        except (pl.exceptions.PolarsError, TypeError, ValueError):
            return None
    if np is not None and type(first) is dict and all(type(b) is dict for b in batches):
        return _numpy_batches(batches, np)
    if pd is not None and np is not None and type(first) is pd.DataFrame:
        return _pandas_batches(batches, pd, np)
    return None


def _pack(data: Any, table: str, grouped: bool, count: int) -> tuple[_Buffers, Any] | None:
    if grouped:
        joined = _join(data)
        if joined is None:
            return None
        data, lengths = joined
        ends = list(accumulate(lengths))
    else:
        ends = []
    rows = _prepare(data, table)
    if not grouped:
        ends = [len(rows.dates)] * count
    return rows, (ctypes.c_size_t * count)(*ends)


def matrix(imports: Any, forecast: Any, grouped: bool, planned: bool, days: Any, many: bool, np: Any) -> Any:
    """Return None to use the existing row evaluator on heterogeneous batches."""
    count = len(imports) if grouped else len(forecast) if planned else 1
    if grouped and planned and count != len(forecast):
        return None
    try:
        actual = _pack(imports, "imports", grouped, count)
        if actual is None:
            return None
        plans = _pack(forecast, "forecast", planned, count)
        if plans is None:
            return None
    except InvalidInput:
        if grouped or planned:
            return None  # original evaluator supplies the exact failing batch and row
        raise
    rows, ends = actual
    future, plan_ends = plans
    width = len(days)
    out = np.empty((count, width), dtype=np.int64) if np is not None else array("q", [0]) * (count * width)
    _check(
        _native.lib.ets_holding_updates(
            *pointers(rows, future),
            ends,
            plan_ends,
            count,
            _ptr(days, ctypes.c_int32),
            width,
            _ptr(out, ctypes.c_int64),
        )
    )
    if np is not None:
        return out if grouped or planned else out[0]
    if not many:
        return out.tolist()
    return [out[i * width : (i + 1) * width].tolist() for i in range(count)]
