//! Canonical JSON: object keys sorted, no spaces
//! (`synchronisation-configuration.md`, section 5). Two Macs that hold the
//! same value write the same bytes, so the tie-break of the merge, which
//! compares these bytes, gives the same winner everywhere.
//!
//! `serde_json` already sorts keys when its `preserve_order` feature is off,
//! but a feature is shared by the whole build (Cargo unifies features): if
//! another crate turned it on one day, the order would silently become the
//! insertion order. Writing the keys sorted here does not depend on it.

use serde_json::Value;

/// `value` in canonical JSON.
pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

fn write(out: &mut String, value: &Value) {
    match value {
        Value::Object(map) => {
            // Rust note: `collect::<Vec<_>>()` gathers the borrowed pairs so
            // they can be sorted; nothing is copied but the references.
            let mut pairs: Vec<(&String, &Value)> = map.iter().collect();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (k, v)) in pairs.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                push_string(out, k);
                out.push(':');
                write(out, v);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(out, v);
            }
            out.push(']');
        }
        Value::String(s) => push_string(out, s),
        // Numbers, booleans and null have one spelling in serde_json.
        other => out.push_str(&other.to_string()),
    }
}

fn push_string(out: &mut String, s: &str) {
    // Escaping as serde_json does it: the same input gives the same bytes.
    out.push_str(&Value::String(s.to_string()).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_are_sorted_at_every_level() {
        let v = json!({"b": 1, "a": {"d": [1, {"z": null, "y": true}], "c": "é\"x"}});
        assert_eq!(to_string(&v), r#"{"a":{"c":"é\"x","d":[1,{"y":true,"z":null}]},"b":1}"#);
    }
}
