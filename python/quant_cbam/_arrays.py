"""Optional NumPy results. A copy detaches each compact result from the larger ABI buffer."""

from __future__ import annotations

from collections.abc import Iterable
from importlib import import_module
from typing import Any

from . import DateLike, InvalidInput, _deprecated, _native, _replay
from ._workflow import Counts, Dates, Detail, _answers, _requests


def _array(name: str, params: Detail, *, strict: bool = False, **sources: Any) -> Any:
    """The answers as a NumPy array. Unless strict, a masked array: a refused row is masked."""
    np = import_module("numpy")
    if not isinstance(strict, bool):
        raise InvalidInput("strict must be True or False.")
    many, requests = _requests(name, params)
    if not many:
        raise InvalidInput("Pass at least one ordered query column for array output.")
    answers, refused = _answers(name, requests, strict=strict, **sources)
    values = _values(np, name, np.frombuffer(answers, dtype=_native.Answer))
    if strict:
        return values
    rows = np.zeros(len(values), dtype=bool)
    rows[list(refused)] = True
    if values.dtype.names is None:
        return np.ma.masked_array(values, mask=rows)
    # A record's mask has one flag a field: a refused row masks all of them.
    names = values.dtype.names
    fields = np.repeat(rows[:, None], len(names), axis=1).view([(n, "?") for n in names]).reshape(-1)
    return np.ma.masked_array(values, mask=fields)


def _values(np: Any, name: str, rows: Any) -> Any:
    if name == "price":
        # The payable price is always in whole cents, including a carry.
        return rows["price"]["value_micros"] // 10_000
    if name == "last_week":
        return rows["quantity"].astype(np.bool_)
    if name == "repurchase":
        return rows["quantity"].copy()
    if name == "surrender":
        fields = rows["due"]
        dtype = [("certificates", "i8"), ("deadline", "i4"), ("liable", "?"), ("declared", "?")]
    else:
        fields = rows["split"]
        dtype = [(key, fields.dtype[key]) for key in fields.dtype.names if key != "reserved"]
    packed = np.empty(len(fields), dtype=dtype)
    for key in packed.dtype.names:
        packed[key] = fields[key]
    return packed


def price_array(
    auctions: Any,
    as_of: Iterable[DateLike],
    *,
    holidays: Iterable[DateLike] = (),
    no_auction_weeks: Iterable[DateLike] | None = None,
    as_if: bool = False,
    strict: bool = False,
) -> Any:
    """Contiguous int64 euro cents per certificate, in query order. A masked array: a date with no
    price is masked, unless ``strict=True``, which raises on it.

    Experimental: may change in a minor release.
    """
    _deprecated("price_array", "price(..., as_array=True)")
    return _array(
        "price",
        dict(as_of=as_of, as_if=_replay(as_if)),
        strict=strict,
        auctions=auctions,
        holidays=holidays,
        no_auction_weeks=no_auction_weeks,
    )


def last_week_array(
    as_of: Iterable[DateLike], *, holidays: Iterable[DateLike] = (), fill_lag: Counts = 0, strict: bool = False
) -> Any:
    """Contiguous boolean decision flags.

    Experimental: may change in a minor release.
    """
    _deprecated("last_week_array", "last_week(..., as_array=True)")
    return _array("last_week", dict(as_of=as_of, fill_lag=fill_lag), strict=strict, holidays=holidays)


def surrender_array(
    imports: Any,
    import_year: Counts,
    *,
    declared: Counts | None = None,
    as_of: Dates | None = None,
    strict: bool = False,
) -> Any:
    """Packed records with certificates, YYYYMMDD deadline, liable and declared.

    Experimental: may change in a minor release.
    """
    _deprecated("surrender_array", "surrender(..., as_array=True)")
    return _array(
        "surrender", dict(import_year=import_year, declared=declared, as_of=as_of), strict=strict, imports=imports
    )


def repurchase_array(
    imports: Any,
    purchase_year: Counts,
    *,
    purchased: Counts,
    as_of: Dates,
    repurchased: Counts = 0,
    strict: bool = False,
) -> Any:
    """Contiguous int64 remaining repurchase caps in certificates.

    Experimental: may change in a minor release.
    """
    _deprecated("repurchase_array", "repurchase(..., as_array=True)")
    return _array(
        "repurchase",
        dict(purchase_year=purchase_year, purchased=purchased, repurchased=repurchased, as_of=as_of),
        strict=strict,
        imports=imports,
    )


def split_array(
    imports: Any,
    import_year: Counts,
    *,
    quantity: Counts,
    purchased_on: Dates,
    declared: Counts | None = None,
    repurchased: Counts = 0,
    as_of: Dates | None = None,
    strict: bool = False,
) -> Any:
    """Packed split records in certificates with YYYYMMDD dates.

    Experimental: may change in a minor release.
    """
    _deprecated("split_array", "split(..., as_array=True)")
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
        imports=imports,
    )
