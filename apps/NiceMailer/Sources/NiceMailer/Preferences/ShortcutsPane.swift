import AppKit
import SwiftUI

// Settings > Shortcuts (`raccourcis.md`, section 12; `docs/keymap.md`,
// "Settings > Shortcuts"): every key of the keymap, by section, changed
// without opening `keymap.toml`.
//
// The app never writes the file: each gesture is one call to `keymap_set`,
// which writes it line by line, reads it again, and answers the keymap in
// effect, the keys another action lost and how to undo. The rules (a key
// refused, a table the tab does not change) are the core's alone: the tab
// shows its refusals rather than knowing them.
//
// The rows are built by `ShortcutSections` (pure, tested on their own);
// `ShortcutsModel` is the state of the tab and its calls, tested with
// `FakeCore` (`ShortcutsModelTests`).

/// `keymap_set`'s answer.
struct KeymapSetResult: Decodable {
    let keymap: KeymapView
    let displaced: [Displaced]
    let undo: KeymapUndo

    /// A key that another action lost to the change.
    struct Displaced: Decodable, Equatable {
        let table: String
        let key: String
        let action: String
    }
}

/// How to undo the last change: the text before it, and the digest of the
/// text it wrote. Sent back as they came in a `restore`, which the core
/// refuses if the file changed since (section 12.4).
struct KeymapUndo: Decodable, Equatable {
    let text: String
    let expected: String
}

/// A gesture of the tab: what `keymap_set` receives for it.
enum ShortcutGesture: Equatable {
    /// `key` added to the row (a row of a context), or set on a row of a
    /// menu that has none.
    case add(ShortcutRow, key: String)
    /// A pastille replaced by `key` (a click on it).
    case replace(ShortcutRow, old: ShortcutKey, key: String)
    /// A pastille removed (×).
    case remove(ShortcutRow, ShortcutKey)
    /// The row back to its default keys.
    case reset(ShortcutRow)

    var row: ShortcutRow {
        switch self {
        case .add(let r, _), .replace(let r, _, _), .remove(let r, _), .reset(let r): r
        }
    }

    /// The key the gesture gives the row, for the notices.
    var addedKey: String? {
        switch self {
        case .add(_, let k), .replace(_, _, let k): k
        case .remove, .reset: nil
        }
    }

    /// The changes of `keymap_set`, in one call: a replacement is a removal
    /// and an addition, applied together or not at all (section 12.9).
    var changes: [[String: String]] {
        let row = self.row
        let menu = row.table.hasPrefix("menu.") ? String(row.table.dropFirst(5)) : nil
        // A row of a menu has one key: it is set, whatever it had.
        if let menu, let key = addedKey {
            return [["op": "set_menu_key", "menu": menu, "action": row.action, "key": key]]
        }
        switch self {
        case .add(_, let key):
            return [["op": "add", "table": row.table, "action": row.action, "key": key]]
        case .replace(_, let old, let key):
            return [["op": "remove", "table": old.table, "action": row.action, "key": old.key],
                    ["op": "add", "table": row.table, "action": row.action, "key": key]]
        case .remove(_, let k):
            return [["op": "remove", "table": k.table, "action": row.action, "key": k.key]]
        case .reset:
            return [["op": "reset", "table": row.table, "action": row.action]]
        }
    }
}

// MARK: - The state of the tab

/// The model of the tab.
///
/// Swift note: `@Observable` makes SwiftUI redraw what reads a property
/// when it changes; `@MainActor` keeps it on the thread of the interface.
@MainActor
@Observable
final class ShortcutsModel {
    /// What a capture is for.
    enum Capture: Equatable {
        /// A key to add to the row of this id.
        case add(String)
        /// A key to put in place of `key` in the row of this id.
        case replace(String, key: String)
        /// A key to search for (section 12.7).
        case search
    }

    /// A refusal of the core, under the row it came from, until the next
    /// change.
    struct RowError: Equatable {
        let row: String
        let text: String
    }

    private(set) var keymap: Keymap = .defaults
    /// Every section, before the filters: built once per keymap.
    private(set) var sections: [ShortcutSection] = ShortcutSections.sections(.defaults)
    /// Where `keymap.toml` is.
    private(set) var path = ""
    /// Why the core refuses the file: the tab is then read-only.
    private(set) var problem: KeymapProblem?
    private(set) var warnings: [KeymapProblem] = []
    private(set) var loaded = false

    var query = ""
    var modifiedOnly = false
    /// The key searched for, as the file spells it.
    var keyFilter: String?
    var capture: Capture? {
        didSet { if capture != oldValue { captureFocused = false } }
    }
    /// The pastille of the capture has the keyboard: for the UI scenarios,
    /// which press the key only then.
    var captureFocused = false

    /// What the last change did, until the next one.
    private(set) var notices: [ShortcutNotice] = []
    /// How to undo the last change; `nil` once undone.
    private(set) var undo: KeymapUndo?
    private(set) var rowError: RowError?
    /// Why the last Undo was refused.
    private(set) var undoError: String?
    /// Calls to `keymap_set` made, for the UI scenarios.
    private(set) var saves = 0

    /// The keymap the core answered, for the rest of the app: the main
    /// window takes the new keys at once, before `KeymapChanged` arrives.
    var onApplied: ((KeymapView) -> Void)?
    /// The name of a folder by its role, as the app shows it.
    var folderName: (String) -> String = { $0 }

    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
    }

    var readOnly: Bool { problem != nil }

    /// The sections shown: the key searched for, then the text and
    /// "Modified only".
    var shown: [ShortcutSection] {
        let byKey = keyFilter.map { ShortcutSections.filter(sections, key: $0) } ?? sections
        return ShortcutSections.filter(byKey, query: query, modifiedOnly: modifiedOnly)
    }

    func row(_ id: String) -> ShortcutRow? {
        sections.lazy.flatMap(\.rows).first { $0.id == id }
    }

    // MARK: Reading

    /// Reads the keymap in effect, with the path of the file and why it is
    /// refused (`keymap_get`). Called when the tab opens, and again when
    /// the keys change (`KeymapChanged`: the file edited by hand, a change
    /// of this tab or of the Folders tab).
    func load() async {
        guard let view: KeymapView = try? await client.call("keymap_get", [:]) else { return }
        show(view)
        loaded = true
    }

    private func show(_ view: KeymapView) {
        path = view.path
        problem = view.error
        warnings = view.warnings
        let new = Keymap(contexts: view.contexts, menus: view.menus)
        if new != keymap || !loaded {
            keymap = new
            sections = ShortcutSections.sections(new)
        }
        // A capture whose row is gone (a menu of the user removed by hand)
        // stops (section 12.9).
        if let c = capture, let id = c.rowId, row(id) == nil { capture = nil }
        if readOnly { capture = nil }
    }

    // MARK: Gestures

    /// The key a capture took.
    func captured(_ key: String) async {
        let c = capture
        capture = nil
        switch c {
        case .search:
            keyFilter = key
        case .add(let id):
            if let row = row(id) { await apply(.add(row, key: key)) }
        case .replace(let id, let old):
            guard let row = row(id), let k = row.keys.first(where: { $0.key == old }) else { return }
            if k.key == key { return }
            await apply(.replace(row, old: k, key: key))
        case nil:
            break
        }
    }

    /// Sends a gesture to the core. Refused, its reason stays under the
    /// row until the next change; the notices of the change before go,
    /// whatever the answer: they were about the file before this one.
    func apply(_ gesture: ShortcutGesture) async {
        guard !readOnly else { return }
        notices = []
        undo = nil
        rowError = nil
        undoError = nil
        saves += 1
        do {
            let result: KeymapSetResult = try await client.call("keymap_set", ["changes": gesture.changes])
            show(result.keymap)
            onApplied?(result.keymap)
            undo = result.undo
            let lost = result.displaced.map { ShortcutNotice.lost(key: $0.key, action: $0.action, table: $0.table) }
            if let key = gesture.addedKey {
                notices = ShortcutSections.notices(adding: key, to: gesture.row.table, displaced: lost,
                                                   after: keymap, folderName: folderName)
            } else {
                notices = lost
            }
        } catch {
            rowError = RowError(row: gesture.row.id, text: AccountSetup.message(error))
        }
    }

    /// Puts the file back as it was before the last change (section
    /// 12.4), unless it changed since.
    func undoLast() async {
        guard let u = undo, !readOnly else { return }
        saves += 1
        do {
            let result: KeymapSetResult = try await client.call(
                "keymap_set", ["changes": [["op": "restore", "text": u.text, "expected": u.expected]]])
            show(result.keymap)
            onApplied?(result.keymap)
            undo = nil
            notices = []
            undoError = nil
        } catch {
            undoError = AccountSetup.message(error)
        }
    }

    /// The search field emptied, and the key searched for.
    func clearSearch() {
        query = ""
        keyFilter = nil
    }
}

extension ShortcutsModel.Capture {
    var rowId: String? {
        switch self {
        case .add(let id), .replace(let id, _): id
        case .search: nil
        }
    }
}

// MARK: - The view

/// The Shortcuts tab.
struct ShortcutsPane: View {
    @Environment(AppModel.self) private var model
    @State private var shortcuts: ShortcutsModel
    @FocusState private var searchFocused: Bool
    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
        _shortcuts = State(initialValue: ShortcutsModel(client: client))
    }

    var body: some View {
        @Bindable var s = shortcuts
        VStack(alignment: .leading, spacing: 8) {
            fileState
            HStack(spacing: 8) {
                searchField
                Toggle(L("Modified only"), isOn: $s.modifiedOnly)
                    .toggleStyle(.checkbox)
                    .uiTarget("prefs-shortcuts-modified")
            }
            noticeBar
            list
            Text(L("Each change is written to keymap.toml at once. The first key of an action is the one the help and the status bar show."))
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding()
        .task {
            shortcuts.folderName = { [model] role in model.folderNames.name(role) }
            shortcuts.onApplied = { [model] view in model.applyKeymap(view) }
            await shortcuts.load()
            UIScript.preferencesShortcutsOpened(shortcuts)
        }
        // The file edited by hand, or by the Folders tab: read again.
        .onChange(of: model.keymap) { Task { await shortcuts.load() } }
        .onChange(of: model.keymapProblem) { Task { await shortcuts.load() } }
    }

    // MARK: The file

    /// The file refused (the tab is read-only), or its warnings.
    @ViewBuilder
    private var fileState: some View {
        if let p = shortcuts.problem {
            VStack(alignment: .leading, spacing: 4) {
                Text(L("keymap.toml is refused, fix it first: %@", p.text))
                    .foregroundStyle(.red).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-shortcuts-blocked")
                fileButtons
            }
        } else if !shortcuts.warnings.isEmpty {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(shortcuts.warnings.enumerated()), id: \.offset) { _, w in
                    Text(w.text).foregroundStyle(Color.orange).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private var fileButtons: some View {
        HStack(spacing: 12) {
            Button(L("Open keymap.toml")) { openFile() }
                .uiTarget("prefs-shortcuts-open-file")
            Button(L("Show in Finder")) {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: shortcuts.path)])
            }
        }
        .buttonStyle(.link)
        .disabled(shortcuts.path.isEmpty)
    }

    private func openFile() {
        guard !shortcuts.path.isEmpty else { return }
        client.openExternally(URL(fileURLWithPath: shortcuts.path))
    }

    // MARK: Search

    private var searchField: some View {
        @Bindable var s = shortcuts
        return HStack(spacing: 4) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            if let key = shortcuts.keyFilter {
                // The key searched for, as a pastille, removed with ×.
                KeyPastille(text: KeyChord.display(key), accent: false, mark: false)
                Button {
                    shortcuts.keyFilter = nil
                } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.borderless)
                    .help(L("Stop searching for this key"))
                    .uiTarget("prefs-shortcuts-search-key-clear")
            }
            TextField(L("Search actions and keys"), text: $s.query)
                .textFieldStyle(.plain)
                .focused($searchFocused)
                .uiTarget("prefs-shortcuts-search")
            if !shortcuts.query.isEmpty {
                Button {
                    shortcuts.query = ""
                } label: { Image(systemName: "xmark.circle.fill") }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                    .help(L("Clear the search"))
                    .uiTarget("prefs-shortcuts-search-clear")
            }
            if shortcuts.capture == .search {
                KeyCaptureChip(onKey: { key in Task { await shortcuts.captured(key) } },
                               onCancel: { shortcuts.capture = nil },
                               onFocus: { shortcuts.captureFocused = true })
                    .fixedSize()
            } else {
                Button {
                    shortcuts.capture = .search
                } label: { Image(systemName: "keyboard") }
                    .buttonStyle(.borderless)
                    .help(L("Find the actions of a key: press it"))
                    .uiTarget("prefs-shortcuts-search-key")
            }
            // ⌘F: the search field, as in the other lists of the Mac.
            Button("") { searchFocused = true }
                .keyboardShortcut("f", modifiers: .command)
                .opacity(0).frame(width: 0, height: 0)
                .accessibilityHidden(true)
        }
        .padding(.horizontal, 6).padding(.vertical, 4)
        .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color(nsColor: .separatorColor)))
    }

    // MARK: Notices

    @ViewBuilder
    private var noticeBar: some View {
        if !shortcuts.notices.isEmpty || shortcuts.undoError != nil {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(shortcuts.notices.enumerated()), id: \.offset) { _, n in
                        Text(n.text).foregroundStyle(n.isWarning ? Color.orange : Color.primary)
                    }
                    if let e = shortcuts.undoError {
                        Text(e).foregroundStyle(.red)
                    }
                }
                .fixedSize(horizontal: false, vertical: true)
                .uiTarget("prefs-shortcuts-notice")
                Spacer()
                if shortcuts.undo != nil {
                    Button(L("Undo")) { Task { await shortcuts.undoLast() } }
                        .uiTarget("prefs-shortcuts-undo")
                }
            }
            .padding(8)
            .background(RoundedRectangle(cornerRadius: 6).fill(Color.secondary.opacity(0.1)))
        }
    }

    // MARK: The list

    private var list: some View {
        let shown = shortcuts.shown
        return List {
            if shown.isEmpty {
                Text(L("No action matches")).foregroundStyle(.secondary)
            }
            ForEach(shown) { section in
                Section {
                    ForEach(section.rows) { row in
                        ShortcutRowView(row: row, model: shortcuts)
                            .listRowSeparator(.hidden)
                    }
                } header: {
                    sectionHeader(section)
                }
            }
        }
        .listStyle(.inset(alternatesRowBackgrounds: true))
        .disabled(shortcuts.readOnly)
        .opacity(shortcuts.readOnly ? 0.6 : 1)
    }

    @ViewBuilder
    private func sectionHeader(_ section: ShortcutSection) -> some View {
        HStack {
            Text(section.title)
            Spacer()
            // The keys of `;` and `m` are those of the folders: changed in
            // one place only (section 12.5).
            if section.id == "menu.goto" || section.id == "menu.move" {
                Button(L("Change in Folders")) { model.preferencesTab = .folders }
                    .buttonStyle(.link)
                    .uiTarget("prefs-shortcuts-folders-\(section.id.dropFirst(5))")
            } else if section.id == "mine" {
                Button(L("Open keymap.toml")) { openFile() }
                    .buttonStyle(.link)
            }
        }
    }
}

/// One row: the label, where and under which name, the keys, + and Reset.
struct ShortcutRowView: View {
    let row: ShortcutRow
    let model: ShortcutsModel

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            HStack(alignment: .center, spacing: 8) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(row.label)
                        .lineLimit(1)
                    Text("\(ShortcutNames.table(row.table)) · \(row.action)")
                        .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 8)
                if let openers = row.openers {
                    // The key that opens the menu, in grey: the row's key
                    // comes second (section 12.5).
                    Text(openers.first.map(KeyChord.display) ?? "—")
                        .foregroundStyle(.secondary)
                        .help(L("The key that opens the menu"))
                }
                keys
                if row.editable, canAdd {
                    Button {
                        model.capture = .add(row.id)
                    } label: { Image(systemName: "plus") }
                        .buttonStyle(.borderless)
                        .help(L("Add a key"))
                        .uiTarget("prefs-shortcut-add-\(row.table)-\(row.action)")
                }
                if row.editable, row.modified {
                    Button {
                        Task { await model.apply(.reset(row)) }
                    } label: { Image(systemName: "arrow.counterclockwise") }
                        .buttonStyle(.borderless)
                        .help(L("Back to the default keys"))
                        .uiTarget("prefs-shortcut-reset-\(row.table)-\(row.action)")
                }
            }
            if row.hasNoKey {
                Text(row.opensBuiltinMenu
                     ? L("No key: this menu now opens only with a click on its block")
                     : L("No key: the action is no longer in the help"))
                    .font(.caption).foregroundStyle(Color.orange)
            }
            if let e = model.rowError, e.row == row.id {
                Text(e.text).font(.caption).foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-shortcut-error")
            }
        }
        .padding(.vertical, 2)
    }

    /// A row of a menu has one key: + only when it has none.
    private var canAdd: Bool { !row.isMenuRow || row.ownKeys.isEmpty }

    @ViewBuilder
    private var keys: some View {
        HStack(spacing: 4) {
            ForEach(Array(row.keys.enumerated()), id: \.element) { i, k in
                if model.capture == .replace(row.id, key: k.key), !k.fromFile {
                    captureChip
                } else {
                    pastille(k, first: i == 0)
                }
            }
            if model.capture == .add(row.id) { captureChip }
        }
    }

    private var captureChip: some View {
        KeyCaptureChip(onKey: { key in Task { await model.captured(key) } },
                       onCancel: { model.capture = nil },
                       onFocus: { model.captureFocused = true })
            .fixedSize()
            .uiTarget("prefs-shortcut-capture")
    }

    private func pastille(_ k: ShortcutKey, first: Bool) -> some View {
        HStack(spacing: 1) {
            // A click puts another key in its place; a key of another table
            // (section 12.6) is removed only. A plain button rather than a
            // tap gesture: in a `List`, the table of the list takes the
            // click before a gesture of its row, a button gets it.
            Button {
                if row.editable, !k.fromFile { model.capture = .replace(row.id, key: k.key) }
            } label: {
                KeyPastille(text: KeyChord.display(k.key), accent: !k.isDefault, mark: k.fromFile)
            }
                .buttonStyle(.borderless)
                .help(help(k, first: first))
                .uiTarget("prefs-shortcut-key-\(row.table)-\(row.action)-\(k.key)")
            if row.editable || k.fromFile {
                Button {
                    Task { await model.apply(.remove(row, k)) }
                } label: { Image(systemName: "xmark").font(.system(size: 8, weight: .bold)) }
                    .buttonStyle(.borderless)
                    .foregroundStyle(.secondary)
                    .help(L("Remove this key"))
                    .uiTarget("prefs-shortcut-remove-\(row.table)-\(row.action)-\(k.key)")
            }
        }
    }

    private func help(_ k: ShortcutKey, first: Bool) -> String {
        var lines: [String] = []
        if k.fromFile { lines.append(L("In %@, from keymap.toml", "[\(k.table)]")) }
        if first, !row.isMenuRow { lines.append(L("The key the help and the status bar show")) }
        if KeyAction(rawValue: row.action)?.isLineMove == true {
            lines.append(L("With Shift, it also selects"))
        }
        if row.editable, !k.fromFile { lines.append(L("Click to press another key")) }
        return lines.joined(separator: "\n")
    }
}

/// A key as a pastille: the Mac's symbols, in the accent when it is not a
/// default key, with a small mark when it comes from a line of the file
/// the tab does not write (section 12.6).
struct KeyPastille: View {
    let text: String
    let accent: Bool
    let mark: Bool

    var body: some View {
        HStack(spacing: 2) {
            Text(text).font(.system(.body, design: .rounded).weight(.medium))
            if mark { Image(systemName: "doc.text").font(.system(size: 9)) }
        }
        .padding(.horizontal, 6).padding(.vertical, 1)
        .foregroundStyle(accent ? Color.accentColor : Color.primary)
        .background(RoundedRectangle(cornerRadius: 5).fill(Color.secondary.opacity(0.12)))
        .overlay(RoundedRectangle(cornerRadius: 5).stroke(accent ? Color.accentColor.opacity(0.6) : Color.secondary.opacity(0.3)))
    }
}
