import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The Folders tab of the Preferences (`FoldersSettings`,
/// `docs/configuration.md`, "Folder names" and "Folder order";
/// `docs/keymap.md`, "Folder keys"): its rows, its checks, its changes, and
/// what it sends to the core.
@MainActor
struct FoldersSettingsTests {
    /// A tab on a fake core that answers `folders_set`, loaded with the
    /// defaults, or `names`, `order` and `keymap`.
    func tab(names: FolderNames = .english, order: FolderOrder = .standard, keymap: Keymap = .defaults,
             answer: @escaping ([String: Any]) -> Any = { _ in ["config_written": true, "keymap_written": true] })
        -> (FoldersSettings, FakeCore) {
        let core = FakeCore { method, params in
            method == "folders_set" ? answer(params) : Fixture.answer(method, params)
        }
        let s = FoldersSettings(client: core)
        s.load(names: names, order: order, keymap: keymap)
        return (s, core)
    }

    func ids(_ rows: [FolderRow]) -> String {
        rows.map { $0.isSeparator ? "|" : $0.id }.joined(separator: " ")
    }

    func sent(_ core: FakeCore) -> [[String: Any]] {
        core.calls.filter { $0.method == "folders_set" }.map(\.params)
    }

    // MARK: Rows

    @Test func theRowsFollowTheOrderWithTheirGapsAndDefaultKeys() {
        let (s, _) = tab()
        #expect(ids(s.folders) == "inbox todo waiting work | archive newsletter paperwork quarantine | sent drafts all_mail | deleted junk banned everything")
        #expect(ids(s.screens) == "contacts tags groups files | history")
        let todo = s.folders.first { $0.id == "todo" }!
        #expect((todo.english, todo.name, todo.standardKey, todo.key) == ("Todo", "", "t", nil))
        #expect(s.folders.first { $0.id == "all_mail" }?.kind == .virtual)
        #expect(s.screens.first { $0.id == "tags" }?.standardKey == "T")
        #expect(s.problems.isEmpty)
    }

    /// A name the file gives, and a key other than the default one, are the
    /// user's; the English name reads as none.
    @Test func theNamesAndKeysInEffectAreShownAsChosen() {
        let keymap = Keymap.defaults.withMenu("goto", [("f", "goto.todo")] + (Keymap.defaults.menu("goto")!.entries
            .filter { $0.action != "goto.todo" }.map { ($0.key, $0.action) }), builtin: true)
        let (s, _) = tab(names: FolderNames(byRole: ["waiting": "Pending", "inbox": "Inbox", "history": "Journal"]), keymap: keymap)
        #expect(s.folders.first { $0.id == "waiting" }?.name == "Pending")
        #expect(s.folders.first { $0.id == "inbox" }?.name == "")
        #expect(s.screens.first { $0.id == "history" }?.name == "Journal")
        #expect(s.folders.first { $0.id == "todo" }?.key == "f")
    }

    // MARK: Checks

    @Test func aKeyTwoRowsShareIsRedOnBoth() {
        let (s, core) = tab()
        s.setKey("todo", "x")
        #expect(s.problems["todo"]?.conflict == L("Also the key of %@", "Junk"))
        #expect(s.problems["junk"]?.conflict == L("Also the key of %@", "Todo"))
        #expect(s.hasBlockingProblem)
        // Nothing is sent while a row is red.
        #expect(sent(core).isEmpty)
    }

    /// Two keys swapped: the second key press makes both rows right, and
    /// both are sent together.
    @Test func twoKeysAreSwappedInTwoPresses() async {
        let (s, core) = tab()
        s.setKey("todo", "x")
        s.setKey("junk", "t")
        #expect(!s.hasBlockingProblem)
        #expect(await eventually { sent(core).count == 1 })
        let keys = sent(core).last?["keys"] as? [String: Any]
        #expect(keys?["todo"] as? String == "x" && keys?["junk"] as? String == "t")
        #expect(keys?["inbox"] is NSNull)
    }

    @Test func aKeyOfAnotherRowOfTheMenuIsAConflictToo() {
        let keymap = Keymap.defaults.withMenu("goto", Keymap.defaults.menu("goto")!.entries.map { ($0.key, $0.action) } + [("S", "save.pdf")], builtin: true)
        let (s, _) = tab(keymap: keymap)
        s.setKey("sent", "S")
        #expect(s.problems["sent"]?.conflict == L("Also the key of %@", KeyAction.savePdf.label))
    }

    /// In Quarantine, a chosen key that a key of the mail screen has is a
    /// warning, not a mistake; the default `d` and `i` say nothing.
    @Test func aKeyOfTheMailScreenInQuarantineIsAWarning() {
        let (s, _) = tab()
        #expect(s.problems["deleted"] == nil && s.problems["inbox"] == nil)
        s.setKey("newsletter", "u")
        let p = s.problems["newsletter"]
        #expect(p?.warning == L("In Quarantine, this key no longer does: %@", KeyAction.mailToggleSeen.label))
        #expect(p?.blocks == false)
        // Not a target of Quarantine: nothing to say.
        s.setKey("todo", "u")
        #expect(s.problems["todo"]?.warning == nil)
    }

    @Test func aNameTwoRowsShareOrTooLongIsRed() {
        let (s, _) = tab()
        s.setName("waiting", "todo")
        #expect(s.problems["waiting"]?.name == L("Also the name of %@", "Todo"))
        s.setName("waiting", String(repeating: "x", count: 25))
        #expect(s.problems["waiting"]?.name == L("At most %lld characters", 24))
        s.setName("waiting", "Pending")
        #expect(s.problems.isEmpty)
        // A screen against a folder.
        s.setName("history", "archive")
        #expect(s.problems["history"]?.name == L("Also the name of %@", "Archive"))
    }

    @Test func onlyOneCharacterWithoutModifierIsAFolderKey() {
        for ok in ["t", "T", "3", ";", "?"] { #expect(FoldersSettings.isFolderKey(ok), "\(ok)") }
        for no in ["", "ctrl-x", "space", "down", "enter", "cmd-t"] { #expect(!FoldersSettings.isFolderKey(no), "\(no)") }
    }

    // MARK: Order

    @Test func gapsCannotBeFirstLastOrTwice() {
        let rows = ["|", "a", "|", "|", "b", "|"].enumerated().map { i, id in
            id == "|" ? FolderRow(id: "|\(i)", kind: .separator) : FolderRow(id: id, kind: .folder)
        }
        #expect(ids(FoldersSettings.normalized(rows)) == "a | b")
    }

    @Test func aDragMovesARowAndIsSent() async {
        let (s, core) = tab()
        // Todo before Inbox.
        s.move(screens: false, from: [1], to: 0)
        #expect(ids(s.folders).hasPrefix("todo inbox waiting"))
        #expect(await eventually { sent(core).count == 1 })
        let folders = sent(core).last?["folders"] as? [String]
        #expect(folders?.prefix(3) == ["todo", "inbox", "waiting"])
        #expect(folders?[4] == "|")
        // A gap dragged to the top goes.
        let gap = s.folders.firstIndex { $0.isSeparator }!
        s.move(screens: false, from: [gap], to: 0)
        #expect(s.folders.first?.isSeparator == false)
    }

    @Test func theButtonsMoveTheSelectionAndAddOrRemoveAGap() {
        let (s, _) = tab()
        s.selection = "todo"
        #expect(s.canMoveSelection(by: -1))
        s.moveSelection(by: -1)
        #expect(ids(s.folders).hasPrefix("todo inbox"))
        #expect(!s.canMoveSelection(by: -1))
        s.moveSelection(by: 1)
        #expect(ids(s.folders).hasPrefix("inbox todo"))
        // A gap after Todo, then removed.
        #expect(s.canAddSeparator)
        s.addSeparator()
        #expect(ids(s.folders).hasPrefix("inbox todo | waiting"))
        // Not after Work, followed by a gap already, nor after the last row.
        s.selection = "work"
        #expect(!s.canAddSeparator)
        s.selection = "everything"
        #expect(!s.canAddSeparator)
        let gap = s.folders[2].id
        s.removeSeparator(gap)
        #expect(ids(s.folders).hasPrefix("inbox todo waiting"))
        // The screens stay among the screens.
        s.selection = "history"
        s.moveSelection(by: -1)
        #expect(ids(s.screens) == "contacts tags groups files history")
    }

    // MARK: Focus

    /// Tab goes from the name to the key of a row, then to the name of the
    /// next, the gaps left out, the screens after the folders, and loops;
    /// Shift-Tab the other way.
    @Test func tabGoesNameKeyNextRowAndLoops() {
        let (s, _) = tab()
        let rows = s.folders + s.screens
        #expect(s.firstField == .name("inbox"))
        #expect(FoldersSettings.field(after: .name("inbox"), in: rows, backward: false) == .key("inbox"))
        #expect(FoldersSettings.field(after: .key("inbox"), in: rows, backward: false) == .name("todo"))
        // Over a gap.
        #expect(FoldersSettings.field(after: .key("work"), in: rows, backward: false) == .name("archive"))
        // From the folders to the screens.
        #expect(FoldersSettings.field(after: .key("everything"), in: rows, backward: false) == .name("contacts"))
        // Both ends.
        #expect(FoldersSettings.field(after: .key("history"), in: rows, backward: false) == .name("inbox"))
        #expect(FoldersSettings.field(after: .name("inbox"), in: rows, backward: true) == .key("history"))
        #expect(FoldersSettings.field(after: .name("archive"), in: rows, backward: true) == .key("work"))
        // A field no longer there: the first.
        #expect(FoldersSettings.field(after: .name("gone"), in: rows, backward: false) == .name("inbox"))
    }

    /// The selection follows the focus, for the buttons under the list.
    @Test func theSelectionFollowsTheFocus() {
        let (s, _) = tab()
        s.focus = .name("waiting")
        s.advance(backward: false)
        #expect(s.focus == .key("waiting") && s.selection == "waiting")
        s.advance(backward: false)
        #expect(s.focus == .name("work") && s.selection == "work")
        s.focus = nil
        s.advance(backward: true)
        #expect(s.focus == .name("inbox"))
    }

    /// A key field reached by Tab shows its key selected, as the name
    /// field shows its text; not without the keyboard, nor without a key.
    @Test func theKeyIsSelectedWhileTheFieldHasTheKeyboard() {
        let font = NSFont.systemFont(ofSize: 13)
        func background(_ v: NSAttributedString) -> NSColor? {
            v.length == 0 ? nil : v.attribute(.backgroundColor, at: 0, effectiveRange: nil) as? NSColor
        }
        let focused = KeyCaptureView.value(key: "x", capturing: true, conflict: false, font: font)
        #expect(focused.string == "x")
        #expect(background(focused) == NSColor.selectedTextBackgroundColor)
        #expect(background(KeyCaptureView.value(key: "x", capturing: false, conflict: false, font: font)) == nil)
        #expect(KeyCaptureView.value(key: nil, capturing: true, conflict: false, font: font).length == 0)
        // Red stays red when selected.
        let red = KeyCaptureView.value(key: "x", capturing: true, conflict: true, font: font)
        #expect(red.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor == NSColor.systemRed)
    }

    // MARK: Writing

    @Test func theWholeStateIsSent() {
        var rows = FoldersSettings.rows(names: .english, order: .standard, keymap: .defaults, separator: { "|x" })
        rows.folders[1].name = " À faire "
        rows.folders[1].key = "f"
        let p = FoldersSettings.params(folders: rows.folders, screens: rows.screens)
        let names = p["names"] as? [String: Any]
        #expect(names?["todo"] as? String == "À faire")
        #expect(names?["inbox"] is NSNull)
        #expect((p["keys"] as? [String: Any])?["todo"] as? String == "f")
        #expect((p["screens"] as? [String]) == ["contacts", "tags", "groups", "files", "|", "history"])
        #expect((names?.count ?? 0) == 20)
    }

    @Test func aRefusalIsShownAndTheRowsStay() async {
        let (s, _) = tab(answer: { _ in CoreClient.RPCError(code: -32602, message: "x", data: ["reason": "folders_not_written", "detail": "disk full"]) })
        s.setName("waiting", "Pending")
        s.commitName()
        #expect(await eventually { s.error != nil })
        #expect(s.folders.first { $0.id == "waiting" }?.name == "Pending")
    }

    /// The gaps keep their ids from one reading to the next.
    @Test func theGapsKeepTheirIds() {
        let (s, _) = tab()
        let before = s.folders.filter(\.isSeparator).map(\.id)
        s.load(names: .english, order: .standard, keymap: .defaults)
        #expect(s.folders.filter(\.isSeparator).map(\.id) == before)
    }

    /// A row in red keeps what the user typed when the files change.
    @Test func aReloadKeepsAnUnfinishedChange() {
        let (s, _) = tab()
        s.setKey("todo", "x")
        s.load(names: .english, order: .standard, keymap: .defaults)
        #expect(s.folders.first { $0.id == "todo" }?.key == "x")
        s.setKey("todo", nil)
        let order = FolderOrder(folders: ["todo"] + FolderOrder.standard.folders.filter { $0 != "todo" }, screens: FolderOrder.standard.screens)
        s.load(names: .english, order: order, keymap: .defaults)
        #expect(s.folders.first?.id == "todo")
    }
}
