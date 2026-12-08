//! The merge of two documents (`synchronisation-configuration.md`,
//! section 5).
//!
//! Each entry, and each attribute of an address or a domain, is merged on
//! its own: the most recent wins. At equal dates, the greater value wins,
//! compared on its canonical JSON with `null` the smallest; then the greater
//! author, then the greater source, then the greater whole entry. These
//! last keys mean nothing; they only make the order total, so that two
//! different entries are never "equal" and the winner never depends on
//! which one came first.
//!
//! Picking the greatest under a total order is what makes the merge safe to
//! repeat in any order: `merge(a, b) = merge(b, a)`, `merge(merge(a, b), c)
//! = merge(a, merge(b, c))`, and `merge(a, a) = a` (the property tests in
//! `tests/merge.rs`). This is why a Mac can reread a stock at any time, and
//! why two stocks may live side by side.

use serde_json::{Map, Value};

use crate::canonical;
use crate::document::{Document, Shape, attribute_groups, entry_is_block, shape};

/// The order of two versions of an entry or an attribute: the tuple is
/// compared field by field, the first difference decides.
///
/// Rust note: `#[derive(PartialOrd, Ord)]` on a struct compares its fields
/// in declaration order, like a tuple.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    /// Block entries (`at` present) sort above non-block entries when a
    /// malformed unchecked unknown section mixes both shapes, keeping
    /// `merge` associative even before `check` runs.
    is_block: bool,
    at: i64,
    /// `false` for `null` (or missing): a tombstone loses a tie.
    present: bool,
    value: String,
    author: String,
    by: String,
    whole: String,
}

fn text(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or_default().to_string()
}

fn rank(is_block: bool, at: Option<&Value>, value: Option<&Value>, author: Option<&Value>, by: Option<&Value>, whole: String) -> Rank {
    let value = value.unwrap_or(&Value::Null);
    Rank {
        is_block,
        // A missing or non-integer date sorts first: such an entry is
        // refused by the checks anyway, this only keeps the order total.
        at: at.and_then(Value::as_i64).unwrap_or(i64::MIN),
        present: !value.is_null(),
        value: canonical::to_string(value),
        author: text(author),
        by: text(by),
        whole,
    }
}

fn block_rank(entry: &Value) -> Rank {
    let whole = canonical::to_string(entry);
    match entry.as_object() {
        Some(m) => rank(m.contains_key("at"), m.get("at"), m.get("value"), m.get("author"), m.get("by"), whole),
        None => rank(false, None, None, None, None, whole),
    }
}

fn attribute_rank(base: &str, keys: &[(&String, &Value)]) -> Rank {
    let get = |name: String| keys.iter().find(|(k, _)| **k == name).map(|(_, v)| *v);
    let whole: Map<String, Value> = keys.iter().map(|(k, v)| ((*k).clone(), (*v).clone())).collect();
    rank(
        false,
        get(format!("{base}_at")),
        get(base.to_string()),
        get(format!("{base}_author")),
        get(format!("{base}_by")),
        canonical::to_string(&Value::Object(whole)),
    )
}

/// Whether a received version `(at, value)` beats the local one, by the
/// same order as the merge, minus the author and the source: a Mac compares
/// a received entry with what its database holds, which records neither.
/// They only break ties between equal values, where nothing would change.
/// `local_at` is `None` for an entry never set here: anything beats it.
pub fn newer(at: i64, value: &Value, local_at: Option<i64>, local_value: &Value) -> bool {
    let Some(local_at) = local_at else { return true };
    let key = |at: i64, v: &Value| (at, !v.is_null(), canonical::to_string(v));
    key(at, value) > key(local_at, local_value)
}

/// Merges `other` into `doc`.
pub fn merge(doc: &mut Document, other: &Document) {
    for (name, theirs) in other.sections() {
        match doc.section_mut(name) {
            None => doc.insert_section(name, theirs.clone()),
            Some(ours) => merge_section(name, ours, theirs),
        }
    }
}

/// The merge of several documents, in any order.
pub fn merge_all<'a>(docs: impl IntoIterator<Item = &'a Document>) -> Document {
    let mut out = Document::new();
    for d in docs {
        merge(&mut out, d);
    }
    out
}

fn merge_section(name: &str, ours: &mut Value, theirs: &Value) {
    let (Value::Object(ours_map), Some(theirs_map)) = (&mut *ours, theirs.as_object()) else {
        keep_greater(ours, theirs);
        return;
    };
    for (key, t) in theirs_map {
        let Some(o) = ours_map.get_mut(key) else {
            ours_map.insert(key.clone(), t.clone());
            continue;
        };
        if shape(name) == Some(Shape::NestedBlock) {
            // `group_members`: one more level, then blocks.
            match (&mut *o, t.as_object()) {
                (Value::Object(o_members), Some(t_members)) => {
                    for (address, te) in t_members {
                        match o_members.get_mut(address) {
                            Some(oe) => merge_block(oe, te),
                            None => {
                                o_members.insert(address.clone(), te.clone());
                            }
                        }
                    }
                }
                _ => keep_greater(o, t),
            }
        } else {
            merge_entry(name, o, t);
        }
    }
}

fn merge_entry(section: &str, ours: &mut Value, theirs: &Value) {
    if entry_is_block(section, ours) || entry_is_block(section, theirs) {
        merge_block(ours, theirs);
        return;
    }
    match (&mut *ours, theirs.as_object()) {
        (Value::Object(o), Some(t)) => merge_attributes(o, t),
        _ => keep_greater(ours, theirs),
    }
}

fn merge_block(ours: &mut Value, theirs: &Value) {
    if block_rank(theirs) > block_rank(ours) {
        *ours = theirs.clone();
    }
}

/// Attribute by attribute: each attribute, with its `_at`, `_by` and
/// `_author`, comes from whichever side wins it.
fn merge_attributes(ours: &mut Map<String, Value>, theirs: &Map<String, Value>) {
    // Rust note: the groups borrow `ours`, which is changed below; the
    // winners are first collected (cloned) so the borrow ends before.
    let mut wins: Vec<(String, Vec<(String, Value)>)> = Vec::new();
    {
        let our_groups = attribute_groups(ours);
        for (base, their_keys) in attribute_groups(theirs) {
            let won = match our_groups.get(base) {
                None => true,
                Some(our_keys) => attribute_rank(base, &their_keys) > attribute_rank(base, our_keys),
            };
            if won {
                wins.push((base.to_string(), their_keys.iter().map(|(k, v)| ((*k).clone(), (*v).clone())).collect()));
            }
        }
    }
    for (base, keys) in wins {
        ours.retain(|k, _| crate::document::attribute_base(k) != base);
        ours.extend(keys);
    }
}

/// For anything malformed (a section or a group that is not an object):
/// the greater canonical JSON, a choice that only has to be the same
/// everywhere.
fn keep_greater(ours: &mut Value, theirs: &Value) {
    if canonical::to_string(theirs) > canonical::to_string(ours) {
        *ours = theirs.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{EntryPath, section};
    use serde_json::json;

    fn address(doc: &Document) -> Value {
        doc.entry(&EntryPath::new(section::ADDRESSES, "a@x.example")).cloned().unwrap()
    }

    #[test]
    fn each_attribute_comes_from_its_most_recent_side() {
        let mut a = Document::new();
        a.set_attribute(section::ADDRESSES, "a@x.example", "screening", json!("newsletter"), 20, "app", Some("alice"));
        a.set_attribute(section::ADDRESSES, "a@x.example", "auth_policy", json!("auto"), 5, "app", Some("alice"));
        let mut b = Document::new();
        b.set_attribute(section::ADDRESSES, "a@x.example", "screening", json!("inbox"), 10, "cli", Some("bob"));
        b.set_attribute(section::ADDRESSES, "a@x.example", "auth_policy", json!("required"), 15, "cli", Some("bob"));
        merge(&mut a, &b);
        let e = address(&a);
        assert_eq!(e["screening"], "newsletter");
        assert_eq!(e["screening_author"], "alice");
        assert_eq!(e["auth_policy"], "required");
        assert_eq!(e["auth_policy_by"], "cli");
        assert_eq!(e["auth_policy_author"], "bob");
    }

    #[test]
    fn at_equal_dates_a_tombstone_loses_and_values_then_authors_decide() {
        let tag = EntryPath::new(section::TAGS, "client");
        let mut a = Document::new();
        a.set_block(&tag, None, 10, "app", Some("zoe"));
        let mut b = Document::new();
        b.set_block(&tag, Some(json!({"name": "Client"})), 10, "app", Some("amy"));
        let mut ab = a.clone();
        merge(&mut ab, &b);
        assert_eq!(ab.entry(&tag).unwrap()["value"]["name"], "Client");

        let mut c = Document::new();
        c.set_block(&tag, Some(json!({"name": "Client"})), 10, "app", Some("bob"));
        let mut bc = b.clone();
        merge(&mut bc, &c);
        assert_eq!(bc.entry(&tag).unwrap()["author"], "bob");
    }

    #[test]
    fn a_received_version_beats_an_older_or_smaller_one() {
        assert!(newer(5, &json!("inbox"), None, &Value::Null));
        assert!(newer(5, &json!("inbox"), Some(0), &json!("inbox")));
        assert!(newer(5, &json!("inbox"), Some(4), &json!("banned")));
        assert!(!newer(5, &json!("inbox"), Some(6), &json!("banned")));
        assert!(newer(5, &json!("inbox"), Some(5), &Value::Null));
        assert!(!newer(5, &Value::Null, Some(5), &json!("inbox")));
        assert!(!newer(5, &json!("inbox"), Some(5), &json!("inbox")));
    }

    #[test]
    fn unknown_sections_and_fields_survive() {
        let a = Document::from_json(
            br#"{"addresses":{"a@x.example":{"screening":"inbox","screening_at":1,"screening_by":"app","mood":"calm","mood_at":3}},
                 "shortcuts":{"k":{"value":{"key":"x"},"at":4,"by":"app","extra":1}},
                 "layout":{"panel":{"width":300,"width_at":2}}}"#,
        )
        .unwrap();
        let b = Document::from_json(br#"{"layout":{"panel":{"width":200,"width_at":1,"height":9,"height_at":1}}}"#).unwrap();
        let mut m = a.clone();
        merge(&mut m, &b);
        let json = m.to_json();
        assert!(json.contains(r#""mood":"calm""#), "{json}");
        assert!(json.contains(r#""extra":1"#), "{json}");
        assert!(json.contains(r#""width":300"#), "{json}");
        assert!(json.contains(r#""height":9"#), "{json}");
    }
}
