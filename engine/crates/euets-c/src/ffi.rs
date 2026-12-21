//! The boundary: error codes, the thread-local last error, panic containment,
//! and every `unsafe` operation of this crate, each in one small helper with
//! its safety contract. The other modules call these helpers and contain no
//! `unsafe` block of their own except the calls.

use std::cell::RefCell;
use std::ffi::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};

use euets_rules::json::{canonical, Value};

/// Status returned by every fallible function. `ETS_OK` is 0.
#[allow(non_camel_case_types)]
pub type ets_status = i32;

/// Success.
pub const ETS_OK: ets_status = 0;
/// Input error: an input is invalid.
pub const ETS_E_INVALID_INPUT: ets_status = 1;
/// Input error: an auction the price needs is missing.
pub const ETS_E_MISSING_AUCTION: ets_status = 2;
/// Input error: no price applies on the day.
pub const ETS_E_MISSING_FIXING: ets_status = 3;
/// Usage error: a required pointer is null.
pub const ETS_E_NULL_ARGUMENT: ets_status = 100;
/// Engine error: an internal fault, please report it.
pub const ETS_E_INTERNAL: ets_status = 201;

/// The stable name of a status, as the Python exception class is named.
pub fn code_name(code: ets_status) -> &'static str {
    match code {
        ETS_OK => "Ok",
        ETS_E_INVALID_INPUT => "InvalidInput",
        ETS_E_MISSING_AUCTION => "MissingAuction",
        ETS_E_MISSING_FIXING => "MissingFixing",
        ETS_E_NULL_ARGUMENT => "NullArgument",
        ETS_E_INTERNAL => "Internal",
        _ => "Unknown",
    }
}

/// A refusal: a status, a sentence, and named details for the JSON form.
#[derive(Debug)]
pub struct Fail {
    /// Status returned for this refusal.
    pub code: ets_status,
    /// The sentence, as `ets_last_error` gives it.
    pub message: String,
    /// Named details for `ets_last_error_json` (input table, row, column, param, hint).
    pub detail: Vec<(String, Value)>,
}

impl Fail {
    /// A refusal with a status and a sentence.
    pub fn new(code: ets_status, message: impl Into<String>) -> Fail {
        Fail {
            code,
            message: message.into(),
            detail: Vec::new(),
        }
    }
    /// An `ETS_E_INVALID_INPUT` refusal with a sentence.
    pub fn invalid(message: impl Into<String>) -> Fail {
        Fail::new(ETS_E_INVALID_INPUT, message)
    }
    /// Adds a named detail to the JSON form.
    pub fn with(mut self, key: &str, value: Value) -> Fail {
        self.detail.push((key.to_string(), value));
        self
    }
    /// Names the input table row and column of a table error.
    pub fn at(self, table: &str, row: usize, column: &str) -> Fail {
        let message = format!("{} ({table} row {row}, {column})", self.message);
        Fail {
            message,
            ..self
                .with("table", Value::str(table))
                .with("row", Value::int(i64::try_from(row).unwrap_or(i64::MAX)))
                .with("column", Value::str(column))
        }
    }
}

fn null(what: &str) -> Fail {
    Fail::new(ETS_E_NULL_ARGUMENT, format!("{what} is a null pointer"))
}

struct Last {
    message: Vec<u8>,
    json: Vec<u8>,
}

thread_local! {
    static LAST: RefCell<Last> = const { RefCell::new(Last { message: Vec::new(), json: Vec::new() }) };
}

const EMPTY: &[u8] = b"\0";

fn nul_terminated(text: &str) -> Vec<u8> {
    let mut bytes: Vec<u8> = text.bytes().filter(|&b| b != 0).collect();
    bytes.push(0);
    bytes
}

fn remember(fail: Fail) -> ets_status {
    let mut m = std::collections::BTreeMap::new();
    m.insert("code".to_string(), Value::int(i64::from(fail.code)));
    m.insert("kind".to_string(), Value::str(code_name(fail.code)));
    m.insert("message".to_string(), Value::str(&fail.message));
    for (k, v) in fail.detail {
        m.entry(k).or_insert(v);
    }
    let json = canonical(&Value::Obj(m));
    // Never panics: a thread being torn down keeps no last error, and the status still says it.
    let _ = LAST.try_with(|last| {
        if let Ok(mut last) = last.try_borrow_mut() {
            last.message = nul_terminated(&fail.message);
            last.json = nul_terminated(&json);
        }
    });
    fail.code
}

/// One of this thread's last-error buffers, or "" if there is none. Never panics: while
/// the thread's storage is being torn down, or borrowed, it gives "".
fn last_text(pick: fn(&Last) -> &Vec<u8>) -> *const c_char {
    LAST.try_with(|last| match last.try_borrow() {
        // The buffer lives in this thread's storage until the next failure.
        Ok(last) if !pick(&last).is_empty() => pick(&last).as_ptr().cast(),
        _ => EMPTY.as_ptr().cast(),
    })
    .unwrap_or_else(|_| EMPTY.as_ptr().cast())
}

/// The last error's message on this thread, NUL-terminated ("" if none).
pub fn last_message() -> *const c_char {
    last_text(|last| &last.message)
}

/// The last error as JSON on this thread, NUL-terminated ("" if none).
pub fn last_json() -> *const c_char {
    last_text(|last| &last.json)
}

/// Runs an entry point: a refusal or a panic becomes a status and the last error.
pub fn guard(body: impl FnOnce() -> Result<(), Fail>) -> ets_status {
    // The host owns the panic hook. Even after it replaces the hook, the
    // unwind payload still carries the message of panic! and assert!.
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => ETS_OK,
        Ok(Err(fail)) => remember(fail),
        Err(payload) => {
            let text = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("non-string panic payload");
            // A user-defined panic payload may itself panic in Drop.
            let message = text.replace(['\n', '\r'], " ");
            if let Err(second) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(second);
            }
            remember(Fail::new(
                ETS_E_INTERNAL,
                format!("the engine stopped on an internal fault; please report it: {message}"),
            ))
        }
    }
}

/// As [guard], naming `rule` on a refusal (see [Fail::cited]).
pub fn guard_rule(rule: crate::cite::Rule, body: impl FnOnce() -> Result<(), Fail>) -> ets_status {
    guard(|| body().map_err(|fail| fail.cited(Some(rule))))
}

// ---- the unsafe helpers ------------------------------------------------------------

/// Borrows `len` elements at `ptr`. A null pointer is accepted only with `len` 0.
///
/// # Safety
/// If `len` is not 0, `ptr` must point to `len` initialised values of `T` that
/// stay valid and unmodified for `'a` (the duration of the call).
pub unsafe fn slice<'a, T>(ptr: *const T, len: usize, what: &str) -> Result<&'a [T], Fail> {
    if len == 0 {
        return Ok(&[]);
    }
    if ptr.is_null() {
        return Err(null(what));
    }
    if !ptr.is_aligned() {
        return Err(Fail::invalid(format!("{what} is not aligned for its type")));
    }
    let most = isize::MAX
        .unsigned_abs()
        .checked_div(std::mem::size_of::<T>().max(1))
        .unwrap_or(0);
    if len > most {
        return Err(Fail::invalid(format!(
            "{what} exceeds the maximum slice length"
        )));
    }
    // SAFETY: non-null, aligned and representable. Valid storage is the caller's contract.
    Ok(unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// Checks an output pointer before any work is done.
pub fn check_out<T>(out: *mut T, what: &str) -> Result<(), Fail> {
    if out.is_null() {
        Err(null(what))
    } else if !out.is_aligned() {
        Err(Fail::invalid(format!("{what} is not aligned for its type")))
    } else {
        Ok(())
    }
}

/// Writes `value` to an output pointer, refusing (never silently skipping) a null or
/// misaligned one. Entry points also call [`check_out`] before any work.
///
/// # Safety
/// `out`, if non-null and aligned, must be valid for writing one `T`.
pub unsafe fn put<T>(out: *mut T, value: T, what: &str) -> Result<(), Fail> {
    check_out(out, what)?;
    // SAFETY: non-null and aligned (checked), and writable by the caller's contract.
    unsafe { out.write(value) };
    Ok(())
}
