//! The C header the C++ interface includes, cpp/include/quant_cbam.h, against this crate: the
//! ABI version, every constant, every struct's size and every exported function. The header is
//! a copy written by hand; this test is what keeps it one.

use std::collections::BTreeMap;
use std::mem::size_of;
use std::path::Path;

use euets_c::batch::{ets_answer, ets_observation, ets_query};
use euets_c::cbam::*;
use euets_c::columns::prepared::history::{ets_balance, ets_event};
use euets_c::columns::prepared::{ets_quote_timing, ets_sale_dates};
use euets_c::ffi::*;
use euets_c::fixing::*;
use euets_c::obligation::{
    ets_holding_split, ets_lot, ets_surrender_due, ETS_LOT_CHEAPEST_SURRENDERED, ETS_LOT_FIFO,
};

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn header() -> String {
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../cpp/include/quant_cbam.h"))
}

/// `#define NAME VALUE` lines, the value as written (a trailing `u` removed).
fn defines(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.strip_prefix("#define ")?.split_whitespace();
            let name = words.next()?.to_string();
            let value = words.next()?.trim_end_matches('u').to_string();
            Some((name, value))
        })
        .collect()
}

fn number(text: &str) -> i64 {
    match text.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .unwrap_or_else(|e| panic!("{text:?}: {e}"))
}

#[test]
fn the_abi_version_and_constants_match() {
    let d = defines(&header());
    let expect: [(&str, i64); 20] = [
        ("ETS_LOT_FIFO", i64::from(ETS_LOT_FIFO)),
        (
            "ETS_LOT_CHEAPEST_SURRENDERED",
            i64::from(ETS_LOT_CHEAPEST_SURRENDERED),
        ),
        ("ETS_PRICE_PUBLISHED", i64::from(ETS_PRICE_PUBLISHED)),
        ("ETS_PRICE_PARTIAL", i64::from(ETS_PRICE_PARTIAL)),
        ("ETS_INDEX_CBAM", i64::from(ETS_INDEX_CBAM)),
        ("ETS_INDEX_AUCTION", i64::from(ETS_INDEX_AUCTION)),
        ("ETS_ABI_VERSION", i64::from(euets_c::ETS_ABI_VERSION)),
        ("ETS_OK", i64::from(ETS_OK)),
        ("ETS_E_INVALID_INPUT", i64::from(ETS_E_INVALID_INPUT)),
        ("ETS_E_MISSING_AUCTION", i64::from(ETS_E_MISSING_AUCTION)),
        ("ETS_E_MISSING_FIXING", i64::from(ETS_E_MISSING_FIXING)),
        ("ETS_E_NULL_ARGUMENT", i64::from(ETS_E_NULL_ARGUMENT)),
        ("ETS_E_INTERNAL", i64::from(ETS_E_INTERNAL)),
        ("ETS_AUCTION_INFER", i64::from(ETS_AUCTION_INFER)),
        ("ETS_AUCTION_SUCCESSFUL", i64::from(ETS_AUCTION_SUCCESSFUL)),
        ("ETS_AUCTION_SCHEDULED", i64::from(ETS_AUCTION_SCHEDULED)),
        ("ETS_AUCTION_CANCELLED", i64::from(ETS_AUCTION_CANCELLED)),
        ("ETS_PRICE_COMPUTED", i64::from(ETS_PRICE_COMPUTED)),
        ("ETS_PRICE_CARRIED", i64::from(ETS_PRICE_CARRIED)),
        (
            "ETS_PRICE_RECONSTRUCTED",
            i64::from(ETS_PRICE_RECONSTRUCTED),
        ),
    ];
    for (name, value) in expect {
        let written = d
            .get(name)
            .unwrap_or_else(|| panic!("quant_cbam.h has no #define {name}"));
        assert_eq!(number(written), value, "{name} in quant_cbam.h");
    }
}

#[test]
fn every_struct_has_the_size_rust_gives_it() {
    use std::mem::offset_of;
    assert_eq!(offset_of!(ets_quote_timing, next_change), 12);
    assert_eq!(offset_of!(ets_sale_dates, published_on), 0);
    assert_eq!(offset_of!(ets_sale_dates, on_sale_from), 4);
    assert_eq!(offset_of!(ets_sale_dates, on_sale_until), 8);
    let text = header();
    let sizes: BTreeMap<&str, usize> = text
        .lines()
        .filter_map(|line| {
            let inner = line.strip_prefix("QC_LAYOUT(")?.strip_suffix(");")?;
            let (name, size) = inner.split_once(',')?;
            let name = name.trim().trim_start_matches("struct ").trim();
            Some((name, size.trim().parse().ok()?))
        })
        .collect();
    let rust = [
        ("ets_fixing_result", size_of::<ets_fixing_result>()),
        ("ets_fixing_request", size_of::<ets_fixing_request>()),
        ("ets_published", size_of::<ets_published>()),
        ("ets_auction", size_of::<ets_auction>()),
        ("ets_certificate_price", size_of::<ets_certificate_price>()),
        ("ets_balance", size_of::<ets_balance>()),
        ("ets_event", size_of::<ets_event>()),
        ("ets_quote_timing", size_of::<ets_quote_timing>()),
        ("ets_sale_dates", size_of::<ets_sale_dates>()),
        ("ets_import", size_of::<ets_import>()),
        ("ets_surrender_due", size_of::<ets_surrender_due>()),
        ("ets_holding_split", size_of::<ets_holding_split>()),
        ("ets_lot", size_of::<ets_lot>()),
        ("ets_observation", size_of::<ets_observation>()),
        ("ets_query", size_of::<ets_query>()),
        ("ets_answer", size_of::<ets_answer>()),
    ];
    for (name, size) in rust {
        assert_eq!(
            sizes.get(name),
            Some(&size),
            "QC_LAYOUT({name}, ...) in quant_cbam.h"
        );
    }
    assert_eq!(
        sizes.len(),
        rust.len(),
        "a QC_LAYOUT line names a struct this test does not know"
    );
}

/// The parameters between `open` (just after a `(`) and its matching `)`: the non-empty
/// pieces between top-level commas, so a trailing comma counts for nothing and `(void)` is 0.
fn parameters(text: &str, open: usize) -> usize {
    let mut depth = 0usize;
    let mut pieces = vec![String::new()];
    for c in text[open..].chars() {
        match c {
            ')' if depth == 0 => break,
            ',' if depth == 0 => {
                pieces.push(String::new());
                continue;
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if let Some(last) = pieces.last_mut() {
            last.push(c);
        }
    }
    pieces
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty() && *p != "void")
        .count()
}

/// Each `extern "C"` function of the crate's sources, with its number of parameters.
fn exported() -> BTreeMap<String, usize> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<_> = std::fs::read_dir(&src)
        .unwrap_or_else(|e| panic!("{}: {e}", src.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    files.sort();
    let mut out = BTreeMap::new();
    for file in files {
        let text = read(&file);
        for marker in ["pub unsafe extern \"C\" fn ", "pub extern \"C\" fn "] {
            for (at, _) in text.match_indices(marker) {
                let rest = &text[at + marker.len()..];
                let Some(paren) = rest.find('(') else {
                    continue;
                };
                let name = rest[..paren].trim().to_string();
                out.insert(name, parameters(rest, paren + 1));
            }
        }
    }
    out
}

#[test]
fn every_exported_function_is_declared_with_its_parameters() {
    let text = header();
    let exported = exported();
    assert!(exported.len() >= 11, "found only {exported:?}");
    for (name, rust) in &exported {
        let at = [format!(" {name}("), format!("*{name}(")]
            .iter()
            .find_map(|needle| text.find(needle.as_str()).map(|i| i + needle.len()))
            .unwrap_or_else(|| panic!("{name} is exported but not declared in quant_cbam.h"));
        assert_eq!(
            parameters(&text, at),
            *rust,
            "{name}: quant_cbam.h declares a different number of parameters than the Rust"
        );
    }
}

#[test]
fn parameters_are_counted() {
    assert_eq!(parameters("a(void);", 2), 0);
    assert_eq!(parameters("a();", 2), 0);
    assert_eq!(parameters("a(int x);", 2), 1);
    assert_eq!(parameters("a(int x, const char *y);", 2), 2);
    assert_eq!(
        parameters("a(\n    x: i32,\n    y: *const i32,\n) -> i32", 2),
        2
    );
    assert_eq!(parameters("a(f: fn(i32, i32) -> i32, b: u8)", 2), 2);
}
