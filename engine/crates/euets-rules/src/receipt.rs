//! [verify] reruns a calculation and reports each field that differs.
//! The digest covers the canonical JSON object without its `digest` field.

use std::collections::BTreeMap;

use crate::data::{current_version, data_digest, VERSIONS};
use crate::json::{canonical, obj, parse, Value};
use crate::sha256::sha256_hex;

/// The receipt format's version.
pub const RECEIPT_VERSION: i64 = 1;

/// The engine's name and version, and the build identity (the environment
/// variable `EUETS_BUILD_ID` at compile time, else `unspecified`).
pub fn engine() -> Value {
    obj([
        ("name", Value::str("euets-rules")),
        ("version", Value::str(env!("CARGO_PKG_VERSION"))),
        (
            "build",
            Value::str(option_env!("EUETS_BUILD_ID").unwrap_or("unspecified")),
        ),
    ])
}

/// Makes a receipt for a result.
pub fn make(kind: &str, inputs: Value, result: Value, rows: Vec<String>) -> Value {
    let mut r = BTreeMap::new();
    r.insert("engine".to_string(), engine());
    r.insert(
        "inputs_digest".to_string(),
        Value::str(sha256_hex(canonical(&inputs).as_bytes())),
    );
    r.insert("inputs".to_string(), inputs);
    r.insert("kind".to_string(), Value::str(kind));
    r.insert("receipt_version".to_string(), Value::int(RECEIPT_VERSION));
    r.insert("result".to_string(), result);
    // Where each input value comes from, and what the result read
    // (python/COST.md, "Provenance"): every input of a cost is the caller's
    // own figure, and the rule data (default values, benchmarks, factors)
    // is the Commission's public law.
    let tag = |source: &str, licence: &str| {
        obj([
            ("licence", Value::str(licence)),
            ("source", Value::str(source)),
        ])
    };
    r.insert("sources".to_string(), obj([("", tag("user", "user"))]));
    r.insert(
        "provenance".to_string(),
        Value::Arr(vec![tag("commission", "public"), tag("user", "user")]),
    );
    r.insert(
        "rules".to_string(),
        obj([
            ("version", Value::str(current_version().id)),
            ("digest", Value::str(data_digest())),
            (
                "rows",
                Value::Arr(rows.into_iter().map(Value::Str).collect()),
            ),
        ]),
    );
    let digest = sha256_hex(canonical(&Value::Obj(r.clone())).as_bytes());
    r.insert("digest".to_string(), Value::str(digest));
    Value::Obj(r)
}

fn mismatch(field: &str, receipt: Option<&Value>, recomputed: Option<&Value>, note: &str) -> Value {
    let show = |v: Option<&Value>| v.map_or(Value::Null, |v| Value::str(canonical(v)));
    obj([
        ("field", Value::str(field)),
        ("receipt", show(receipt)),
        ("recomputed", show(recomputed)),
        ("note", Value::str(note)),
    ])
}

fn report(ok: bool, mismatches: Vec<Value>, extra: Vec<(&str, Value)>) -> Value {
    let mut m = BTreeMap::new();
    m.insert("ok".to_string(), Value::Bool(ok));
    m.insert("mismatches".to_string(), Value::Arr(mismatches));
    for (k, v) in extra {
        m.insert(k.to_string(), v);
    }
    Value::Obj(m)
}

/// Checks a receipt (JSON text) by rerunning it. Returns `{"ok", "mismatches", ...}`:
/// each mismatch names the field (`inputs`, `inputs_digest`, `kind`,
/// `rules.version`, `rules.digest`, `rules.rows`, `result.<name>`,
/// `engine.<name>`, `digest`) with both values.
pub fn verify(text: &str) -> Value {
    let receipt = match parse(text) {
        Ok(v @ Value::Obj(_)) => v,
        Ok(_) => {
            return report(
                false,
                vec![mismatch(
                    "receipt",
                    None,
                    None,
                    "a receipt is a JSON object",
                )],
                vec![],
            )
        }
        Err(e) => {
            return report(
                false,
                vec![mismatch("receipt", None, None, &format!("not JSON: {e}"))],
                vec![],
            )
        }
    };
    let mut out = Vec::new();
    let field = |k: &str| receipt.get(k);

    if field("receipt_version") != Some(&Value::int(RECEIPT_VERSION)) {
        out.push(mismatch(
            "receipt_version",
            field("receipt_version"),
            Some(&Value::int(RECEIPT_VERSION)),
            "this library reads receipt version 1",
        ));
        return report(false, out, vec![]);
    }

    // The rule-data version: rerun against it if carried.
    let version = receipt
        .get("rules")
        .and_then(|r| r.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !VERSIONS.iter().any(|v| v.id == version) {
        out.push(mismatch(
            "rules.version",
            receipt.get("rules").and_then(|r| r.get("version")),
            Some(&Value::str(current_version().id)),
            "this library does not carry that rule-data version; verify with a release that does",
        ));
        return report(
            false,
            out,
            vec![
                ("needs_rule_version", Value::str(version)),
                (
                    "carried_rule_versions",
                    Value::Arr(VERSIONS.iter().map(|v| Value::str(v.id)).collect()),
                ),
            ],
        );
    }
    // Only one version is carried so far; with several, the rerun would select it here.

    let inputs = field("inputs").cloned().unwrap_or(Value::Null);
    let given_inputs_digest = field("inputs_digest");
    let inputs_digest = Value::str(sha256_hex(canonical(&inputs).as_bytes()));
    let inputs_hold = given_inputs_digest == Some(&inputs_digest);

    let kind = field("kind").and_then(Value::as_str).unwrap_or("");
    let fresh = match crate::rerun(kind, &inputs) {
        Some(Ok(fresh)) => fresh,
        Some(Err(e)) => {
            // Inputs that still match their digest were accepted when the
            // receipt was made: the kind is what changed.
            let name = if inputs_hold { "kind" } else { "inputs" };
            out.push(mismatch(
                name,
                if inputs_hold {
                    field("kind")
                } else {
                    Some(&inputs)
                },
                None,
                &format!("the rerun refuses the inputs under this kind: {e}"),
            ));
            return report(false, out, vec![]);
        }
        None => {
            out.push(mismatch(
                "kind",
                field("kind"),
                None,
                "not a kind of receipt this crate reruns (cbam_cost, cbam_exporter_row); the Python library's euets.verify reruns the others",
            ));
            return report(false, out, vec![]);
        }
    };

    compare_fresh(&receipt, &fresh, version)
}

/// Add version and digests to an external receipt and return canonical JSON.
/// If the rule digest is absent, hash the canonical `{rows, version}` object.
pub fn seal_json(text: &str) -> String {
    let mut r = match parse(text) {
        Ok(Value::Obj(m)) => m,
        Ok(_) => return canonical(&obj([("error", Value::str("a receipt is a JSON object"))])),
        Err(e) => return canonical(&obj([("error", Value::str(format!("not JSON: {e}")))])),
    };
    r.remove("digest");
    let inputs = r.get("inputs").cloned().unwrap_or(Value::Null);
    r.insert(
        "inputs_digest".to_string(),
        Value::str(sha256_hex(canonical(&inputs).as_bytes())),
    );
    r.insert("receipt_version".to_string(), Value::int(RECEIPT_VERSION));
    if let Some(Value::Obj(rules)) = r.get_mut("rules") {
        if !rules.contains_key("digest") {
            let mut named = rules.clone();
            named.retain(|k, _| k == "rows" || k == "version");
            rules.insert(
                "digest".to_string(),
                Value::str(sha256_hex(canonical(&Value::Obj(named)).as_bytes())),
            );
        }
    }
    let digest = sha256_hex(canonical(&Value::Obj(r.clone())).as_bytes());
    r.insert("digest".to_string(), Value::str(digest));
    canonical(&Value::Obj(r))
}

/// Verifies a receipt against a fresh receipt the caller made by rerunning
/// its inputs (both JSON text), for kinds this crate cannot rerun itself.
/// The report is the one [verify] gives.
pub fn compare_json(given: &str, fresh: &str) -> String {
    let (receipt, fresh) = match (parse(given), parse(fresh)) {
        (Ok(g @ Value::Obj(_)), Ok(f @ Value::Obj(_))) => (g, f),
        _ => {
            return canonical(&report(
                false,
                vec![mismatch(
                    "receipt",
                    None,
                    None,
                    "a receipt is a JSON object",
                )],
                vec![],
            ))
        }
    };
    if receipt.get("receipt_version") != Some(&Value::int(RECEIPT_VERSION)) {
        return canonical(&report(
            false,
            vec![mismatch(
                "receipt_version",
                receipt.get("receipt_version"),
                Some(&Value::int(RECEIPT_VERSION)),
                "this library reads receipt version 1",
            )],
            vec![],
        ));
    }
    let version = receipt
        .get("rules")
        .and_then(|r| r.get("version"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    canonical(&compare_fresh(&receipt, &fresh, &version))
}

/// Every field of a fresh receipt against the given one; both digests recomputed.
fn compare_fresh(receipt: &Value, fresh: &Value, version: &str) -> Value {
    let mut out = Vec::new();
    let field = |k: &str| receipt.get(k);
    let inputs = field("inputs").cloned().unwrap_or(Value::Null);
    let given_inputs_digest = field("inputs_digest");
    let inputs_digest = Value::str(sha256_hex(canonical(&inputs).as_bytes()));
    let inputs_hold = given_inputs_digest == Some(&inputs_digest);
    // Every field of the fresh receipt against the given one.
    let digest_ok = {
        let mut without = receipt.clone();
        if let Value::Obj(m) = &mut without {
            m.remove("digest");
        }
        field("digest") == Some(&Value::str(sha256_hex(canonical(&without).as_bytes())))
    };
    let mut engine_differs = Vec::new();
    for (k, fresh_v) in match &fresh {
        Value::Obj(m) => m.iter(),
        _ => unreachable!(),
    } {
        if k == "digest" || k == "inputs" {
            continue;
        }
        if k == "inputs_digest" {
            continue;
        }
        let given = field(k);
        match (given, fresh_v) {
            (Some(Value::Obj(g)), Value::Obj(f)) => {
                let keys: std::collections::BTreeSet<&String> = g.keys().chain(f.keys()).collect();
                for sub in keys {
                    if g.get(sub) != f.get(sub) {
                        let name = format!("{k}.{sub}");
                        if k == "engine" {
                            engine_differs.push((name, g.get(sub).cloned(), f.get(sub).cloned()));
                        } else {
                            out.push(mismatch(
                                &name,
                                g.get(sub),
                                f.get(sub),
                                "differs from the rerun",
                            ));
                        }
                    }
                }
            }
            _ => {
                if given != Some(fresh_v) {
                    out.push(mismatch(k, given, Some(fresh_v), "differs from the rerun"));
                }
            }
        }
    }
    // An input changed after issue changes the rerun's result; a changed
    // inputs_digest alone does not.
    if !inputs_hold {
        let results_differ = out.iter().any(|m| {
            m.get("field")
                .and_then(Value::as_str)
                .is_some_and(|f| f.starts_with("result") || f.starts_with("rules"))
        });
        let (name, note) = if results_differ {
            ("inputs", "the inputs do not match inputs_digest and give a different result: an input was changed after the receipt was made")
        } else {
            ("inputs_digest", "inputs_digest does not match the inputs, which give the recorded result: the digest was changed")
        };
        out.insert(
            0,
            mismatch(name, given_inputs_digest, Some(&inputs_digest), note),
        );
    }
    // A receipt from another engine version verifies if everything else matches;
    // a changed engine field in a receipt whose digest no longer holds is named.
    let mut notes = Vec::new();
    for (name, g, f) in engine_differs {
        if digest_ok {
            notes.push(Value::str(format!(
                "{name} was {} when the receipt was made; this library is {}",
                g.map_or("absent".into(), |v| canonical(&v)),
                f.map_or("absent".into(), |v| canonical(&v))
            )));
        } else {
            out.push(mismatch(
                &name,
                g.as_ref(),
                f.as_ref(),
                "differs, and the receipt's digest does not hold",
            ));
        }
    }
    if !digest_ok {
        let mut without = receipt.clone();
        if let Value::Obj(m) = &mut without {
            m.remove("digest");
        }
        out.push(mismatch(
            "digest",
            field("digest"),
            Some(&Value::str(sha256_hex(canonical(&without).as_bytes()))),
            "the digest does not match the receipt's other fields",
        ));
    }
    let ok = out.is_empty();
    report(
        ok,
        out,
        vec![
            ("rule_version", Value::str(version)),
            ("notes", Value::Arr(notes)),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = r#"{"kind":"price","inputs":{"fixed":80.0},"result":{"pv":53963.437921938465},"rules":{"version":"euets-pricing-1","rows":["cbam-weekly-2027"]},"engine":{"name":"euets","version":"0.1.0","build":"unspecified"}}"#;

    #[test]
    fn sealed_float_text_and_field_diffs() {
        let sealed = seal_json(BODY);
        assert!(sealed.contains(r#""pv":53963.437921938465"#));
        let value = parse(&sealed).unwrap();
        let inputs = value.get("inputs").unwrap();
        assert_eq!(
            value.get("inputs_digest"),
            Some(&Value::str(sha256_hex(canonical(inputs).as_bytes())))
        );
        let same = parse(&compare_json(&sealed, &sealed)).unwrap();
        assert_eq!(same.get("ok"), Some(&Value::Bool(true)));
        let changed = sealed.replace("53963.437921938465", "53964.437921938465");
        let report = compare_json(&changed, &sealed);
        assert!(report.contains(r#""field":"result.pv""#), "{report}");
        assert!(report.contains(r#""field":"digest""#), "{report}");
    }
}
