"""The C library (``libeuets_c``, crate ``engine/crates/euets-c``) through ctypes: its structs and functions."""

from __future__ import annotations

import ctypes
import json
import os
import sys
from pathlib import Path
from typing import Any

ABI_MAJOR, ABI_MINOR = 4, 13  # engine/crates/euets-c ETS_ABI_VERSION; a test checks they agree


class Auction(ctypes.Structure):
    _fields_ = (
        ("date", ctypes.c_int32),
        ("status", ctypes.c_int32),
        ("price_micros", ctypes.c_int64),
        ("volume_t", ctypes.c_int64),
        ("platform", ctypes.c_char * 8),
    )


class Published(ctypes.Structure):
    _fields_ = [
        ("period", ctypes.c_char * 16),
        ("published_on", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
        ("price_micros", ctypes.c_int64),
    ]


class FixingRequest(ctypes.Structure):
    _fields_ = [
        ("period", ctypes.c_char * 16),
        ("as_of", ctypes.c_int32),
        ("index", ctypes.c_int32),
        ("partial", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
    ]


class FixingResult(ctypes.Structure):
    _fields_ = [
        ("value_micros", ctypes.c_int64),
        ("computed_cents", ctypes.c_int64),
        ("published_cents", ctypes.c_int64),
        ("status", ctypes.c_int32),
        ("complete", ctypes.c_int32),
        ("period", ctypes.c_char * 16),
        ("carried_from", ctypes.c_char * 16),
    ]


class CertificatePrice(ctypes.Structure):
    _fields_ = (
        ("value_micros", ctypes.c_int64),
        ("status", ctypes.c_int32),
        ("week_start", ctypes.c_int32),
        ("week", ctypes.c_char * 16),
        ("source_week_start", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
        ("source_week", ctypes.c_char * 16),
    )


class QuoteTiming(ctypes.Structure):
    _fields_ = (
        ("published_on", ctypes.c_int32),
        ("on_sale_from", ctypes.c_int32),
        ("on_sale_until", ctypes.c_int32),
        ("next_change", ctypes.c_int32),
    )


class SaleDates(ctypes.Structure):
    _fields_ = (
        ("published_on", ctypes.c_int32),
        ("on_sale_from", ctypes.c_int32),
        ("on_sale_until", ctypes.c_int32),
    )


class Import(ctypes.Structure):
    _fields_ = (
        ("date", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
        ("mass_kg", ctypes.c_int64),
        ("certificates", ctypes.c_int64),
    )


class SurrenderDue(ctypes.Structure):
    _fields_ = (
        ("certificates", ctypes.c_int64),
        ("deadline", ctypes.c_int32),
        ("liable", ctypes.c_int32),
        ("declared", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
    )


class HoldingSplit(ctypes.Structure):
    _fields_ = (
        ("surrendered", ctypes.c_int64),
        ("refundable", ctypes.c_int64),
        ("at_risk", ctypes.c_int64),
        ("surrender_by", ctypes.c_int32),
        ("sell_back_by", ctypes.c_int32),
        ("at_risk_until", ctypes.c_int32),
        ("cancelled_on", ctypes.c_int32),
        ("reserved", ctypes.c_int64),
    )


class Lot(ctypes.Structure):
    _fields_ = (
        ("bought", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
        ("quantity", ctypes.c_int64),
        ("price_micros", ctypes.c_int64),
    )


class Observation(ctypes.Structure):
    _fields_ = (("row", Import), ("known_on", ctypes.c_int32), ("forecast", ctypes.c_int32))


class Event(ctypes.Structure):
    _fields_ = [(k, ctypes.c_int32) for k in ("kind", "date", "known_on", "year", "vintage", "reserved")] + [
        (k, ctypes.c_int64) for k in ("record", "lot", "mass_kg", "quantity")
    ]


class Balance(ctypes.Structure):
    _fields_ = [
        (k, ctypes.c_uint64)
        for k in (
            "held",
            "required",
            "shortfall",
            "due",
            "surrendered",
            "outstanding",
            "vintage_held",
            "remaining_cap",
            "eligible",
            "cancelled",
            "repurchased",
            "reason",
        )
    ]


class Query(ctypes.Structure):
    _fields_ = (
        ("kind", ctypes.c_int32),
        ("as_of", ctypes.c_int32),
        ("year", ctypes.c_int32),
        ("purchased_on", ctypes.c_int32),
        ("quantity", ctypes.c_int64),
        ("repurchased", ctypes.c_int64),
        ("declared", ctypes.c_int64),
    )


class Answer(ctypes.Structure):
    _fields_ = (
        ("price", CertificatePrice),
        ("due", SurrenderDue),
        ("split", HoldingSplit),
        ("quantity", ctypes.c_int64),
        ("mass_kg", ctypes.c_uint64),
        ("prior_kg", ctypes.c_uint64),
        ("certificates", ctypes.c_uint64),
        ("threshold_kg", ctypes.c_uint64),
        ("percentage", ctypes.c_uint64),
        ("first_year", ctypes.c_int32),
        ("reserved", ctypes.c_int32),
    )


def _name() -> str:
    if sys.platform == "darwin":
        return "libeuets_c.dylib"
    if sys.platform in ("win32", "cygwin"):
        return "euets_c.dll"
    return "libeuets_c.so"


def check_abi(version: int, path: object = "the library") -> None:
    """Raises ImportError unless ``version`` (major << 16 | minor) has this package's major and at
    least its minor, as the package requires of a binary."""
    if version >> 16 != ABI_MAJOR or version & 0xFFFF < ABI_MINOR:
        raise ImportError(
            f"quant_cbam: {path} has ABI {version >> 16}.{version & 0xFFFF}, this package needs "
            f"{ABI_MAJOR}.{ABI_MINOR} or a later {ABI_MAJOR}.x. "
            "Rebuild the library with scripts/build-python.sh, or reinstall the package."
        )


FUNCTIONS = ("ets_abi_version", "ets_last_error", "ets_last_error_json", "ets_price_in_force", "ets_price_windows", "ets_price_timing",
             "ets_required_holding", "ets_last_week_of_quarter",
             "ets_surrender_due", "ets_repurchase_cap", "ets_holding_split", "ets_holding_split_with_repurchases", "ets_split_lots", "ets_batch", "ets_holding_columns", "ets_holding_updates",
             "ets_prepare","ets_prepared_query","ets_prepared_query_rows","ets_prepared_holding","ets_prepared_free","ets_fixing","ets_history","ets_statement","ets_disclosures","ets_fixing_known")  # fmt: skip


def _load() -> ctypes.CDLL:
    given = os.environ.get("QUANT_CBAM_LIBRARY")
    # QUANT_CBAM_LIBRARY is resolved here, once: a relative path is taken from the current directory.
    path = Path(given).resolve() if given else Path(__file__).with_name(_name())
    if not path.is_file():
        where = f"QUANT_CBAM_LIBRARY={given!r} names {path}, which" if given else f"{path}"
        raise ImportError(
            f"quant_cbam: {where} is missing. Run scripts/build-python.sh, or install with pip install ./python."
        )
    try:
        lib = ctypes.CDLL(str(path))
    except OSError as e:
        raise ImportError(f"quant_cbam: {path} could not be loaded: {e}") from None
    absent = [f for f in FUNCTIONS if not hasattr(lib, f)]
    if absent:
        raise ImportError(f"quant_cbam: {path} is not the quant_cbam native library: it lacks {', '.join(absent)}.")
    lib.ets_abi_version.restype = ctypes.c_uint32
    check_abi(lib.ets_abi_version(), path)
    lib.ets_last_error.restype = ctypes.c_char_p
    lib.ets_last_error_json.restype = ctypes.c_char_p
    size = ctypes.c_size_t
    lib.ets_price_timing.argtypes = (
        ctypes.c_void_p,
        ctypes.POINTER(Query),
        size,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(QuoteTiming),
    )
    lib.ets_price_windows.argtypes = (
        ctypes.c_void_p,
        ctypes.POINTER(Query),
        ctypes.c_size_t,
        ctypes.POINTER(ctypes.c_int32),
        ctypes.c_size_t,
        ctypes.POINTER(SaleDates),
    )
    lib.ets_fixing.argtypes = (
        ctypes.POINTER(Auction),
        size,
        ctypes.POINTER(Published),
        size,
        ctypes.POINTER(FixingRequest),
        ctypes.POINTER(FixingResult),
    )
    lib.ets_price_in_force.argtypes = (
        ctypes.POINTER(Auction),
        size,
        ctypes.c_int32,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(CertificatePrice),
    )
    lib.ets_required_holding.argtypes = (ctypes.POINTER(Import), size, ctypes.c_int32, ctypes.POINTER(ctypes.c_int64))
    lib.ets_last_week_of_quarter.argtypes = (
        ctypes.c_int32,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(ctypes.c_int32),
    )
    lib.ets_surrender_due.argtypes = (
        ctypes.POINTER(Import),
        size,
        ctypes.c_int32,
        ctypes.c_int64,
        ctypes.POINTER(SurrenderDue),
    )
    lib.ets_repurchase_cap.argtypes = (
        ctypes.POINTER(Import),
        size,
        ctypes.c_int32,
        ctypes.c_int64,
        ctypes.c_int64,
        ctypes.c_int32,
        ctypes.POINTER(ctypes.c_int64),
    )
    lib.ets_holding_split.argtypes = (
        ctypes.POINTER(Import),
        size,
        ctypes.c_int32,
        ctypes.c_int64,
        ctypes.c_int32,
        ctypes.c_int64,
        ctypes.POINTER(HoldingSplit),
    )
    lib.ets_holding_split_with_repurchases.argtypes = (
        *lib.ets_holding_split.argtypes[:-1],
        ctypes.c_int64,
        ctypes.POINTER(HoldingSplit),
    )
    lib.ets_split_lots.argtypes = (
        ctypes.POINTER(Import),
        size,
        ctypes.c_int32,
        ctypes.POINTER(Lot),
        size,
        ctypes.c_int64,
        ctypes.c_int32,
        ctypes.POINTER(HoldingSplit),
    )
    days = ctypes.POINTER(ctypes.c_int32)
    amounts = ctypes.POINTER(ctypes.c_int64)
    lib.ets_holding_columns.argtypes = (
        days,
        days,
        amounts,
        amounts,
        size,
        days,
        days,
        amounts,
        amounts,
        size,
        days,
        size,
        ctypes.POINTER(Answer),
    )
    ends = ctypes.POINTER(size)
    lib.ets_holding_updates.argtypes = (*lib.ets_holding_columns.argtypes[:10], ends, ends, size, days, size, amounts)
    handle = ctypes.c_void_p
    lib.ets_prepare.argtypes = (
        handle,
        *lib.ets_holding_columns.argtypes[:10],
        ctypes.POINTER(Auction),
        size,
        days,
        size,
        days,
        size,
        ctypes.POINTER(handle),
    )
    lib.ets_prepared_holding.argtypes = (handle, days, size, amounts)
    lib.ets_prepared_query.argtypes = (handle, ctypes.POINTER(Query), size, ctypes.POINTER(Answer))
    lib.ets_prepared_query_rows.argtypes = (*lib.ets_prepared_query.argtypes, ctypes.POINTER(ctypes.c_int32))
    lib.ets_history.argtypes = (handle, ctypes.POINTER(Event), size, ctypes.POINTER(handle))
    lib.ets_statement.argtypes = (handle, ctypes.c_int32, ctypes.c_int32, ctypes.c_int32, ctypes.POINTER(Balance))
    lib.ets_disclosures.argtypes = (handle, days, size, ctypes.POINTER(handle))
    lib.ets_fixing_known.argtypes = (days, *lib.ets_fixing.argtypes)
    lib.ets_prepared_free.argtypes = (handle,)
    lib.ets_batch.argtypes = (
        ctypes.POINTER(Query),
        size,
        ctypes.POINTER(Observation),
        size,
        ctypes.POINTER(Auction),
        size,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(ctypes.c_int32),
        size,
        ctypes.POINTER(Answer),
    )
    for f in (
        lib.ets_prepare,
        lib.ets_prepared_query,
        lib.ets_prepared_query_rows,
        lib.ets_prepared_holding,
        lib.ets_prepared_free,
        lib.ets_batch,
        lib.ets_holding_columns,
        lib.ets_holding_updates,
        lib.ets_holding_split,
        lib.ets_holding_split_with_repurchases,
        lib.ets_price_in_force,
        lib.ets_price_windows,
        lib.ets_price_timing,
        lib.ets_fixing,
        lib.ets_history,
        lib.ets_statement,
        lib.ets_disclosures,
        lib.ets_fixing_known,
        lib.ets_required_holding,
        lib.ets_last_week_of_quarter,
        lib.ets_surrender_due,
        lib.ets_repurchase_cap,
    ):
        f.restype = ctypes.c_int32
    return lib


lib = _load()


def last_error() -> tuple[str, dict[str, Any]]:
    """The calling thread's last error: its sentence and its details (code, kind, table, row, column)."""
    message = (lib.ets_last_error() or b"").decode("utf-8", "replace")
    detail = json.loads((lib.ets_last_error_json() or b"{}").decode("utf-8", "replace") or "{}")
    return message, detail
