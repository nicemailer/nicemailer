import Foundation

// What Settings > Shortcuts shows, as pure functions of the keymap in
// effect (`raccourcis.md`, section 12.2): its sections, the rows of each
// (an action in a table where it has default keys), the keys of each row
// as pastilles, the search, and what a change said (`notices`). No view
// and no call to the core here, so that `ShortcutSectionsTests` covers it
// all.
//
// A row is an action **in a table**, not an action: `menu.save` has its
// default keys in `[mail]` and in `[files]`, so it has two rows, each said
// with its context. A key added from a row goes into the row's table, as
// `keymap_set` requires (section 12.1).

/// One key of a row, shown as a pastille.
struct ShortcutKey: Equatable, Hashable {
    /// The canonical spelling (`ctrl-shift-c`), as the core sends it.
    let key: String
    /// The table it is bound in: the row's, or another one for a line the
    /// user wrote by hand in a child table (section 12.6).
    let table: String
    /// One of the action's default keys in that table.
    let isDefault: Bool
    /// Bound in another table than the row's (`I = "goto.inbox"` in
    /// `[mail]`): shown with a mark, removable, not replaceable.
    let fromFile: Bool
}

/// One row of the tab.
struct ShortcutRow: Equatable, Identifiable {
    /// The action, as the file names it (`mail.archive`).
    let action: String
    /// `mail`, `menu.save`.
    let table: String
    /// In the order of the keymap in effect: the first one is the key the
    /// help and the status bar show.
    let keys: [ShortcutKey]
    /// Its default keys in `table`.
    let defaultKeys: [String]
    /// For a row of a menu: the keys that open the menu, the first shown
    /// in grey before the row's key ("s T"). Empty when no key opens it.
    /// `nil` for a row of a context.
    let openers: [String]?
    /// Whether the tab changes it: not the rows of `;` and `m` (Settings
    /// > Folders), nor those of the menus of the user (the file).
    let editable: Bool

    var id: String { "\(table) \(action)" }
    var label: String { ShortcutNames.action(action) }
    var isMenuRow: Bool { openers != nil }
    /// The keys of the row's own table.
    var ownKeys: [String] { keys.filter { !$0.fromFile }.map(\.key) }
    /// Its keys differ from the defaults: another key, one taken away, or
    /// a line of the file elsewhere (section 12.7, "Modified only").
    var modified: Bool { Set(ownKeys) != Set(defaultKeys) || keys.contains(where: \.fromFile) }
    /// No key runs it any more: said in orange (section 12.2).
    var hasNoKey: Bool { keys.isEmpty }
    /// It opens a built-in menu: without a key, only the block of the
    /// status bar opens it.
    var opensBuiltinMenu: Bool { ["menu.goto", "menu.move", "menu.save", "menu.view"].contains(action) }
}

/// A titled group of rows.
struct ShortcutSection: Equatable, Identifiable {
    let id: String
    let title: String
    let rows: [ShortcutRow]
}

/// What a change did that the user should know (section 12.4), said in a
/// line above the list until the next change.
enum ShortcutNotice: Equatable {
    /// `key` no longer runs `action` in `table`: taken by the change.
    case lost(key: String, action: String, table: String)
    /// `key` now hides the action a parent context gives it, in `table`
    /// only (`?` added in `[contacts]`).
    case parentHidden(key: String, action: String, table: String)
    /// A child context keeps its own action on `key`: the new key does not
    /// work there.
    case childKeeps(key: String, action: String, table: String)
    /// In Quarantine, `key` moves to a folder before the keys of the mail
    /// screen apply.
    case quarantine(key: String, folder: String)

    var text: String {
        switch self {
        case let .lost(key, action, table), let .parentHidden(key, action, table):
            L("%1$@ no longer does “%2$@” (%3$@)", ShortcutNames.key(key), ShortcutNames.action(action), ShortcutNames.table(table))
        case let .childKeeps(key, action, table):
            L("%1$@ keeps “%2$@” (%3$@)", ShortcutNames.key(key), ShortcutNames.action(action), ShortcutNames.table(table))
        case let .quarantine(key, folder):
            L("In Quarantine, %1$@ moves to %2$@", ShortcutNames.key(key), folder)
        }
    }

    /// Orange rather than the plain line of a key taken: the user may not
    /// expect it, nothing was undone for them.
    var isWarning: Bool {
        switch self {
        case .lost, .parentHidden: false
        case .childKeeps, .quarantine: true
        }
    }
}

enum ShortcutSections {
    /// The parent of each context, as the core's catalogue
    /// (`catalog.rs`, `Context::parent`): where a key is looked for next.
    static let parents: [KeyContext: KeyContext] = [
        .normal: .everywhere, .menuNavigation: .everywhere, .lineEdit: .everywhere, .choice: .everywhere,
        .aiPanel: .everywhere, .compose: .everywhere,
        .mail: .normal, .screen: .normal,
        .contacts: .screen, .tags: .screen, .groups: .screen, .history: .screen, .files: .screen,
        .picker: .lineEdit, .contactFilter: .lineEdit,
    ]

    /// The contexts of the file, in its order (`quarantine` is derived by
    /// the core, not a table).
    static let tables: [KeyContext] = KeyContext.allCases.filter { $0 != .quarantine }

    /// The sections of rows of contexts, in order, each with its actions
    /// (section 12.2). The first eight are the help's groups.
    ///
    /// Swift note: the titles are closures (`() -> String`), called each
    /// time the sections are built. A `static let` is computed once, the
    /// first time it is read: a title written there would stay in the
    /// language of that moment after the user changes it.
    static let contextSections: [(id: String, title: () -> String, actions: [String])] = [
        ("bar", { L("Menus of the bar") }, ["picker.accounts", "menu.goto", "picker.attributes", "menu.view", "menu.move", "menu.save", "ai.menu", "help.show"]),
        ("navigate", { L("Navigate") }, ["list.down", "list.up", "list.half_page_down", "list.half_page_up", "list.first", "list.last", "message.next", "message.previous"]),
        ("read", { L("Read") }, ["mail.open", "reader.open_or_page_down", "reader.page_down", "reader.page_up", "reader.toggle_all",
                                 "reader.skip_quoted", "view.toggle_html", "view.toggle_remote_images", "picker.links", "sender.card", "sender.copy"]),
        ("select", { L("Select") }, ["list.mark_down", "list.mark_up", "list.mark_to_first", "list.mark_to_last", "list.mark_all"]),
        ("act", { L("Act on mails") }, ["picker.commands", "mail.archive", "mail.delete", "mail.toggle_seen", "mail.mark_seen", "mail.toggle_flag",
                                        "picker.tag", "picker.group", "mail.rename", "undo.last", "mail.unsubscribe"]),
        ("write", { L("Write") }, ["compose.reply_all", "compose.reply_sender", "compose.forward", "compose.new"]),
        ("find", { L("Find and go") }, ["picker.search", "sender.mails"]),
        ("window", { L("Window") }, ["window.full_screen", "text.bigger", "text.smaller", "text.reset", "app.reload"]),
        ("screens", { L("Screens") }, ["screen.down", "screen.up", "screen.half_page_down", "screen.half_page_up", "screen.first", "screen.last", "screen.open",
                                       "label.rename", "label.delete", "contacts.filter", "contacts.decide_address",
                                       "contacts.decide_domain", "contacts.sender_kind", "history.toggle_read", "history.filter_source"]),
        ("files", { L("Files") }, ["files.save", "files.save_open", "files.open_mail", "files.preview", "files.filter_name",
                                   "files.mark_down", "files.mark_up", "files.mark_to_first", "files.mark_to_last"]),
        ("compose", { L("In a reply") }, ["compose.send", "compose.file_and_send", "compose.abandon", "ai.compose_menu",
                                          "compose.toggle_plain", "compose.attach", "compose.from", "compose.filing", "compose.bcc",
                                          "compose.next_field", "compose.previous_field", "compose.paste", "compose.paste_plain"]),
        ("ai", { L("AI panel") }, ["ai.accept", "ai.refuse", "ai.copy", "ai.confirm", "ai.open", "ai.next", "ai.previous"]),
        ("panels", { L("Menus, pickers and questions") }, ["menu.next", "menu.previous", "menu.choose", "menu.choose_alt",
                                                           "picker.next", "picker.previous", "picker.choose", "picker.choose_alt",
                                                           "choice.next", "choice.previous", "choice.choose"]),
        ("lines", { L("Lines of text") }, ["line.start", "line.end", "line.word_left", "line.word_right", "line.delete_word",
                                           "line.delete_to_start", "line.select_all", "line.copy", "line.cut", "line.paste",
                                           "contact_filter.close"]),
    ]

    /// The built-in menus, in the order of their sections: the two the tab
    /// changes last, after the two it shows only.
    static let menuSections: [(name: String, editable: Bool)] = [("goto", false), ("move", false), ("save", true), ("view", true)]

    /// Every section of the tab for `keymap`, before any filter.
    static func sections(_ keymap: Keymap, defaults: Keymap = .defaults) -> [ShortcutSection] {
        let extra = linesElsewhere(keymap, defaults: defaults)
        var out: [ShortcutSection] = contextSections.map { s in
            let rows = s.actions.flatMap { action in
                defaultTables(of: action, defaults: defaults).map { table in
                    contextRow(action, table, keymap, defaults: defaults, extra: extra)
                }
            }
            return ShortcutSection(id: s.id, title: s.title(), rows: rows)
        }
        for (name, editable) in menuSections {
            let rows = (defaults.menu(name)?.entries ?? []).map { entry in
                menuRow(entry.action, menu: name, keymap, defaults: defaults, editable: editable, extra: extra)
            }
            out.append(ShortcutSection(id: "menu.\(name)", title: ShortcutNames.table("menu.\(name)"), rows: rows))
        }
        let mine = keymap.menus.filter { !$0.builtin }.flatMap { menu in
            menu.entries.map { entry in
                ShortcutRow(action: entry.action, table: "menu.\(menu.name)",
                            keys: [ShortcutKey(key: entry.key, table: "menu.\(menu.name)", isDefault: false, fromFile: false)],
                            defaultKeys: [], openers: openers(of: menu.name, for: entry.action, keymap), editable: false)
            }
        }
        if !mine.isEmpty { out.append(ShortcutSection(id: "mine", title: L("Your menus"), rows: mine)) }
        return out
    }

    /// The contexts where `action` has default keys, in the order of the
    /// file: the tables of its rows.
    static func defaultTables(of action: String, defaults: Keymap = .defaults) -> [KeyContext] {
        tables.filter { c in defaults.contexts[c]?.contains { $0.action == action } ?? false }
    }

    /// The lines of the keymap that give an action a key in a context
    /// where it has no default key (section 12.6), by action.
    static func linesElsewhere(_ keymap: Keymap, defaults: Keymap = .defaults) -> [String: [ShortcutKey]] {
        var out: [String: [ShortcutKey]] = [:]
        for c in tables {
            for b in keymap.contexts[c] ?? [] where b.action != "none" && !defaultTables(of: b.action, defaults: defaults).contains(c) {
                out[b.action, default: []].append(ShortcutKey(key: b.key, table: c.rawValue, isDefault: false, fromFile: true))
            }
        }
        return out
    }

    private static func contextRow(_ action: String, _ table: KeyContext, _ keymap: Keymap, defaults: Keymap,
                                   extra: [String: [ShortcutKey]]) -> ShortcutRow {
        let defaultKeys = (defaults.contexts[table] ?? []).filter { $0.action == action }.map(\.key)
        var keys = (keymap.contexts[table] ?? []).filter { $0.action == action }.map {
            ShortcutKey(key: $0.key, table: table.rawValue, isDefault: defaultKeys.contains($0.key), fromFile: false)
        }
        // The lines elsewhere go with the first row of the action only.
        if defaultTables(of: action, defaults: defaults).first == table { keys += extra[action] ?? [] }
        return ShortcutRow(action: action, table: table.rawValue, keys: keys, defaultKeys: defaultKeys, openers: nil, editable: true)
    }

    private static func menuRow(_ action: String, menu: String, _ keymap: Keymap, defaults: Keymap, editable: Bool,
                                extra: [String: [ShortcutKey]]) -> ShortcutRow {
        let table = "menu.\(menu)"
        let defaultKeys = (defaults.menu(menu)?.entries ?? []).filter { $0.action == action }.map(\.key)
        var keys = (keymap.menu(menu)?.entries ?? []).filter { $0.action == action }.map {
            ShortcutKey(key: $0.key, table: table, isDefault: defaultKeys.contains($0.key), fromFile: false)
        }
        // `goto.inbox` and `move.todo` have no row of a context: a key the
        // file gives them in one shows on their row of `;` or `m`.
        if defaultTables(of: action, defaults: defaults).isEmpty {
            keys += extra[action] ?? []
        }
        return ShortcutRow(action: action, table: table, keys: keys, defaultKeys: defaultKeys,
                           openers: openers(of: menu, for: action, keymap), editable: editable)
    }

    /// The keys that open the menu `name` where its row `action` shows:
    /// on the Files screen for the rows of files, on the mail screen
    /// otherwise.
    static func openers(of name: String, for action: String, _ keymap: Keymap) -> [String] {
        let screen: KeyContext = action.hasPrefix("files.") ? .files : .mail
        return keymap.keys(raw: "menu.\(name)", in: chain(screen))
    }

    /// `context` and its parents, the most precise first.
    ///
    /// Swift note: `sequence(first:next:)` yields `first`, then what `next`
    /// returns from the previous value, until it returns `nil`: here, up the
    /// parents to `everywhere`, which has none.
    static func chain(_ context: KeyContext) -> [KeyContext] {
        Array(sequence(first: context) { parents[$0] })
    }

    // MARK: Filters (section 12.7)

    /// The sections keeping the rows that `query` finds (label, action,
    /// context, or key in either spelling), and only the modified ones if
    /// asked. Sections left empty are dropped.
    static func filter(_ sections: [ShortcutSection], query: String, modifiedOnly: Bool) -> [ShortcutSection] {
        let q = query.trimmingCharacters(in: .whitespaces).lowercased()
        return sections.compactMap { s in
            let rows = s.rows.filter { row in
                (!modifiedOnly || row.modified) && (q.isEmpty || matches(row, q))
            }
            return rows.isEmpty ? nil : ShortcutSection(id: s.id, title: s.title, rows: rows)
        }
    }

    /// The rows that use `key` (a spelling of the file), in any table.
    static func filter(_ sections: [ShortcutSection], key: String) -> [ShortcutSection] {
        sections.compactMap { s in
            let rows = s.rows.filter { $0.keys.contains { $0.key == key } }
            return rows.isEmpty ? nil : ShortcutSection(id: s.id, title: s.title, rows: rows)
        }
    }

    private static func matches(_ row: ShortcutRow, _ q: String) -> Bool {
        let words = [row.label, row.action, ShortcutNames.table(row.table), row.table].map { $0.lowercased() }
        if words.contains(where: { $0.contains(q) }) { return true }
        // A key: as the file spells it (`cmd-shift-t`) or as the app shows
        // it (`⇧⌘T`), whole, so that "t" does not find every key with a t.
        return row.keys.contains { k in
            k.key.lowercased() == q || ShortcutNames.key(k.key).lowercased() == q
        }
    }

    // MARK: Notices (section 12.4)

    /// What adding `key` to `table` said, beyond the keys `displaced`
    /// reports: a parent's key hidden there, a child keeping its own, a
    /// folder of Quarantine taking it first.
    static func notices(adding key: String, to table: String, displaced: [ShortcutNotice], after keymap: Keymap,
                        folderName: (String) -> String = { $0 }) -> [ShortcutNotice] {
        var out = displaced
        guard let context = KeyContext(name: table) else { return out }
        // A parent's action on the key, now hidden here.
        for parent in chain(context).dropFirst() {
            if let b = keymap.contexts[parent]?.first(where: { $0.key == key }) {
                if b.action != "none" { out.append(.parentHidden(key: key, action: b.action, table: table)) }
                break
            }
        }
        // A child with its own action on the key.
        for child in tables where child != context && chain(child).contains(context) {
            if let b = keymap.contexts[child]?.first(where: { $0.key == key }), b.action != "none" {
                out.append(.childKeeps(key: key, action: b.action, table: child.rawValue))
            }
        }
        // The direct moves of Quarantine come before `[mail]`.
        if chain(.mail).contains(context),
           let move = keymap.contexts[.quarantine]?.first(where: { $0.key == key }),
           let role = KeyAction(rawValue: move.action)?.moveRole {
            out.append(.quarantine(key: key, folder: folderName(role)))
        }
        return out
    }
}
