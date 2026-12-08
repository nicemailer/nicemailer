//! Cutting the changes of a Mac into updates
//! (`synchronisation-configuration.md`, section 7, "Écriture des updates"):
//! at most [`crate::UPDATE_MAX_ENTRIES`] entries and
//! [`crate::UPDATE_MAX_BYTES`] of JSON each.

use crate::canonical;
use crate::document::Document;

/// An entry too big for any update: it cannot be published. The checks
/// keep every known value far below (a title has at most 200 characters);
/// this guards against an unknown field gone wild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TooBig(pub crate::document::EntryPath);

/// Cuts `doc` into documents of at most `max_entries` entries and
/// `max_bytes` bytes of canonical JSON, in entry order. A document without
/// entries gives none.
///
/// The size of a piece is counted as it grows, with an upper bound: each
/// entry, group and section is counted with its comma, even the last one.
/// The real JSON is never longer, so no piece goes over.
pub fn split(doc: &Document, max_entries: usize, max_bytes: usize) -> Result<Vec<Document>, TooBig> {
    let mut out = Vec::new();
    let mut piece = Document::new();
    let mut count = 0;
    // `{}` around the whole document.
    let mut bytes = 2;
    // The section and group already opened in the current piece.
    let mut open: (Option<String>, Option<String>) = (None, None);
    for (path, entry) in doc.entries() {
        let entry_bytes = json_len(&path.key) + 1 + canonical::to_string(entry).len() + 1;
        let mut extra = entry_bytes;
        if open.0.as_deref() != Some(path.section.as_str()) {
            // `"section":{` … `},`
            extra += json_len(&path.section) + 4;
        }
        if let Some(g) = &path.group
            && (open.0.as_deref() != Some(path.section.as_str()) || open.1.as_deref() != Some(g.as_str()))
        {
            extra += json_len(g) + 4;
        }
        if max_entries == 0 || (count > 0 && (count + 1 > max_entries || bytes + extra > max_bytes)) {
            if max_entries == 0 {
                return Err(TooBig(path));
            }
            out.push(std::mem::take(&mut piece));
            count = 0;
            bytes = 2;
            extra = entry_bytes + json_len(&path.section) + 4 + path.group.as_deref().map_or(0, |g| json_len(g) + 4);
        }
        if bytes + extra > max_bytes {
            return Err(TooBig(path));
        }
        piece.set_entry(&path, entry.clone());
        count += 1;
        bytes += extra;
        open = (Some(path.section.clone()), path.group.clone());
    }
    if count > 0 {
        out.push(piece);
    }
    Ok(out)
}

/// The length of `s` written as a JSON string, quotes included.
fn json_len(s: &str) -> usize {
    canonical::string_len(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{EntryPath, section};
    use crate::merge::merge_all;
    use serde_json::json;

    fn many(n: usize) -> Document {
        let mut doc = Document::new();
        for i in 0..n {
            doc.set_attribute(section::ADDRESSES, &format!("a{i:04}@x.example"), "screening", json!("newsletter"), 10 + i as i64, "app", None);
            doc.set_block(&EntryPath::member("g_0000000000000001", &format!("m{i:04}@x.example")), Some(json!({"member": true})), 10, "app", None);
            doc.set_block(&EntryPath::new(section::TAGS, &format!("t{i}")), Some(json!({"name": format!("Tag {i}")})), 10, "app", None);
        }
        doc
    }

    #[test]
    fn pieces_respect_both_limits_and_merge_back() {
        let doc = many(150);
        for (max_entries, max_bytes) in [(100, 64 * 1024), (7, 64 * 1024), (100, 900), (1, 200)] {
            let pieces = split(&doc, max_entries, max_bytes).unwrap();
            for p in &pieces {
                assert!(p.entry_count() <= max_entries);
                assert!(p.to_json().len() <= max_bytes, "{} > {max_bytes}", p.to_json().len());
            }
            assert_eq!(pieces.iter().map(Document::entry_count).sum::<usize>(), 450);
            assert_eq!(merge_all(&pieces), doc);
        }
        assert_eq!(split(&doc, 100, 64 * 1024).unwrap().len(), 5);
    }

    #[test]
    fn an_empty_document_gives_no_update_and_a_huge_entry_an_error() {
        assert!(split(&Document::new(), 100, 1000).unwrap().is_empty());
        let mut doc = Document::new();
        doc.set_block(&EntryPath::new("notes", "k"), Some(json!({"text": "x".repeat(2000)})), 10, "app", None);
        assert_eq!(split(&doc, 100, 1000), Err(TooBig(EntryPath::new("notes", "k"))));
    }
}
