//! Property tests of the merge (`synchronisation-configuration.md`,
//! section 5): on random documents, the merge is commutative, associative
//! and idempotent, so every Mac ends with the same configuration whatever
//! the order in which it reads the messages, and rereading one changes
//! nothing.
//!
//! The documents are drawn from small sets of keys, dates, values and
//! authors on purpose: collisions and ties, where a merge can go wrong,
//! are then frequent.
//!
//! Rust note: `proptest!` turns each `fn` into a test that runs it on many
//! random inputs drawn from the strategies after `in`; when one fails, it
//! shrinks the input to a smallest failing case before reporting it.

use nm_sync::document::{EntryPath, section};
use nm_sync::merge::{merge, merge_all};
use nm_sync::split::split;
use nm_sync::Document;
use proptest::prelude::*;
use serde_json::{Value, json};

fn author() -> impl Strategy<Value = Option<&'static str>> {
    prop::option::of(prop::sample::select(vec!["alice", "bob"]))
}

fn by() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["app", "cli"])
}

fn attribute_change() -> impl Strategy<Value = (usize, &'static str, Value, i64, &'static str, Option<&'static str>)> {
    (
        0..3usize,
        prop::sample::select(vec!["screening", "auth_policy", "mood"]),
        prop::sample::select(vec![json!(null), json!("inbox"), json!("banned"), json!("required")]),
        1..4i64,
        by(),
        author(),
    )
}

fn block_change() -> impl Strategy<Value = (usize, usize, Option<Value>, i64, &'static str, Option<&'static str>)> {
    (
        0..3usize,
        0..3usize,
        prop::option::of(prop::sample::select(vec![
            json!({"name": "Client"}),
            json!({"name": "Client", "color": "#3b82f6"}),
            json!({"name": "VIP", "extra": [1, 2]}),
            json!({"member": true}),
        ])),
        1..4i64,
        by(),
        author(),
    )
}

/// A random document: addresses, tags, members of two groups, and an
/// unknown section of each shape.
fn document() -> impl Strategy<Value = Document> {
    (prop::collection::vec(attribute_change(), 0..6), prop::collection::vec(block_change(), 0..6)).prop_map(|(attrs, blocks)| {
        let mut doc = Document::new();
        for (i, (key, name, value, at, by, author)) in attrs.into_iter().enumerate() {
            let sect = if i % 2 == 0 { section::ADDRESSES } else { "layout" };
            doc.set_attribute(sect, &format!("k{key}@x.example"), name, value, at, by, author);
        }
        for (i, (group, key, value, at, by, author)) in blocks.into_iter().enumerate() {
            let path = match i % 3 {
                0 => EntryPath::new(section::TAGS, &format!("t{key}")),
                1 => EntryPath::member(&format!("g_000000000000000{group}"), &format!("m{key}@x.example")),
                _ => EntryPath::new("shortcuts", &format!("s{key}")),
            };
            doc.set_block(&path, value, at, by, author);
        }
        doc
    })
}

fn merged(a: &Document, b: &Document) -> Document {
    let mut out = a.clone();
    merge(&mut out, b);
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn merge_is_commutative(a in document(), b in document()) {
        prop_assert_eq!(merged(&a, &b).to_json(), merged(&b, &a).to_json());
    }

    #[test]
    fn merge_is_associative(a in document(), b in document(), c in document()) {
        prop_assert_eq!(merged(&merged(&a, &b), &c).to_json(), merged(&a, &merged(&b, &c)).to_json());
    }

    #[test]
    fn merge_is_idempotent(a in document(), b in document()) {
        prop_assert_eq!(merged(&a, &a).to_json(), a.to_json());
        let ab = merged(&a, &b);
        prop_assert_eq!(merged(&ab, &b).to_json(), ab.to_json());
    }

    #[test]
    fn any_order_of_many_messages_gives_the_same_stock(docs in prop::collection::vec(document(), 1..6), seed in any::<u64>()) {
        let forward = merge_all(&docs);
        let mut shuffled: Vec<&Document> = docs.iter().collect();
        // A cheap deterministic shuffle from the seed.
        let n = shuffled.len();
        for i in (1..n).rev() {
            shuffled.swap(i, (seed.rotate_left(i as u32) % (i as u64 + 1)) as usize);
        }
        prop_assert_eq!(merge_all(shuffled).to_json(), forward.to_json());
    }

    #[test]
    fn split_pieces_merge_back(a in document(), max_entries in 1..5usize) {
        let pieces = split(&a, max_entries, 64 * 1024).unwrap();
        prop_assert!(pieces.iter().all(|p| p.entry_count() <= max_entries));
        prop_assert_eq!(merge_all(&pieces).to_json(), a.to_json());
    }
}
