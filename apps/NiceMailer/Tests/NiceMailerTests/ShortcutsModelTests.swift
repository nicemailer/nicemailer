import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// Settings > Shortcuts against `FakeCore` (`ShortcutsPane.swift`,
/// `raccourcis.md`, section 12): what each gesture sends to `keymap_set`,
/// the notices and Undo, a refusal under its row, the read-only tab of a
/// refused file. The core's own rules are tested in `nm-engine`
/// (`keymap/edit_tests.rs`): here it answers what it is told to.
@MainActor
struct ShortcutsModelTests {
    /// The JSON of a `KeymapView` for `keymap`.
    nonisolated static func view(_ keymap: Keymap, error: String? = nil) -> [String: Any] {
        func bindings(_ list: [Keymap.Binding]) -> [[String: Any]] { list.map { ["key": $0.key, "action": $0.action] } }
        var contexts: [String: Any] = [:]
        for (c, list) in keymap.contexts where c != .quarantine { contexts[c.rawValue] = bindings(list) }
        var out: [String: Any] = [
            "path": "/tmp/example/keymap.toml", "exists": true, "contexts": contexts,
            "menus": keymap.menus.map { ["name": $0.name, "builtin": $0.builtin, "entries": bindings($0.entries)] as [String: Any] },
            "warnings": [] as [Any],
        ]
        if let error { out["error"] = ["file": "keymap.toml", "line": 3, "message": error] }
        return out
    }

    /// The defaults with `bindings` of a context put first (the user's
    /// keys come first) or in place of a key already there.
    nonisolated static func keymap(_ context: KeyContext, _ bindings: [(String, String)]) -> Keymap {
        var contexts = Keymap.defaults.contexts
        var list = contexts[context] ?? []
        for (key, action) in bindings {
            if let i = list.firstIndex(where: { $0.key == key }) {
                list[i] = Keymap.Binding(key: key, action: action)
            } else {
                list.insert(Keymap.Binding(key: key, action: action), at: 0)
            }
        }
        contexts[context] = list
        return Keymap(contexts: contexts, menus: Keymap.defaults.menus)
    }

    /// A core that answers `keymap_get` with `current`, and `keymap_set`
    /// with `next` (or `refusal`), with the keys `displaced`.
    final class Core: @unchecked Sendable {
        var current: Keymap = .defaults
        var next: Keymap = .defaults
        var displaced: [[String: String]] = []
        var refusal: CoreClient.RPCError?
        var error: String?
        lazy var fake = FakeCore { [unowned self] method, _ in
            switch method {
            case "keymap_get":
                return ShortcutsModelTests.view(self.current, error: self.error)
            case "keymap_set":
                if let r = self.refusal { return r }
                self.current = self.next
                return ["keymap": ShortcutsModelTests.view(self.next), "displaced": self.displaced,
                        "undo": ["text": "# before\n", "expected": "abc123"]] as [String: Any]
            default:
                return [String: Any]()
            }
        }
    }

    static func refusal(_ reason: String, _ data: [String: String]) -> CoreClient.RPCError {
        CoreClient.RPCError(code: -32000, message: "refused", data: data.merging(["reason": reason]) { a, _ in a })
    }

    func loaded(_ core: Core) async -> ShortcutsModel {
        let m = ShortcutsModel(client: core.fake)
        await m.load()
        return m
    }

    // MARK: Gestures

    @Test func eachGestureSendsItsChanges() throws {
        let sections = ShortcutSections.sections(.defaults)
        func row(_ table: String, _ action: String) throws -> ShortcutRow {
            try #require(sections.flatMap(\.rows).first { $0.table == table && $0.action == action })
        }
        let archive = try row("mail", "mail.archive")
        let d = archive.keys[0]
        #expect(ShortcutGesture.add(archive, key: "e").changes
            == [["op": "add", "table": "mail", "action": "mail.archive", "key": "e"]])
        // A replacement: removed and added in one call.
        #expect(ShortcutGesture.replace(archive, old: d, key: "e").changes
            == [["op": "remove", "table": "mail", "action": "mail.archive", "key": "d"],
                ["op": "add", "table": "mail", "action": "mail.archive", "key": "e"]])
        #expect(ShortcutGesture.remove(archive, d).changes
            == [["op": "remove", "table": "mail", "action": "mail.archive", "key": "d"]])
        #expect(ShortcutGesture.reset(archive).changes == [["op": "reset", "table": "mail", "action": "mail.archive"]])
        // A row of a menu: its key is set; removed, the row goes.
        let text = try row("menu.save", "save.text")
        #expect(ShortcutGesture.replace(text, old: text.keys[0], key: "x").changes
            == [["op": "set_menu_key", "menu": "save", "action": "save.text", "key": "x"]])
        #expect(ShortcutGesture.remove(text, text.keys[0]).changes
            == [["op": "remove", "table": "menu.save", "action": "save.text", "key": "t"]])
        // A key of another table (section 12.6) is removed from that table.
        let other = ShortcutKey(key: "I", table: "mail", isDefault: false, fromFile: true)
        let inbox = try row("menu.goto", "goto.inbox")
        #expect(ShortcutGesture.remove(inbox, other).changes
            == [["op": "remove", "table": "mail", "action": "goto.inbox", "key": "I"]])
    }

    @Test func aKeyCapturedIsAddedAndTheRowsFollow() async throws {
        let core = Core()
        core.next = Self.keymap(.mail, [("e", "mail.archive")])
        let m = await loaded(core)
        var applied: KeymapView?
        m.onApplied = { applied = $0 }
        m.capture = .add("mail mail.archive")
        await m.captured("e")
        #expect(m.capture == nil)
        let sent = try #require(core.fake.calls("keymap_set").first?["changes"] as? [[String: String]])
        #expect(sent == [["op": "add", "table": "mail", "action": "mail.archive", "key": "e"]])
        #expect(m.row("mail mail.archive")?.keys.map(\.key) == ["e", "d"])
        #expect(applied != nil, "the main window gets the new keys")
        #expect(m.undo == KeymapUndo(text: "# before\n", expected: "abc123"))
        #expect(m.saves == 1)
    }

    @Test func aKeyTakenFromAnotherActionIsSaidAndUndone() async throws {
        let core = Core()
        core.next = Self.keymap(.mail, [("d", "mail.toggle_flag")])
        core.displaced = [["table": "mail", "key": "d", "action": "mail.archive"]]
        let m = await loaded(core)
        m.capture = .add("mail mail.toggle_flag")
        await m.captured("d")
        #expect(m.notices.contains(.lost(key: "d", action: "mail.archive", table: "mail")))
        // Undo: the text before, as it came, alone in its call.
        core.next = .defaults
        await m.undoLast()
        let restore = try #require(core.fake.calls("keymap_set").last?["changes"] as? [[String: String]])
        #expect(restore == [["op": "restore", "text": "# before\n", "expected": "abc123"]])
        #expect(m.notices.isEmpty && m.undo == nil)
        #expect(m.row("mail mail.archive")?.keys.map(\.key) == ["d"])
    }

    @Test func anUndoRefusedIsSaid() async {
        let core = Core()
        let m = await loaded(core)
        m.capture = .add("mail mail.archive")
        await m.captured("e")
        core.refusal = Self.refusal("keymap_changed_since", [:])
        await m.undoLast()
        #expect(m.undoError == L("keymap.toml changed since: this change cannot be undone"))
        #expect(m.undo != nil, "Undo stays, for another try once the file is back")
    }

    @Test func aRefusalStaysUnderItsRowUntilTheNextChange() async {
        let core = Core()
        core.refusal = Self.refusal("key_types_character", ["key": "a", "table": "compose"])
        let m = await loaded(core)
        m.capture = .add("compose compose.send")
        await m.captured("a")
        #expect(m.rowError?.row == "compose compose.send")
        #expect(m.rowError?.text.isEmpty == false)
        #expect(m.undo == nil && m.notices.isEmpty)
        core.refusal = nil
        m.capture = .add("mail mail.archive")
        await m.captured("e")
        #expect(m.rowError == nil)
    }

    @Test func theSameKeyReplacedSendsNothing() async {
        let core = Core()
        let m = await loaded(core)
        m.capture = .replace("mail mail.archive", key: "d")
        await m.captured("d")
        #expect(core.fake.calls("keymap_set").isEmpty)
    }

    @Test func aKeySearchedForFiltersTheRows() async {
        let m = await loaded(Core())
        m.capture = .search
        await m.captured("ctrl-d")
        #expect(m.keyFilter == "ctrl-d")
        #expect(Set(m.shown.flatMap(\.rows).map(\.id)) == ["mail list.half_page_down", "screen screen.half_page_down"])
        m.clearSearch()
        #expect(m.shown.flatMap(\.rows).count == m.sections.flatMap(\.rows).count)
    }

    // MARK: A refused file

    @Test func aRefusedFileMakesTheTabReadOnly() async {
        let core = Core()
        core.error = "unknown key `foo`"
        let m = await loaded(core)
        #expect(m.readOnly)
        #expect(m.path == "/tmp/example/keymap.toml")
        let row = m.row("mail mail.archive")!
        await m.apply(.add(row, key: "e"))
        #expect(core.fake.calls("keymap_set").isEmpty)
        // Fixed: the tab can change the keys again.
        core.error = nil
        await m.load()
        #expect(!m.readOnly)
    }

    /// A capture whose row went (the file edited by hand) stops.
    @Test func aCaptureWithoutItsRowStops() async {
        let core = Core()
        core.current = Keymap(contexts: Keymap.defaults.contexts,
                              menus: Keymap.defaults.menus + [Keymap.Menu(name: "mine", builtin: false, entries: [Keymap.Binding(key: "c", action: "save.clipboard")])])
        let m = await loaded(core)
        m.capture = .add("menu.mine save.clipboard")
        core.current = .defaults
        await m.load()
        #expect(m.capture == nil)
    }

    // MARK: Capture

    @Test func aKeyPressedDuringACapture() {
        func outcome(_ chars: String, code: UInt16 = 0, _ flags: NSEvent.ModifierFlags = []) -> KeyCapture.Outcome {
            KeyCapture.outcome(characters: chars, ignoringModifiers: chars, keyCode: code, flags: flags)
        }
        #expect(outcome("e", code: 14) == .key("e"))
        #expect(outcome("E", code: 14, .shift) == .key("E"))
        // Keys of the app's menus are taken, not run.
        #expect(outcome("w", code: 13, .command) == .key("cmd-w"))
        #expect(outcome(",", code: 43, .command) == .key("cmd-,"))
        #expect(outcome("\t", code: KeyCode.tab) == .key("tab"))
        // Escape stops the capture; ⌘Q quits.
        #expect(outcome("\u{1b}", code: KeyCode.escape) == .cancel)
        #expect(outcome("q", code: 12, .command) == .passThrough)
        // With a modifier, Escape is a key like another (the core refuses
        // or takes it).
        #expect(outcome("\u{1b}", code: KeyCode.escape, .command) == .key("cmd-esc"))
    }

    /// The monitor of the main window leaves a key of another window to it.
    @Test func theMainWindowLeavesTheKeysOfThePreferences() {
        let main = NSWindow()
        let prefs = NSWindow()
        #expect(!KeyRouting.isForMainWindow(eventWindow: prefs, mainWindow: main))
        #expect(KeyRouting.isForMainWindow(eventWindow: main, mainWindow: main))
    }
}
