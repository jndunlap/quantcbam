//! The functions through the native boundary, as Python's ctypes sees them, and the
//! boundary's own guarantees: refused pointers, contained panics, per-thread errors.

use std::ffi::CStr;
use std::ptr;

use euets_c::cbam::*;
use euets_c::ffi::*;
use euets_c::obligation::{
    ets_holding_split, ets_lot, ets_split_lots, ETS_LOT_CHEAPEST_SURRENDERED, ETS_LOT_FIFO,
};

fn auction(date: i32, price_micros: i64) -> ets_auction {
    ets_auction {
        date,
        status: ETS_AUCTION_INFER,
        price_micros,
        volume_t: 1000,
        platform: *b"EU\0\0\0\0\0\0",
    }
}

fn cancelled(date: i32) -> ets_auction {
    ets_auction {
        status: ETS_AUCTION_CANCELLED,
        ..auction(date, 0)
    }
}

fn last_error() -> String {
    // SAFETY: a static or thread-local NUL-terminated string.
    unsafe { CStr::from_ptr(euets_c::ets_last_error()) }
        .to_string_lossy()
        .into_owned()
}

fn last_error_json() -> String {
    // SAFETY: as above.
    unsafe { CStr::from_ptr(euets_c::ets_last_error_json()) }
        .to_string_lossy()
        .into_owned()
}

fn text(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|&b| b == 0).unwrap();
    std::str::from_utf8(&bytes[..end]).unwrap()
}

/// The price in force, or the status and error message.
fn price(
    rows: &[ets_auction],
    as_of: i32,
    holidays: &[i32],
    quiet: Option<&[i32]>,
) -> Result<ets_certificate_price, (ets_status, String)> {
    let mut out = ets_certificate_price::default();
    let (q, n) = quiet.map_or((ptr::null(), 0), |q| (q.as_ptr(), q.len()));
    // SAFETY: valid arrays with their lengths and an output struct.
    let status = unsafe {
        ets_price_in_force(
            rows.as_ptr(),
            rows.len(),
            as_of,
            holidays.as_ptr(),
            holidays.len(),
            q,
            n,
            &mut out,
        )
    };
    if status == ETS_OK {
        Ok(out)
    } else {
        Err((status, last_error()))
    }
}

fn last_week(as_of: i32, holidays: &[i32]) -> Result<i32, ets_status> {
    let mut out = -1;
    // SAFETY: a valid array with its length and an output integer.
    let status =
        unsafe { ets_last_week_of_quarter(as_of, holidays.as_ptr(), holidays.len(), &mut out) };
    if status == ETS_OK {
        Ok(out)
    } else {
        Err(status)
    }
}

#[test]
fn last_weeks_auction_average_is_in_force() {
    let rows = [
        auction(20270106, 80_000_000),
        auction(20270107, 80_000_000),
        auction(20270111, 83_000_000),
        auction(20270112, 83_000_000),
    ];
    let out = price(&rows, 20270112, &[], None).unwrap();
    assert_eq!(out.value_micros, 80_000_000);
    assert_eq!(out.status, ETS_PRICE_COMPUTED);
    assert_eq!(text(&out.week), "2027-W01");
    assert_eq!(out.week_start, 20270104);
    assert_eq!(text(&out.source_week), "2027-W01", "computed: its own week");
    assert_eq!(out.source_week_start, 20270104);
    assert_eq!(out.reserved, 0);
}

#[test]
fn a_monday_holiday_keeps_the_old_price_a_day_longer() {
    let rows = [auction(20270112, 80_000_000), auction(20270119, 83_000_000)];
    let on = |holidays: &[i32]| {
        let out = price(&rows, 20270126, holidays, None).unwrap();
        (out.value_micros, text(&out.week).to_string())
    };
    assert_eq!(on(&[]), (83_000_000, "2027-W03".into()));
    assert_eq!(
        on(&[20270125]),
        (80_000_000, "2027-W02".into()),
        "published on the 26th, sold from the 27th"
    );
}

#[test]
fn a_week_missing_from_the_data_is_refused_not_carried() {
    let rows = [auction(20270302, 70_000_000)];
    let (status, message) = price(&rows, 20270323, &[], None).unwrap_err();
    assert_eq!(status, ETS_E_MISSING_AUCTION);
    assert!(message.contains("2027-W11"), "{message}");
    let rows = [auction(20270302, 70_000_000), auction(20270316, 90_000_000)];
    let (status, message) = price(&rows, 20270317, &[], None).unwrap_err();
    assert_eq!(status, ETS_E_MISSING_AUCTION, "a gap in the middle too");
    assert!(message.contains("2027-W10"), "{message}");
}

#[test]
fn a_cancelled_week_carries_and_names_its_source() {
    let rows = [
        auction(20270302, 70_000_000),
        cancelled(20270309),
        auction(20270316, 90_000_000),
    ];
    let out = price(&rows, 20270317, &[], None).unwrap();
    assert_eq!(out.status, ETS_PRICE_CARRIED);
    assert_eq!(out.value_micros, 70_000_000);
    assert_eq!(text(&out.week), "2027-W10");
    assert_eq!(text(&out.source_week), "2027-W09");
    assert_eq!(out.source_week_start, 20270301);
}

#[test]
fn weeks_without_auctions_are_the_callers_to_name() {
    let rows = [auction(20271221, 70_000_000), auction(20280111, 72_000_000)];
    let (status, message) = price(&rows, 20280112, &[], None).unwrap_err();
    assert_eq!(
        status, ETS_E_MISSING_AUCTION,
        "W01 2028 is not a default pause"
    );
    assert!(message.contains("2028-W01"), "{message}");
    let quiet = [20271227, 20280103];
    let out = price(&rows, 20280112, &[], Some(&quiet)).unwrap();
    assert_eq!(out.status, ETS_PRICE_CARRIED);
    assert_eq!(text(&out.source_week), "2027-W51");
    let (status, _) = price(&rows, 20280112, &[], Some(&[])).unwrap_err();
    assert_eq!(
        status, ETS_E_MISSING_AUCTION,
        "an empty list replaces the default"
    );
}

#[test]
fn a_bad_row_is_named() {
    let (status, message) = price(&[auction(20270106, -1)], 20270112, &[], None).unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(
        message.contains("auctions row 0, price_micros"),
        "{message}"
    );
    let (status, _) = price(
        &[auction(20270106, 80_000_000)],
        20270112,
        &[20270230],
        None,
    )
    .unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    let json = last_error_json();
    assert!(json.contains("\"table\":\"holidays\""), "{json}");
}

#[test]
fn rows_that_cannot_bear_on_the_price_are_ignored() {
    let week = [auction(20270106, 80_000_000), auction(20270107, 80_000_000)];
    // An auction on as_of, or earlier in its week, that has not cleared yet; a duplicate
    // and a malformed-looking later row: none is part of the price on sale on 13 January.
    let rows = [
        week[0],
        week[1],
        auction(20270111, 0),
        auction(20270113, 0),
        auction(20270120, 90_000_000),
        auction(20270120, 90_000_000),
    ];
    let out = price(&rows, 20270113, &[], None).unwrap();
    assert_eq!(out.value_micros, 80_000_000);
}

#[test]
fn a_row_refusal_names_the_callers_row_and_its_date() {
    // Row 3 in the caller's array, with row 2 (after as_of) dropped before the engine.
    let rows = [
        auction(20270106, 80_000_000),
        auction(20270111, 83_000_000),
        auction(20270125, 90_000_000),
        auction(20270113, 0),
        auction(20270120, 0),
    ];
    let (status, message) = price(&rows, 20270121, &[], None).unwrap_err();
    assert_eq!(status, ETS_E_MISSING_AUCTION);
    assert!(
        message.starts_with("auctions row 3 (2027-01-13) has no clearing price"),
        "{message}"
    );
    let json = last_error_json();
    assert!(json.contains("\"row\":3"), "{json}");
    assert!(
        json.contains("\"column\":\"price_micros\""),
        "C names the column: {json}"
    );
    assert_eq!(json.matches("\"row\"").count(), 1, "{json}");

    let dup = [auction(20270106, 80_000_000), auction(20270106, 81_000_000)];
    let (status, message) = price(&dup, 20270112, &[], None).unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(
        message.contains("auctions row 1 has the same date (2027-01-06)"),
        "{message}"
    );
}

#[test]
fn half_the_certificates_after_the_crossing_quarter() {
    let imports = [
        ets_import {
            date: 20270201,
            reserved: 0,
            mass_kg: 60_000,
            certificates: 101,
        },
        ets_import {
            date: 20270501,
            reserved: 0,
            mass_kg: 10_000,
            certificates: 20,
        },
    ];
    let mut n = -1i64;
    // SAFETY: a valid array and an output integer.
    assert_eq!(
        unsafe { ets_required_holding(imports.as_ptr(), 2, 20270315, &mut n) },
        ETS_OK
    );
    assert_eq!(n, 0, "grace in the crossing quarter");
    // SAFETY: as above.
    assert_eq!(
        unsafe { ets_required_holding(imports.as_ptr(), 2, 20270502, &mut n) },
        ETS_OK
    );
    assert_eq!(n, 61, "half of 121, rounded up");
}

#[test]
fn the_last_week_of_each_quarter() {
    assert_eq!(last_week(20270325, &[]), Ok(1));
    assert_eq!(last_week(20270324, &[]), Ok(0));
    assert_eq!(last_week(20271224, &[]), Ok(0));
    assert_eq!(
        last_week(20271224, &[20271231]),
        Ok(1),
        "31 December closed"
    );
    assert_eq!(last_week(20270230, &[]), Err(ETS_E_INVALID_INPUT));
    assert_eq!(last_week(20271224, &[20271232]), Err(ETS_E_INVALID_INPUT));
    // SAFETY: a null output is refused, not written.
    let status = unsafe { ets_last_week_of_quarter(20270325, ptr::null(), 0, ptr::null_mut()) };
    assert_eq!(status, ETS_E_NULL_ARGUMENT);
}

#[test]
fn a_null_array_with_a_count_is_refused() {
    let mut out = ets_certificate_price::default();
    // SAFETY: NULL with a nonzero count must be refused before any read.
    let status = unsafe {
        ets_price_in_force(
            ptr::null(),
            3,
            20270112,
            ptr::null(),
            0,
            ptr::null(),
            0,
            &mut out,
        )
    };
    assert_eq!(status, ETS_E_NULL_ARGUMENT);
    // SAFETY: as above, for the weeks without auctions.
    let rows = [auction(20270106, 80_000_000)];
    let status = unsafe {
        ets_price_in_force(
            rows.as_ptr(),
            1,
            20270112,
            ptr::null(),
            0,
            ptr::null(),
            2,
            &mut out,
        )
    };
    assert_eq!(status, ETS_E_NULL_ARGUMENT);
    let mut n = 0i64;
    // SAFETY: as above.
    let status = unsafe { ets_required_holding(ptr::null(), 1, 20270112, &mut n) };
    assert_eq!(status, ETS_E_NULL_ARGUMENT);
    let mut last = 0;
    // SAFETY: as above.
    let status = unsafe { ets_last_week_of_quarter(20270325, ptr::null(), 1, &mut last) };
    assert_eq!(status, ETS_E_NULL_ARGUMENT);
}

#[test]
fn a_misaligned_array_is_refused() {
    let words = [0i64; 8];
    // One byte past an aligned address: never aligned for an i32 or ets_import.
    let odd = words.as_ptr().cast::<u8>().wrapping_add(1);
    let mut n = 0i64;
    // SAFETY: the pointer is refused for its alignment before any read.
    let status = unsafe { ets_required_holding(odd.cast(), 1, 20270112, &mut n) };
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(last_error().contains("not aligned"), "{}", last_error());
    let mut last = 0;
    // SAFETY: as above.
    let status = unsafe { ets_last_week_of_quarter(20270325, odd.cast(), 1, &mut last) };
    assert_eq!(status, ETS_E_INVALID_INPUT);

    // A misaligned output is refused too, never written past or skipped with ETS_OK.
    let mut words = [0i64; 8];
    let odd_out = words.as_mut_ptr().cast::<u8>().wrapping_add(1);
    // SAFETY: the output pointer is refused for its alignment before any write.
    let status = unsafe { ets_last_week_of_quarter(20270325, ptr::null(), 0, odd_out.cast()) };
    assert_eq!(status, ETS_E_INVALID_INPUT);
    // SAFETY: as above.
    let status = unsafe { ets_required_holding(ptr::null(), 0, 20270325, odd_out.cast()) };
    assert_eq!(status, ETS_E_INVALID_INPUT);
    let rows = [auction(20270106, 80_000_000), auction(20270111, 83_000_000)];
    // SAFETY: as above.
    let status = unsafe {
        ets_price_in_force(
            rows.as_ptr(),
            2,
            20270112,
            ptr::null(),
            0,
            ptr::null(),
            0,
            odd_out.cast(),
        )
    };
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert_eq!(words, [0; 8], "nothing written");
}

#[test]
fn calls_during_thread_exit_answer_and_never_abort() {
    // A thread-local destructor runs while the thread's storage is torn down, in an order
    // the library does not control. Every entry point must still answer with a status.
    struct AtExit;
    impl Drop for AtExit {
        fn drop(&mut self) {
            let rows = [auction(20270106, 80_000_000), auction(20270111, 83_000_000)];
            assert_eq!(
                price(&rows, 20270112, &[], None).unwrap().value_micros,
                80_000_000
            );
            assert!(matches!(price(&[], 20270112, &[], None), Err((s, _)) if s != ETS_OK));
            assert_eq!(last_week(20270325, &[]), Ok(1));
            let _ = last_error_json();
        }
    }
    thread_local!(static AT_EXIT: AtExit = const { AtExit });
    // Both orders: the library's storage set up before ours, and after it.
    for library_first in [true, false] {
        std::thread::spawn(move || {
            if library_first {
                let _ = price(&[], 20270112, &[], None);
            }
            AT_EXIT.with(|_| ());
            if !library_first {
                let _ = price(&[], 20270112, &[], None);
            }
        })
        .join()
        .unwrap();
    }
}

#[test]
fn a_panic_becomes_an_internal_error() {
    let status = guard(|| panic!("planted"));
    assert_eq!(status, ETS_E_INTERNAL);
    assert!(last_error().contains("planted"), "{}", last_error());
    assert!(
        last_error_json().contains("\"kind\":\"Internal\""),
        "{}",
        last_error_json()
    );
    assert_eq!(guard(|| Ok(())), ETS_OK, "the next call is unaffected");
}

#[test]
fn the_last_error_is_kept_per_thread_and_survives_success() {
    assert_eq!(last_week(20270230, &[]), Err(ETS_E_INVALID_INPUT));
    let mine = last_error();
    assert!(!mine.is_empty());
    let other = std::thread::spawn(|| {
        let before = last_error();
        assert_eq!(last_week(20270231, &[]), Err(ETS_E_INVALID_INPUT));
        (before, last_error())
    })
    .join()
    .unwrap();
    assert_eq!(other.0, "", "a new thread starts with no error");
    assert!(other.1.contains("20270231"), "{}", other.1);
    assert_eq!(
        last_error(),
        mine,
        "another thread's error does not reach this one"
    );
    assert_eq!(last_week(20270325, &[]), Ok(1));
    assert_eq!(last_error(), mine, "a success leaves the last error alone");
}

fn import(date: i32, mass_kg: i64, certificates: i64) -> ets_import {
    ets_import {
        date,
        reserved: 0,
        mass_kg,
        certificates,
    }
}

fn surrender(
    rows: &[ets_import],
    year: i32,
    declared: i64,
) -> Result<euets_c::obligation::ets_surrender_due, (ets_status, String)> {
    let mut out = euets_c::obligation::ets_surrender_due::default();
    // SAFETY: a valid array with its length and an output struct.
    let status = unsafe {
        euets_c::obligation::ets_surrender_due(rows.as_ptr(), rows.len(), year, declared, &mut out)
    };
    if status == ETS_OK {
        Ok(out)
    } else {
        Err((status, last_error()))
    }
}

fn cap(
    rows: &[ets_import],
    year: i32,
    bought: i64,
    repurchased: i64,
    as_of: i32,
) -> Result<i64, (ets_status, String)> {
    let mut out = 0i64;
    // SAFETY: a valid array with its length and an output.
    let status = unsafe {
        euets_c::obligation::ets_repurchase_cap(
            rows.as_ptr(),
            rows.len(),
            year,
            bought,
            repurchased,
            as_of,
            &mut out,
        )
    };
    if status == ETS_OK {
        Ok(out)
    } else {
        Err((status, last_error()))
    }
}

#[test]
fn the_surrender_due_for_a_year_and_its_deadline() {
    let rows = [
        import(20270115, 30_000, 4),
        import(20270601, 30_000, 5),
        import(20280110, 70_000, 9),
    ];
    let due = surrender(&rows, 2027, -1).unwrap();
    assert_eq!(
        (
            due.certificates,
            due.deadline,
            due.liable,
            due.declared,
            due.reserved
        ),
        (9, 20280930, 1, 0, 0)
    );
    let due = surrender(&rows, 2027, 12).unwrap();
    assert_eq!((due.certificates, due.declared), (12, 1));
    // Exactly 50,000 kg is not liable: nothing is due, whatever is declared.
    let due = surrender(&[import(20270115, 50_000, 4)], 2027, 7).unwrap();
    assert_eq!((due.certificates, due.liable, due.declared), (0, 0, 0));
    assert_eq!(
        surrender(&rows, 2025, -1).unwrap_err().0,
        ETS_E_INVALID_INPUT
    );
    let (status, message) = surrender(&rows, 2027, -2).unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(message.contains("declared"), "{message}");
}

#[test]
fn the_repurchase_cap_of_a_purchase_year() {
    let liable = [import(20270115, 60_000, 9)];
    assert_eq!(cap(&liable, 2027, 10, 0, 20271015), Ok(5)); // half of 9, rounded up
    assert_eq!(cap(&liable, 2027, 10, 2, 20281015), Ok(3));
    let exempt = [import(20270115, 40_000, 9)];
    assert_eq!(cap(&exempt, 2027, 6, 0, 20271215), Ok(0)); // the year is not over
    assert_eq!(cap(&exempt, 2027, 6, 1, 20280105), Ok(5)); // over and exempt: all of them
    let (status, message) = cap(&liable, 2026, 1, 0, 20271015).unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(message.contains("2027"), "{message}");
    let (status, message) = cap(&[import(20270115, -1, 0)], 2027, 1, 0, 20271015).unwrap_err();
    assert_eq!(status, ETS_E_INVALID_INPUT);
    assert!(message.contains("mass_kg"), "{message}");
}

#[test]
fn null_obligation_arguments_are_refused() {
    let mut due = euets_c::obligation::ets_surrender_due::default();
    let mut n = 0i64;
    // SAFETY: NULL pointers are refused before any read or write.
    unsafe {
        assert_eq!(
            euets_c::obligation::ets_surrender_due(ptr::null(), 2, 2027, -1, &mut due),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            euets_c::obligation::ets_surrender_due(ptr::null(), 0, 2027, -1, ptr::null_mut()),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            euets_c::obligation::ets_repurchase_cap(ptr::null(), 1, 2027, 1, 0, 20271015, &mut n),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            euets_c::obligation::ets_repurchase_cap(
                ptr::null(),
                0,
                2027,
                1,
                0,
                20271015,
                ptr::null_mut()
            ),
            ETS_E_NULL_ARGUMENT
        );
    }
    // An empty list is no imports: not liable.
    assert_eq!(surrender(&[], 2027, -1).unwrap().liable, 0);
}

fn split(
    rows: &[ets_import],
    year: i32,
    quantity: i64,
    bought: i32,
    declared: i64,
) -> Result<ets_holding_split, (ets_status, String)> {
    let mut out = ets_holding_split::default();
    // SAFETY: a valid array with its length and an output struct.
    let status = unsafe {
        ets_holding_split(
            rows.as_ptr(),
            rows.len(),
            year,
            quantity,
            bought,
            declared,
            &mut out,
        )
    };
    if status == ETS_OK {
        Ok(out)
    } else {
        Err((status, last_error()))
    }
}

#[test]
fn a_lot_is_split_by_what_becomes_of_it() {
    let rows = [import(20270201, 60_000, 10)];
    let h = split(&rows, 2027, 18, 20270301, -1).unwrap();
    assert_eq!((h.surrendered, h.refundable, h.at_risk), (10, 5, 3));
    assert_eq!(
        (
            h.surrender_by,
            h.sell_back_by,
            h.at_risk_until,
            h.cancelled_on
        ),
        (20280930, 20281031, 20290930, 20291101)
    );
    assert_eq!(h.reserved, 0);
    let h = split(&rows, 2027, 18, 20270301, 16).unwrap();
    assert_eq!((h.refundable, h.at_risk), (2, 0));
}

#[test]
fn prior_returns_reduce_the_cap_and_invalid_counts_leave_the_output_unchanged() {
    use euets_c::obligation::ets_holding_split_with_repurchases;
    let rows = [import(20270201, 60_000, 10)];
    let mut out = ets_holding_split::default();
    // SAFETY: one readable row and a separate writable result.
    let run = |n, out: &mut ets_holding_split| unsafe {
        ets_holding_split_with_repurchases(
            rows.as_ptr(),
            rows.len(),
            2027,
            18,
            20270301,
            -1,
            n,
            out,
        )
    };
    assert_eq!(run(2, &mut out), ETS_OK);
    assert_eq!((out.surrendered, out.refundable, out.at_risk), (10, 3, 5));
    assert_eq!(run(-1, &mut out), ETS_E_INVALID_INPUT);
    assert_eq!(out.refundable, 3);
    assert!(last_error_json().contains("repurchased"));
}

#[test]
fn holding_split_refusals_name_the_input() {
    let rows = [import(20270201, 60_000, 10)];
    for ((year, n, day, declared), words) in [
        ((2026, 1, 20260301, -1), "2026 class"),
        ((2027, 1, 20281001, -1), "bought must be from"),
        ((2027, -1, 20270301, -1), "quantity"),
        ((2027, 1, 20270301, -2), "declared"),
        ((2027, 1, 20270230, -1), "bought"),
    ] {
        let (status, message) = split(&rows, year, n, day, declared).unwrap_err();
        assert_eq!(status, ETS_E_INVALID_INPUT, "{message}");
        assert!(message.contains(words), "{words}: {message}");
    }
    let mut out = ets_holding_split::default();
    // SAFETY: NULL pointers are refused before any read or write.
    unsafe {
        assert_eq!(
            ets_holding_split(ptr::null(), 1, 2027, 1, 20270301, -1, &mut out),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_holding_split(ptr::null(), 0, 2027, 1, 20270301, -1, ptr::null_mut()),
            ETS_E_NULL_ARGUMENT
        );
    }
}

fn lot(bought: i32, quantity: i64, price_micros: i64) -> ets_lot {
    ets_lot {
        bought,
        reserved: 0,
        quantity,
        price_micros,
    }
}

/// Each lot's (surrendered, refundable, at risk, cancelled on).
type Parts = (i64, i64, i64, i32);

fn split_lots(
    rows: &[ets_import],
    lots: &[ets_lot],
    declared: i64,
    choice: i32,
) -> Result<Vec<Parts>, (ets_status, String)> {
    let mut out = vec![ets_holding_split::default(); lots.len()];
    // SAFETY: valid arrays with their lengths, and room for one result per lot.
    let status = unsafe {
        ets_split_lots(
            rows.as_ptr(),
            rows.len(),
            2027,
            lots.as_ptr(),
            lots.len(),
            declared,
            choice,
            out.as_mut_ptr(),
        )
    };
    if status != ETS_OK {
        return Err((status, last_error()));
    }
    Ok(out
        .iter()
        .map(|h| (h.surrendered, h.refundable, h.at_risk, h.cancelled_on))
        .collect())
}

#[test]
fn lots_share_one_obligation_and_one_cap_per_purchase_year() {
    // account.md section 11: 10 due, a 2027 cap of 5 and a 2028 cap of 0.
    let rows = [import(20270201, 60_000, 10)];
    let lots = [
        lot(20270301, 12, 80_000_000),
        lot(20270601, 6, 70_000_000),
        lot(20280201, 4, 90_000_000),
    ];
    assert_eq!(
        split_lots(&rows, &lots, -1, ETS_LOT_FIFO).unwrap(),
        [
            (10, 2, 0, 20291101),
            (0, 3, 3, 20291101),
            (0, 0, 4, 20301101)
        ]
    );
    assert_eq!(
        split_lots(&rows, &lots, -1, ETS_LOT_CHEAPEST_SURRENDERED).unwrap(),
        [
            (4, 5, 3, 20291101),
            (6, 0, 0, 20291101),
            (0, 0, 4, 20301101)
        ]
    );
    // One lot is holding_split's answer.
    let one = split(&rows, 2027, 18, 20270301, -1).unwrap();
    assert_eq!(
        split_lots(&rows, &[lot(20270301, 18, -1)], -1, ETS_LOT_FIFO).unwrap(),
        [(
            one.surrendered,
            one.refundable,
            one.at_risk,
            one.cancelled_on
        )]
    );
    assert_eq!(split_lots(&rows, &[], -1, ETS_LOT_FIFO).unwrap(), []);
}

#[test]
fn split_lots_refusals_name_the_input() {
    let rows = [import(20270201, 60_000, 10)];
    for (lots, choice, words, column) in [
        (vec![lot(20270301, 1, -1)], 0, "choice must be", ""),
        (vec![lot(20270301, 1, -1)], 3, "none is assumed", ""),
        (
            vec![lot(20270301, 1, -1)],
            ETS_LOT_CHEAPEST_SURRENDERED,
            "price is needed",
            "price",
        ),
        (
            vec![lot(20270301, 1, 1), lot(20281001, 1, 1)],
            ETS_LOT_FIFO,
            "bought must be from",
            "bought",
        ),
        (vec![lot(20270230, 1, 1)], ETS_LOT_FIFO, "bought", "bought"),
        (
            vec![lot(20270301, -1, 1)],
            ETS_LOT_FIFO,
            "quantity",
            "quantity",
        ),
        (
            vec![lot(20270301, 1, -2)],
            ETS_LOT_FIFO,
            "price_micros",
            "price_micros",
        ),
    ] {
        let (status, message) = split_lots(&rows, &lots, -1, choice).unwrap_err();
        assert_eq!(status, ETS_E_INVALID_INPUT, "{message}");
        assert!(message.contains(words), "{words}: {message}");
        if !column.is_empty() {
            assert!(
                last_error_json().contains(&format!("\"column\":\"{column}\"")),
                "{}",
                last_error_json()
            );
        }
    }
    let lots = [lot(20270301, 1, -1)];
    let mut out = ets_holding_split::default();
    let words = [0i64; 8];
    let odd = words.as_ptr().cast::<u8>().wrapping_add(1);
    // SAFETY: NULL and misaligned pointers are refused before any read or write.
    unsafe {
        assert_eq!(
            ets_split_lots(
                rows.as_ptr(),
                1,
                2027,
                ptr::null(),
                1,
                -1,
                ETS_LOT_FIFO,
                &mut out
            ),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_split_lots(
                rows.as_ptr(),
                1,
                2027,
                lots.as_ptr(),
                1,
                -1,
                ETS_LOT_FIFO,
                ptr::null_mut()
            ),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_split_lots(
                rows.as_ptr(),
                1,
                2027,
                odd.cast(),
                1,
                -1,
                ETS_LOT_FIFO,
                &mut out
            ),
            ETS_E_INVALID_INPUT
        );
        let mut words = [0i64; 8];
        let odd_out = words.as_mut_ptr().cast::<u8>().wrapping_add(1);
        assert_eq!(
            ets_split_lots(
                rows.as_ptr(),
                1,
                2027,
                lots.as_ptr(),
                1,
                -1,
                ETS_LOT_FIFO,
                odd_out.cast()
            ),
            ETS_E_INVALID_INPUT
        );
        // No lots: nothing is read or written, and NULL is accepted.
        assert_eq!(
            ets_split_lots(
                rows.as_ptr(),
                1,
                2027,
                ptr::null(),
                0,
                -1,
                ETS_LOT_FIFO,
                ptr::null_mut()
            ),
            ETS_OK
        );
    }
}

#[test]
fn batch_is_atomic_and_validates_each_slice() {
    use euets_c::batch::*;
    let obs = ets_observation {
        row: ets_import {
            date: 20270101,
            mass_kg: 60_000,
            certificates: 101,
            reserved: 0,
        },
        known_on: 20270415,
        forecast: 0,
    };
    let holding = ets_query {
        kind: 2,
        as_of: 20270415,
        ..Default::default()
    };
    let queries = [
        ets_query {
            as_of: 20270414,
            ..holding
        },
        holding,
    ];
    let mut results = [ets_answer::default(); 2];
    let run = |queries: *const ets_query,
               n: usize,
               rows: *const ets_observation,
               out: *mut ets_answer| {
        // SAFETY: all non-null, aligned inputs refer to the arrays above for the call,
        // except the oversized count, which must fail the layout check before any read.
        unsafe {
            ets_batch(
                queries,
                n,
                rows,
                1,
                ptr::null(),
                0,
                ptr::null(),
                0,
                ptr::null(),
                0,
                out,
            )
        }
    };
    assert_eq!(run(queries.as_ptr(), 2, &obs, results.as_mut_ptr()), ETS_OK);
    assert_eq!([results[0].quantity, results[1].quantity], [0, 51]);
    assert_eq!(results[1].prior_kg, 60_000);
    assert_eq!(run(ptr::null(), 0, ptr::null(), ptr::null_mut()), ETS_OK);
    assert_eq!(
        run(ptr::null(), 2, &obs, results.as_mut_ptr()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(queries.as_ptr(), 2, ptr::null(), results.as_mut_ptr()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(queries.as_ptr(), 2, &obs, ptr::null_mut()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(queries.as_ptr(), usize::MAX, &obs, results.as_mut_ptr()),
        ETS_E_INVALID_INPUT
    );
    assert_eq!(
        run(
            queries.as_ptr(),
            2,
            &obs,
            results.as_mut_ptr().cast::<u8>().wrapping_add(1).cast()
        ),
        ETS_E_INVALID_INPUT
    );
    let bad = [
        holding,
        ets_query {
            as_of: 20270230,
            ..holding
        },
    ];
    assert_eq!(
        run(bad.as_ptr(), 2, &obs, results.as_mut_ptr()),
        ETS_E_INVALID_INPUT
    );
    assert!(last_error_json().contains("\"batch_index\":1"));
    assert_eq!(results[0].quantity, 0);
    let invalid = ets_observation { forecast: 1, ..obs };
    assert_eq!(
        run(queries.as_ptr(), 2, &invalid, results.as_mut_ptr()),
        ETS_E_INVALID_INPUT
    );
}

#[test]
fn dated_columns_preserve_query_order_and_leave_output_untouched_on_error() {
    use euets_c::{batch::ets_answer, columns::ets_holding_columns};
    // 1 Jan 2027 = 20,819 days since epoch. A late Q1 report arrives on 2 April.
    let dates = [20819, 20953, 20953];
    let known = [20910, 20953, 20911];
    let mass = [60_000, 4_000, 4_000];
    let certificates = [101, 20, 30];
    let days = [20953, 20909, 20910, 20911, 21243, 20911];
    let mut out = [ets_answer::default(); 6];
    let run = |ptr: *const i32,
               known: *const i32,
               count,
               queries: *const i32,
               n,
               out: *mut ets_answer| {
        // SAFETY: the arrays above live throughout each call. Invalid pointers and
        // oversized lengths in the refusal tests must fail before a read or write.
        unsafe {
            ets_holding_columns(
                ptr,
                known,
                mass.as_ptr(),
                certificates.as_ptr(),
                2,
                dates[2..].as_ptr(),
                if known.is_null() {
                    ptr::null()
                } else {
                    known.wrapping_add(2)
                },
                mass[2..].as_ptr(),
                certificates[2..].as_ptr(),
                count - 2usize,
                queries,
                n,
                out,
            )
        }
    };
    assert_eq!(
        run(
            dates.as_ptr(),
            known.as_ptr(),
            3,
            days.as_ptr(),
            6,
            out.as_mut_ptr()
        ),
        ETS_OK
    );
    assert_eq!(out.map(|v| v.quantity), [61, 0, 51, 66, 0, 66]);
    assert_eq!(
        run(
            ptr::null(),
            known.as_ptr(),
            3,
            days.as_ptr(),
            6,
            out.as_mut_ptr()
        ),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(
            dates.as_ptr(),
            ptr::null(),
            3,
            days.as_ptr(),
            6,
            out.as_mut_ptr()
        ),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(
            dates.as_ptr(),
            known.as_ptr(),
            3,
            days.as_ptr(),
            6,
            ptr::null_mut()
        ),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(
            dates.as_ptr().cast::<u8>().wrapping_add(1).cast(),
            known.as_ptr(),
            3,
            days.as_ptr(),
            6,
            out.as_mut_ptr()
        ),
        ETS_E_INVALID_INPUT
    );
    assert_eq!(
        run(
            dates.as_ptr(),
            known.as_ptr(),
            3,
            days.as_ptr(),
            usize::MAX,
            out.as_mut_ptr()
        ),
        ETS_E_INVALID_INPUT
    );
    assert_eq!(
        run(
            dates.as_ptr(),
            known.as_ptr(),
            3,
            [20909, i32::MAX].as_ptr(),
            2,
            out.as_mut_ptr()
        ),
        ETS_E_INVALID_INPUT
    );
    assert!(last_error_json().contains("\"batch_index\":1"));
    assert_eq!(out[0].quantity, 61);
}

#[test]
fn prepared_books_are_independent_and_release_once() {
    use euets_c::batch::{ets_answer, ets_query};
    use euets_c::columns::prepared::*;
    let mut book = ptr::null_mut();
    let mut updated = ptr::null_mut();
    let days = [20819, 20909];
    let mut out = [-1i64; 2];
    let prepare = |parent, addr, slot| {
        // SAFETY: all non-null inputs refer to local arrays or a live book.
        unsafe {
            ets_prepare(
                parent,
                addr,
                ptr::null(),
                [50001].as_ptr(),
                [3].as_ptr(),
                1,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                ptr::null(),
                0,
                ptr::null(),
                0,
                ptr::null(),
                0,
                slot,
            )
        }
    };
    assert_eq!(
        prepare(ptr::null(), ptr::null(), &mut book),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        prepare(ptr::null(), days.as_ptr(), ptr::null_mut()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(prepare(ptr::null(), days.as_ptr(), &mut book), ETS_OK);
    assert_eq!(prepare(book, days.as_ptr(), &mut updated), ETS_OK);
    // SAFETY: these two handles stay live through the queries. Deliberately null
    // or unaligned pointers must fail validation before a read. Each book is freed once.
    unsafe {
        assert_eq!(
            ets_prepared_holding(ptr::null(), days.as_ptr(), 2, out.as_mut_ptr()),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_prepared_holding(
                book,
                days.as_ptr().cast::<u8>().wrapping_add(1).cast(),
                2,
                out.as_mut_ptr()
            ),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            ets_prepared_holding(book, [20909, i32::MAX].as_ptr(), 2, out.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(out, [-1, -1]);
        assert_eq!(
            ets_prepared_holding(book, days.as_ptr(), 2, out.as_mut_ptr()),
            ETS_OK
        );
        assert_eq!(out, [0, 2]);
        assert_eq!(ets_prepared_free(book), ETS_OK);
        assert_eq!(ets_prepared_free(book), ETS_E_INVALID_INPUT);
        assert_eq!(
            ets_prepared_free(out.as_mut_ptr().cast()),
            ETS_E_INVALID_INPUT
        );
        let mut replacement = ptr::null_mut();
        assert_eq!(
            prepare(ptr::null(), days.as_ptr(), &mut replacement),
            ETS_OK
        );
        assert_ne!(book, replacement);
        assert_eq!(ets_prepared_free(book), ETS_E_INVALID_INPUT);
        assert_eq!(
            ets_prepared_holding(book, days.as_ptr(), 2, out.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(ets_prepared_free(replacement), ETS_OK);
        assert_eq!(
            ets_prepared_holding(updated, days.as_ptr(), 2, out.as_mut_ptr()),
            ETS_OK
        );
        assert_eq!(out, [0, 3]);
        let q = ets_query {
            kind: 4,
            year: 2027,
            declared: -1,
            ..ets_query::default()
        };
        let mut answer = ets_answer::default();
        assert_eq!(
            ets_prepared_query(updated, ptr::null(), 1, &mut answer),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(ets_prepared_query(updated, &q, 1, &mut answer), ETS_OK);
        assert_eq!(answer.due.certificates, 6);
        let mut dates = ets_sale_dates::default();
        let price = ets_query {
            kind: 1,
            as_of: 20270202,
            ..q
        };
        assert_eq!(
            ets_price_windows(updated, &q, 1, ptr::null(), 0, &mut dates),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            ets_price_windows(updated, &price, 1, &20270201, 1, &mut dates),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            ets_price_windows(updated, &price, 1, ptr::null(), 0, &mut dates),
            ETS_OK
        );
        assert_eq!(dates.published_on, 20270201);
        assert_eq!(ets_prepared_free(updated), ETS_OK);
        assert_eq!(ets_prepared_free(ptr::null_mut()), ETS_OK);
    }
}

#[test]
fn finite_holding_reports_are_prefixes_and_refusals_are_atomic() {
    use euets_c::columns::ets_holding_updates;
    let dates = [20819, 20908, 20953];
    let mass = [50_000, 1, 200];
    let known = [20819, 20910, 20953];
    let forecast = [20953];
    let issued = [20911];
    let days = [20953, 20909, 20910, 20911, 21243, 20911];
    let ends = [1, 2, 2, 3];
    let plans = [0, 0, 1, 1];
    let mut result = [-1; 24];
    let run = |ends: *const usize, certificates: &[i64; 3], out: &mut [i64; 24]| {
        // SAFETY: all arrays have the indicated lengths. ends is null for
        // the missing-pointer test or points to four live boundary values.
        unsafe {
            ets_holding_updates(
                dates.as_ptr(),
                known.as_ptr(),
                mass.as_ptr(),
                certificates.as_ptr(),
                3,
                forecast.as_ptr(),
                issued.as_ptr(),
                [100].as_ptr(),
                [30].as_ptr(),
                1,
                ends,
                plans.as_ptr(),
                4,
                days.as_ptr(),
                6,
                out.as_mut_ptr(),
            )
        }
    };
    let certificates = [101, 0, 20];
    assert_eq!(run(ends.as_ptr(), &certificates, &mut result), ETS_OK);
    assert_eq!(&result[0..6], &[0; 6]);
    assert_eq!(&result[6..12], &[51, 0, 51, 51, 0, 51]);
    assert_eq!(&result[12..18], &[51, 0, 51, 66, 0, 66]);
    assert_eq!(&result[18..], &[61, 0, 51, 66, 0, 66]);
    let saved = result;
    assert_eq!(
        run(ends.as_ptr(), &[101, 0, -1], &mut result),
        ETS_E_INVALID_INPUT
    );
    assert!(last_error_json().contains("\"column\":\"certificates\""));
    assert!(last_error_json().contains("\"update_index\":3"));
    assert!(last_error_json().contains("\"row\":0"));
    for bad in [[1, 3, 2, 3], [0, 1, 2, 2], [1, 1, 1, 4]] {
        assert_eq!(
            run(bad.as_ptr(), &certificates, &mut result),
            ETS_E_INVALID_INPUT
        );
    }
    assert_eq!(
        run(ptr::null(), &certificates, &mut result),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(result, saved);
    // SAFETY: product overflow must be rejected before reading any arrays.
    unsafe {
        assert_eq!(
            ets_holding_updates(
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                0,
                ptr::null(),
                ptr::null(),
                usize::MAX,
                ptr::null(),
                2,
                ptr::null_mut()
            ),
            ETS_E_INVALID_INPUT
        );
    }
}

#[test]
fn strict_windows_are_atomic_and_calendar_specific() {
    use euets_c::{batch::ets_query, columns::prepared::*};
    let price = |as_of| ets_query {
        kind: 1,
        as_of,
        ..Default::default()
    };
    let mut requests = [price(20270203), price(20270112)];
    let mut out = [ets_sale_dates::default(); 2];
    let holiday = 20270201;
    let mut words = [0i64; 8];
    let odd = words.as_mut_ptr().cast::<u8>().wrapping_add(1);
    // SAFETY: arrays cover their lengths. Null and misaligned pointers
    // below must be refused before reading or writing through them.
    unsafe {
        let run = |q, n, h, k, o| ets_price_windows(ptr::null(), q, n, h, k, o);
        let null = ptr::null();
        assert_eq!(
            run(requests.as_ptr(), 2, &holiday, 1, out.as_mut_ptr()),
            ETS_OK
        );
        assert_eq!(
            (
                out[0].published_on,
                out[0].on_sale_from,
                out[0].on_sale_until
            ),
            (20270202, 20270203, 20270208)
        );
        assert_eq!(
            (
                out[1].published_on,
                out[1].on_sale_from,
                out[1].on_sale_until
            ),
            (20270111, 0, 0)
        );
        requests[1] = price(20270230);
        assert_eq!(
            run(requests.as_ptr(), 2, null, 0, out.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert!(last_error_json().contains("\"batch_index\":1"));
        assert_eq!(out[0].published_on, 20270202);
        assert_eq!(run(ptr::null(), 0, null, 0, ptr::null_mut()), ETS_OK);
        assert_eq!(
            run(ptr::null(), 1, null, 0, out.as_mut_ptr()),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            run(requests.as_ptr(), 1, null, 1, out.as_mut_ptr()),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            run(requests.as_ptr(), 1, null, 0, ptr::null_mut()),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            run(odd.cast(), 1, null, 0, out.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            run(requests.as_ptr(), 1, null, 0, odd.cast()),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            run(requests.as_ptr(), usize::MAX, null, 0, out.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            run(&price(20270202), 1, &20270202, 1, out.as_mut_ptr()),
            ETS_E_MISSING_FIXING
        );
    }
}

#[test]
fn observed_fixing_keeps_both_amounts_and_checks_the_boundary() {
    use euets_c::fixing::*;
    use std::mem::offset_of;
    assert_eq!(offset_of!(ets_published, price_micros), 24);
    assert_eq!(offset_of!(ets_fixing_request, partial), 24);
    assert_eq!(offset_of!(ets_fixing_result, carried_from), 48);
    let req = ets_fixing_request {
        period: *b"2026Q1\0\0\0\0\0\0\0\0\0\0",
        as_of: 20260407,
        ..Default::default()
    };
    let release = ets_published {
        period: req.period,
        published_on: 20260407,
        price_micros: 88_050_000,
        reserved: 0,
    };
    let sale = auction(20260106, 88_000_000);
    let mut out = ets_fixing_result::default();
    // SAFETY: all rows are live and disjoint. Invalid addresses and
    // unrepresentable lengths below must fail before dereference.
    unsafe {
        assert_eq!(ets_fixing(&sale, 1, &release, 1, &req, &mut out), ETS_OK);
        assert_eq!(
            (out.computed_cents, out.published_cents, out.status),
            (8800, 8805, ETS_PRICE_PUBLISHED)
        );
        assert_eq!(
            ets_fixing(ptr::null(), 0, &release, 1, &req, &mut out),
            ETS_OK
        );
        assert_eq!(out.computed_cents, -1);
        let saved = out;
        let odd = ptr::from_ref(&req).cast::<u8>().wrapping_add(1);
        assert_eq!(
            ets_fixing(&sale, 1, ptr::null(), 0, odd.cast(), &mut out),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            ets_fixing(&sale, 1, &release, usize::MAX, &req, &mut out),
            ETS_E_INVALID_INPUT
        );
        assert_eq!(
            ets_fixing(&sale, 1, ptr::null(), 1, &req, &mut out),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_fixing(&sale, 1, &release, 1, ptr::null(), &mut out),
            ETS_E_NULL_ARGUMENT
        );
        assert_eq!(
            ets_fixing(&sale, 1, &release, 1, &req, ptr::null_mut()),
            ETS_E_NULL_ARGUMENT
        );
        let mut bad = req.period;
        bad[9] = b'X';
        for invalid in [
            ets_fixing_request { index: -1, ..req },
            ets_fixing_request {
                index: ETS_INDEX_AUCTION,
                ..req
            },
            ets_fixing_request { partial: 2, ..req },
            ets_fixing_request { reserved: 1, ..req },
            ets_fixing_request { period: bad, ..req },
            ets_fixing_request {
                period: [b'1'; 16],
                ..req
            },
            ets_fixing_request {
                period: [255; 16],
                ..req
            },
        ] {
            assert_eq!(
                ets_fixing(&sale, 1, &release, 1, &invalid, &mut out),
                ETS_E_INVALID_INPUT
            );
        }
        for invalid in [
            ets_published {
                price_micros: 1,
                ..release
            },
            ets_published {
                reserved: 1,
                ..release
            },
            ets_published {
                published_on: 0,
                ..release
            },
            ets_published {
                period: bad,
                ..release
            },
        ] {
            assert_eq!(
                ets_fixing(&sale, 1, &invalid, 1, &req, &mut out),
                ETS_E_INVALID_INPUT
            );
            assert!(last_error_json().contains("published"));
        }
        assert_eq!(out, saved);
    }
}

#[test]
fn timing_uses_the_same_calendar_and_preserves_the_old_layout() {
    use euets_c::{
        batch::{ets_answer, ets_batch, ets_query},
        columns::prepared::*,
    };
    let q = ets_query {
        kind: 1,
        as_of: 20270312,
        ..Default::default()
    };
    let holiday = 20270316;
    let mut dates = ets_quote_timing::default();
    let mut words = [0i64; 8];
    let odd = words.as_mut_ptr().cast::<u8>().wrapping_add(1);
    // SAFETY: arrays live throughout. Misaligned, null and impossible lengths
    // must be rejected by the shared validator before a read or write.
    unsafe {
        let run =
            |queries, count, out| ets_price_timing(ptr::null(), queries, count, &holiday, 1, out);
        assert_eq!(run(&q, 1, &mut dates), ETS_OK);
        assert_eq!(
            (dates.on_sale_until, dates.next_change),
            (20270315, 20270317)
        );
        assert_eq!(run(ptr::null(), 1, &mut dates), ETS_E_NULL_ARGUMENT);
        assert_eq!(run(&q, 1, ptr::null_mut()), ETS_E_NULL_ARGUMENT);
        assert_eq!(run(&q, usize::MAX, &mut dates), ETS_E_INVALID_INPUT);
        assert_eq!(run(odd.cast(), 1, &mut dates), ETS_E_INVALID_INPUT);
        assert_eq!(run(&q, 1, odd.cast()), ETS_E_INVALID_INPUT);
        let mut tasks = [
            ets_query {
                kind: 7,
                quantity: 2,
                ..q
            },
            ets_query {
                kind: 8,
                purchased_on: 20270317,
                ..q
            },
            ets_query {
                kind: 3,
                as_of: 20270323,
                quantity: 2,
                ..q
            },
        ];
        let mut answers = [ets_answer::default(); 3];
        let batch = |rows, out| {
            ets_batch(
                rows,
                3,
                ptr::null(),
                0,
                ptr::null(),
                0,
                &holiday,
                1,
                ptr::null(),
                0,
                out,
            )
        };
        assert_eq!(batch(tasks.as_ptr(), answers.as_mut_ptr()), ETS_OK);
        assert_eq!(answers.map(|a| a.quantity), [20270317, 0, 1]);
        tasks[2].quantity = -1;
        assert_eq!(
            batch(tasks.as_ptr(), answers.as_mut_ptr()),
            ETS_E_INVALID_INPUT
        );
        assert!(last_error().contains("fill_lag"));
    }
}

#[test]
fn row_calls_answer_each_query_and_give_refusals_their_own_status() {
    use euets_c::batch::*;
    use euets_c::columns::prepared::{ets_prepare, ets_prepared_free, ets_prepared_query_rows};
    let rows = [
        auction(20270106, 80_000_000),
        auction(20270107, 80_000_000),
        auction(20270111, 83_000_000),
        auction(20270112, 83_000_000),
    ];
    let price = |as_of| ets_query {
        kind: 1,
        as_of,
        declared: -1,
        ..ets_query::default()
    };
    // Priced; before weekly pricing; not a date.
    let queries = [price(20270112), price(20261230), price(20271340)];
    let mut out = [ets_answer {
        quantity: 7,
        ..ets_answer::default()
    }; 3];
    let mut status = [-1; 3];
    let run =
        |queries: *const ets_query, n: usize, out: *mut ets_answer, status: *mut ets_status| {
            // SAFETY: valid arrays for the call, or the null and misaligned ones under test.
            unsafe {
                ets_batch_rows(
                    queries,
                    n,
                    ptr::null(),
                    0,
                    rows.as_ptr(),
                    rows.len(),
                    ptr::null(),
                    0,
                    ptr::null(),
                    0,
                    out,
                    status,
                )
            }
        };
    assert_eq!(
        run(queries.as_ptr(), 3, out.as_mut_ptr(), status.as_mut_ptr()),
        ETS_OK
    );
    assert_eq!(status, [ETS_OK, ETS_E_MISSING_FIXING, ETS_E_INVALID_INPUT]);
    assert_eq!(out[0].price.value_micros, 80_000_000);
    assert_eq!(out[1].quantity, 0, "a refused query's answer is zeroed");
    assert_eq!(out[2].price.value_micros, 0);
    // Each status is what the strict call gives that query alone.
    for (q, want) in queries.iter().zip(status) {
        let mut one = ets_answer::default();
        // SAFETY: one query and one answer.
        let got = unsafe {
            ets_batch(
                q,
                1,
                ptr::null(),
                0,
                rows.as_ptr(),
                rows.len(),
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut one,
            )
        };
        assert_eq!(got, want);
    }
    // Problems with the call itself fail it whole and write nothing.
    let mut untouched = [-1; 3];
    assert_eq!(
        run(queries.as_ptr(), 3, out.as_mut_ptr(), ptr::null_mut()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(ptr::null(), 3, out.as_mut_ptr(), untouched.as_mut_ptr()),
        ETS_E_NULL_ARGUMENT
    );
    assert_eq!(
        run(
            queries.as_ptr(),
            3,
            out.as_mut_ptr(),
            untouched.as_mut_ptr().cast::<u8>().wrapping_add(1).cast()
        ),
        ETS_E_INVALID_INPUT
    );
    assert_eq!(
        run(
            queries.as_ptr(),
            usize::MAX,
            out.as_mut_ptr(),
            untouched.as_mut_ptr()
        ),
        ETS_E_INVALID_INPUT
    );
    assert_eq!(untouched, [-1; 3]);
    assert_eq!(
        run(ptr::null(), 0, ptr::null_mut(), ptr::null_mut()),
        ETS_OK
    );
    // A bad table row is not a query's refusal: the whole call fails.
    let bad = [auction(20270106, -1)];
    // SAFETY: valid arrays for the call.
    let whole = unsafe {
        ets_batch_rows(
            queries.as_ptr(),
            3,
            ptr::null(),
            0,
            bad.as_ptr(),
            1,
            ptr::null(),
            0,
            ptr::null(),
            0,
            out.as_mut_ptr(),
            untouched.as_mut_ptr(),
        )
    };
    assert_eq!(whole, ETS_E_INVALID_INPUT);
    assert_eq!(untouched, [-1; 3]);

    // The same through a prepared book.
    let mut book = ptr::null_mut();
    // SAFETY: empty import columns, the auctions above and an output handle.
    let made = unsafe {
        ets_prepare(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            rows.as_ptr(),
            rows.len(),
            ptr::null(),
            0,
            ptr::null(),
            0,
            &mut book,
        )
    };
    assert_eq!(made, ETS_OK, "{}", last_error());
    let mut status = [-1; 3];
    // SAFETY: a live book, three queries, three answers and three statuses.
    let got = unsafe {
        ets_prepared_query_rows(
            book,
            queries.as_ptr(),
            3,
            out.as_mut_ptr(),
            status.as_mut_ptr(),
        )
    };
    assert_eq!(got, ETS_OK);
    assert_eq!(status, [ETS_OK, ETS_E_MISSING_FIXING, ETS_E_INVALID_INPUT]);
    assert_eq!(out[0].price.value_micros, 80_000_000);
    // SAFETY: as above, with a null status array.
    let got = unsafe {
        ets_prepared_query_rows(book, queries.as_ptr(), 3, out.as_mut_ptr(), ptr::null_mut())
    };
    assert_eq!(got, ETS_E_NULL_ARGUMENT);
    // SAFETY: the book is freed once.
    assert_eq!(unsafe { ets_prepared_free(book) }, ETS_OK);
}

#[test]
fn live_and_replay_can_share_a_book_but_never_a_first_week_price() {
    use euets_c::batch::{ets_answer, ets_batch, ets_query};
    use euets_c::columns::prepared::{ets_price_timing, ets_quote_timing};
    let rows = [auction(20261230, 10_000_000), auction(20270101, 20_000_000)];
    let q = ets_query {
        kind: 1,
        as_of: 20270105,
        ..Default::default()
    };
    let mut requests = [q, ets_query { kind: 9, ..q }];
    let mut out = [ets_answer::default(); 2];
    let mut dates = [ets_quote_timing::default(); 2];
    // SAFETY: two readable rows and requests, two disjoint writable outputs.
    // Empty optional arrays have length zero.
    unsafe {
        let batch = |qs, answers| {
            ets_batch(
                qs,
                2,
                ptr::null(),
                0,
                rows.as_ptr(),
                2,
                ptr::null(),
                0,
                ptr::null(),
                0,
                answers,
            )
        };
        for _ in 0..2 {
            assert_eq!(batch(requests.as_ptr(), out.as_mut_ptr()), ETS_OK);
            assert_eq!(
                ets_price_timing(
                    ptr::null(),
                    requests.as_ptr(),
                    2,
                    ptr::null(),
                    0,
                    dates.as_mut_ptr()
                ),
                ETS_OK
            );
            for (i, req) in requests.iter().enumerate() {
                let live = req.kind == 1;
                assert_eq!(
                    out[i].price.value_micros,
                    if live { 20_000_000 } else { 15_000_000 }
                );
                assert_eq!(dates[i].on_sale_from, if live { 0 } else { 20270105 });
            }
            requests.reverse();
        }
        requests[0].as_of = 20130115;
        assert_eq!(
            batch(requests.as_ptr(), out.as_mut_ptr()),
            ETS_E_MISSING_FIXING
        );
        assert!(last_error_json().contains("before_weekly_pricing"));
        requests[0].kind = 9;
        assert_eq!(
            batch(requests.as_ptr(), out.as_mut_ptr()),
            ETS_E_MISSING_FIXING
        );
        assert!(last_error_json().contains("auctions_missing"));
    }
}

#[test]
fn history_boundary_owns_snapshots_and_refuses_bad_pointers() {
    use euets_c::columns::prepared::{ets_prepare, ets_prepared_free, history::*};
    let mut empty = ptr::null_mut();
    let mut child = ptr::null_mut();
    let mut balance = ets_balance::default();
    let row = ets_event {
        kind: 1,
        date: 20270110,
        known_on: 20270110,
        record: 1,
        mass_kg: 60000,
        quantity: 40,
        ..Default::default()
    };
    let rows = [
        row,
        ets_event {
            quantity: 80,
            known_on: 20270402,
            ..row
        },
    ];
    // SAFETY: valid arrays and output slots except pointers rejected before access.
    unsafe {
        let n = ptr::null();
        assert_eq!(
            ets_prepare(
                ptr::null(),
                n,
                n,
                ptr::null(),
                ptr::null(),
                0,
                n,
                n,
                ptr::null(),
                ptr::null(),
                0,
                ptr::null(),
                0,
                n,
                0,
                n,
                0,
                &mut empty
            ),
            ETS_OK
        );
        assert_ne!(ets_history(ptr::null(), ptr::null(), 0, &mut child), ETS_OK);
        assert_eq!(ets_history(empty, ptr::null(), 0, &mut child), ETS_OK);
        assert_eq!(
            ets_statement(child, 20270401, 2027, 2027, &mut balance),
            ETS_OK
        );
        assert_eq!((balance.held, balance.due, balance.eligible), (0, 0, 0));
        assert_eq!(balance.reason, 2);
        assert_eq!(ets_prepared_free(child), ETS_OK);
        child = ptr::null_mut();
        assert_ne!(ets_history(empty, ptr::null(), 1, &mut child), ETS_OK);
        assert_ne!(
            ets_history(empty, rows.as_ptr(), 2, ptr::null_mut()),
            ETS_OK
        );
        assert_ne!(ets_disclosures(empty, ptr::null(), 1, &mut child), ETS_OK);
        assert_ne!(ets_disclosures(empty, &20270101, 1, &mut child), ETS_OK);
        assert_eq!(ets_history(empty, rows.as_ptr(), 2, &mut child), ETS_OK);
        assert_eq!(ets_prepared_free(empty), ETS_OK);
        assert_ne!(
            ets_statement(child, 20270401, 2027, 2027, ptr::null_mut()),
            ETS_OK
        );
        let bad = ptr::addr_of_mut!(balance)
            .cast::<u8>()
            .wrapping_add(1)
            .cast();
        assert_ne!(ets_statement(child, 20270401, 2027, 2027, bad), ETS_OK);
        for (day, qty) in [(20270401, 20), (20270402, 40)] {
            assert_eq!(ets_statement(child, day, 2027, 2027, &mut balance), ETS_OK);
            assert_eq!(
                (balance.required, balance.shortfall, balance.due),
                (qty, qty, qty * 2)
            );
        }
        assert_eq!(ets_prepared_free(child), ETS_OK);
    }
}

/// The `rule` and `rule_url` of the last error, or None when it names none.
fn last_citation() -> Option<(String, String)> {
    let json = last_error_json();
    let field = |key: &str| {
        let start = json.find(&format!("\"{key}\":\""))? + key.len() + 4;
        let len = json[start..].find('"')?;
        Some(json[start..start + len].to_owned())
    };
    Some((field("rule")?, field("rule_url")?))
}

/// The citation each refusal must carry: the article and the end of its link.
fn assert_cites(status: ets_status, article: &str, anchor: &str) {
    assert_ne!(status, ETS_OK);
    let (rule, url) = last_citation().unwrap_or_else(|| panic!("no rule in {}", last_error_json()));
    assert_eq!(rule, article, "{}", last_error_json());
    assert!(url.ends_with(anchor), "{url} for {article}");
}

#[test]
fn every_rule_refusal_cites_its_article_and_data_errors_do_not() {
    use euets_c::batch::*;
    use euets_c::cite::{Rule, LAW};
    use euets_c::columns::prepared::{
        ets_prepare, ets_prepared_free, ets_prepared_holding, ets_prepared_query, ets_price_timing,
        ets_quote_timing,
    };
    use euets_c::columns::{ets_holding_columns, ets_holding_updates};
    use euets_c::fixing::{ets_fixing, ets_fixing_request, ets_fixing_result};
    let rows = [auction(20270106, 80_000_000), auction(20270111, 83_000_000)];
    let law = |anchor: &str| format!("#art_{anchor}");
    let order = "#page=20".to_owned();

    // A wait: no weekly price is on sale before 5 January 2027.
    let status = price(&rows, 20261230, &[], None).map(|_| ()).unwrap_err().0;
    assert_eq!(status, ETS_E_MISSING_FIXING);
    assert_cites(status, "Article 21(1)", &law("21"));
    assert!(last_citation().unwrap().1.starts_with(LAW));
    // And the readings of open law it depends on (docs/readings.mdx), R-6 among them: the
    // strict reading that leaves a day with no price on sale.
    assert!(last_error_json().contains(&format!("\"readings\":\"{}\"", Rule::Price.readings())));
    assert!(Rule::Price.readings().contains("R-6"));
    // A bad row of the caller's auctions is the data's fault, not a rule's.
    let status = price(&[auction(20271340, 80_000_000)], 20270112, &[], None)
        .map(|_| ())
        .unwrap_err()
        .0;
    assert!(last_error_json().contains("\"table\":\"auctions\""));
    assert_eq!(last_citation(), None, "{status}: {}", last_error_json());

    let mut week = 0;
    // SAFETY: an empty calendar and an output integer.
    let status = unsafe { ets_last_week_of_quarter(20271340, ptr::null(), 0, &mut week) };
    assert_cites(status, "Article 22(2)", &law("22"));
    let mut held = 0i64;
    // SAFETY: no imports and an output integer.
    let status = unsafe { ets_required_holding(ptr::null(), 0, 20271340, &mut held) };
    assert_cites(status, "Article 22(2)", &law("22"));
    let status = surrender(&[], 1, -1).map(|_| ()).unwrap_err().0;
    assert_cites(status, "Article 22(1)", &law("22"));
    let status = cap(&[], 2027, 10, 0, 20271340).map(|_| ()).unwrap_err().0;
    assert_cites(status, "Article 23(2)", &law("23"));
    let status = split(&[], 2027, 1, 20271340, -1).map(|_| ()).unwrap_err().0;
    assert_cites(status, "Article 24(1)", &law("24"));
    let status = split_lots(&[], &[lot(20280201, 1, 1)], -1, 99)
        .unwrap_err()
        .0;
    assert_cites(status, "Article 24(1)", &law("24"));
    let request = ets_fixing_request {
        index: -1,
        period: *b"2026Q1\0\0\0\0\0\0\0\0\0\0",
        as_of: 20260407,
        ..Default::default()
    };
    let mut fixed = ets_fixing_result::default();
    // SAFETY: no auctions or releases, one request and one output.
    let status = unsafe { ets_fixing(ptr::null(), 0, ptr::null(), 0, &request, &mut fixed) };
    assert_cites(status, "Article 5", "#art_5");

    // Each query kind cites its own rule, in a batch and from a prepared book.
    let kinds = [
        (1, "Article 21(1)", law("21")),
        (2, "Article 22(2)", law("22")),
        (3, "Article 22(2)", law("22")),
        (4, "Article 22(1)", law("22")),
        (5, "Article 23(2)", law("23")),
        (6, "Article 24(1)", law("24")),
        (7, "Article 2", law("2")),
        (8, "Article 13(1)", order.clone()),
        (9, "Article 21(1)", law("21")),
        (10, "Article 13(1)", order.clone()),
        (11, "Article 22(2)", law("22")),
        (12, "Article 22(2)", law("22")),
        (13, "Article 22(2)", law("22")),
        (14, "Article 22(2)", law("22")),
    ];
    let mut book = ptr::null_mut();
    // SAFETY: empty columns, two auctions and an output handle.
    let status = unsafe {
        ets_prepare(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            rows.as_ptr(),
            rows.len(),
            ptr::null(),
            0,
            ptr::null(),
            0,
            &mut book,
        )
    };
    assert_eq!(status, ETS_OK);
    for (kind, article, anchor) in &kinds {
        assert_eq!(Rule::of_kind(*kind).unwrap().citation().0, *article);
        let q = ets_query {
            kind: *kind,
            as_of: 20271340,
            year: 2027,
            purchased_on: 20271340,
            declared: -1,
            ..ets_query::default()
        };
        let mut out = ets_answer::default();
        // SAFETY: one query, the two auctions and one answer.
        let status = unsafe {
            ets_batch(
                &q,
                1,
                ptr::null(),
                0,
                rows.as_ptr(),
                rows.len(),
                ptr::null(),
                0,
                ptr::null(),
                0,
                &mut out,
            )
        };
        assert_cites(status, article, anchor);
        assert!(last_error_json().contains("\"batch_index\":0"));
        let readings = Rule::of_kind(*kind).unwrap().readings();
        assert_eq!(
            last_error_json().contains("\"readings\""),
            !readings.is_empty(),
            "kind {kind}"
        );
        // SAFETY: a live book, one query and one answer.
        let status = unsafe { ets_prepared_query(book, &q, 1, &mut out) };
        assert_cites(status, article, anchor);
    }
    // An unknown kind applies no rule.
    let q = ets_query {
        kind: 99,
        as_of: 20270112,
        declared: -1,
        ..ets_query::default()
    };
    let mut out = ets_answer::default();
    // SAFETY: as above.
    assert_ne!(unsafe { ets_prepared_query(book, &q, 1, &mut out) }, ETS_OK);
    assert_eq!(last_citation(), None);
    // Price timing answers price queries only.
    let mut timing = ets_quote_timing::default();
    let q = ets_query { kind: 2, ..q };
    // SAFETY: a live book, one query, no holidays and one output.
    let status = unsafe { ets_price_timing(book, &q, 1, ptr::null(), 0, &mut timing) };
    assert_cites(status, "Article 21(1)", &law("21"));
    // The holding calls: a day out of range.
    let day = i32::MAX;
    // SAFETY: a live book, one day and one output.
    let status = unsafe { ets_prepared_holding(book, &day, 1, &mut held) };
    assert_cites(status, "Article 22(2)", &law("22"));
    let mut answer = ets_answer::default();
    // SAFETY: no imports or plans, one day and one answer.
    let status = unsafe {
        ets_holding_columns(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            &day,
            1,
            &mut answer,
        )
    };
    assert_cites(status, "Article 22(2)", &law("22"));
    let ends = [0usize];
    // SAFETY: no imports or plans, one empty update, one day and one output.
    let status = unsafe {
        ets_holding_updates(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            ends.as_ptr(),
            ends.as_ptr(),
            1,
            &day,
            1,
            &mut held,
        )
    };
    assert_cites(status, "Article 22(2)", &law("22"));
    // SAFETY: the book from ets_prepare, freed once.
    assert_eq!(unsafe { ets_prepared_free(book) }, ETS_OK);
}
