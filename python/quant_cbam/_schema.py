"""Generate a local JSON Schema for each compact function's keyword arguments."""

from __future__ import annotations

import inspect
from typing import Any

from . import InvalidInput, _workflow

_DAY = {"type": "string", "format": "date", "pattern": r"^[1-9][0-9]{3}-[0-9]{2}-[0-9]{2}$"}
_COUNT = {"type": "integer", "minimum": 0, "maximum": 2**63 - 1}
_IMPORT = {
    "date": _DAY,
    "mass_kg": {**_COUNT, "description": "Net mass in kg."},
    "certificates": {**_COUNT, "description": "Whole certificates after adjustments."},
    "known_on": _DAY,
}
_AUCTION = {
    "date": _DAY,
    "clearing_price": {
        "type": ["string", "null"],
        "pattern": r"^[0-9]+(?:\.[0-9]{1,2})?$",
        "description": "EUR per allowance in whole cents, or null for no price.",
    },
    "volume": {**_COUNT, "minimum": 1},
    "auction": {"type": "string", "minLength": 1},
    "cancelled": {"type": "boolean"},
    "known_on": _DAY,
}


def _field(name: str, key: str) -> dict[str, Any]:
    if key in {"explain", "as_if", "strict", "as_array", "supplied", "typed"}:
        return {"type": "boolean"}
    if key in {"imports", "forecast", "auctions"}:
        properties = _AUCTION if key == "auctions" else _IMPORT
        required = list(properties)[:3]
        if key == "forecast":
            required.append("known_on")
        row = {"type": "object", "properties": properties, "required": required}
        if name == "holding":
            return {
                "type": "array",
                "items": {**row, "type": ["object", "array"], "items": row},
                "anyOf": [{"items": {"type": "object"}}, {"items": {"type": "array"}}],
                "description": "One table of rows or ordered batches of new rows, one result per batch.",
            }
        return {"type": "array", "items": row}
    if key in {"holidays", "no_auction_weeks"}:
        return {"type": "array" if key == "holidays" else ["array", "null"], "items": _DAY}
    if key in {"import_year", "purchase_year"}:
        scalar: dict[str, Any] = {"type": "integer", "minimum": 2026 if name == "surrender" else 2027, "maximum": 9998}
    elif key in {"n", "fill_lag"}:
        scalar = {
            **_COUNT,
            "minimum": -(2**32 - 1) if key == "n" else 0,
            "maximum": 2**32 - 1,
            "description": "Commission working days.",
        }
    elif key in {"as_of", "purchased_on", "day", "placed_on", "fill_on"}:
        scalar = dict(_DAY)
    else:
        scalar = {**_COUNT, "description": "Whole certificates."}
    options = [scalar, {"type": "array", "items": scalar}]
    if key == "declared" or (key == "as_of" and name in {"surrender", "split"}):
        options.append({"type": "null"})
    return {"oneOf": options}


def schema(function: str) -> dict[str, Any]:
    """Return a fresh JSON Schema for one compact function's JSON inputs, derived from its signature.

    Experimental: may change in a minor release.
    """
    import copy

    if function not in _workflow._RULES:
        raise InvalidInput(f"Unknown function {function!r}. Choose from {', '.join(_workflow._RULES)}.")
    fn = getattr(_workflow, function)
    params = inspect.signature(fn).parameters
    return copy.deepcopy(
        {
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": function,
            "description": fn.__doc__ or function,
            "type": "object",
            "additionalProperties": False,
            "properties": {key: _field(function, key) for key in params},
            "required": [k for k, p in params.items() if p.default is inspect.Parameter.empty],
        }
    )
