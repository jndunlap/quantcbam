//! Compare TLC and Rust graphs by (source, rule, arguments, destination).
//! Rust explores the bounded `MCNext` input domains breadth first.
//!
//! Run `cargo test --profile model --test model -- --include-ignored --nocapture`
//! with Python 3, Java and `tools/tla2tools.jar`. `CBAM_NO_CACHE=1` bypasses
//! `target/graph-cache`.

use cbam_engine::{account, Period};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
#[path = "model/cache.rs"]
mod cache;

/// A TLA+ value as TLC prints it. Records, tuples and functions are all
/// functions, so all three become a `Map`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum V {
    Bool(bool),
    Int(i64),
    Str(String),
    Set(BTreeSet<V>),
    Map(BTreeMap<V, V>),
}

fn int(n: impl TryInto<i64>) -> V {
    V::Int(n.try_into().ok().expect("a model-sized number"))
}
fn text(s: &str) -> V {
    V::Str(s.to_string())
}
fn record<const N: usize>(fields: [(&str, V); N]) -> V {
    V::Map(fields.into_iter().map(|(k, v)| (text(k), v)).collect())
}
fn tuple(items: impl IntoIterator<Item = V>) -> V {
    V::Map(
        items
            .into_iter()
            .enumerate()
            .map(|(i, v)| (int(i + 1), v))
            .collect(),
    )
}

struct Parser<'a> {
    src: &'a str,
}

impl<'a> Parser<'a> {
    fn eat(&mut self, token: &str) -> bool {
        self.src = self.src.trim_start();
        match self.src.strip_prefix(token) {
            Some(rest) => {
                self.src = rest;
                true
            }
            None => false,
        }
    }
    fn expect(&mut self, token: &str) {
        assert!(
            self.eat(token),
            "expected `{token}` at `{}`",
            &self.src[..self.src.len().min(60)]
        );
    }
    fn word(&mut self) -> &'a str {
        self.src = self.src.trim_start();
        let len = self
            .src
            .char_indices()
            .find(|&(i, c)| !(c.is_ascii_alphanumeric() || c == '_' || (i == 0 && c == '-')))
            .map_or(self.src.len(), |(i, _)| i);
        let (word, rest) = self.src.split_at(len);
        assert!(
            len > 0,
            "expected a word at `{}`",
            &rest[..rest.len().min(60)]
        );
        self.src = rest;
        word
    }
    fn list(&mut self, close: &str) -> Vec<V> {
        let mut items = Vec::new();
        while !self.eat(close) {
            if !items.is_empty() {
                self.expect(",");
            }
            items.push(self.value());
        }
        items
    }
    /// `a :> x @@ b :> y` is a function. Anything else is a plain value.
    fn value(&mut self) -> V {
        let first = self.plain();
        if !self.eat(":>") {
            return first;
        }
        let mut map = BTreeMap::new();
        map.insert(first, self.plain());
        while self.eat("@@") {
            let key = self.plain();
            self.expect(":>");
            map.insert(key, self.plain());
        }
        V::Map(map)
    }
    fn plain(&mut self) -> V {
        if self.eat("(") {
            let v = self.value();
            self.expect(")");
            return v;
        }
        if self.eat("{") {
            return V::Set(self.list("}").into_iter().collect());
        }
        if self.eat("<<") {
            return tuple(self.list(">>"));
        }
        if self.eat("[") {
            let mut fields = BTreeMap::new();
            loop {
                let key = text(self.word());
                self.expect("|->");
                fields.insert(key, self.value());
                if self.eat("]") {
                    return V::Map(fields);
                }
                self.expect(",");
            }
        }
        if self.eat("\"") {
            let end = self.src.find('"').expect("unterminated string");
            let s = &self.src[..end];
            self.src = &self.src[end + 1..];
            return text(s);
        }
        match self.word() {
            "TRUE" => V::Bool(true),
            "FALSE" => V::Bool(false),
            n => V::Int(n.parse().unwrap_or_else(|_| panic!("unexpected `{n}`"))),
        }
    }
}

impl std::fmt::Display for V {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            V::Bool(b) => write!(f, "{}", if *b { "yes" } else { "no" }),
            V::Int(n) => write!(f, "{n}"),
            V::Str(s) => write!(f, "{s}"),
            V::Set(items) => {
                write!(f, "{{")?;
                items.iter().try_for_each(|v| write!(f, "{v} "))?;
                write!(f, "}}")
            }
            V::Map(map) => {
                write!(f, "[")?;
                map.iter().try_for_each(|(k, v)| write!(f, "{k}:{v} "))?;
                write!(f, "]")
            }
        }
    }
}

// A state is a set of (variable name, complete value) pairs. Many states
// share large records. Intern each pair once across BOTH graphs, comparing
// the full V for equality, never just a hash. Sort IDs to ignore print order.
type State = Vec<u32>;

#[derive(Default)]
struct Fields {
    ids: HashMap<String, HashMap<V, u32>>,
    descriptions: Vec<String>,
}

impl Fields {
    fn id(&mut self, name: &str, value: V) -> u32 {
        let values = match self.ids.get_mut(name) {
            Some(values) => values,
            None => self.ids.entry(name.to_owned()).or_default(),
        };
        *values.entry(value).or_insert_with_key(|v| {
            let id = u32::try_from(self.descriptions.len()).unwrap();
            self.descriptions.push(format!("{name}={v}"));
            id
        })
    }

    fn show(&self, state: &State) -> String {
        state
            .iter()
            .map(|&i| self.descriptions[i as usize].as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// TLC separates variables with a newline and /\\, whereas the line breaks
/// inside a variable are indented. Parse a repeated assignment only once.
fn parse_state(src: &str, fields: &mut Fields, parsed: &mut HashMap<String, u32>) -> State {
    let mut state = Vec::with_capacity(fields.ids.len());
    for raw in src.strip_prefix(r"/\\ ").unwrap().split(r"\n/\\ ") {
        let id = if let Some(&id) = parsed.get(raw) {
            id
        } else {
            let assignment = dot_string(raw);
            let mut p = Parser { src: &assignment };
            let name = p.word();
            p.expect("=");
            let value = p.value();
            assert!(p.src.trim().is_empty(), "trailing text in {assignment}");
            let id = fields.id(name, value);
            parsed.insert(raw.to_owned(), id);
            id
        };
        state.push(id);
    }
    state
}

/// Undoes the escaping of a quoted string in a dot file.
fn dot_string(src: &str) -> String {
    let mut out = String::new();
    let mut chars = src.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next().expect("dangling escape") {
                'n' => out.push('\n'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    out
}

// Intern labels once across both graphs. Order by endpoints, then rule,
// then concrete call so the old name-only projection is a linear scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Label {
    rule: usize,
    call: usize,
}

#[derive(Default)]
struct Labels {
    ids: HashMap<String, usize>,
}

impl Labels {
    fn id(&mut self, name: &str) -> usize {
        let next = self.ids.len();
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        self.ids.insert(name.to_owned(), next);
        next
    }

    fn label(&mut self, call: &str) -> Label {
        let rule = call.split_once('_').map_or(call, |(rule, _)| rule);
        Label {
            rule: self.id(rule),
            call: self.id(call),
        }
    }

    fn show(&self, label: Label) -> &str {
        self.ids
            .iter()
            .find(|(_, id)| **id == label.call)
            .unwrap()
            .0
    }
}

type Edge = (usize, usize, Label);

fn projection(edges: &[Edge]) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    let mut previous = None;
    edges
        .iter()
        .map(|&(from, to, label)| (from, to, label.rule))
        .filter(move |edge| previous.replace(*edge) != Some(*edge))
}

struct Graph {
    /// In order, so a position means the same state in two equal graphs.
    states: Vec<State>,
    initial: BTreeSet<usize>,
    /// (from, to, rule and arguments), as positions in `states`.
    edges: Vec<Edge>,
}

/// Puts the states in order and renumbers the edges to match.
fn graph(mut states: Vec<State>, initial: Vec<usize>, edges: Vec<Edge>) -> Graph {
    for state in &mut states {
        state.sort_unstable();
    }
    let mut order: Vec<usize> = (0..states.len()).collect();
    order.sort_by(|a, b| states[*a].cmp(&states[*b]));
    let mut place = vec![0; states.len()];
    for (new, old) in order.iter().enumerate() {
        place[*old] = new;
    }
    let mut slots: Vec<Option<State>> = states.into_iter().map(Some).collect();
    let states: Vec<State> = order
        .iter()
        .map(|old| slots[*old].take().unwrap())
        .collect();
    assert!(
        states.windows(2).all(|w| w[0] != w[1]),
        "the same state twice"
    );
    let mut edges: Vec<_> = edges
        .into_iter()
        .map(|(a, b, l)| (place[a], place[b], l))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    Graph {
        states,
        initial: initial.into_iter().map(|i| place[i]).collect(),
        edges,
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

/// The CONSTANTS of a configuration file.
fn constants(config: &str) -> BTreeMap<String, V> {
    let text = std::fs::read_to_string(repo().join("engine/tla").join(config)).unwrap();
    let mut out = BTreeMap::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.split("\\*").next().unwrap().trim();
        match line.split_once('=') {
            _ if line.is_empty() => {}
            // `Name <- Definition`: the value is a definition in the module.
            _ if inside && line.contains("<-") => {
                let (name, definition) = line.split_once("<-").unwrap();
                out.insert(
                    name.trim().to_string(),
                    V::Str(definition.trim().to_string()),
                );
            }
            Some((name, value)) if inside => {
                out.insert(name.trim().to_string(), Parser { src: value }.value());
            }
            _ => inside = line == "CONSTANTS",
        }
    }
    out
}

fn read_dump(dot: &Path, labels: &mut Labels, fields: &mut Fields) -> Graph {
    let mut ids: HashMap<i64, usize> = HashMap::new();
    let mut parsed = HashMap::new();
    let mut states = Vec::new();
    let mut initial = Vec::new();
    let mut edges = Vec::new();
    let mut reader = BufReader::new(std::fs::File::open(dot).unwrap());
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap() == 0 {
            break;
        }
        let Some((id, rest)) = line.trim_end().split_once(' ') else {
            continue;
        };
        let Ok(id) = id.parse::<i64>() else { continue };
        if let Some(rest) = rest.strip_prefix("-> ") {
            let (to, rest) = rest.split_once(' ').unwrap();
            let label = rest
                .strip_prefix("[label=\"")
                .unwrap()
                .split_once('"')
                .unwrap()
                .0;
            let to = to.parse::<i64>().unwrap();
            // `Rest` of the MC wrappers: the run stays at the horizon. It keeps
            // TLC from calling the horizon a deadlock and is no step of the Rust code.
            if label == "Rest" {
                assert_eq!(id, to, "Rest must leave the state unchanged");
                continue;
            }
            edges.push((id, to, labels.label(label)));
        } else if let std::collections::hash_map::Entry::Vacant(entry) = ids.entry(id) {
            if rest.ends_with(",style = filled]") {
                initial.push(states.len());
            }
            entry.insert(states.len());
            // The label ends at its first unescaped quote: warpspec repeats it as a tooltip.
            let src = quoted(rest.strip_prefix("[label=\"").unwrap());
            states.push(parse_state(src, fields, &mut parsed));
        }
    }
    let edges = edges
        .into_iter()
        .map(|(a, b, l)| (ids[&a], ids[&b], l))
        .collect();
    graph(states, initial, edges)
}

/// The text up to the first quote that is not escaped.
fn quoted(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut i = 0;
    while bytes[i] != b'"' {
        i += if bytes[i] == b'\\' { 2 } else { 1 };
    }
    &text[..i]
}

/// Breadth-first search of a Rust state machine. `successors` gives every
/// enabled transition as (concrete call, next state). A step into a state that
/// fails `within` is left out, as the model checker leaves out a step into a
/// state that fails its CONSTRAINT.
fn explore<S: Clone + Eq + std::hash::Hash>(
    start: S,
    labels: &mut Labels,
    successors: impl Fn(&S) -> Vec<(String, S)>,
    within: impl Fn(&S) -> bool,
    mut render: impl FnMut(&S) -> State,
) -> Graph {
    let mut seen = HashMap::from([(start.clone(), 0usize)]);
    let mut queue = VecDeque::from([(start, 0usize)]);
    let mut states = Vec::new();
    let mut edges = Vec::new();
    while let Some((s, from)) = queue.pop_front() {
        assert_eq!(states.len(), from);
        states.push(render(&s));
        for (action, next) in successors(&s) {
            if !within(&next) {
                continue;
            }
            let to = match seen.get(&next) {
                Some(to) => *to,
                None => {
                    let to = seen.len();
                    seen.insert(next.clone(), to);
                    queue.push_back((next, to));
                    to
                }
            };
            edges.push((from, to, labels.label(&action)));
        }
    }
    graph(states, vec![0], edges)
}

fn compare(module: &str, config: &str, labels: &mut Labels, fields: &mut Fields, rust: Graph) {
    let model = cache::with_dump(module, config, |path| read_dump(path, labels, fields));
    // Both vectors are sorted and unique. Only construct difference sets
    // for diagnostics if the comparison fails.
    if model.states != rust.states {
        let (m, r): (BTreeSet<_>, BTreeSet<_>) =
            (model.states.iter().collect(), rust.states.iter().collect());
        for (name, a, b) in [("model", &m, &r), ("Rust", &r, &m)] {
            if let Some(s) = a.difference(b).next() {
                eprintln!(
                    "{} states only in {name}, for example:\n    {}",
                    a.difference(b).count(),
                    fields.show(s)
                );
            }
        }
        panic!("{config}: the model and Rust states differ");
    }
    assert_eq!(
        model.initial, rust.initial,
        "{config}: the initial states differ"
    );
    if model.edges != rust.edges {
        if projection(&model.edges).eq(projection(&rust.edges)) {
            eprintln!("name-only graphs agree, rule arguments differ");
        }
        for (name, a, b) in [
            ("model", &model.edges, &rust.edges),
            ("Rust", &rust.edges, &model.edges),
        ] {
            if let Some(&(from, to, action)) = a.iter().find(|edge| b.binary_search(edge).is_err())
            {
                eprintln!(
                    "transition only in {name}: {}\n    from {}\n    to   {}",
                    labels.show(action),
                    fields.show(&model.states[from]),
                    fields.show(&model.states[to])
                );
            }
        }
        panic!("{config}: the model and Rust transitions differ");
    }
    assert!(
        model.states.len() > 1 && !model.edges.is_empty(),
        "empty graph"
    );
    eprintln!(
        "same graph: {} states, {} transitions ({} with arguments)",
        model.states.len(),
        projection(&model.edges).count(),
        model.edges.len()
    );
}

fn ints(v: &V) -> Vec<i64> {
    match v {
        V::Set(s) => s.iter().map(num).collect(),
        other => panic!("expected a set, found {other:?}"),
    }
}
fn num(v: &V) -> i64 {
    match v {
        V::Int(n) => *n,
        other => panic!("expected a number, found {other:?}"),
    }
}
fn settings(c: &BTreeMap<String, V>) -> account::Settings {
    let flag = |name: &str| c[name] == V::Bool(true);
    account::Settings {
        carry_over_counts: flag("CarryOverCounts"),
        holding_before_surrender: flag("HoldingBeforeSurrender"),
        repurchase_before_surrender: flag("RepurchaseBeforeSurrender"),
        required_rounds_up: flag("RequiredRoundsUp"),
    }
}

// The domains are fixed for one comparison. Memoize the conversion of
// repeated tables by their full rows in domain order.
#[derive(Default)]
struct AccountTables {
    years: HashMap<Vec<account::YearRecord>, u32>,
    lots: HashMap<Vec<u64>, u32>,
}

fn account_variables(
    s: &account::Account,
    years: &[i64],
    keys: &[i64],
    tables: &mut AccountTables,
    f: &mut Fields,
) -> State {
    let rows = years.iter().map(|&y| s.of(y as u32).clone()).collect();
    let year_id = *tables.years.entry(rows).or_insert_with_key(|rows| {
        let per_year = years.iter().zip(rows).map(|(&y, r)| {
            let fields = record([
                ("mass", int(r.mass)),
                ("emissions", int(r.emissions)),
                ("holding", int(r.holding)),
                ("assessment", int(r.assessment)),
                ("grace", V::Bool(r.grace)),
                ("lateCrossing", V::Bool(r.late_crossing)),
                ("specialReturned", int(r.special_returned)),
                ("declared", V::Bool(r.declared)),
                ("verified", int(r.verified)),
                ("surrendered", int(r.surrendered)),
                ("settled", V::Bool(r.settled)),
                ("shortfall", int(r.shortfall)),
                ("flagged", V::Bool(r.flagged)),
                ("holdingBreach", V::Bool(r.holding_breach)),
                ("bought", int(r.bought)),
                ("surrenderedFrom", int(r.surrendered_from)),
                ("repurchased", int(r.repurchased)),
                ("cancelled", int(r.cancelled)),
            ]);
            (int(y), fields)
        });
        f.id("years", V::Map(per_year.collect()))
    });
    let lots = || {
        years
            .iter()
            .flat_map(|&y| keys.iter().map(move |&k| (y, k)))
    };
    let held = lots().map(|(y, k)| s.lot((y as u32, k as u64))).collect();
    let lot_id = *tables.lots.entry(held).or_insert_with_key(|held| {
        let entries = lots()
            .zip(held)
            .map(|((y, k), &n)| (tuple([int(y), int(k)]), int(n)));
        f.id("lots", V::Map(entries.collect()))
    });
    vec![
        f.id("year", int(s.year)),
        f.id("period", text(s.period.as_str())),
        f.id("authorised", V::Bool(s.authorised)),
        year_id,
        lot_id,
        f.id("surrenderedInPeriod", int(s.surrendered_in_period)),
    ]
}

/// A copy of an account configuration under other settings, written under
/// engine/target so that nothing the repository keeps changes. Returns its full path.
fn account_config(base: &str, tag: &str, settings: &[(&str, bool)]) -> String {
    let mut text = std::fs::read_to_string(repo().join("engine/tla").join(base)).unwrap();
    for (name, value) in settings {
        let start = text
            .find(&format!("    {name} = "))
            .unwrap_or_else(|| panic!("{base}: no {name}"));
        let end = start + text[start..].find('\n').unwrap();
        text.replace_range(
            start..end,
            &format!("    {name} = {}", if *value { "TRUE" } else { "FALSE" }),
        );
    }
    let dir = repo().join("engine/target/model-cfg");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}-{tag}.cfg", base.trim_end_matches(".cfg")));
    // Write only on a change, so that a concurrent reader never sees a partial file.
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let part = dir.join(format!(
            "{}.{}",
            path.file_name().unwrap().to_string_lossy(),
            std::process::id()
        ));
        std::fs::write(&part, &text).unwrap();
        std::fs::rename(&part, &path).unwrap();
    }
    path.to_str().unwrap().to_owned()
}

/// `MCNext` of AccountMC.tla under the 8 settings of X1 to X3, as
/// scripts/check-engine.sh checks the properties. X4 cannot change anything
/// with the even emissions of AccountMC.cfg: `account_odd_matches_model` varies it.
#[test]
#[ignore = "slow: cargo test --profile model --test model -- --include-ignored --nocapture"]
fn account_matches_model() {
    let base = bounds("CmpMC.cfg", "AccountMC.cfg");
    let mut configs = Vec::new();
    for x1 in [true, false] {
        for x2 in [true, false] {
            for x3 in [true, false] {
                let tag: String = [x1, x2, x3]
                    .iter()
                    .map(|&b| if b { 'T' } else { 'F' })
                    .collect();
                configs.push(account_config(
                    base,
                    &tag,
                    &[
                        ("CarryOverCounts", x1),
                        ("HoldingBeforeSurrender", x2),
                        ("RepurchaseBeforeSurrender", x3),
                    ],
                ));
            }
        }
    }
    compare_all(&configs);
}

/// Compare each configuration on its own thread: each dump and exploration uses one processor.
fn compare_all(configs: &[String]) {
    std::thread::scope(|s| {
        for config in configs {
            s.spawn(move || account_compare(config));
        }
    });
}

/// An odd emission, so the rounding setting X4 matters, both ways.
#[test]
#[ignore = "slow: cargo test --profile model --test model -- --include-ignored --nocapture"]
fn account_odd_matches_model() {
    let configs: Vec<String> = [true, false]
        .into_iter()
        .map(|x4| {
            account_config(
                bounds("CmpOdd.cfg", "AccountOdd.cfg"),
                if x4 { "T" } else { "F" },
                &[("RequiredRoundsUp", x4)],
            )
        })
        .collect();
    compare_all(&configs);
}

/// Imports whose holding and assessment bases differ from the estimate.
#[test]
#[ignore = "slow: cargo test --profile model --test model -- --include-ignored --nocapture"]
fn account_bases_match_model() {
    account_compare(bounds("CmpBases.cfg", "AccountBases.cfg"));
}

/// Four years, so an ordinary lot (2027) expires and is cancelled in 2029.
#[test]
#[ignore = "slow: cargo test --profile model --test model -- --include-ignored --nocapture"]
fn account_expiry_matches_model() {
    // Four years is 4 million states at the smallest bounds: only with CBAM_GRAPHS=large
    // (check-engine.sh --deep). The expiry rules are in every scenario replay.
    if std::env::var("CBAM_GRAPHS").as_deref() != Ok("large") {
        eprintln!("AccountExpiry.cfg: not compared without CBAM_GRAPHS=large");
        return;
    }
    account_compare("AccountExpiry.cfg");
}

/// Two price keys: a vintage held as two lots.
#[test]
#[ignore = "slow: cargo test --profile model --test model -- --include-ignored --nocapture"]
fn account_keys_match_model() {
    account_compare(bounds("CmpKeys.cfg", "AccountKeys.cfg"));
}

/// The small bounds (engine/tla/Cmp*.cfg) unless CBAM_GRAPHS=large, which compares at the
/// bounds the properties are checked at: about 25 times the states.
fn bounds(small: &'static str, large: &'static str) -> &'static str {
    if std::env::var("CBAM_GRAPHS").as_deref() == Ok("large") {
        large
    } else {
        small
    }
}

/// `MCNext` of AccountMC.tla within the bounds of `config`: a file in
/// engine/tla, or the full path of one written by `account_config`.
fn account_compare(config: &str) {
    let c = constants(config);
    let x = settings(&c);
    let (years, keys) = (ints(&c["Years"]), ints(&c["Keys"]));
    let (mass_lots, emission_lots) = (ints(&c["MassLots"]), ints(&c["EmissionLots"]));
    let (holding_lots, assessment_lots) = (ints(&c["HoldingLots"]), ints(&c["AssessmentLots"]));
    let (max_mass, max_emissions, max_bought) = (
        num(&c["MaxMass"]) as u64,
        num(&c["MaxEmissions"]) as u64,
        num(&c["MaxBought"]) as u64,
    );
    let last_year = *years.last().unwrap() as u32;

    let successors = |s: &account::Account| {
        use account::Action::*;
        let mut actions = vec![Authorise];
        let now = s.of(s.year);
        for &m in &mass_lots {
            for &e in &emission_lots {
                if now.mass + m as u64 <= max_mass && now.emissions + e as u64 <= max_emissions {
                    actions.push(Import {
                        mass_kg: m as u64,
                        emissions: e as u64,
                    });
                    // ImportBasesSome: at least one base differs from the estimate.
                    for &h in &holding_lots {
                        for &a in &assessment_lots {
                            if h != e || a != e {
                                actions.push(ImportBases {
                                    mass_kg: m as u64,
                                    emissions: e as u64,
                                    holding: h as u64,
                                    assessment: a as u64,
                                });
                            }
                        }
                    }
                }
            }
        }
        for &k in &keys {
            for n in 1..=max_bought.saturating_sub(now.bought) {
                for for_2026 in [false, true] {
                    actions.push(Buy {
                        key: k as u64,
                        n,
                        for_2026,
                    });
                }
            }
        }
        for v in 0..=max_emissions {
            actions.push(Declare { verified: v });
        }
        for ((b, k), held) in s.lots() {
            for n in 1..=held {
                for &y in &years {
                    actions.push(Surrender {
                        year: y as u32,
                        bought: b,
                        key: k,
                        n,
                    });
                }
                actions.push(Repurchase {
                    bought: b,
                    key: k,
                    n,
                });
            }
        }
        if s.period != Period::Q4b || s.year < last_year {
            actions.push(Advance);
        }
        let mut out = Vec::new();
        for action in actions {
            if let Ok(t) = s.step(&x, action) {
                t.check(&x)
                    .unwrap_or_else(|p| panic!("{p} after {action:?} from {s:?}"));
                s.check_step(&x, &t)
                    .unwrap_or_else(|p| panic!("{p} for {action:?} from {s:?}"));
                let call = match action {
                    Authorise => "Authorise".to_owned(),
                    ImportBases {
                        mass_kg,
                        emissions,
                        holding,
                        assessment,
                    } => format!("ImportBases_{mass_kg}_{emissions}_{holding}_{assessment}"),
                    Import { mass_kg, emissions } => format!("Import_{mass_kg}_{emissions}"),
                    Buy { key, n, for_2026 } => {
                        format!("{}_{key}_{n}", if for_2026 { "Buy2026" } else { "Buy" })
                    }
                    Declare { verified } => format!("Declare_{verified}"),
                    Surrender {
                        year,
                        bought,
                        key,
                        n,
                    } => format!("Surrender_{year}_{bought}_{key}_{n}"),
                    Repurchase { bought, key, n } => format!("Repurchase_{bought}_{key}_{n}"),
                    Advance => "Advance".to_owned(),
                };
                out.push((call, t));
            }
        }
        out
    };
    let mut fields = Fields::default();
    let mut tables = AccountTables::default();
    let mut labels = Labels::default();
    let rust = explore(
        account::Account::new(),
        &mut labels,
        successors,
        |_| true,
        |s| account_variables(s, &years, &keys, &mut tables, &mut fields),
    );
    compare("AccountMC.tla", config, &mut labels, &mut fields, rust);
}
