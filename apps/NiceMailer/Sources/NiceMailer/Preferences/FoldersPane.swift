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

/// A field of the tab that takes the keyboard: the name or the key of a
/// row, by the row's id.
enum FolderField: Hashable {
    case name(String)
    case key(String)

    var row: String {
        switch self {
        case .name(let id), .key(let id): id
        }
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
    /// The field that has the keyboard. The tab keeps it rather than
    /// SwiftUI's focus: Tab and Shift-Tab go from field to field in the
    /// order of the rows (`field(after:)`), which AppKit's own loop of
    /// fields does not know, the rows of the list being made as they come
    /// into view. The row of the field is the row chosen.
    var focus: FolderField? {
        didSet {
            if let row = focus?.row, row != selection { selection = row }
        }
    }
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
        // A key typed for a row is the default one: nothing to keep.
        update(id) { $0.key = key == $0.standardKey ? nil : key }
        scheduleSave()
    }

    /// The name typed in a row, as it is typed: checked at once, sent when
    /// the field is left or Return is pressed (`commitName`).
    func setName(_ id: String, _ name: String) {
        update(id) { $0.name = name }
        namesTyped = true
    }

    /// Sends the names typed, if any was since the last call: leaving a
    /// field by Tab without typing writes nothing.
    func commitName() {
        guard namesTyped else { return }
        scheduleSave()
    }

    /// A name was typed and not sent yet (the whole state, names included,
    /// goes with each call).
    private var namesTyped = false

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

    // MARK: Focus

    /// The field after `field` (`backward`: before), in the order of the
    /// rows: the name then the key of each, the gaps left out, the screens
    /// after the folders; after the last, the first again, and the other
    /// way round. The first field when `field` is no longer there.
    static func field(after field: FolderField, in rows: [FolderRow], backward: Bool) -> FolderField? {
        let fields = rows.filter { !$0.isSeparator }.flatMap { [FolderField.name($0.id), .key($0.id)] }
        guard !fields.isEmpty else { return nil }
        guard let i = fields.firstIndex(of: field) else { return fields.first }
        return fields[(i + (backward ? fields.count - 1 : 1)) % fields.count]
    }

    /// The first field: the name of the first row.
    var firstField: FolderField? {
        (folders + screens).first { !$0.isSeparator }.map { .name($0.id) }
    }

    /// Tab (`backward`: Shift-Tab) in a field of the tab.
    func advance(backward: Bool) {
        guard let f = focus else {
            focus = firstField
            return
        }
        focus = Self.field(after: f, in: folders + screens, backward: backward)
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
        namesTyped = false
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

    init(client: any CoreCalling) {
        _settings = State(initialValue: FoldersSettings(client: client))
    }

    /// The widths of the columns, shared by the header and the rows.
    private enum Column {
        static let english: CGFloat = 130
        static let name: CGFloat = 170
        static let standard: CGFloat = 90
        static let key: CGFloat = 110
        /// The room between the name and the two key columns: the default
        /// key reads with the key chosen next to it, not with the name.
        static let keysGap: CGFloat = 32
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
            // Swift note: `ScrollViewReader` gives a proxy that scrolls the
            // list to a row by its id: the row of the field Tab goes to is
            // brought into view, so that its fields exist to take the keys.
            ScrollViewReader { proxy in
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
                // No line between the rows: the gaps alone draw one, so
                // that the blocks show.
                .listStyle(.inset(alternatesRowBackgrounds: false))
                .onChange(of: settings.focus) { _, f in
                    if let f { proxy.scrollTo(f.row) }
                }
            }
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
            // The keyboard starts in the name of the first row.
            if settings.focus == nil { settings.focus = settings.firstField }
            UIScript.preferencesFoldersOpened(settings)
        }
        // A change made elsewhere (the files by hand, this tab's own once
        // written): read again.
        .onChange(of: model.folderNames) { reload() }
        .onChange(of: model.folderOrder) { reload() }
        .onChange(of: model.keymap) { reload() }
        // A row clicked: its name field takes the keyboard at once, the
        // usual reason to click it, unless a field of that row has it
        // already (the selection follows the focus too). A gap has no
        // field.
        .onChange(of: settings.selection) { _, id in
            guard let id, settings.focus?.row != id,
                  (settings.folders + settings.screens).contains(where: { $0.id == id && !$0.isSeparator }) else { return }
            settings.focus = .name(id)
        }
    }

    private func reload() {
        settings.load(names: model.folderNames, order: model.folderOrder, keymap: model.keymap)
    }

    private var header: some View {
        HStack(spacing: 8) {
            Text(L("Folder")).frame(width: Column.english, alignment: .leading)
            Text(L("Name")).frame(width: Column.name, alignment: .leading)
            Text(L("Default key")).frame(width: Column.standard, alignment: .center)
                .padding(.leading, Column.keysGap)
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
                    FolderNameField(
                        text: row.name, invalid: p?.name != nil, focused: settings.focus == .name(row.id),
                        onChange: { settings.setName(row.id, $0) },
                        onCommit: { settings.commitName() },
                        onFocus: { settings.focus = .name(row.id) },
                        onTab: { settings.advance(backward: $0) }
                    )
                    .frame(width: Column.name)
                    .uiTarget("prefs-folder-name-\(row.id)")
                    Text(row.standardKey.map(KeyChord.display) ?? "—")
                        .foregroundStyle(.secondary)
                        .frame(width: Column.standard, alignment: .center)
                        .padding(.leading, Column.keysGap)
                    // Drawn as the name field: Delete in it goes back to
                    // the default key.
                    KeyCaptureField(
                        key: row.key, conflict: p?.conflict != nil, focused: settings.focus == .key(row.id),
                        onCapture: { settings.setKey(row.id, $0) },
                        onFocus: { settings.focus = .key(row.id) },
                        onTab: { settings.advance(backward: $0) },
                        onEscape: { settings.focus = nil }
                    )
                    .frame(width: Column.key)
                    .uiTarget("prefs-folder-key-\(row.id)")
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

// MARK: - The fields

/// Gives the keyboard to `view` once it is in a window, if it still wants
/// it then: a row brought into view by Tab is made after the focus moved
/// to it. Later, on the next turn of the main loop, so that SwiftUI is not
/// in the middle of an update.
@MainActor
private func takeFocus(_ view: NSView, wanted: @escaping () -> Bool, has: @escaping () -> Bool) {
    guard wanted(), !has() else { return }
    DispatchQueue.main.async {
        guard wanted(), !has(), let w = view.window else { return }
        w.makeFirstResponder(view)
    }
}

/// The name field of a row. AppKit rather than SwiftUI's `TextField`, for
/// Tab: an `NSTextField`'s delegate is told of it (`insertTab`) before the
/// window moves the keyboard, and sends it to the tab (`onTab`), which
/// knows the next field.
struct FolderNameField: NSViewRepresentable {
    let text: String
    let invalid: Bool
    let focused: Bool
    let onChange: (String) -> Void
    let onCommit: () -> Void
    let onFocus: () -> Void
    /// `true` for Shift-Tab.
    let onTab: (Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> FolderNameTextField {
        let f = FolderNameTextField()
        f.isBezeled = true
        f.bezelStyle = .roundedBezel
        f.isEditable = true
        f.lineBreakMode = .byTruncatingTail
        f.cell?.isScrollable = true
        f.wantsLayer = true
        f.layer?.cornerRadius = 5
        f.delegate = context.coordinator
        return f
    }

    func updateNSView(_ f: FolderNameTextField, context: Context) {
        context.coordinator.field = self
        f.onFocus = onFocus
        // Not while it is typed in: the text is the user's there.
        if f.currentEditor() == nil, f.stringValue != text { f.stringValue = text }
        f.layer?.borderColor = NSColor.systemRed.cgColor
        f.layer?.borderWidth = invalid ? 1.5 : 0
        f.wantsFocus = focused
        f.takeFocusIfWanted()
    }

    /// The field's delegate. Swift note: AppKit calls an object conforming
    /// to `NSTextFieldDelegate` for the field's events; SwiftUI keeps one
    /// per field (`makeCoordinator`) for as long as the field lives.
    final class Coordinator: NSObject, NSTextFieldDelegate {
        var field: FolderNameField?

        func controlTextDidChange(_ n: Notification) {
            if let f = n.object as? NSTextField { field?.onChange(f.stringValue) }
        }

        /// Left by a click elsewhere: the name is sent, as with Return.
        func controlTextDidEndEditing(_ n: Notification) {
            field?.onCommit()
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            switch selector {
            case #selector(NSResponder.insertTab(_:)):
                field?.onCommit()
                field?.onTab(false)
                return true
            case #selector(NSResponder.insertBacktab(_:)):
                field?.onCommit()
                field?.onTab(true)
                return true
            case #selector(NSResponder.insertNewline(_:)):
                field?.onCommit()
                return true
            default:
                return false
            }
        }
    }
}

/// The view of `FolderNameField`.
final class FolderNameTextField: NSTextField {
    var onFocus: (() -> Void)?
    var wantsFocus = false

    /// Typing in it: the window's field editor has the keyboard for it.
    var hasFocus: Bool {
        guard let editor = currentEditor() else { return false }
        return window?.firstResponder === editor
    }

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok { onFocus?() }
        return ok
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        takeFocusIfWanted()
    }

    func takeFocusIfWanted() {
        takeFocus(self, wanted: { [weak self] in self?.wantsFocus == true }, has: { [weak self] in self?.hasFocus ?? true })
    }
}

/// The key field of a row: while it has the keyboard, the key pressed is
/// the folder's (one character, with or without Shift, `isFolderKey`), and
/// the field keeps the keyboard, to show it, in red if another row has it.
/// Delete goes back to the default key (no button for it: the field looks
/// as the name field), Escape leaves the field, Tab and
/// Shift-Tab go to the next and previous field; another key (with ⌘, ⌥ or
/// ⌃, an arrow, Return) is refused with the system's beep.
///
/// AppKit rather than SwiftUI: SwiftUI has no view that takes a key
/// press as such, and a text field would show and keep a character typed.
struct KeyCaptureField: NSViewRepresentable {
    let key: String?
    let conflict: Bool
    let focused: Bool
    /// The key pressed, or `nil` for Delete (back to the default key).
    let onCapture: (String?) -> Void
    let onFocus: () -> Void
    /// `true` for Shift-Tab.
    let onTab: (Bool) -> Void
    let onEscape: () -> Void

    func makeNSView(context: Context) -> KeyCaptureView {
        KeyCaptureView()
    }

    func updateNSView(_ v: KeyCaptureView, context: Context) {
        v.onCapture = onCapture
        v.onFocus = onFocus
        v.onTab = onTab
        v.onEscape = onEscape
        v.key = key
        v.conflict = conflict
        v.wantsFocus = focused
        v.refresh()
        v.takeFocusIfWanted()
    }
}

/// The view of `KeyCaptureField`: a text field that cannot be typed in,
/// so that it looks as the name field next to it (white, its border, the
/// focus ring), but takes each key press itself.
final class KeyCaptureView: NSTextField {
    var key: String?
    var conflict = false
    var wantsFocus = false
    var onCapture: ((String?) -> Void)?
    var onFocus: (() -> Void)?
    var onTab: ((Bool) -> Void)?
    var onEscape: (() -> Void)?
    private(set) var capturing = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        isEditable = false
        isSelectable = false
        isBezeled = true
        bezelStyle = .roundedBezel
        drawsBackground = true
        backgroundColor = .textBackgroundColor
        focusRingType = .exterior
        wantsLayer = true
        layer?.cornerRadius = 5
        layer?.borderColor = NSColor.systemRed.cgColor
        setAccessibilityRole(.button)
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var acceptsFirstResponder: Bool { true }
    override var canBecomeKeyView: Bool { true }

    /// The whole field takes the click.
    override func hitTest(_ point: NSPoint) -> NSView? {
        frame.contains(point) ? self : nil
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
    }

    // The focus ring of a field that cannot be typed in: AppKit draws it
    // around the shape given here, as around the name field.
    override func drawFocusRingMask() {
        NSBezierPath(roundedRect: bounds, xRadius: 5, yRadius: 5).fill()
    }

    override var focusRingMaskBounds: NSRect { bounds }

    override func becomeFirstResponder() -> Bool {
        capturing = true
        refresh()
        noteFocusRingMaskChanged()
        onFocus?()
        return true
    }

    override func resignFirstResponder() -> Bool {
        capturing = false
        refresh()
        noteFocusRingMaskChanged()
        return true
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        takeFocusIfWanted()
    }

    func takeFocusIfWanted() {
        takeFocus(self, wanted: { [weak self] in self?.wantsFocus == true },
                  has: { [weak self] in self.map { $0.window?.firstResponder === $0 } ?? true })
    }

    override func keyDown(with event: NSEvent) {
        guard capturing else { return super.keyDown(with: event) }
        switch event.keyCode {
        case KeyCode.tab:
            onTab?(event.modifierFlags.contains(.shift))
        case KeyCode.escape:
            window?.makeFirstResponder(nil)
            onEscape?()
        case KeyCode.delete:
            onCapture?(nil)
        default:
            let spelling = KeyChord.of(event)
            guard FoldersSettings.isFolderKey(spelling) else {
                NSSound.beep()
                return
            }
            onCapture?(spelling)
        }
    }

    /// The text of the field. While it has the keyboard, its key is shown
    /// selected, as the text of the name field is when Tab arrives there:
    /// the next key pressed replaces it. A key another row has is red.
    static func value(key: String?, capturing: Bool, conflict: Bool, font: NSFont) -> NSAttributedString {
        guard let key else { return NSAttributedString(string: "") }
        var attributes: [NSAttributedString.Key: Any] = [
            .font: font,
            .foregroundColor: conflict ? NSColor.systemRed : NSColor.labelColor,
        ]
        if capturing {
            attributes[.backgroundColor] = NSColor.selectedTextBackgroundColor
            if !conflict { attributes[.foregroundColor] = NSColor.selectedTextColor }
        }
        return NSAttributedString(string: KeyChord.display(key), attributes: attributes)
    }

    func refresh() {
        // Without a key of its own, the field says what it waits for while
        // it has the keyboard.
        attributedStringValue = Self.value(key: key, capturing: capturing, conflict: conflict,
                                           font: font ?? .systemFont(ofSize: NSFont.systemFontSize))
        placeholderString = capturing ? L("Press a key") : nil
        // A key another row has: the red border of a name another row has.
        layer?.borderWidth = conflict ? 1.5 : 0
        setAccessibilityLabel(key.map(KeyChord.display) ?? (capturing ? L("Press a key") : L("Default key")))
    }
}
