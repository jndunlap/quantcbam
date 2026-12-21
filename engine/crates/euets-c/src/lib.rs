//! The native library behind the Python package `quant_cbam`: the three functions a
//! weekly CBAM buying decision calls (the certificate price in force, the 50 %
//! holding at the next quarter end, the last week to buy before it),
//! `ets_surrender_due` and `ets_repurchase_cap` for the annual obligation, and
//! `ets_holding_split`, what becomes of a lot. `ets_fixing` observes a period. Python
//! calls them through `ctypes`, and C++ through `cpp/include/quant_cbam.h`, so they use
//! the C calling convention and `#[repr(C)]` structs. The definitions here are the source of
//! truth; the Python tests check the package's ctypes view against them field by field, and
//! `tests/header.rs` checks the C header's constants, struct sizes and functions.
//!
//! Pointer validation lives in [ffi]. Each export documents its caller obligations.

#![deny(unsafe_op_in_unsafe_fn)]
#![deny(missing_docs)]
// Arithmetic is checked or carries a one-line proof; no unwrap or expect outside
// tests; no `as` cast that can truncate, wrap or lose a sign.
#![cfg_attr(
    not(test),
    deny(
        clippy::arithmetic_side_effects,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        clippy::cast_sign_loss
    )
)]
// The exported names are the ones the Python package's ctypes view uses.
#![allow(non_camel_case_types)]

pub mod batch;
pub mod cbam;
pub mod cite;
pub mod columns;
pub mod ffi;
pub mod fixing;
pub mod obligation;
mod units;

use std::ffi::c_char;

pub use ffi::ets_status;

/// ABI version: major in the high 16 bits, minor in the low 16. A major
/// change breaks callers; a minor one only adds.
pub const ETS_ABI_VERSION: u32 = 0x0004_000d;

/// The ABI version of this binary.
#[no_mangle]
pub extern "C" fn ets_abi_version() -> u32 {
    ETS_ABI_VERSION
}

/// The engine version, NUL-terminated, static.
#[no_mangle]
pub extern "C" fn ets_engine_version() -> *const c_char {
    concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast()
}

/// The last error's message on the calling thread ("" if none).
#[no_mangle]
pub extern "C" fn ets_last_error() -> *const c_char {
    ffi::last_message()
}

/// The last error on the calling thread as canonical JSON ("" if none). A rule's refusal
/// also names `rule` and `rule_url` (see [cite]).
#[no_mangle]
pub extern "C" fn ets_last_error_json() -> *const c_char {
    ffi::last_json()
}
