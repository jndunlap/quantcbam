//! A Rust host may call the library from a `Drop` while it unwinds from a panic. Its own
//! test binary, so this is the process's first call into the library: the host owns the hook.

use euets_c::cbam::ets_last_week_of_quarter;
use euets_c::ffi::ETS_OK;

struct CallsOnDrop;

impl Drop for CallsOnDrop {
    fn drop(&mut self) {
        assert!(std::thread::panicking());
        let mut last = 0;
        // SAFETY: no holidays (NULL with 0) and a valid output.
        let status = unsafe { ets_last_week_of_quarter(20270325, std::ptr::null(), 0, &mut last) };
        assert_eq!((status, last), (ETS_OK, 1));
    }
}

#[test]
fn a_first_call_while_the_caller_unwinds_answers_and_never_aborts() {
    let unwound = std::panic::catch_unwind(|| {
        let _guard = CallsOnDrop;
        panic!("the host's own panic");
    });
    assert!(unwound.is_err());
    let mut last = 0;
    // SAFETY: as above. A later call still answers.
    let status = unsafe { ets_last_week_of_quarter(20270325, std::ptr::null(), 0, &mut last) };
    assert_eq!((status, last), (ETS_OK, 1));

    use euets_c::ffi::{guard, last_message, ETS_E_INTERNAL};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NOTICES: AtomicUsize = AtomicUsize::new(0);
    let previous = std::panic::take_hook();
    for round in 1..=2 {
        std::panic::set_hook(Box::new(|_| {
            NOTICES.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(guard(|| panic!("host {round}")), ETS_E_INTERNAL);
        // SAFETY: the last message remains valid until the next error on this thread.
        let text = unsafe { std::ffi::CStr::from_ptr(last_message()) }.to_string_lossy();
        assert!(text.contains(&format!("host {round}")));
        assert_eq!(NOTICES.load(Ordering::SeqCst), round);
    }
    std::panic::set_hook(previous);
}
