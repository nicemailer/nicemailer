import Foundation
import Testing
@testable import NiceMailer

/// Settings > Shortcuts as pure functions (`ShortcutSections.swift`,
/// `raccourcis.md`, section 12): sections, rows, pastilles, filters,
/// notices, and the label of every action.
struct ShortcutSectionsTests {
    /// The defaults with `bindings` of a context applied as the core merges
    /// a file (`keymap/mod.rs`, `merge`): a key already there gets the new
    /// action in place, a new key goes before the first key of its action.
    func keymap(_ context: KeyContext, _ bindings: [(String, String)], menus: [Keymap.Menu]? = nil) -> Keymap {
        var contexts = Keymap.defaults.contexts
        var list = contexts[context] ?? []
        for (key, action) in bindings {
            if let i = list.firstIndex(where: { $0.key == key }) {
                list[i] = Keymap.Binding(key: key, action: action)
            } else if let i = list.firstIndex(where: { $0.action == action }) {
                list.insert(Keymap.Binding(key: key, action: action), at: i)
            } else {
                list.append(Keymap.Binding(key: key, action: action))
            }
        }
        contexts[context] = list
        return Keymap(contexts: contexts, menus: menus ?? Keymap.defaults.menus)
    }

    func row(_ sections: [ShortcutSection], _ table: String, _ action: String) -> ShortcutRow? {
        sections.flatMap(\.rows).first { $0.table == table && $0.action == action }
    }

    // MARK: Sections and rows

    /// Each action of the catalogue has a row in exactly one section per
    /// table of its default keys, and an action without any (none today)
    /// would be caught here.
    @Test func everyActionHasItsRowsOnce() {
        let rows = ShortcutSections.sections(.defaults).flatMap(\.rows)
        let ids = rows.map(\.id)
        #expect(Set(ids).count == ids.count, "a row is listed twice")
        for action in Keymap.catalogue {
            let contextTables = ShortcutSections.defaultTables(of: action).map(\.rawValue)
            let menuTables = Keymap.defaults.menus.filter { $0.entries.contains { $0.action == action } }.map { "menu.\($0.name)" }
            let expected = Set(contextTables + menuTables)
            #expect(!expected.isEmpty, "\(action) has no default key")
            #expect(Set(rows.filter { $0.action == action }.map(\.table)) == expected, "\(action)")
        }
    }

    /// An action whose default keys are in two tables has a row in each.
    @Test func anActionHasARowPerTableOfItsDefaultKeys() {
        let sections = ShortcutSections.sections(.defaults)
        for action in ["menu.save", "menu.view", "picker.attributes"] {
            #expect(row(sections, "mail", action) != nil && row(sections, "files", action) != nil, "\(action)")
        }
        #expect(row(sections, "tags", "label.rename") != nil && row(sections, "groups", "label.rename") != nil)
        #expect(row(sections, "normal", "menu.save") == nil)
    }

    /// The rows of the defaults: their keys in order, none modified, the
    /// menus of folders read-only, those of Save and Show editable.
    @Test func theRowsOfTheDefaults() throws {
        let sections = ShortcutSections.sections(.defaults)
        let down = try #require(row(sections, "mail", "list.down"))
        #expect(down.keys.map(\.key) == ["j", "down"])
        #expect(down.keys.allSatisfy { $0.isDefault })
        #expect(!down.modified && !down.isMenuRow && down.editable)
        let text = try #require(row(sections, "menu.save", "save.text"))
        #expect(text.keys.map(\.key) == ["t"])
        #expect(text.openers == ["s"])
        #expect(text.editable)
        let zip = try #require(row(sections, "menu.save", "files.save_zip"))
        #expect(zip.openers == ["s"], "the opener of the Files screen")
        #expect(row(sections, "menu.goto", "goto.todo")?.editable == false)
        #expect(row(sections, "menu.move", "move.todo")?.editable == false)
        #expect(!sections.contains { $0.id == "mine" })
        #expect(sections.flatMap(\.rows).allSatisfy { !$0.modified })
    }

    /// A key added by the user comes first (the one the help shows), in
    /// the accent; a default key taken away leaves the row modified.
    @Test func aKeyOfTheUserAndAKeyRemoved() throws {
        let k = keymap(.mail, [("e", "mail.archive"), ("j", "none")])
        let sections = ShortcutSections.sections(k)
        let archive = try #require(row(sections, "mail", "mail.archive"))
        #expect(archive.keys.map(\.key) == ["e", "d"])
        #expect(archive.keys.map(\.isDefault) == [false, true])
        #expect(archive.modified)
        let down = try #require(row(sections, "mail", "list.down"))
        #expect(down.keys.map(\.key) == ["down"] && down.modified)
    }

    /// A key given by hand in another table shows on the action's row with
    /// its mark (section 12.6), and makes it modified.
    @Test func aLineOfTheFileInAChildTable() throws {
        let k = keymap(.mail, [("I", "goto.inbox"), ("X", "help.show")])
        let sections = ShortcutSections.sections(k)
        let inbox = try #require(row(sections, "menu.goto", "goto.inbox"))
        #expect(inbox.keys.contains(ShortcutKey(key: "I", table: "mail", isDefault: false, fromFile: true)))
        #expect(inbox.modified)
        let help = try #require(row(sections, "normal", "help.show"))
        #expect(help.keys.map(\.key) == ["?", "X"] && help.keys[1].fromFile)
    }

    /// A row without any key is said; one of a built-in menu knows it.
    @Test func aRowWithoutKey() throws {
        let k = keymap(.mail, [("m", "none")])
        let move = try #require(row(ShortcutSections.sections(k), "mail", "menu.move"))
        #expect(move.hasNoKey && move.opensBuiltinMenu)
        // The rows of the menu then have no key to show before theirs.
        let todo = try #require(row(ShortcutSections.sections(k), "menu.move", "move.todo"))
        #expect(todo.openers == [])
    }

    /// The prefix of a menu follows its opener.
    @Test func theRowsOfAMenuFollowItsOpener() throws {
        let k = keymap(.mail, [("S", "menu.save")])
        let text = try #require(row(ShortcutSections.sections(k), "menu.save", "save.text"))
        #expect(text.openers == ["S", "s"])
    }

    /// The menus of the user, read-only, in a section of their own.
    @Test func theMenusOfTheUser() throws {
        let mine = Keymap.Menu(name: "mine", builtin: false, entries: [Keymap.Binding(key: "c", action: "save.clipboard")])
        let k = keymap(.mail, [("x", "menu.mine")], menus: Keymap.defaults.menus + [mine])
        let sections = ShortcutSections.sections(k)
        let section = try #require(sections.last)
        #expect(section.id == "mine")
        #expect(section.rows.map(\.table) == ["menu.mine"])
        #expect(section.rows[0].openers == ["x"] && !section.rows[0].editable)
    }

    // MARK: Filters

    @Test func theSearchFindsLabelsNamesContextsAndKeys() {
        let sections = ShortcutSections.sections(.defaults)
        func found(_ q: String) -> Set<String> {
            Set(ShortcutSections.filter(sections, query: q, modifiedOnly: false).flatMap(\.rows).map(\.id))
        }
        #expect(found(L("done (archive)")) == ["mail mail.archive"], "\(found(L("done (archive)")))")
        #expect(found("mail.archive") == ["mail mail.archive"])
        #expect(found("cmd-shift-t") == ["compose compose.toggle_plain"])
        #expect(found("⇧⌘T") == ["compose compose.toggle_plain"])
        #expect(found("CMD-SHIFT-T") == ["compose compose.toggle_plain"])
        // A key is matched whole: `t` finds the rows of `t`, not of `ctrl-t`.
        #expect(found("t").contains("mail picker.tag"))
        #expect(found(ShortcutNames.table("ai_panel")).count == 7)
        #expect(found("").count == sections.flatMap(\.rows).count)
        #expect(found("no such thing").isEmpty)
    }

    @Test func modifiedOnlyAndSearchByKey() {
        let k = keymap(.mail, [("e", "mail.archive")])
        let sections = ShortcutSections.sections(k)
        let modified = ShortcutSections.filter(sections, query: "", modifiedOnly: true)
        #expect(modified.flatMap(\.rows).map(\.id) == ["mail mail.archive"])
        let ctrlD = ShortcutSections.filter(sections, key: "ctrl-d").flatMap(\.rows).map(\.id)
        #expect(Set(ctrlD) == ["mail list.half_page_down", "screen screen.half_page_down"])
    }

    // MARK: Notices

    @Test func addingAKeySaysWhatItHidesOrDoesNotReach() {
        // `?` added to the filter of Contacts: the help is hidden there.
        let contacts = keymap(.contacts, [("?", "contacts.filter")])
        #expect(ShortcutSections.notices(adding: "?", to: "contacts", displaced: [], after: contacts)
            == [.parentHidden(key: "?", action: "help.show", table: "contacts")])
        // `d` added to the help in `[normal]`: the mail screen keeps it.
        let normal = keymap(.normal, [("d", "help.show")])
        #expect(ShortcutSections.notices(adding: "d", to: "normal", displaced: [], after: normal)
            .contains(.childKeeps(key: "d", action: "mail.archive", table: "mail")))
        // `t` added in `[mail]`: in Quarantine, `t` is not a target by
        // default; `i` is (the Inbox).
        let mail = keymap(.mail, [("i", "mail.toggle_flag")])
        #expect(ShortcutSections.notices(adding: "i", to: "mail", displaced: [], after: mail, folderName: { $0 })
            .contains(.quarantine(key: "i", folder: "inbox")))
        // Passed through: the keys another action lost.
        let lost = ShortcutNotice.lost(key: "d", action: "mail.archive", table: "mail")
        #expect(ShortcutSections.notices(adding: "x", to: "compose", displaced: [lost], after: .defaults) == [lost])
        #expect(!lost.isWarning && ShortcutNotice.quarantine(key: "i", folder: "Inbox").isWarning)
    }

    @Test func aNoticeIsWrittenWithTheWordsOfTheApp() {
        let lost = ShortcutNotice.lost(key: "d", action: "mail.archive", table: "mail")
        #expect(lost.text == L("%1$@ no longer does “%2$@” (%3$@)", "d", L("done (archive)"), L("Mail screen")))
        #expect(L(in: "fr", "%1$@ no longer does “%2$@” (%3$@)", "d", "fait (archiver)", "Écran des mails")
            == "d ne fait plus « fait (archiver) » (Écran des mails)")
    }

    // MARK: Labels

    /// Every action has a label, never its name, in English and in French:
    /// the tab names each one (section 12.2).
    @Test func everyActionHasALabel() {
        for action in KeyAction.allCases where action.moveRole == nil && action.gotoRole == nil && action.gotoVirtual == nil {
            #expect(action.label != action.rawValue, "\(action.rawValue) has no label")
            #expect(L(in: "fr", action.label) != action.rawValue, "\(action.rawValue)")
        }
        // Two actions of a row never read the same in one table.
        for section in ShortcutSections.sections(.defaults) {
            let byTable = Dictionary(grouping: section.rows, by: \.table)
            for (table, rows) in byTable {
                let labels = rows.map(\.label)
                #expect(Set(labels).count == labels.count, "\(table): \(labels)")
            }
        }
    }

    /// The names of the tables, in French.
    @Test func theTablesAreSaidAsPlaces() {
        #expect(L(in: "fr", "Mail screen") == "Écran des mails")
        #expect(L(in: "fr", "In a line of text") == "Dans une ligne de texte")
        #expect(ShortcutNames.table("menu.mine") == "menu.mine")
        #expect(ShortcutNames.key("ctrl-shift-c") == "⌃⇧C")
    }
}
