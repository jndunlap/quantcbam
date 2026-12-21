//! Seeded round trips and malformed inputs for receipt JSON and decimals.

use euets_rules::dec::Dec;
use euets_rules::json::{canonical, parse, Value};
use std::collections::BTreeMap;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

fn text(r: &mut Random) -> String {
    const PIECES: &[&str] = &[
        "a", "Z", " ", "\"", "\\", "\n", "\u{8}", "\u{1f}", "é", "𝄞", "/",
    ];
    (0..r.below(8))
        .map(|_| PIECES[r.below(PIECES.len() as u64) as usize])
        .collect()
}

fn value(r: &mut Random, depth: u32) -> Value {
    match r.below(if depth > 3 { 4 } else { 6 }) {
        0 => Value::Null,
        1 => Value::Bool(r.below(2) == 1),
        2 => Value::int(r.next() as i64 >> r.below(64)),
        3 => Value::str(text(r)),
        4 => Value::Arr((0..r.below(5)).map(|_| value(r, depth + 1)).collect()),
        _ => Value::Obj(
            (0..r.below(5))
                .map(|_| (text(r), value(r, depth + 1)))
                .collect::<BTreeMap<_, _>>(),
        ),
    }
}

#[test]
fn canonical_text_reads_back_the_same() {
    let mut r = Random(20261218);
    for _ in 0..5000 {
        let v = value(&mut r, 0);
        let written = canonical(&v);
        let back = parse(&written).unwrap_or_else(|e| panic!("{e}: {written}"));
        assert_eq!(back, v, "{written}");
        assert_eq!(canonical(&back), written);
    }
}

#[test]
fn no_text_makes_the_readers_panic() {
    let mut r = Random(7);
    assert!(parse(&"{\"a\":".repeat(100_000)).is_err());
    for _ in 0..20_000 {
        let mut b = canonical(&value(&mut r, 0)).into_bytes();
        for _ in 0..=r.below(3) {
            let at = r.below(b.len() as u64 + 1) as usize;
            match r.below(3) {
                0 if at < b.len() => b[at] = r.next() as u8,
                1 => b.truncate(at),
                _ => b.insert(at, b"[]{}\",:-.eE0\\u"[r.below(14) as usize]),
            }
        }
        let _ = parse(&String::from_utf8_lossy(&b));
    }
    for _ in 0..20_000 {
        let s: String = (0..r.below(30))
            .map(|_| b"0123456789.-+eE "[r.below(16) as usize] as char)
            .collect();
        if let Ok(d) = Dec::parse(&s, r.below(40) as u32) {
            // What reads also writes and reads back to the same value. An
            // exponent may widen a number past the 24 digits the reader takes
            // as written (up to 10^30, by design), so only those that fit are
            // read back.
            let written = d.to_string();
            if written.bytes().filter(u8::is_ascii_digit).count() <= 24 {
                let again = Dec::parse(&written, 40)
                    .unwrap_or_else(|e| panic!("{s:?} read as {d}, which does not read back: {e}"));
                assert_eq!(again, d, "{s}");
            }
        }
    }
}

#[test]
fn exact_arithmetic_obeys_its_laws() {
    let mut r = Random(11);
    let any = |r: &mut Random| {
        let m = (r.next() >> (20 + r.below(40))) as i128 * if r.below(2) == 0 { 1 } else { -1 };
        Dec::new(m, r.below(10) as u32)
    };
    for _ in 0..20_000 {
        let (a, b, c) = (any(&mut r), any(&mut r), any(&mut r));
        let (Ok(ab), Ok(ba)) = (a.try_plus(b), b.try_plus(a)) else {
            continue;
        };
        assert_eq!(ab, ba);
        if let (Ok(bc), Ok(x)) = (b.try_plus(c), ab.try_plus(c)) {
            if let Ok(y) = a.try_plus(bc) {
                assert_eq!(x, y);
            }
        }
        if let Ok(back) = ab.try_minus(b) {
            assert_eq!(back, a);
        }
        if let (Ok(p), Ok(q)) = (a.try_times(b), b.try_times(a)) {
            assert_eq!(p, q);
        }
    }
}
