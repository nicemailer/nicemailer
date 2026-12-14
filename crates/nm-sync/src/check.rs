//! The checks of a received document (`synchronisation-configuration.md`,
//! section 9).
//!
//! A received entry goes through the same checks as a local change: one
//! that fails is removed and reported, and the other entries of the
//! message still apply. There are two levels:
//!
//! - [`check`] removes what is **malformed** (a value out of its list, a
//!   missing date, an invalid key), **in the future** (section 5, "Dates")
//!   or **signed by the core** (an automatic acceptance travels as
//!   `correspondent`, signed by a client, section 5). No Mac applies
//!   such an entry, and the compaction does not carry it into the stock.
//! - [`refuse`] removes what **this Mac's rules** refuse: a rule on a public
//!   domain (`domaines-publics.md`). The compaction keeps it: the list of
//!   public domains changes with the versions of the app, and the stock is
//!   shared by all of them.
//!
//! [`check`] also normalizes the keys of addresses and domains
//! ([`crate::normalize`]) after validating entries, merging two valid
//! entries that turn out to be one. [`refuse`] assumes [`check`] has run.

use std::fmt;

use nm_core::{AuthPolicy, FolderRole, ScreeningTarget, SenderKind, Source};
use serde_json::{Map, Value};

use crate::document::{Document, EntryPath, Shape, attribute, attribute_base, attribute_groups, section, shape};
use crate::{merge, normalize};

/// Why an entry, or one attribute of it, was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// Malformed: the text says what is wrong.
    Invalid(&'static str),
    /// Dated after the server's `INTERNALDATE` of its message, beyond the
    /// tolerance.
    Future,
    /// Signed by the core: no change is published under that source.
    Core,
    /// A rule on a public domain.
    PublicDomain,
}

/// One removal, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    pub path: EntryPath,
    /// The attribute, when only one attribute of an address or a domain
    /// was removed.
    pub attribute: Option<String>,
    pub reason: Reason,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.path)?;
        if let Some(a) = &self.attribute {
            write!(f, " ({a})")?;
        }
        match &self.reason {
            Reason::Invalid(why) => write!(f, ": {why}"),
            Reason::Future => write!(f, ": dated in the future"),
            Reason::Core => write!(f, ": made by the core"),
            Reason::PublicDomain => write!(f, ": rule on a public domain"),
        }
    }
}

/// The latest date allowed in a message the server stamped with
/// `internal_date` (its `INTERNALDATE`, Unix seconds).
pub fn not_after(internal_date: i64) -> i64 {
    internal_date.saturating_add(crate::FUTURE_TOLERANCE_SECS)
}

/// Whether the subject's timestamp is in the future: the whole message is
/// then refused (section 5, "Dates").
pub fn subject_in_future(subject: &crate::Subject, internal_date: i64) -> bool {
    subject.created_at > not_after(internal_date)
}

/// The structural checks; `not_after` from [`not_after`]. Returns what was
/// removed.
///
/// Entries are validated **before** colliding keys are merged (section 9):
/// otherwise a future-dated, `core`, or malformed entry under `Info@…`
/// could beat and erase a valid entry under `info@…` before itself being
/// discarded.
pub fn check(doc: &mut Document, not_after: i64) -> Vec<Rejection> {
    let mut out = Vec::new();
    remove_bad_containers(doc, &mut out);
    for (path, entry) in owned_entries(doc) {
        if let Some(reason) = check_key(&path) {
            doc.remove_entry(&path);
            out.push(Rejection { path, attribute: None, reason });
            continue;
        }
        let kept = match (shape(&path.section), entry) {
            (Some(Shape::Attributes), Value::Object(map)) => check_attributes(&path, map, not_after, &mut out),
            (Some(Shape::Attributes), _) => Err(Reason::Invalid("not an object")),
            (None, Value::Object(map)) if !map.contains_key("at") => check_attributes(&path, map, not_after, &mut out),
            (_, entry) => check_block(&path, entry, not_after),
        };
        match kept {
            Ok(Some(entry)) => doc.set_entry(&path, entry),
            Ok(None) => {
                doc.remove_entry(&path);
            }
            Err(reason) => {
                doc.remove_entry(&path);
                out.push(Rejection { path, attribute: None, reason });
            }
        }
    }
    normalize_keys(doc);
    remove_empty_containers(doc);
    out
}

/// This Mac's rules: removes the rules on public domains.
pub fn refuse(doc: &mut Document) -> Vec<Rejection> {
    let mut out = Vec::new();
    let keys: Vec<String> = match doc.section(section::DOMAINS).and_then(Value::as_object) {
        Some(map) => map.keys().filter(|k| nm_core::public_domains::is_public_domain_or_subdomain(k)).cloned().collect(),
        None => return out,
    };
    for key in keys {
        let path = EntryPath::new(section::DOMAINS, &key);
        doc.remove_entry(&path);
        out.push(Rejection { path, attribute: None, reason: Reason::PublicDomain });
    }
    out
}

fn owned_entries(doc: &Document) -> Vec<(EntryPath, Value)> {
    doc.entries().into_iter().map(|(p, v)| (p, v.clone())).collect()
}

/// A known section that is not an object, a group of members that is not
/// one, or whose key is not a group key: nothing in it can be read.
fn remove_bad_containers(doc: &mut Document, out: &mut Vec<Rejection>) {
    let names: Vec<String> = doc.sections().map(|(n, _)| n.to_string()).collect();
    for name in names {
        let known = shape(&name).is_some();
        let Some(value) = doc.section_mut(&name) else { continue };
        let Value::Object(map) = value else {
            if known {
                doc.remove_section(&name);
                out.push(Rejection { path: EntryPath::new(&name, ""), attribute: None, reason: Reason::Invalid("section not an object") });
            }
            continue;
        };
        if shape(&name) == Some(Shape::NestedBlock) {
            let bad: Vec<String> =
                map.iter().filter(|(g, v)| !valid_group_key(g) || !v.is_object()).map(|(g, _)| g.clone()).collect();
            for g in bad {
                map.remove(&g);
                out.push(Rejection { path: EntryPath::new(&name, &g), attribute: None, reason: Reason::Invalid("invalid group") });
            }
            if map.is_empty() {
                doc.remove_section(&name);
            }
        }
    }
}

/// Validates the normalized form of address/domain keys before any merge.
fn check_key(path: &EntryPath) -> Option<Reason> {
    match path.section.as_str() {
        section::ADDRESSES | section::GROUP_MEMBERS => {
            (!valid_address(&normalize::address(&path.key))).then_some(Reason::Invalid("invalid address"))
        }
        section::DOMAINS => (!valid_domain(&normalize::domain(&path.key))).then_some(Reason::Invalid("invalid domain")),
        _ => None,
    }
}

/// Rewrites the keys of valid addresses, domains and members in their
/// normal form; two entries that meet are merged by the usual rules.
fn normalize_keys(doc: &mut Document) {
    for (path, entry) in owned_entries(doc) {
        let normal = match path.section.as_str() {
            section::ADDRESSES | section::GROUP_MEMBERS => normalize::address(&path.key),
            section::DOMAINS => normalize::domain(&path.key),
            _ => continue,
        };
        if normal == path.key {
            continue;
        }
        doc.remove_entry(&path);
        let moved = EntryPath { key: normal, ..path };
        let mut single = Document::new();
        single.set_entry(&moved, entry);
        merge::merge(doc, &single);
    }
}

/// Removes empty sections and empty `group_members` objects so they do not
/// accumulate in stocks or make `is_empty()` disagree with `to_json()`.
fn remove_empty_containers(doc: &mut Document) {
    let names: Vec<String> = doc.sections().map(|(n, _)| n.to_string()).collect();
    for name in names {
        let Some(Value::Object(map)) = doc.section_mut(&name) else { continue };
        if shape(&name) == Some(Shape::NestedBlock) {
            map.retain(|_, v| v.as_object().is_some_and(|m| !m.is_empty()));
        }
        if map.is_empty() {
            doc.remove_section(&name);
        }
    }
}

/// The attributes of an address or a domain, each checked on its own;
/// `Ok(None)` when none is left.
fn check_attributes(path: &EntryPath, map: Map<String, Value>, not_after: i64, out: &mut Vec<Rejection>) -> Result<Option<Value>, Reason> {
    let mut kept = map.clone();
    for (base, keys) in attribute_groups(&map) {
        let get = |name: String| keys.iter().find(|(k, _)| **k == name).map(|(_, v)| *v);
        let known = known_attribute(&path.section, base);
        let result = check_dated(get(format!("{base}_at")), get(format!("{base}_by")), get(format!("{base}_author")), not_after, known.is_some())
            .and_then(|()| match known {
                Some(valid) => match get(base.to_string()) {
                    Some(v) if valid(v) => Ok(()),
                    Some(_) => Err(Reason::Invalid("value out of its list")),
                    None => Err(Reason::Invalid("attribute without a value")),
                },
                None => Ok(()),
            });
        if let Err(reason) = result {
            kept.retain(|k, _| attribute_base(k) != base);
            out.push(Rejection { path: path.clone(), attribute: Some(base.to_string()), reason });
        }
    }
    Ok((!kept.is_empty()).then_some(Value::Object(kept)))
}

/// The test of the value of a known attribute, `null` (no decision)
/// included.
///
/// Rust note: `fn(&Value) -> bool` is a plain function pointer, enough here
/// since the tests capture nothing.
fn known_attribute(section: &str, base: &str) -> Option<fn(&Value) -> bool> {
    match (section, base) {
        (section::ADDRESSES | section::DOMAINS, attribute::SCREENING) => {
            Some(|v| v.is_null() || v.as_str().and_then(ScreeningTarget::parse).is_some())
        }
        (section::ADDRESSES, attribute::AUTH_POLICY) => Some(|v| v.is_null() || v.as_str().and_then(AuthPolicy::parse).is_some()),
        (section::ADDRESSES, attribute::SENDER_KIND) => Some(|v| v.is_null() || v.as_str().and_then(SenderKind::parse).is_some()),
        // A fact: there is nothing to take back, so never `null` nor `false`.
        (section::ADDRESSES, attribute::CORRESPONDENT) => Some(|v| *v == Value::Bool(true)),
        _ => None,
    }
}

/// The date, source and author of an attribute or a block. An unknown
/// attribute may lack them; when it has them, they are checked like the
/// others.
fn check_dated(at: Option<&Value>, by: Option<&Value>, author: Option<&Value>, not_after: i64, required: bool) -> Result<(), Reason> {
    match at {
        None if required => return Err(Reason::Invalid("no date")),
        None => {}
        Some(at) => match at.as_i64() {
            Some(t) if t > not_after => return Err(Reason::Future),
            Some(t) if t > 0 => {}
            // Date 0 is how the database marks an automatic decision: it
            // travels as the attribute `correspondent`, with a real date
            // (section 5).
            _ => return Err(Reason::Invalid("invalid date")),
        },
    }
    match by {
        None if required => return Err(Reason::Invalid("no source")),
        None => {}
        Some(by) => match by.as_str().and_then(Source::parse) {
            Some(Source::Core) => return Err(Reason::Core),
            Some(Source::App | Source::Cli | Source::Tui | Source::Web | Source::Mcp) => {}
            _ => return Err(Reason::Invalid("invalid source")),
        },
    }
    if let Some(author) = author
        && !author.as_str().is_some_and(crate::valid_author)
    {
        return Err(Reason::Invalid("invalid author"));
    }
    Ok(())
}

/// A block entry: its key, date, source, author and value.
fn check_block(path: &EntryPath, entry: Value, not_after: i64) -> Result<Option<Value>, Reason> {
    let Value::Object(map) = &entry else { return Err(Reason::Invalid("not an object")) };
    let known = shape(&path.section).is_some();
    check_dated(map.get("at"), map.get("by"), map.get("author"), not_after, true)?;
    if !known {
        return Ok(Some(entry));
    }
    if !valid_block_key(path) {
        return Err(Reason::Invalid("invalid key"));
    }
    // The MCP agent is never allowed to set or clear conversation titles
    // (`synchronisation-configuration.md`, section 7, "Titres de conversation").
    if path.section == section::THREAD_TITLES && map.get("by").and_then(Value::as_str) == Some("mcp") {
        return Err(Reason::Invalid("invalid source"));
    }
    let value = map.get("value").ok_or(Reason::Invalid("no value"))?;
    if value.is_null() {
        return Ok(Some(entry));
    }
    let Value::Object(v) = value else { return Err(Reason::Invalid("value not an object")) };
    let ok = match path.section.as_str() {
        section::FOLDER_ROLES => v.get("path").and_then(Value::as_str).is_some_and(valid_folder_path),
        section::TAGS => v.get("name").is_some_and(valid_label) && optional(v.get("color"), valid_color),
        section::GROUPS => {
            v.get("name").is_some_and(valid_label)
                && optional(v.get("color"), valid_color)
                && optional(v.get("position"), |p| p.as_i64().is_some_and(|p| p >= 0))
        }
        section::GROUP_MEMBERS => v.get("member") == Some(&Value::Bool(true)),
        section::THREAD_TITLES => v
            .get("title")
            .and_then(Value::as_str)
            .is_some_and(|t| !t.chars().any(char::is_control) && nm_api::thread_title(t).ok().flatten().as_deref() == Some(t)),
        _ => true,
    };
    if ok { Ok(Some(entry)) } else { Err(Reason::Invalid("invalid value")) }
}

/// A field that may be missing or `null`, else must pass `valid`.
fn optional(v: Option<&Value>, valid: impl Fn(&Value) -> bool) -> bool {
    v.is_none_or(|v| v.is_null() || valid(v))
}

fn valid_block_key(path: &EntryPath) -> bool {
    let k = path.key.as_str();
    match path.section.as_str() {
        section::FOLDER_ROLES => FolderRole::parse(k).is_some(),
        section::TAGS => valid_keyword(k),
        section::GROUPS => valid_group_key(k),
        // The group was checked with its container, the address with the
        // keys.
        section::GROUP_MEMBERS => true,
        section::THREAD_TITLES => nm_core::compose::valid_msgid(k),
        _ => true,
    }
}

/// A domain as the screening accepts one (`nm-store`, `screening.rs`,
/// `set_domain_screening`), plus UTS 46 IDNA checks: broken punycode
/// (`xn--…` left undecoded) and invisible format characters (`Cf`, e.g.
/// zero-width spaces) are rejected so they cannot bypass normalization or
/// public-domain refusal.
pub fn valid_domain(d: &str) -> bool {
    !d.is_empty()
        && d.len() <= 253
        && d.contains('.')
        && !d.starts_with('.')
        && !d.ends_with('.')
        && !d.contains("..")
        && !d.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(
                    c,
                    '%' | '_'
                        | '@'
                        | '\u{00AD}'
                        | '\u{200B}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2060}'..='\u{206F}'
                        | '\u{FEFF}'
                )
        })
        && !d.split('.').any(|label| label.is_empty() || label.starts_with("xn--"))
        && idna::domain_to_unicode(d).1.is_ok()
        && idna::domain_to_ascii(d).is_ok()
}

/// An address: a local part without spaces, controls or `@`, and a valid domain.
pub fn valid_address(a: &str) -> bool {
    match a.rsplit_once('@') {
        Some((local, d)) => {
            !local.is_empty()
                && a.len() <= 320
                && !local.chars().any(|c| c.is_whitespace() || c.is_control() || c == '@')
                && valid_domain(d)
        }
        None => false,
    }
}

/// A tag's IMAP keyword, as `nm-store` derives it (`library.rs`,
/// `tag_keyword`): ASCII letters, digits, `-` and `_`, never starting
/// with `$` (reserved to the core and the servers).
fn valid_keyword(k: &str) -> bool {
    !k.is_empty() && k.len() <= 200 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `g_` and 16 lowercase hexadecimal digits (`groupes.md`, section 3).
fn valid_group_key(k: &str) -> bool {
    k.strip_prefix("g_").is_some_and(|h| h.len() == 16 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// The name of a tag or a group: 1 to 64 characters, trimmed, one line.
fn valid_label(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.is_empty() && s.trim() == s && s.chars().count() <= 64 && !s.chars().any(char::is_control))
}

/// `#rrggbb`.
fn valid_color(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit()))
}

fn valid_folder_path(p: &str) -> bool {
    !p.is_empty() && p.len() <= 1000 && !p.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_765_000_000;

    fn checked(json: &str) -> (Document, Vec<Rejection>) {
        let mut doc = Document::from_json(json.as_bytes()).unwrap();
        let out = check(&mut doc, not_after(NOW));
        (doc, out)
    }

    fn reasons(out: &[Rejection]) -> Vec<String> {
        out.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_bad_attribute_costs_only_itself() {
        let (doc, out) = checked(
            r#"{"addresses":{"a@x.example":{
                "screening":"quarantine","screening_at":1764999000,"screening_by":"app",
                "auth_policy":"required","auth_policy_at":1764999000,"auth_policy_by":"app"}}}"#,
        );
        let e = doc.entry(&EntryPath::new(section::ADDRESSES, "a@x.example")).unwrap();
        assert!(e.get("screening").is_none());
        assert_eq!(e["auth_policy"], "required");
        assert_eq!(reasons(&out), ["addresses/a@x.example (screening): value out of its list"]);
    }

    #[test]
    fn dates_in_the_future_zero_and_core_are_refused() {
        let (doc, out) = checked(&format!(
            r#"{{"addresses":{{
                "a@x.example":{{"screening":"inbox","screening_at":{},"screening_by":"app"}},
                "b@x.example":{{"screening":"inbox","screening_at":{},"screening_by":"app"}},
                "c@x.example":{{"screening":"inbox","screening_at":0,"screening_by":"app"}},
                "d@x.example":{{"screening":"inbox","screening_at":5,"screening_by":"core"}},
                "e@x.example":{{"screening":"inbox","screening_at":5,"screening_by":"imap"}}}}}}"#,
            NOW + crate::FUTURE_TOLERANCE_SECS,
            NOW + crate::FUTURE_TOLERANCE_SECS + 1,
        ));
        assert_eq!(doc.entry_count(), 1);
        assert_eq!(
            reasons(&out),
            [
                "addresses/b@x.example (screening): dated in the future",
                "addresses/c@x.example (screening): invalid date",
                "addresses/d@x.example (screening): made by the core",
                "addresses/e@x.example (screening): invalid source",
            ]
        );
    }

    #[test]
    fn a_correspondent_is_only_ever_true() {
        let (doc, out) = checked(
            r#"{"addresses":{
                "a@x.example":{"correspondent":true,"correspondent_at":10,"correspondent_by":"app"},
                "b@x.example":{"correspondent":false,"correspondent_at":10,"correspondent_by":"app"},
                "c@x.example":{"correspondent":null,"correspondent_at":10,"correspondent_by":"app"},
                "d@x.example":{"correspondent":true,"correspondent_at":0,"correspondent_by":"app"}}}"#,
        );
        assert_eq!(doc.entry_count(), 1);
        assert_eq!(doc.entry(&EntryPath::new(section::ADDRESSES, "a@x.example")).unwrap()["correspondent"], true);
        assert_eq!(
            reasons(&out),
            [
                "addresses/b@x.example (correspondent): value out of its list",
                "addresses/c@x.example (correspondent): value out of its list",
                "addresses/d@x.example (correspondent): invalid date",
            ]
        );
    }

    /// What lets `correspondent` be added without a new format: a version
    /// that does not know an attribute keeps it through its checks, and so
    /// through its compaction.
    #[test]
    fn an_unknown_attribute_survives_the_checks() {
        let (doc, out) = checked(r#"{"addresses":{"a@x.example":{"later":true,"later_at":10,"later_by":"app"}}}"#);
        assert!(out.is_empty(), "{out:?}");
        assert_eq!(doc.entry(&EntryPath::new(section::ADDRESSES, "a@x.example")).unwrap()["later"], true);
    }

    #[test]
    fn keys_are_normalized_and_merged() {
        let (doc, out) = checked(
            r#"{"addresses":{
                "Info@XN--CAF-DMA.example":{"screening":"banned","screening_at":20,"screening_by":"app"},
                "info@café.example":{"screening":"inbox","screening_at":10,"screening_by":"app"},
                "not-an-address":{"screening":"inbox","screening_at":10,"screening_by":"app"}},
               "domains":{"Promo.Example.":{"screening":"banned","screening_at":10,"screening_by":"app"},
                          "a b.example":{"screening":"banned","screening_at":10,"screening_by":"app"}}}"#,
        );
        assert_eq!(doc.entry(&EntryPath::new(section::ADDRESSES, "info@café.example")).unwrap()["screening"], "banned");
        assert!(doc.entry(&EntryPath::new(section::DOMAINS, "promo.example")).is_some());
        assert_eq!(doc.entry_count(), 2);
        assert_eq!(reasons(&out), ["addresses/not-an-address: invalid address", "domains/a b.example: invalid domain"]);
    }

    #[test]
    fn block_values_are_checked_per_section() {
        let entry = |v: Value| json!({"value": v, "at": 10, "by": "app"});
        let mut doc = Document::new();
        let ok = [
            (EntryPath::new(section::FOLDER_ROLES, "archive"), json!({"path": "Archives"})),
            (EntryPath::new(section::TAGS, "Equipe_Paris"), json!({"name": "Équipe Paris", "color": "#3B82F6"})),
            (EntryPath::new(section::GROUPS, "g_3fa9c2d41b0e7a55"), json!({"name": "VIP", "color": null, "position": 0})),
            (EntryPath::member("g_3fa9c2d41b0e7a55", "patron@entreprise.example"), json!({"member": true})),
            (EntryPath::new(section::THREAD_TITLES, "a1b2c3@mail.example.com"), json!({"title": "Payer la facture"})),
            (EntryPath::new(section::TAGS, "urgent"), Value::Null),
        ];
        let bad = [
            (EntryPath::new(section::FOLDER_ROLES, "config"), json!({"path": "nicemailer-sync"})),
            (EntryPath::new(section::FOLDER_ROLES, "junk"), json!({"path": ""})),
            (EntryPath::new(section::TAGS, "$NmTodo"), json!({"name": "x"})),
            (EntryPath::new(section::TAGS, "client"), json!({"name": " Client"})),
            (EntryPath::new(section::TAGS, "vip"), json!({"name": "VIP", "color": "blue"})),
            (EntryPath::new(section::GROUPS, "g_3fa9"), json!({"name": "VIP"})),
            (EntryPath::new(section::GROUPS, "g_0000000000000002"), json!({"name": "VIP", "position": -1})),
            (EntryPath::member("g_3fa9c2d41b0e7a55", "b@entreprise.example"), json!({"member": false})),
            (EntryPath::new(section::THREAD_TITLES, "<a@b.example>"), json!({"title": "x"})),
            (EntryPath::new(section::THREAD_TITLES, "b@mail.example.com"), json!({"title": "two\nlines"})),
        ];
        for (p, v) in ok.iter().chain(bad.iter()) {
            doc.set_entry(p, entry(v.clone()));
        }
        let out = check(&mut doc, not_after(NOW));
        assert_eq!(doc.entry_count(), ok.len(), "{}", doc.to_json());
        assert_eq!(out.len(), bad.len(), "{out:?}");
    }

    #[test]
    fn unknown_sections_keep_their_entries_but_not_future_ones() {
        let (doc, out) = checked(&format!(
            r#"{{"shortcuts":{{"k":{{"value":{{"key":"x"}},"at":10,"by":"app"}},"l":{{"value":1,"at":{},"by":"app"}}}},
                "notes":7}}"#,
            NOW + 10_000
        ));
        assert!(doc.section("notes").is_some());
        assert_eq!(doc.entry_count(), 1);
        assert_eq!(reasons(&out), ["shortcuts/l: dated in the future"]);
    }

    #[test]
    fn public_domains_are_refused_by_policy_only() {
        let (mut doc, out) = checked(
            r#"{"domains":{"mail.orange.fr":{"screening":"banned","screening_at":10,"screening_by":"app"},
                           "acme.example":{"screening":"inbox","screening_at":10,"screening_by":"app"}}}"#,
        );
        assert!(out.is_empty());
        assert_eq!(doc.entry_count(), 2);
        let out = refuse(&mut doc);
        assert_eq!(reasons(&out), ["domains/mail.orange.fr: rule on a public domain"]);
        assert_eq!(doc.entry_count(), 1);
    }

    #[test]
    fn invalid_colliding_key_does_not_overwrite_a_valid_entry() {
        let (doc, out) = checked(&format!(
            r#"{{"addresses":{{
                "info@banque.example":{{"screening":"newsletter","screening_at":100,"screening_by":"app"}},
                "Info@Banque.Example":{{"screening":"banned","screening_at":{},"screening_by":"app"}},
                "INFO@Banque.Example":{{"screening":"banned","screening_at":200,"screening_by":"core"}}}}}}"#,
            NOW + 10_000
        ));
        let e = doc.entry(&EntryPath::new(section::ADDRESSES, "info@banque.example")).unwrap();
        assert_eq!(e["screening"], "newsletter");
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn broken_punycode_invisible_chars_and_malformed_addresses_are_refused() {
        let (doc, out) = checked(
            r#"{"domains":{
                "xn---.example":{"screening":"banned","screening_at":10,"screening_by":"app"},
                "xn--caf-dma.xn---.example":{"screening":"banned","screening_at":10,"screening_by":"app"},
                "gmail.com\u200e":{"screening":"banned","screening_at":10,"screening_by":"app"},
                "gmail.com\u200d":{"screening":"banned","screening_at":10,"screening_by":"app"},
                "banque.example..":{"screening":"banned","screening_at":10,"screening_by":"app"}},
               "addresses":{
                "user@@banque.example":{"screening":"banned","screening_at":10,"screening_by":"app"},
                "user@ banque.example":{"screening":"banned","screening_at":10,"screening_by":"app"}},
               "groups":{
                "g_3FA9C2D41B0E7A55":{"value":{"name":"VIP"},"at":10,"by":"app"}},
               "thread_titles":{
                "a@x.example":{"value":{"title":"ok"},"at":10,"by":"mcp"},
                "b@x.example":{"value":{"title":"bad\tcontrol"},"at":10,"by":"app"}}}"#,
        );
        assert!(doc.is_empty(), "{}", doc.to_json());
        assert_eq!(doc.to_json(), "{}");
        assert_eq!(out.len(), 10, "{out:?}");

        // UTS 46 maps U+200B (zero-width space) away, so `gmail.com\u200b`
        // normalizes to `gmail.com` and is then caught by `refuse`.
        let (mut doc, out) = checked(r#"{"domains":{"gmail.com\u200b":{"screening":"banned","screening_at":10,"screening_by":"app"}}}"#);
        assert!(out.is_empty());
        assert_eq!(reasons(&refuse(&mut doc)), ["domains/gmail.com: rule on a public domain"]);
        assert!(doc.is_empty());
    }

    #[test]
    fn empty_sections_and_empty_member_groups_are_pruned() {
        let (doc, out) = checked(r#"{"addresses":{},"tags":{},"group_members":{"g_0000000000000001":{}}}"#);
        assert!(out.is_empty());
        assert!(doc.is_empty());
        assert_eq!(doc.to_json(), "{}");
    }
}
