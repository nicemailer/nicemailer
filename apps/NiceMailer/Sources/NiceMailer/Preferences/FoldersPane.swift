import AppKit
import SwiftUI

// The Folders tab of the Preferences (`docs/configuration.md`, "Folder
// names" and "Folder order"; `docs/keymap.md`, "Folder keys"): for each
// folder of the workflow, each virtual folder and each screen of the menu
// `;`, its English name, the name chosen, its key by default and the key
// chosen; the rows in the order of the lists of the app, moved by drag and
// drop, with the gaps between blocks as rows of their own.
//
// The app never writes the files: `folders_set` asks the core, which writes
// `config.toml` and `keymap.toml` line by line, keeping the user's comments.
// The tab reads what is in effect from the model (`folderNames`,
// `folderOrder`, `keymap`), which `ConfigChanged` and `KeymapChanged` keep
// up to date, a change made by hand in the files included.
//
// Applied at once, without a Save button: each change is sent as soon as
// the tab holds no mistake. A key two rows share, or a name two rows
// share, is shown in red as it is typed, and nothing is sent while a row
// is red; once every row is right again, the whole state goes in one call.
// So two folders swap their keys in two key presses: the first makes both
// red, the second makes both right, and both are written together.

// MARK: - The rows

/// One row of the tab: a folder, a virtual folder, a screen, or a gap.
struct FolderRow: Identifiable, Equatable {
    enum Kind: Equatable { case folder, virtual, screen, separator }

    /// The id of `[folder_names]` and `[folder_order]` (`waiting`,
    /// `all_mail`, `history`); for a gap, `|` and a number, unique in the
    /// tab (SwiftUI needs an id per row; the file writes `|` alone).
    var id: String
    var kind: Kind
    /// The English name, the default of `[folder_names]`: the column of
    /// the name that does not change.
    var english: String = ""
    /// The name typed; empty for the English one.
    var name: String = ""
    /// Its key in the menu `;` by default (`t`), as the file spells it.
    var standardKey: String?
    /// The key chosen in the tab; `nil` for the default one.
    var key: String?

    var isSeparator: Bool { kind == .separator }
    /// The key in effect.
    var effectiveKey: String? { key ?? standardKey }
    /// The name shown in the app.
    var shownName: String {
        let n = name.trimmingCharacters(in: .whitespaces)
        return n.isEmpty ? english : n
    }
}

/// What is wrong with a row, in the user's language: `conflict` and `name`
/// keep the tab from sending anything (red), `warning` does not (orange).
struct FolderRowProblems: Equatable {
    var conflict: String?
    var name: String?
    var warning: String?
    var blocks: Bool { conflict != nil || name != nil }
}

// MARK: - The state of the tab

/// The model of the tab. Its logic is in static functions, tested without a
/// view (`FoldersSettingsTests`).
///
/// Swift note: `@Observable` makes SwiftUI redraw what reads a property
/// when it changes; `@MainActor` keeps it on the thread of the interface.
@MainActor
@Observable
final class FoldersSettings {
    /// The folders and their gaps, in order.
    var folders: [FolderRow] = []
    /// The screens and their gaps, in order.
    var screens: [FolderRow] = []
    /// The row chosen in the list: the buttons under it act on it.
    var selection: String?
    /// Why the last change was refused, in the user's language.
    private(set) var error: String?
    /// The keys of the menu `;` and of the mail screen, for the checks.
    private(set) var keymap: Keymap = .defaults
    private(set) var loaded = false
    /// Calls to `folders_set` made, for the UI scenarios.
    private(set) var saves = 0
    /// The number of the next gap's id.
    private var nextSeparator = 0

    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
    }

    // MARK: Reading

    /// The rows from what is in effect. Not while a row is red: the user's
    /// unfinished change would be lost (the files have not changed since
    /// the tab last sent anything, so nothing new is missed either).
    func load(names: FolderNames, order: FolderOrder, keymap: Keymap) {
        self.keymap = keymap
        if loaded, hasBlockingProblem { return }
        let rows = Self.rows(names: names, order: order, keymap: keymap, separator: { FolderOrder.separator })
        // The gaps keep their ids from one reading to the next: new ids
        // would be new rows for SwiftUI, which would redraw the whole list
        // after each change, and lose the gap selected.
        let newFolders = Self.keepingGapIds(rows.folders, of: folders, fresh: separatorId)
        let newScreens = Self.keepingGapIds(rows.screens, of: screens, fresh: separatorId)
        if newFolders != folders { folders = newFolders }
        if newScreens != screens { screens = newScreens }
        loaded = true
    }

    /// The rows of the tab for the names, order and keys in effect.
    ///
    /// A name equal to the English one reads as "not named" (the core sends
    /// every name, the English one when the file has none). A key in effect
    /// other than the default one is a key chosen. `separator` gives the
    /// id of each gap.
    static func rows(names: FolderNames, order: FolderOrder, keymap: Keymap,
                     separator: () -> String) -> (folders: [FolderRow], screens: [FolderRow]) {
        func row(_ id: String, _ kind: FolderRow.Kind) -> FolderRow {
            if id == FolderOrder.separator { return FolderRow(id: separator(), kind: .separator) }
            let english = englishName(id, kind)
            let written = names.byRole[id] ?? english
            let standard = Keymap.defaults.menuKey(id: id)
            let inEffect = keymap.menuKey(id: id)
            return FolderRow(
                id: id, kind: kind, english: english,
                name: written == english ? "" : written,
                standardKey: standard,
                key: inEffect == standard ? nil : inEffect
            )
        }
        let virtual = Set(AppModel.Virtual.allCases.map(\.id))
        return (
            order.folders.map { row($0, virtual.contains($0) ? .virtual : .folder) },
            order.screens.map { row($0, .screen) }
        )
    }

    /// The English name of a folder, virtual folder or screen.
    static func englishName(_ id: String, _ kind: FolderRow.Kind) -> String {
        switch kind {
        case .screen: FolderNames.screenEnglish[id] ?? id
        case .virtual: AppModel.Virtual.allCases.first { $0.id == id }?.name ?? id
        case .folder: Role.names[id] ?? id
        case .separator: ""
        }
    }

    /// `rows` whose n-th gap takes the id of the n-th gap of `old`, or a
    /// new one from `fresh` when `old` has fewer gaps.
    static func keepingGapIds(_ rows: [FolderRow], of old: [FolderRow], fresh: () -> String) -> [FolderRow] {
        var ids = old.filter(\.isSeparator).map(\.id).makeIterator()
        return rows.map { r in
            guard r.isSeparator else { return r }
            var kept = r
            kept.id = ids.next() ?? fresh()
            return kept
        }
    }

    private func separatorId() -> String {
        nextSeparator += 1
        return "|\(nextSeparator)"
    }

    // MARK: Checks

    /// The problems of every row, by id.
    var problems: [String: FolderRowProblems] { Self.problems(folders + screens, keymap: keymap) }

    var hasBlockingProblem: Bool { problems.values.contains { $0.blocks } }

    /// The roles Quarantine moves to with a single key: those of the
    /// `quarantine` context of the core's defaults (`move_targets`), so
    /// that their list is written in the core only.
    static let quarantineTargets: Set<String> = Set(
        (Keymap.defaults.contexts[.quarantine] ?? []).compactMap { KeyAction(rawValue: $0.action)?.moveRole }
    )

    /// What is wrong with each row (`docs/keymap.md`, "Folder keys";
    /// `docs/configuration.md`, "Folder names"):
    ///
    /// - a key in effect that another row has, or another row of the menu
    ///   `;` the user added in `keymap.toml` (`S = "save.pdf"`): red;
    /// - a name longer than 24 characters, or that another row shows,
    ///   compared without case: red, the core would refuse it;
    /// - a key chosen for a target of Quarantine that a key of the mail
    ///   screen has: orange, since in Quarantine the folder's key wins (as
    ///   `d` and `i` by default, which is why only a chosen key is warned).
    static func problems(_ rows: [FolderRow], keymap: Keymap) -> [String: FolderRowProblems] {
        let items = rows.filter { !$0.isSeparator }
        let ids = Set(items.map(\.id))
        // The other rows of `;`: not a folder nor a screen of the tab.
        let extra = (keymap.menu("goto")?.entries ?? []).filter { e in
            !(e.action.hasPrefix("goto.") && ids.contains(String(e.action.dropFirst(5))))
        }
        var out: [String: FolderRowProblems] = [:]
        for row in items {
            var p = FolderRowProblems()
            if let k = row.effectiveKey {
                if let other = items.first(where: { $0.id != row.id && $0.effectiveKey == k }) {
                    p.conflict = L("Also the key of %@", other.shownName)
                } else if let e = extra.first(where: { $0.key == k }) {
                    p.conflict = L("Also the key of %@", KeyAction(rawValue: e.action)?.label ?? e.action)
                }
                if row.key != nil, quarantineTargets.contains(row.id),
                   let action = keymap.action(k, in: Keymap.mailChain), action.moveRole == nil {
                    p.warning = L("In Quarantine, this key no longer does: %@", action.label)
                }
            }
            let name = row.shownName
            if name.count > maxNameLength {
                p.name = L("At most %lld characters", maxNameLength)
            } else if let other = items.first(where: { $0.id != row.id && $0.shownName.lowercased() == name.lowercased() }) {
                p.name = L("Also the name of %@", other.english)
            }
            if p != FolderRowProblems() { out[row.id] = p }
        }
        return out
    }

    /// The longest name (`FOLDER_NAME_MAX_CHARS` in `config.rs`).
    static let maxNameLength = 24

    /// Whether `spelling` (`KeyChord.of`) can be a folder's key: one
    /// character typed, with or without Shift (`t`, `T`, `3`, `;`), no
    /// other modifier, as the core checks (`valid_folder_key`).
    static func isFolderKey(_ spelling: String) -> Bool {
        spelling.count == 1 && spelling != " "
    }

    // MARK: Changes

    /// The key captured for a row; the default key or `nil` goes back to
    /// the default.
    func setKey(_ id: String, _ key: String?) {
        update(id) { $0.key = key == $0.standardKey ? nil : key }
        scheduleSave()
    }

    /// The name typed in a row, as it is typed: checked at once, sent when
    /// the field is left or Return is pressed (`commitName`).
    func setName(_ id: String, _ name: String) {
        update(id) { $0.name = name }
    }

    func commitName() {
        scheduleSave()
    }

    private func update(_ id: String, _ change: (inout FolderRow) -> Void) {
        if let i = folders.firstIndex(where: { $0.id == id }) {
            change(&folders[i])
        } else if let i = screens.firstIndex(where: { $0.id == id }) {
            change(&screens[i])
        }
    }

    /// A drag and drop in the folders (`screens`: in the screens). The rows
    /// stay in their list: a screen is never among the folders.
    func move(screens inScreens: Bool, from offsets: IndexSet, to offset: Int) {
        if inScreens {
            screens = Self.normalized(Self.moved(screens, from: offsets, to: offset))
        } else {
            folders = Self.normalized(Self.moved(folders, from: offsets, to: offset))
        }
        scheduleSave()
    }

    /// The selected row one place up (`-1`) or down (`1`): the buttons
    /// under the list, the same as a drag.
    func moveSelection(by step: Int) {
        guard let id = selection else { return }
        let inScreens = screens.contains { $0.id == id }
        let rows = inScreens ? screens : folders
        guard let i = rows.firstIndex(where: { $0.id == id }), rows.indices.contains(i + step) else { return }
        move(screens: inScreens, from: [i], to: step > 0 ? i + 2 : i - 1)
    }

    func canMoveSelection(by step: Int) -> Bool {
        guard let id = selection else { return false }
        let rows = screens.contains { $0.id == id } ? screens : folders
        guard let i = rows.firstIndex(where: { $0.id == id }) else { return false }
        return rows.indices.contains(i + step)
    }

    /// A gap after the selected row: not after the last row, nor next to
    /// another gap.
    func addSeparator() {
        guard let (inScreens, i) = separatorPlace() else { return }
        let gap = FolderRow(id: separatorId(), kind: .separator)
        if inScreens { screens.insert(gap, at: i + 1) } else { folders.insert(gap, at: i + 1) }
        scheduleSave()
    }

    var canAddSeparator: Bool { separatorPlace() != nil }

    private func separatorPlace() -> (Bool, Int)? {
        guard let id = selection else { return nil }
        let inScreens = screens.contains { $0.id == id }
        let rows = inScreens ? screens : folders
        guard let i = rows.firstIndex(where: { $0.id == id }), !rows[i].isSeparator,
              i + 1 < rows.count, !rows[i + 1].isSeparator else { return nil }
        return (inScreens, i)
    }

    /// Removes the gap `id`.
    func removeSeparator(_ id: String) {
        folders.removeAll { $0.id == id && $0.isSeparator }
        screens.removeAll { $0.id == id && $0.isSeparator }
        if selection == id { selection = nil }
        scheduleSave()
    }

    /// `rows` with `offsets` moved before `offset`, as `onMove` gives them.
    static func moved(_ rows: [FolderRow], from offsets: IndexSet, to offset: Int) -> [FolderRow] {
        var out = rows
        out.move(fromOffsets: offsets, toOffset: offset)
        return out
    }

    /// Without the gaps a list cannot have: first, last, or next to
    /// another one (a drag can leave them there; the file would refuse
    /// them, `FolderOrder::complete` in `config.rs`).
    static func normalized(_ rows: [FolderRow]) -> [FolderRow] {
        var out: [FolderRow] = []
        for r in rows {
            if r.isSeparator, out.last?.isSeparator ?? true { continue }
            out.append(r)
        }
        while out.last?.isSeparator == true { out.removeLast() }
        return out
    }

    // MARK: Writing

    /// The parameters of `folders_set`: the whole state of the tab.
    static func params(folders: [FolderRow], screens: [FolderRow]) -> [String: Any] {
        let items = (folders + screens).filter { !$0.isSeparator }
        var names: [String: Any] = [:]
        var keys: [String: Any] = [:]
        for r in items {
            let n = r.name.trimmingCharacters(in: .whitespaces)
            names[r.id] = n.isEmpty ? NSNull() : n
            keys[r.id] = r.key ?? NSNull()
        }
        let ids = { (rows: [FolderRow]) in rows.map { $0.isSeparator ? FolderOrder.separator : $0.id } }
        return ["names": names, "keys": keys, "folders": ids(folders), "screens": ids(screens)]
    }

    /// Whether a save is already on its way: changes made in one go (two
    /// keys swapped, a drag that also drops a gap) make one call, which
    /// sends the state as it is when it runs.
    private var savePending = false

    /// Sends the state of the tab soon, once for the changes made until then.
    private func scheduleSave() {
        guard !savePending else { return }
        savePending = true
        Task {
            savePending = false
            await save()
        }
    }

    /// Sends the state of the tab, unless a row is red.
    func save() async {
        guard !hasBlockingProblem else { return }
        saves += 1
        do {
            let _: FoldersSetResult = try await client.call("folders_set", Self.params(folders: folders, screens: screens))
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

/// `folders_set`'s answer: which files changed.
struct FoldersSetResult: Decodable {
    var configWritten: Bool
    var keymapWritten: Bool
}

extension Keymap {
    /// The first key of `goto.<id>` in the menu `;`, as the file spells it.
    func menuKey(id: String) -> String? {
        menu("goto")?.entries.first { $0.action == "goto.\(id)" }?.key
    }
}

// MARK: - The view

/// The Folders tab.
struct FoldersPane: View {
    @Environment(AppModel.self) private var model
    @State private var settings: FoldersSettings
    /// The name field being edited, by row: leaving it sends the name, as
    /// Return does. Swift note: `@FocusState` follows which field has the
    /// keyboard; SwiftUI sets it, and the view reads it.
    @FocusState private var editedName: String?

    init(client: any CoreCalling) {
        _settings = State(initialValue: FoldersSettings(client: client))
    }

    /// The widths of the columns, shared by the header and the rows.
    private enum Column {
        static let english: CGFloat = 130
        static let name: CGFloat = 170
        static let standard: CGFloat = 80
        static let key: CGFloat = 110
    }

    /// Why the tab cannot change anything: a file the core refuses. The
    /// user's edit in progress is theirs to finish (`folders_set` would
    /// refuse it anyway).
    private var blockingFile: String? {
        // `configProblem` also says why `accounts.toml` is refused, which
        // changes nothing here.
        let config = model.configProblem.flatMap { $0.file?.hasSuffix("accounts.toml") == true ? nil : $0 }
        if let p = config ?? model.keymapProblem { return L("A file is refused, fix it first: %@", p.text) }
        return nil
    }

    var body: some View {
        // Swift note: `@Bindable` gives bindings (`$s.selection`) to the
        // properties of an `@Observable` object.
        @Bindable var s = settings
        let problems = settings.problems
        VStack(alignment: .leading, spacing: 8) {
            if let why = blockingFile {
                Text(why).foregroundStyle(.red).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-folders-blocked")
            }
            header
            List(selection: $s.selection) {
                Section(L("Folders")) {
                    ForEach(settings.folders) { row in rowView(row, problems[row.id]).tag(Optional(row.id)).listRowSeparator(.hidden) }
                        .onMove { settings.move(screens: false, from: $0, to: $1) }
                }
                Section(L("Screens")) {
                    ForEach(settings.screens) { row in rowView(row, problems[row.id]).tag(Optional(row.id)).listRowSeparator(.hidden) }
                        .onMove { settings.move(screens: true, from: $0, to: $1) }
                }
            }
            // No line between the rows: the gaps alone draw one, so that
            // the blocks show.
            .listStyle(.inset(alternatesRowBackgrounds: false))
            buttons
            if let e = settings.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled).uiTarget("prefs-folders-error")
            }
            Text(L("Drag the rows to change the order, everywhere the folders are listed. A key chosen here is the folder's in the menu ;, in the move menu m and in Quarantine. An empty name keeps the English one."))
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding()
        .disabled(blockingFile != nil)
        .task {
            reload()
            UIScript.preferencesFoldersOpened(settings)
        }
        // A change made elsewhere (the files by hand, this tab's own once
        // written): read again.
        .onChange(of: model.folderNames) { reload() }
        .onChange(of: model.folderOrder) { reload() }
        .onChange(of: model.keymap) { reload() }
        // A name field left, by a click elsewhere or Tab: its name is sent.
        .onChange(of: editedName) { old, _ in
            if old != nil { settings.commitName() }
        }
    }

    private func reload() {
        settings.load(names: model.folderNames, order: model.folderOrder, keymap: model.keymap)
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text(L("Folder")).frame(width: Column.english, alignment: .leading)
            Text(L("Name")).frame(width: Column.name, alignment: .leading)
            Text(L("Default key")).frame(width: Column.standard, alignment: .leading)
            Text(L("Key")).frame(width: Column.key, alignment: .leading)
        }
        .font(.callout.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.leading, 18)
    }

    @ViewBuilder
    private func rowView(_ row: FolderRow, _ p: FolderRowProblems?) -> some View {
        if row.isSeparator {
            HStack {
                VStack { Divider() }
                Button {
                    settings.removeSeparator(row.id)
                } label: {
                    Image(systemName: "minus.circle")
                }
                .buttonStyle(.borderless)
                .help(L("Remove this gap"))
                .uiTarget("prefs-folder-gap-remove-\(row.id.dropFirst())")
            }
            .frame(height: 14)
            .uiTarget("prefs-folder-gap-\(row.id.dropFirst())")
        } else {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    // A click on the English name selects the row, for the
                    // buttons under the list: nothing of its own takes the
                    // click there, so the list's table gets it.
                    Text(row.english)
                        .foregroundStyle(row.kind == .virtual ? Palette.accentText : Color.primary)
                        .lineLimit(1)
                        .frame(width: Column.english, alignment: .leading)
                        .uiTarget("prefs-folder-\(row.id)")
                    TextField("", text: Binding(get: { row.name }, set: { settings.setName(row.id, $0) }))
                        .textFieldStyle(.roundedBorder)
                        .focused($editedName, equals: row.id)
                        .onSubmit { settings.commitName() }
                        .frame(width: Column.name)
                        .overlay(RoundedRectangle(cornerRadius: 5).stroke(Color.red, lineWidth: p?.name != nil ? 1.5 : 0))
                        .uiTarget("prefs-folder-name-\(row.id)")
                    Text(row.standardKey.map(KeyChord.display) ?? "—")
                        .foregroundStyle(.secondary)
                        .frame(width: Column.standard, alignment: .leading)
                    HStack(spacing: 4) {
                        KeyCaptureField(key: row.key, conflict: p?.conflict != nil) { settings.setKey(row.id, $0) }
                            .frame(width: 70, height: 22)
                            .uiTarget("prefs-folder-key-\(row.id)")
                        if row.key != nil {
                            Button {
                                settings.setKey(row.id, nil)
                            } label: {
                                Image(systemName: "delete.left")
                            }
                            .buttonStyle(.borderless)
                            .help(L("Back to the default key"))
                            .uiTarget("prefs-folder-key-clear-\(row.id)")
                        }
                    }
                    .frame(width: Column.key, alignment: .leading)
                }
                ForEach([p?.conflict, p?.name].compactMap { $0 }, id: \.self) { message in
                    Text(message).font(.callout).foregroundStyle(.red)
                }
                if let w = p?.warning {
                    Text(w).font(.callout).foregroundStyle(.orange)
                }
            }
            .padding(.vertical, 2)
        }
    }

    private var buttons: some View {
        HStack(spacing: 8) {
            Button {
                settings.moveSelection(by: -1)
            } label: {
                Image(systemName: "arrow.up")
            }
            .disabled(!settings.canMoveSelection(by: -1))
            .help(L("Move up"))
            .uiTarget("prefs-folders-up")
            Button {
                settings.moveSelection(by: 1)
            } label: {
                Image(systemName: "arrow.down")
            }
            .disabled(!settings.canMoveSelection(by: 1))
            .help(L("Move down"))
            .uiTarget("prefs-folders-down")
            Button(L("Add a gap below")) { settings.addSeparator() }
                .disabled(!settings.canAddSeparator)
                .uiTarget("prefs-folders-add-gap")
            Spacer()
        }
    }
}

// MARK: - The key field

/// A field that takes the next key pressed as a folder's key: a click on
/// it, then the key. Escape gives up; a key that cannot be a folder's
/// (with ⌘, ⌥ or ⌃, an arrow, Return) is refused with the system's beep.
///
/// AppKit rather than SwiftUI: SwiftUI has no view that takes a key
/// press as such, and a text field would show and keep a character typed.
struct KeyCaptureField: NSViewRepresentable {
    let key: String?
    let conflict: Bool
    let onCapture: (String) -> Void

    func makeNSView(context: Context) -> KeyCaptureView {
        let v = KeyCaptureView()
        v.onCapture = onCapture
        return v
    }

    func updateNSView(_ v: KeyCaptureView, context: Context) {
        v.onCapture = onCapture
        v.key = key
        v.conflict = conflict
        v.refresh()
    }
}

/// The view of `KeyCaptureField`.
final class KeyCaptureView: NSView {
    var key: String?
    var conflict = false
    var onCapture: ((String) -> Void)?
    private(set) var capturing = false
    private let label = NSTextField(labelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 5
        layer?.borderWidth = 1
        label.alignment = .center
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.centerXAnchor.constraint(equalTo: centerXAnchor),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            label.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 4),
        ])
        setAccessibilityRole(.button)
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var acceptsFirstResponder: Bool { true }

    /// The whole field takes the click, its label included (a label would
    /// keep it otherwise).
    override func hitTest(_ point: NSPoint) -> NSView? {
        frame.contains(point) ? self : nil
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
    }

    override func becomeFirstResponder() -> Bool {
        capturing = true
        refresh()
        return true
    }

    override func resignFirstResponder() -> Bool {
        capturing = false
        refresh()
        return true
    }

    override func keyDown(with event: NSEvent) {
        guard capturing else { return super.keyDown(with: event) }
        if event.keyCode == KeyCode.escape {
            window?.makeFirstResponder(nil)
            return
        }
        let spelling = KeyChord.of(event)
        guard FoldersSettings.isFolderKey(spelling) else {
            NSSound.beep()
            return
        }
        window?.makeFirstResponder(nil)
        onCapture?(spelling)
    }

    func refresh() {
        if capturing {
            label.stringValue = L("Press a key")
            label.textColor = .secondaryLabelColor
        } else {
            label.stringValue = key.map(KeyChord.display) ?? ""
            label.textColor = conflict ? .systemRed : .labelColor
        }
        layer?.borderColor = (conflict ? NSColor.systemRed : capturing ? NSColor.controlAccentColor : NSColor.separatorColor).cgColor
        layer?.borderWidth = conflict || capturing ? 2 : 1
        setAccessibilityLabel(capturing ? L("Press a key") : (key.map(KeyChord.display) ?? L("Default key")))
    }
}
