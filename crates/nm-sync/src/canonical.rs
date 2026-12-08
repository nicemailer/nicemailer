//! Canonical JSON: object keys sorted, no spaces
//! (`synchronisation-configuration.md`, section 5). Two Macs that hold the
//! same value write the same bytes, so the tie-break of the merge, which
//! compares these bytes, gives the same winner everywhere.
//!
//! `serde_json` already sorts keys when its `preserve_order` feature is off,
//! but a feature is shared by the whole build (Cargo unifies features): if
//! another crate turned it on one day, the order would silently become the
//! insertion order. Writing the keys sorted here does not depend on it.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;

/// `value` in canonical JSON.
pub fn to_string(value: &Value) -> String {
    let mut out = String::new();
    write(&mut out, value);
    out
}

/// Serializes an already-sorted `BTreeMap` of top-level sections without
/// cloning it into a `serde_json::Value`.
pub(crate) fn btree_to_string(sections: &BTreeMap<String, Value>) -> String {
    let mut out = String::new();
    out.push('{');
    for (i, (k, v)) in sections.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_string(&mut out, k);
        out.push(':');
        write(&mut out, v);
    }
    out.push('}');
    out
}

/// Length of `s` serialized as a JSON string, quotes included, without
/// allocating.
pub(crate) fn string_len(s: &str) -> usize {
    let mut len = 2; // surrounding quotes
    for c in s.chars() {
        len += match c {
            '"' | '\\' | '\x08' | '\x0c' | '\n' | '\r' | '\t' => 2,
            c if (c as u32) < 0x20 => 6, // `\u00xx`
            c => c.len_utf8(),
        };
    }
    len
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
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        // Numbers have one spelling in serde_json.
        Value::Number(n) => {
            let _ = write!(out, "{n}");
        }
    }
}

fn push_string(out: &mut String, s: &str) {
    // Escaping matching serde_json directly into `out`, avoiding two heap
    // allocations per key/string on an 8 MiB stock.
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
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

    #[test]
    fn string_escaping_and_len_match_serde_json() {
        for s in ["", "abc", "é\"\\\n\r\t\x08\x0c\x00\x1f", "café ☕"] {
            let expected = serde_json::to_string(s).unwrap();
            let mut got = String::new();
            push_string(&mut got, s);
            assert_eq!(got, expected);
            assert_eq!(string_len(s), expected.len());
        }
    }
}
