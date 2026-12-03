//! The commands of the contact groups that an AI agent uses (`mcp.md`,
//! section 5, "Groupes"; `groupes.md`, section 6): `create_group`,
//! `update_group` (name, colour and place in one transaction),
//! `list_group_members`, and `set_group_members` (several members in one
//! transaction, `create: false`). The rules of membership themselves are
//! tested in `library.rs`.

use nm_api::reason;
use nm_core::Source;
use nm_store::library::MemberRef;
use nm_store::{Store, StoreError};

fn store() -> Store {
    Store::open_in_memory().unwrap()
}

/// The names of the active groups, in the order of `list_groups`.
fn names(s: &Store) -> Vec<String> {
    s.list_groups().unwrap().into_iter().map(|g| g.name).collect()
}

/// The positions stored for the active groups, in display order.
fn positions(s: &Store) -> Vec<i64> {
    let mut stmt = s
        .conn()
        .prepare("SELECT position FROM contact_group WHERE date_deleted IS NULL ORDER BY position, name COLLATE NOCASE")
        .unwrap();
    stmt.query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap()
}

/// The lines of the history of the group `id`: (action, source).
fn history(s: &Store, id: i64) -> Vec<(String, String)> {
    let mut stmt = s
        .conn()
        .prepare("SELECT action, created_by FROM audit_log WHERE entity = 'contact_group' AND entity_id = ?1 ORDER BY id")
        .unwrap();
    stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<Result<_, _>>().unwrap()
}

fn reason_of(e: StoreError) -> (&'static str, serde_json::Map<String, serde_json::Value>) {
    match e {
        StoreError::Invalid(w) => (w.reason.name, w.values),
        other => panic!("not a reason: {other:?}"),
    }
}

#[test]
fn a_group_is_created_once_whatever_the_case() {
    let mut s = store();
    let (id, name) = s.create_group("  Équipe ", Some("#F59E0B"), Source::Mcp).unwrap();
    assert_eq!(name, "Équipe");
    let g = &s.list_groups().unwrap()[0];
    // The colour is stored in one form, lower case.
    assert_eq!((g.id, g.color.as_deref()), (id, Some("#f59e0b")));
    // The same name, Unicode case folded: refused with the group's id.
    let (why, values) = reason_of(s.create_group("équipe", None, Source::Mcp).unwrap_err());
    assert_eq!(why, reason::GROUP_EXISTS.name);
    assert_eq!((values["group"].as_str(), values["group_id"].as_i64()), (Some("Équipe"), Some(id)));
    // Bad names and colours: nothing created.
    assert!(matches!(reason_of(s.create_group(" ", None, Source::Mcp).unwrap_err()).0, "group_name_invalid"));
    for bad in ["red", "#fff", "#12345g", "f59e0b"] {
        assert_eq!(reason_of(s.create_group("Autre", Some(bad), Source::Mcp).unwrap_err()).0, "group_color_invalid", "{bad}");
    }
    assert_eq!(names(&s), ["Équipe"]);
    // Recorded, with the source.
    assert_eq!(history(&s, id), [("create".to_string(), "mcp".to_string())]);
    let by: String = s.conn().query_row("SELECT created_by FROM contact_group WHERE id = ?1", [id], |r| r.get(0)).unwrap();
    assert_eq!(by, "mcp");
}

#[test]
fn a_deleted_group_is_created_again_empty() {
    let mut s = store();
    s.set_group_member("Famille", Some("alice@example.org"), None, false, &[], Source::App).unwrap();
    let (old, _) = s.delete_group("Famille", Source::App).unwrap();
    let (id, _) = s.create_group("famille", None, Source::Mcp).unwrap();
    // The row is taken again (its sync key with it), without its members.
    assert_eq!(id, old);
    assert_eq!(s.list_groups().unwrap()[0].member_count, 0);
    assert_eq!(names(&s), ["famille"]);
}

#[test]
fn update_changes_name_colour_and_place_together_or_not_at_all() {
    let mut s = store();
    let a = s.create_group("Alpha", None, Source::App).unwrap().0;
    let b = s.create_group("Beta", None, Source::App).unwrap().0;
    let c = s.create_group("Gamma", None, Source::App).unwrap().0;
    // Everything at once.
    assert!(s.update_group(c, Some("Clients"), Some(Some("#00AA00")), Some(0), Source::Mcp).unwrap());
    assert_eq!(names(&s), ["Clients", "Alpha", "Beta"]);
    assert_eq!(positions(&s), [0, 1, 2]);
    assert_eq!(s.list_groups().unwrap()[0].color.as_deref(), Some("#00aa00"));
    // One line in the history, with what changed only.
    let detail: String = s
        .conn()
        .query_row("SELECT detail FROM audit_log WHERE entity_id = ?1 AND action = 'update'", [c], |r| r.get(0))
        .unwrap();
    let detail: serde_json::Value = serde_json::from_str(&detail).unwrap();
    assert_eq!(detail["before"], serde_json::json!({"name": "Gamma", "color": null, "position": 2}));
    assert_eq!(detail["after"], serde_json::json!({"name": "Clients", "color": "#00aa00", "position": 0}));
    // A name taken: neither the colour nor the place change.
    let (why, values) = reason_of(s.update_group(a, Some("beta"), Some(Some("#111111")), Some(2), Source::Mcp).unwrap_err());
    assert_eq!((why, values["group_id"].as_i64()), ("group_exists", Some(b)));
    assert_eq!(names(&s), ["Clients", "Alpha", "Beta"]);
    assert_eq!(s.list_groups().unwrap()[1].color, None);
    // A bad colour: the name does not change either.
    assert!(s.update_group(a, Some("Amis"), Some(Some("vert")), None, Source::Mcp).is_err());
    assert_eq!(names(&s), ["Clients", "Alpha", "Beta"]);
    // The default colour again; a place beyond the end is the last one.
    assert!(s.update_group(c, None, Some(None), Some(99), Source::Mcp).unwrap());
    assert_eq!(names(&s), ["Alpha", "Beta", "Clients"]);
    assert_eq!(positions(&s), [0, 1, 2]);
    assert_eq!(s.list_groups().unwrap()[2].color, None);
    // Nothing to change: no line in the history.
    let lines = history(&s, c).len();
    assert!(!s.update_group(c, Some("Clients"), Some(None), Some(2), Source::Mcp).unwrap());
    assert_eq!(history(&s, c).len(), lines);
    // A deleted or unknown group.
    s.delete_group("Beta", Source::App).unwrap();
    assert!(matches!(s.update_group(b, Some("X"), None, None, Source::Mcp), Err(StoreError::NotFound(_))));
    assert!(matches!(s.update_group(999, None, None, Some(0), Source::Mcp), Err(StoreError::NotFound(_))));
}

#[test]
fn moving_a_group_numbers_the_list_without_gap_or_duplicate() {
    let mut s = store();
    let ids: Vec<i64> = ["A", "B", "C", "D"].iter().map(|n| s.create_group(n, None, Source::App).unwrap().0).collect();
    // Positions left with gaps and a duplicate, as an older version or a
    // synchronization could leave them.
    for (id, p) in ids.iter().zip([0, 5, 5, 9]) {
        s.conn().execute("UPDATE contact_group SET position = ?2 WHERE id = ?1", [*id, p]).unwrap();
    }
    assert!(s.update_group(ids[3], None, None, Some(1), Source::Mcp).unwrap());
    assert_eq!(names(&s), ["A", "D", "B", "C"]);
    assert_eq!(positions(&s), [0, 1, 2, 3]);
    // Down the list.
    assert!(s.update_group(ids[0], None, None, Some(2), Source::Mcp).unwrap());
    assert_eq!(names(&s), ["D", "B", "A", "C"]);
    assert_eq!(positions(&s), [0, 1, 2, 3]);
}

#[test]
fn rename_keeps_its_rules_through_update() {
    let mut s = store();
    s.create_group("VIP", None, Source::App).unwrap();
    let other = s.create_group("Famille", None, Source::App).unwrap().0;
    assert!(s.rename_group("vip", "Proches", Source::App).unwrap());
    let (why, values) = reason_of(s.rename_group("proches", "FAMILLE", Source::App).unwrap_err());
    assert_eq!((why, values["group_id"].as_i64()), ("group_exists", Some(other)));
    // Only the case: a change of the name.
    assert!(s.rename_group("proches", "PROCHES", Source::App).unwrap());
    assert_eq!(names(&s), ["PROCHES", "Famille"]);
}

#[test]
fn members_are_listed_by_address_in_pages() {
    let mut s = store();
    let addrs: Vec<String> = (0..7).map(|i| format!("m{i}@example.org")).collect();
    let members: Vec<MemberRef> = addrs.iter().rev().map(|a| MemberRef::Addr(a)).collect();
    let (id, _) = s.set_group_members("Club", &members, false, true, &[], Source::Mcp).unwrap();
    // One removed: no longer listed.
    s.set_group_member("Club", Some("m3@example.org"), None, true, &[], Source::Mcp).unwrap();
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let (page, next) = s.list_group_members(id, cursor.as_deref(), 2).unwrap();
        assert!(page.len() <= 2);
        seen.extend(page.into_iter().map(|m| m.addr));
        match next {
            Some(c) => cursor = Some(c),
            None => break,
        }
    }
    let expected: Vec<String> = addrs.into_iter().filter(|a| a != "m3@example.org").collect();
    assert_eq!(seen, expected);
    assert!(matches!(s.list_group_members(999, None, 10), Err(StoreError::NotFound(_))));
}

#[test]
fn several_members_change_together_or_not_at_all() {
    let mut s = store();
    s.set_group_member("VIP", Some("bob@example.org"), None, false, &[], Source::App).unwrap();
    let ok = [MemberRef::Addr("alice@example.org"), MemberRef::Addr("BOB@example.org"), MemberRef::Addr("alice@example.org")];
    let (id, out) = s.set_group_members("vip", &ok, false, false, &[], Source::Mcp).unwrap();
    // Each address once, in the order given, with whether it changed.
    assert_eq!(out, [("alice@example.org".to_string(), true), ("bob@example.org".to_string(), false)]);
    assert_eq!(s.list_groups().unwrap()[0].member_count, 2);
    // One bad address: none of the others is added.
    let bad = [MemberRef::Addr("carol@example.org"), MemberRef::Addr("not an address")];
    assert_eq!(reason_of(s.set_group_members("VIP", &bad, false, true, &[], Source::Mcp).unwrap_err()).0, "address_invalid");
    // An address of the user: refused too, nothing added.
    let own = vec!["me@example.org".to_string()];
    let mine = [MemberRef::Addr("dave@example.org"), MemberRef::Addr("me@example.org")];
    assert!(s.set_group_members("VIP", &mine, false, true, &own, Source::Mcp).is_err());
    let (members, _) = s.list_group_members(id, None, 10).unwrap();
    assert_eq!(members.iter().map(|m| m.addr.as_str()).collect::<Vec<_>>(), ["alice@example.org", "bob@example.org"]);
    // Removed together; the history has a line per member that changed.
    let gone = [MemberRef::Addr("alice@example.org"), MemberRef::Addr("bob@example.org"), MemberRef::Addr("zoe@example.org")];
    let (_, out) = s.set_group_members("VIP", &gone, true, false, &[], Source::Mcp).unwrap();
    assert_eq!(out.iter().map(|(_, c)| *c).collect::<Vec<_>>(), [true, true, false]);
    let actions: Vec<String> = history(&s, id).into_iter().filter(|(_, by)| by == "mcp").map(|(a, _)| a).collect();
    assert_eq!(actions, ["add_member", "remove_member", "remove_member"]);
    // An address never seen, removed: not created.
    let zoe: i64 = s.conn().query_row("SELECT count(*) FROM address WHERE addr = 'zoe@example.org'", [], |r| r.get(0)).unwrap();
    assert_eq!(zoe, 0);
}

#[test]
fn an_unknown_group_is_created_only_when_asked() {
    let mut s = store();
    let one = [MemberRef::Addr("alice@example.org")];
    // `create: false`: refused, and nothing written, not even the address.
    assert!(matches!(s.set_group_members("Famile", &one, false, false, &[], Source::Mcp), Err(StoreError::NotFound(_))));
    assert!(names(&s).is_empty());
    let n: i64 = s.conn().query_row("SELECT count(*) FROM address", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
    // A deleted group is unknown too.
    s.create_group("Famille", None, Source::App).unwrap();
    s.delete_group("Famille", Source::App).unwrap();
    assert!(matches!(s.set_group_members("Famille", &one, false, false, &[], Source::Mcp), Err(StoreError::NotFound(_))));
    // `create: true` (the app): created, the address with it.
    let (id, out) = s.set_group_members("Amis", &one, false, true, &[], Source::Mcp).unwrap();
    assert!(id > 0 && out[0].1);
    assert_eq!(history(&s, id), [("create".to_string(), "mcp".to_string()), ("add_member".to_string(), "mcp".to_string())]);
    let by: String = s.conn().query_row("SELECT created_by FROM address WHERE addr = 'alice@example.org'", [], |r| r.get(0)).unwrap();
    assert_eq!(by, "mcp");
}

#[test]
fn a_call_changes_at_most_a_hundred_members() {
    let mut s = store();
    let addrs: Vec<String> = (0..=nm_api::MAX_GROUP_MEMBERS).map(|i| format!("p{i}@example.org")).collect();
    let members: Vec<MemberRef> = addrs.iter().map(|a| MemberRef::Addr(a)).collect();
    let (why, values) = reason_of(s.set_group_members("Gros", &members, false, true, &[], Source::Mcp).unwrap_err());
    assert_eq!((why, values["max"].as_u64()), ("too_many_members", Some(100)));
    assert!(names(&s).is_empty());
    assert!(s.set_group_members("Gros", &members[..100], false, true, &[], Source::Mcp).is_ok());
}
