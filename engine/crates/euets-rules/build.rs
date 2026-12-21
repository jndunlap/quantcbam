//! Validate and compile the Official Journal tables in `data/*.csv`.
//! `engine/tools/build_rule_data.py --check` compares them with the source text.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

const ROUTES: &str = "ABCDEFGHJKL";

fn main() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo")).join("data");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo"));
    for name in [
        "default_values.csv",
        "countries.csv",
        "benchmarks.csv",
        "sources.csv",
    ] {
        println!("cargo:rerun-if-changed=data/{name}");
    }
    println!("cargo:rerun-if-changed=build.rs");

    let dv = default_values(&dir);
    fs::write(out.join("default_values.rs"), dv).expect("write default_values.rs");
    let bm = benchmarks(&dir);
    fs::write(out.join("benchmarks.rs"), bm).expect("write benchmarks.rs");
}

/// A CSV file with its header checked: rows of fields, each with its line number.
struct Table {
    file: String,
    rows: Vec<Row>,
}

/// The line a row starts on, and its fields.
type Row = (usize, Vec<String>);

impl Table {
    fn read(dir: &Path, file: &str, header: &[&str]) -> Table {
        let text =
            fs::read_to_string(dir.join(file)).unwrap_or_else(|e| panic!("data/{file}: {e}"));
        let mut rows =
            parse_csv(&text).unwrap_or_else(|(line, e)| panic!("data/{file}:{line}: {e}"));
        if rows.is_empty() || rows[0].1 != header {
            panic!("data/{file}:1: the header must be {}", header.join(","));
        }
        rows.remove(0);
        for (line, r) in &rows {
            if r.len() != header.len() {
                panic!(
                    "data/{file}:{line}: {} fields, expected {}",
                    r.len(),
                    header.len()
                );
            }
        }
        Table {
            file: file.to_string(),
            rows,
        }
    }

    fn fail(&self, line: usize, msg: String) -> ! {
        panic!("data/{}:{line}: {msg}", self.file)
    }
}

/// RFC 4180 CSV: comma separated, fields quoted with `"` when they hold a
/// comma, quote or line break, `""` for a quote inside. Lines end in `\n`.
fn parse_csv(text: &str) -> Result<Vec<Row>, (usize, String)> {
    let mut rows = Vec::new();
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while chars.peek().is_some() {
        let start = line;
        let mut fields = Vec::new();
        loop {
            let mut field = String::new();
            if chars.peek() == Some(&'"') {
                chars.next();
                loop {
                    match chars.next() {
                        Some('"') if chars.peek() == Some(&'"') => {
                            chars.next();
                            field.push('"');
                        }
                        Some('"') => break,
                        Some(c) => {
                            if c == '\n' {
                                line += 1;
                            }
                            field.push(c);
                        }
                        None => return Err((start, "a quoted field is not closed".into())),
                    }
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c == ',' || c == '\n' {
                        break;
                    }
                    if c == '"' || c == '\r' {
                        return Err((line, format!("{c:?} in an unquoted field")));
                    }
                    field.push(c);
                    chars.next();
                }
            }
            fields.push(field);
            match chars.next() {
                Some(',') => continue,
                Some('\n') => {
                    line += 1;
                    break;
                }
                None => return Err((line, "the last line has no line end".into())),
                Some(c) => return Err((line, format!("{c:?} after a quoted field"))),
            }
        }
        rows.push((start, fields));
    }
    Ok(rows)
}

/// A Rust string literal.
fn lit(s: &str) -> String {
    format!("{s:?}")
}

fn sector(t: &Table, line: usize, s: &str) -> &'static str {
    match s {
        "iron_and_steel" => "IronSteel",
        "aluminium" => "Aluminium",
        "cement" => "Cement",
        "fertilisers" => "Fertilisers",
        "hydrogen" => "Hydrogen",
        _ => t.fail(line, format!("unknown sector {s:?}")),
    }
}

/// `1.870` (tonnes CO2e a tonne, exactly three decimals) as whole grams.
fn grams(t: &Table, line: usize, s: &str) -> u32 {
    let ok = s.len() >= 5
        && s.as_bytes()[s.len() - 4] == b'.'
        && s.bytes()
            .enumerate()
            .all(|(i, c)| c.is_ascii_digit() || i == s.len() - 4);
    let whole: Option<u32> = if ok {
        s[..s.len() - 4].parse().ok()
    } else {
        None
    };
    let milli: Option<u32> = if ok {
        s[s.len() - 3..].parse().ok()
    } else {
        None
    };
    match (whole, milli) {
        (Some(w), Some(m)) => w
            .checked_mul(1_000_000)
            .and_then(|g| m.checked_mul(1_000).and_then(|m| g.checked_add(m)))
            .unwrap_or_else(|| t.fail(line, format!("value too large: {s:?}"))),
        _ => t.fail(line, format!("not a value with three decimals: {s:?}")),
    }
}

fn cell(t: &Table, line: usize, s: &str) -> String {
    match s {
        "-" => "Cell::Dash".into(),
        "N/A" => "Cell::NotApplicable".into(),
        "see below" => "Cell::SeeBelow".into(),
        _ => format!("V({})", grams(t, line, s)),
    }
}

fn cn(t: &Table, line: usize, s: &str) -> String {
    let ok = matches!(s.len(), 4 | 6 | 8 | 10) && s.bytes().all(|c| c.is_ascii_digit());
    if !ok {
        t.fail(
            line,
            format!("not a CN code of 4, 6, 8 or 10 digits: {s:?}"),
        );
    }
    lit(s)
}

fn routes(t: &Table, line: usize, s: &str) -> String {
    let mut items = Vec::new();
    for c in s.chars() {
        if !ROUTES.contains(c) {
            t.fail(line, format!("unknown route {c:?} in {s:?}"));
        }
        items.push(format!("Route::{c}"));
    }
    format!("&[{}]", items.join(", "))
}

fn default_values(dir: &Path) -> String {
    let countries = Table::read(dir, "countries.csv", &["country", "name"]);
    let rows = Table::read(
        dir,
        "default_values.csv",
        &[
            "country", "cn", "sector", "direct", "indirect", "total", "route",
        ],
    );
    let mut out = String::new();
    writeln!(
        out,
        "pub(crate) static DEFAULT_VALUES: [Dv; {}] = [",
        rows.rows.len()
    )
    .unwrap();
    for (line, r) in &rows.rows {
        let line = *line;
        writeln!(
            out,
            "    Dv {{ country: {}, cn: {}, sector: Sector::{}, direct: {}, indirect: {}, total: {}, route: {} }},",
            lit(&r[0]),
            cn(&rows, line, &r[1]),
            sector(&rows, line, &r[2]),
            cell(&rows, line, &r[3]),
            cell(&rows, line, &r[4]),
            cell(&rows, line, &r[5]),
            routes(&rows, line, &r[6]),
        )
        .unwrap();
    }
    out.push_str("];\n\n");

    // Rows come grouped by country, in the order of countries.csv; a country may have none.
    writeln!(
        out,
        "pub(crate) static COUNTRIES: [(&str, &str, usize, usize); {}] = [",
        countries.rows.len()
    )
    .unwrap();
    let mut next = 0;
    let mut previous = String::new();
    for (line, c) in &countries.rows {
        let iso = &c[0];
        let valid = iso.len() == 2 && iso.bytes().all(|b| b.is_ascii_uppercase());
        if !valid || *iso <= previous {
            countries.fail(
                *line,
                format!("{iso:?}: two capital letters, in ascending order, each once"),
            );
        }
        previous = iso.clone();
        let start = next;
        while next < rows.rows.len() && rows.rows[next].1[0] == *iso {
            next += 1;
        }
        writeln!(out, "    ({}, {}, {start}, {next}),", lit(iso), lit(&c[1])).unwrap();
    }
    if let Some((line, r)) = rows.rows.get(next) {
        rows.fail(
            *line,
            format!(
                "country {:?} is not in countries.csv, or its rows are not together in that order",
                r[0]
            ),
        );
    }
    out.push_str("];\n");
    out
}

/// A benchmark cell: values separated by spaces, each followed by its route
/// letter and its production-years indicator in brackets when it has them:
/// `1.460 (F) (1) 0.659 (G) (1)`. Empty for no value.
fn bm_values(t: &Table, line: usize, s: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    let mut words = s.split_whitespace().peekable();
    while let Some(v) = words.next() {
        let g = grams(t, line, v);
        let mut route = "None".to_string();
        let mut years = "Years::All";
        if let Some(w) = words.peek() {
            let c = w
                .strip_prefix('(')
                .and_then(|w| w.strip_suffix(')'))
                .unwrap_or("");
            if c.len() == 1 && ROUTES.contains(c) {
                route = format!("Some(Route::{c})");
                words.next();
            }
        }
        if let Some(w) = words.peek() {
            match *w {
                "(1)" => years = "Years::Y2026To2027",
                "(2)" => years = "Years::Y2028To2030",
                _ => {}
            }
            if years != "Years::All" {
                words.next();
            }
        }
        items.push(format!(
            "Bm {{ grams: {g}, route: {route}, years: {years} }}"
        ));
    }
    format!("&[{}]", items.join(", "))
}

fn benchmarks(dir: &Path) -> String {
    let rows = Table::read(
        dir,
        "benchmarks.csv",
        &["cn", "sector", "description", "column_a", "column_b"],
    );
    let mut out = String::new();
    writeln!(
        out,
        "pub(crate) static BENCHMARKS: [BmRow; {}] = [",
        rows.rows.len()
    )
    .unwrap();
    for (line, r) in &rows.rows {
        let line = *line;
        writeln!(
            out,
            "    BmRow {{ cn: {}, sector: Sector::{}, description: {}, column_a: {}, column_b: {} }},",
            cn(&rows, line, &r[0]),
            sector(&rows, line, &r[1]),
            lit(&r[2]),
            bm_values(&rows, line, &r[3]),
            bm_values(&rows, line, &r[4]),
        )
        .unwrap();
    }
    out.push_str("];\n");
    out
}
