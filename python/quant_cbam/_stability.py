"""Which public names are stable and which are experimental: the one list, kept beside the code.

Stable: no breaking change without a major version (before 1.0, the minor version, as in
Semantic Versioning: 0.1 to 0.2). A stable C struct keeps its size and field offsets.
Experimental: may change in any minor release; its docstring and reference page say so.

``python/tests/test_stability.py`` checks that every public name in Python, C and C++ has a
status here, that no stable name disappears, that stable structs keep their layout, and that
docs/reference/stability.mdx shows the same list.
"""

from __future__ import annotations

STABLE = "stable"
EXPERIMENTAL = "experimental"

# Every name in quant_cbam.__all__.
PYTHON: dict[str, str] = {
    # One answer from the rules, unchanged in shape since the first release.
    "price_in_force": STABLE,
    "required_holding": STABLE,
    "last_week_of_quarter": STABLE,
    "surrender_due": STABLE,
    "repurchase_cap": STABLE,
    "holding_split": STABLE,
    "CertificatePrice": STABLE,
    "SurrenderDue": STABLE,
    "HoldingSplit": STABLE,
    "Auction": STABLE,
    "Import": STABLE,
    "Obligation": STABLE,
    "serialize": STABLE,
    "QuantCbamError": STABLE,
    "InputError": STABLE,
    "InvalidInput": STABLE,
    "MissingAuction": STABLE,
    "MissingFixing": STABLE,
    "EngineError": STABLE,
    # Recommended scalar and batch calls, including the error returned for a refused row.
    "price": STABLE,
    "holding": STABLE,
    "last_week": STABLE,
    "surrender": STABLE,
    "repurchase": STABLE,
    "split": STABLE,
    "Refused": STABLE,
    # Other query helpers, prepared books, replay and the fixing are still taking shape.
    "working_day": EXPERIMENTAL,
    "order_valid": EXPERIMENTAL,
    "price_array": EXPERIMENTAL,
    "holding_array": EXPERIMENTAL,
    "last_week_array": EXPERIMENTAL,
    "surrender_array": EXPERIMENTAL,
    "repurchase_array": EXPERIMENTAL,
    "split_array": EXPERIMENTAL,
    "prepare": EXPERIMENTAL,
    "Prepared": EXPERIMENTAL,
    "split_lots": EXPERIMENTAL,
    "fixing": EXPERIMENTAL,
    "Fixing": EXPERIMENTAL,
    "Published": EXPERIMENTAL,
    "schema": EXPERIMENTAL,
}

# Every extern "C" function in engine/crates/euets-c.
C_FUNCTIONS: dict[str, str] = {
    "ets_abi_version": STABLE,
    "ets_engine_version": STABLE,
    "ets_last_error": STABLE,
    "ets_last_error_json": STABLE,
    "ets_price_in_force": STABLE,
    "ets_required_holding": STABLE,
    "ets_last_week_of_quarter": STABLE,
    "ets_surrender_due": STABLE,
    "ets_repurchase_cap": STABLE,
    "ets_holding_split": STABLE,
    "ets_holding_split_with_repurchases": STABLE,
    "ets_price_windows": EXPERIMENTAL,
    "ets_price_timing": EXPERIMENTAL,
    "ets_split_lots": EXPERIMENTAL,
    "ets_fixing": EXPERIMENTAL,
    "ets_fixing_known": EXPERIMENTAL,
    "ets_batch": EXPERIMENTAL,
    "ets_batch_rows": EXPERIMENTAL,
    "ets_prepare": EXPERIMENTAL,
    "ets_prepared_query": EXPERIMENTAL,
    "ets_prepared_query_rows": EXPERIMENTAL,
    "ets_prepared_holding": EXPERIMENTAL,
    "ets_prepared_free": EXPERIMENTAL,
    "ets_holding_columns": EXPERIMENTAL,
    "ets_holding_updates": EXPERIMENTAL,
    "ets_history": EXPERIMENTAL,
    "ets_disclosures": EXPERIMENTAL,
    "ets_statement": EXPERIMENTAL,
}

# Every #[repr(C)] struct. A stable struct's size and (field, offset) pairs are frozen here.
C_STRUCTS: dict[str, str] = {
    "ets_auction": STABLE,
    "ets_import": STABLE,
    "ets_certificate_price": STABLE,
    "ets_surrender_due": STABLE,
    "ets_holding_split": STABLE,
    "ets_published": EXPERIMENTAL,
    "ets_fixing_request": EXPERIMENTAL,
    "ets_fixing_result": EXPERIMENTAL,
    "ets_sale_dates": EXPERIMENTAL,
    "ets_quote_timing": EXPERIMENTAL,
    "ets_lot": EXPERIMENTAL,
    "ets_observation": EXPERIMENTAL,
    "ets_query": EXPERIMENTAL,
    "ets_answer": EXPERIMENTAL,
    "ets_event": EXPERIMENTAL,
    "ets_balance": EXPERIMENTAL,
}

LAYOUTS: dict[str, tuple[int, tuple[tuple[str, int], ...]]] = {
    "ets_auction": (32, (("date", 0), ("status", 4), ("price_micros", 8), ("volume_t", 16), ("platform", 24))),
    "ets_import": (24, (("date", 0), ("reserved", 4), ("mass_kg", 8), ("certificates", 16))),
    "ets_certificate_price": (
        56,
        (
            ("value_micros", 0),
            ("status", 8),
            ("week_start", 12),
            ("week", 16),
            ("source_week_start", 32),
            ("reserved", 36),
            ("source_week", 40),
        ),
    ),
    "ets_surrender_due": (
        24,
        (("certificates", 0), ("deadline", 8), ("liable", 12), ("declared", 16), ("reserved", 20)),
    ),
    "ets_holding_split": (
        48,
        (
            ("surrendered", 0),
            ("refundable", 8),
            ("at_risk", 16),
            ("surrender_by", 24),
            ("sell_back_by", 28),
            ("at_risk_until", 32),
            ("cancelled_on", 36),
            ("reserved", 40),
        ),
    ),
}

# Every public name in namespace quant_cbam (qc::) of cpp/include/quant_cbam.hpp, outside detail.
# A class's members share its status.
CPP: dict[str, str] = {
    "price_in_force": STABLE,
    "required_holding": STABLE,
    "last_week_of_quarter": STABLE,
    "surrender_due": STABLE,
    "repurchase_cap": STABLE,
    "holding_split": STABLE,
    "engine_version": STABLE,
    "CertificatePrice": STABLE,
    "SurrenderDue": STABLE,
    "HoldingSplit": STABLE,
    "PriceStatus": STABLE,
    "to_string": STABLE,
    "Auction": STABLE,
    "Import": STABLE,
    "Obligation": STABLE,
    "Date": STABLE,
    "Eur": STABLE,
    "Calendar": STABLE,  # holidays, no_auction_weeks and as_if: Python's stable price_in_force
    "View": STABLE,
    "Error": STABLE,
    "InputError": STABLE,
    "InvalidInput": STABLE,
    "MissingAuction": STABLE,
    "MissingFixing": STABLE,
    "EngineError": STABLE,
    "last_week": EXPERIMENTAL,
    "working_day": EXPERIMENTAL,
    "order_valid": EXPERIMENTAL,
    "OrderValidity": EXPERIMENTAL,
    "Explain": EXPERIMENTAL,
    "explain": EXPERIMENTAL,
    "holding": EXPERIMENTAL,
    "holding_array": EXPERIMENTAL,
    "holding_columns": EXPERIMENTAL,
    "holding_details": EXPERIMENTAL,
    "HoldingColumns": EXPERIMENTAL,
    "HoldingDetail": EXPERIMENTAL,
    "HoldingQuery": EXPERIMENTAL,
    "batch": EXPERIMENTAL,
    "batch_rows": EXPERIMENTAL,
    "Row": EXPERIMENTAL,
    "Observation": EXPERIMENTAL,
    "prepare": EXPERIMENTAL,
    "Prepared": EXPERIMENTAL,
    "AuctionHistory": EXPERIMENTAL,
    "split_lots": EXPERIMENTAL,
    "Lot": EXPERIMENTAL,
    "LotChoice": EXPERIMENTAL,
    "fixing": EXPERIMENTAL,
    "Fixing": EXPERIMENTAL,
    "FixingIndex": EXPERIMENTAL,
    "FixingStatus": EXPERIMENTAL,
    "Published": EXPERIMENTAL,
    "prepare_accounts": EXPERIMENTAL,
    "Portfolio": EXPERIMENTAL,
    "AccountEvent": EXPERIMENTAL,
    "AccountStatement": EXPERIMENTAL,
    "Event": EXPERIMENTAL,
    "Action": EXPERIMENTAL,
    "Decision": EXPERIMENTAL,
}

# A stable C++ function's overload that takes one of these experimental types is experimental.
# Every other overload of a stable function takes only stable types (test_stability checks).
CPP_EXPERIMENTAL_OVERLOADS: dict[str, tuple[str, ...]] = {
    "price_in_force": ("AuctionHistory",),
    "to_string": ("FixingStatus",),
}

EXPERIMENTAL_NOTE = "Experimental: may change in a minor release."
