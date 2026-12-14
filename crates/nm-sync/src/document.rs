//! The JSON document of a sync message (`synchronisation-configuration.md`,
//! section 4, "Format du JSON").
//!
//! A document is a table of sections (`addresses`, `tags`…), each a table
//! of entries. Entries come in two shapes:
//!
//! - **attributes** (`addresses`, `domains`): each attribute `foo` of the
//!   entry goes with `foo_at` (its date), `foo_by` (the source that changed
//!   it) and, in a stock, `foo_author`; two Macs may change two attributes
//!   of one address, and both changes are kept;
//! - **block** (every other section): `{"value": …, "at": …, "by": …,
//!   "author": …}`, the whole `value` replaced at once.
//!
//! `group_members` has one more level: group key, then address.
//!
//! A section this version does not know is read the same way, one level of
//! entries: an entry that has `at` is a block, any other one is a set of
//! attributes. This is the rule every future section must follow, so that
//! an older Mac merges it correctly without understanding it.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::canonical;

/// The names of the sections this version knows.
pub mod section {
    pub const ADDRESSES: &str = "addresses";
    pub const DOMAINS: &str = "domains";
    pub const FOLDER_ROLES: &str = "folder_roles";
    pub const TAGS: &str = "tags";
    pub const GROUPS: &str = "groups";
    pub const GROUP_MEMBERS: &str = "group_members";
    pub const THREAD_TITLES: &str = "thread_titles";

    /// Every known section, in the order of the spec.
    pub const ALL: [&str; 7] = [ADDRESSES, DOMAINS, FOLDER_ROLES, TAGS, GROUPS, GROUP_MEMBERS, THREAD_TITLES];
}

/// The attributes this version knows, per attribute section. The JSON name
/// of the forced sender kind is `sender_kind`; in the database it is
/// `address.sender_kind_user`.
pub mod attribute {
    pub const SCREENING: &str = "screening";
    pub const AUTH_POLICY: &str = "auth_policy";
    pub const SENDER_KIND: &str = "sender_kind";
    /// `true`: the core of the author accepted this address by itself,
    /// because the user wrote to it. A fact, not a decision: it never
    /// competes with `screening`, whatever the dates (section 5, "Décisions
    /// automatiques"). An attribute of its own, and not a `screening` dated
    /// 0: a version that does not know it refuses a date 0 and its
    /// compaction would erase the entry, while it carries an unknown
    /// attribute along.
    pub const CORRESPONDENT: &str = "correspondent";
}

/// How the entries of a section merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Attribute by attribute (`addresses`, `domains`).
    Attributes,
    /// The whole entry at once.
    Block,
    /// Blocks, one level deeper (`group_members`: group, then address).
    NestedBlock,
}

/// The shape of a known section; `None` for an unknown one, whose entries
/// are told apart one by one ([`entry_is_block`]).
pub fn shape(section: &str) -> Option<Shape> {
    match section {
        section::ADDRESSES | section::DOMAINS => Some(Shape::Attributes),
        section::GROUP_MEMBERS => Some(Shape::NestedBlock),
        s if section::ALL.contains(&s) => Some(Shape::Block),
        _ => None,
    }
}

/// Whether an entry of `section` merges as a block.
pub fn entry_is_block(section: &str, entry: &Value) -> bool {
    match shape(section) {
        Some(Shape::Attributes) => false,
        Some(_) => true,
        None => entry.get("at").is_some(),
    }
}

/// The attribute a key of an attribute entry belongs to: `screening_at`,
/// `screening_by` and `screening_author` all belong to `screening`. An
/// attribute name therefore never ends with `_at`, `_by` or `_author`.
pub fn attribute_base(key: &str) -> &str {
    for suffix in ["_author", "_at", "_by"] {
        if let Some(base) = key.strip_suffix(suffix)
            && !base.is_empty()
        {
            return base;
        }
    }
    key
}

/// The keys of an attribute entry, gathered by attribute.
///
/// Rust note: the returned strings and values are borrowed from `entry`
/// (the compiler infers that their lifetime is the one of `entry`): they
/// live as long as it does, nothing is copied.
pub fn attribute_groups(entry: &Map<String, Value>) -> BTreeMap<&str, Vec<(&String, &Value)>> {
    let mut groups: BTreeMap<&str, Vec<(&String, &Value)>> = BTreeMap::new();
    for (k, v) in entry {
        groups.entry(attribute_base(k)).or_default().push((k, v));
    }
    groups
}

/// Where an entry sits in a document.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryPath {
    pub section: String,
    /// The group key, for `group_members` only.
    pub group: Option<String>,
    pub key: String,
}

impl EntryPath {
    pub fn new(section: &str, key: &str) -> Self {
        EntryPath { section: section.to_string(), group: None, key: key.to_string() }
    }

    pub fn member(group: &str, address: &str) -> Self {
        EntryPath { section: section::GROUP_MEMBERS.to_string(), group: Some(group.to_string()), key: address.to_string() }
    }
}

impl std::fmt::Display for EntryPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.group {
            Some(g) => write!(f, "{}/{}/{}", self.section, g, self.key),
            None => write!(f, "{}/{}", self.section, self.key),
        }
    }
}

/// A sync document. Sections are kept as JSON so that unknown ones, and
/// unknown fields in known ones, are written back as they came.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    sections: BTreeMap<String, Value>,
}

impl Document {
    pub fn new() -> Self {
        Document::default()
    }

    /// Reads the JSON of an attachment. The top level must be an object;
    /// what each section holds is checked later ([`crate::check`]), entry
    /// by entry, so that one bad entry does not cost the others.
    pub fn from_json(bytes: &[u8]) -> Result<Document, String> {
        match serde_json::from_slice::<Value>(bytes) {
            Ok(Value::Object(map)) => Ok(Document { sections: map.into_iter().collect() }),
            Ok(_) => Err("the JSON is not an object".into()),
            Err(e) => Err(format!("invalid JSON: {e}")),
        }
    }

    /// The document in canonical JSON ([`canonical`]): the same document
    /// gives the same bytes on every Mac.
    pub fn to_json(&self) -> String {
        canonical::btree_to_string(&self.sections)
    }

    pub fn is_empty(&self) -> bool {
        self.entry_count() == 0
    }

    /// The sections, in name order.
    pub fn sections(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.sections.iter().map(|(k, v)| (k.as_str(), v))
    }

    pub fn section(&self, name: &str) -> Option<&Value> {
        self.sections.get(name)
    }

    pub(crate) fn section_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.sections.get_mut(name)
    }

    pub(crate) fn insert_section(&mut self, name: &str, value: Value) {
        self.sections.insert(name.to_string(), value);
    }

    pub(crate) fn remove_section(&mut self, name: &str) -> Option<Value> {
        self.sections.remove(name)
    }

    /// Every entry, in a stable order (section, group, key). A section or a
    /// group that is not an object holds no entry: [`crate::check`] removes
    /// it.
    pub fn entries(&self) -> Vec<(EntryPath, &Value)> {
        let mut out = Vec::new();
        for (name, value) in &self.sections {
            let Some(map) = value.as_object() else { continue };
            if shape(name) == Some(Shape::NestedBlock) {
                for (group, members) in map {
                    let Some(members) = members.as_object() else { continue };
                    for (key, entry) in members {
                        out.push((
                            EntryPath { section: name.clone(), group: Some(group.clone()), key: key.clone() },
                            entry,
                        ));
                    }
                }
            } else {
                for (key, entry) in map {
                    out.push((EntryPath { section: name.clone(), group: None, key: key.clone() }, entry));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The number of entries: what the limit of 100 per update counts. An
    /// address with three attributes is one entry; a member is one entry.
    pub fn entry_count(&self) -> usize {
        let mut count = 0;
        for (name, value) in &self.sections {
            let Some(map) = value.as_object() else { continue };
            if shape(name) == Some(Shape::NestedBlock) {
                for members in map.values() {
                    if let Some(members) = members.as_object() {
                        count += members.len();
                    }
                }
            } else {
                count += map.len();
            }
        }
        count
    }

    pub fn entry(&self, path: &EntryPath) -> Option<&Value> {
        let section = self.sections.get(&path.section)?.as_object()?;
        match &path.group {
            Some(g) => section.get(g)?.as_object()?.get(&path.key),
            None => section.get(&path.key),
        }
    }

    pub(crate) fn entry_mut(&mut self, path: &EntryPath) -> Option<&mut Value> {
        let section = self.sections.get_mut(&path.section)?.as_object_mut()?;
        match &path.group {
            Some(g) => section.get_mut(g)?.as_object_mut()?.get_mut(&path.key),
            None => section.get_mut(&path.key),
        }
    }

    /// Puts `value` at `path`, creating the section (and group) as needed,
    /// replacing what was there.
    pub fn set_entry(&mut self, path: &EntryPath, value: Value) {
        let section = self.sections.entry(path.section.clone()).or_insert_with(|| Value::Object(Map::new()));
        if !section.is_object() {
            *section = Value::Object(Map::new());
        }
        // Rust note: `let … else` binds when the pattern matches and runs
        // the `else` block (which must leave the function) when it does not.
        let Value::Object(map) = section else { return };
        let map = match &path.group {
            Some(g) => {
                let group = map.entry(g.clone()).or_insert_with(|| Value::Object(Map::new()));
                if !group.is_object() {
                    *group = Value::Object(Map::new());
                }
                let Value::Object(inner) = group else { return };
                inner
            }
            None => map,
        };
        map.insert(path.key.clone(), value);
    }

    /// Removes the entry at `path`, and its group and section once empty.
    pub fn remove_entry(&mut self, path: &EntryPath) -> Option<Value> {
        let section = self.sections.get_mut(&path.section)?.as_object_mut()?;
        let removed = match &path.group {
            Some(g) => {
                let group = section.get_mut(g)?.as_object_mut()?;
                let removed = group.remove(&path.key);
                if group.is_empty() {
                    section.remove(g);
                }
                removed
            }
            None => section.remove(&path.key),
        };
        if section.is_empty() {
            self.sections.remove(&path.section);
        }
        removed
    }

    /// Sets one attribute of an address or a domain, with its date and
    /// source (and author, in a stock). Builds the updates a Mac sends.
    #[allow(clippy::too_many_arguments)]
    pub fn set_attribute(&mut self, section: &str, key: &str, name: &str, value: Value, at: i64, by: &str, author: Option<&str>) {
        let path = EntryPath::new(section, key);
        let mut entry = match self.entry(&path) {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        entry.insert(name.to_string(), value);
        entry.insert(format!("{name}_at"), Value::from(at));
        entry.insert(format!("{name}_by"), Value::from(by));
        match author {
            Some(a) => entry.insert(format!("{name}_author"), Value::from(a)),
            None => entry.remove(&format!("{name}_author")),
        };
        self.set_entry(&path, Value::Object(entry));
    }

    /// Sets a block entry; `value` is `None` for a tombstone.
    pub fn set_block(&mut self, path: &EntryPath, value: Option<Value>, at: i64, by: &str, author: Option<&str>) {
        let mut entry = Map::new();
        entry.insert("value".into(), value.unwrap_or(Value::Null));
        entry.insert("at".into(), Value::from(at));
        entry.insert("by".into(), Value::from(by));
        if let Some(a) = author {
            entry.insert("author".into(), Value::from(a));
        }
        self.set_entry(path, Value::Object(entry));
    }

    /// Writes `author` on every entry (every dated attribute, every block).
    ///
    /// An update carries no author inside: its author is in its subject,
    /// and every entry is theirs (section 4). Reading one, the engine stamps
    /// that author with `overwrite`, so a document that claims another
    /// author inside does not change who is credited. A stock carries the
    /// author of each entry; one that lacks it gets the stock's author,
    /// without `overwrite`.
    pub fn stamp_author(&mut self, author: &str, overwrite: bool) {
        let paths: Vec<EntryPath> = self.entries().into_iter().map(|(p, _)| p).collect();
        for path in paths {
            let block = self.entry(&path).is_some_and(|e| entry_is_block(&path.section, e));
            let Some(Value::Object(entry)) = self.entry_mut(&path) else { continue };
            if block {
                if overwrite || !entry.contains_key("author") {
                    entry.insert("author".into(), Value::from(author));
                }
                continue;
            }
            let dated: Vec<String> = entry
                .keys()
                .filter_map(|k| k.strip_suffix("_at").filter(|b| !b.is_empty() && attribute_base(k) == *b))
                .map(str::to_string)
                .collect();
            if overwrite {
                // In an update, every `*_author` field (even on an undated
                // unknown attribute) receives the subject's author so no
                // forged author can slip through.
                let existing_authors: Vec<String> =
                    entry.keys().filter(|k| k.ends_with("_author") && attribute_base(k) != k.as_str()).cloned().collect();
                for key in existing_authors {
                    entry.insert(key, Value::from(author));
                }
            }
            for base in dated {
                let key = format!("{base}_author");
                if overwrite || !entry.contains_key(&key) {
                    entry.insert(key, Value::from(author));
                }
            }
        }
    }

    /// Removes every author: what an update carries (section 4).
    pub fn strip_authors(&mut self) {
        let paths: Vec<EntryPath> = self.entries().into_iter().map(|(p, _)| p).collect();
        for path in paths {
            let block = self.entry(&path).is_some_and(|e| entry_is_block(&path.section, e));
            let Some(Value::Object(entry)) = self.entry_mut(&path) else { continue };
            if block {
                entry.remove("author");
            } else {
                entry.retain(|k, _| !(k.ends_with("_author") && attribute_base(k) != k));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn attribute_keys_gather_by_base() {
        assert_eq!(attribute_base("screening_at"), "screening");
        assert_eq!(attribute_base("auth_policy_author"), "auth_policy");
        assert_eq!(attribute_base("sender_kind_by"), "sender_kind");
        assert_eq!(attribute_base("sender_kind"), "sender_kind");
        assert_eq!(attribute_base("_at"), "_at");
    }

    #[test]
    fn entries_count_members_one_by_one() {
        let doc = Document::from_json(
            br#"{"addresses":{"a@x.example":{"screening":"inbox","screening_at":1,"screening_by":"app",
                 "auth_policy":"required","auth_policy_at":1,"auth_policy_by":"app"}},
                 "group_members":{"g_0000000000000001":{"a@x.example":{"value":{"member":true},"at":1,"by":"app"},
                                                       "b@x.example":{"value":null,"at":1,"by":"app"}}},
                 "future":{"k":{"value":1,"at":1}}}"#,
        )
        .unwrap();
        assert_eq!(doc.entry_count(), 4);
    }

    #[test]
    fn stamping_writes_the_author_of_every_dated_attribute_and_block() {
        let mut doc = Document::new();
        doc.set_attribute(section::ADDRESSES, "a@x.example", "screening", json!("inbox"), 10, "app", None);
        doc.set_block(&EntryPath::new(section::TAGS, "client"), Some(json!({"name": "Client"})), 11, "app", Some("eve"));
        doc.stamp_author("bob", false);
        assert_eq!(doc.entry(&EntryPath::new(section::ADDRESSES, "a@x.example")).unwrap()["screening_author"], "bob");
        assert_eq!(doc.entry(&EntryPath::new(section::TAGS, "client")).unwrap()["author"], "eve");
        doc.stamp_author("bob", true);
        assert_eq!(doc.entry(&EntryPath::new(section::TAGS, "client")).unwrap()["author"], "bob");
        doc.strip_authors();
        assert!(!doc.to_json().contains("author"));
    }

    #[test]
    fn removing_the_last_entry_removes_the_section() {
        let mut doc = Document::new();
        let path = EntryPath::member("g_0000000000000001", "a@x.example");
        doc.set_block(&path, None, 5, "app", None);
        assert_eq!(doc.entry_count(), 1);
        doc.remove_entry(&path);
        assert!(doc.section(section::GROUP_MEMBERS).is_none());
    }
}
