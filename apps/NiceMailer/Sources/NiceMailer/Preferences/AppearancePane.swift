import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// The Appearance tab of the Preferences (`specifications/themes.md`,
/// section 12): the themes on the left, the editor of the one selected in
/// the middle, the preview on the right. Wider than the other tabs
/// (`PreferencesWindow.width(for:)`).
struct AppearancePane: View {
    @Environment(AppModel.self) private var model
    @State private var editor: ThemeEditor
    private let client: any CoreCalling

    /// The widths of the columns (section 12.2).
    enum Column {
        static let list: CGFloat = 200
        static let preview: CGFloat = 360
    }

    init(client: any CoreCalling, apply: @escaping (ThemeView) -> Void) {
        self.client = client
        _editor = State(initialValue: ThemeEditor(client: client, apply: apply))
    }

    var body: some View {
        HStack(spacing: 0) {
            themeList
                .frame(width: Column.list)
            Divider()
            // The rest, about 500 points; never more: a wide control
            // pushing it would cut the two other columns.
            editorColumn
                // Swift note: a child wider than its frame is centered in
                // it and overflows on both sides; on the left, over the
                // list of themes, whose rows then took no clicks. Aligned
                // on the leading edge and clipped, what is too wide is cut
                // on the right instead (the controls fall back to narrower
                // forms first: `ChoiceControl`).
                .frame(minWidth: 0, maxWidth: .infinity, alignment: .leading)
                .clipped()
            Divider()
            ThemePreviewColumn(editor: editor)
                .frame(width: Column.preview)
        }
        // The window's own background, which a window of a UI script, made
        // transparent, does not draw: its snapshots in dark showed white
        // text on white.
        .background(Color(nsColor: .windowBackgroundColor))
        .task {
            await editor.load(select: model.appearanceRequest)
            model.appearanceRequest = nil
            UIScript.preferencesAppearanceOpened(editor)
        }
        // "Edit Themes…" while the tab is open: the theme in effect.
        .onChange(of: model.appearanceRequest) { _, name in
            guard let name else { return }
            model.appearanceRequest = nil
            Task { await editor.select(name) }
        }
        .onChange(of: model.themesRevision) { _, _ in
            Task { await editor.themesChanged(model.themesChangedNames) }
        }
        .onChange(of: model.theme.revision) { _, _ in
            Task { await editor.themeChanged() }
        }
        .onChange(of: model.palettesRevision) { _, _ in
            Task { await editor.palettesChanged() }
        }
        .onDisappear { editor.forgetHistory() }
        // A sheet of the window; in UI script mode the same view over the
        // tab, in the window the script clicks in (a sheet is a window of
        // its own, out of its reach).
        .sheet(item: UIScript.isActive ? .constant(nil) : $editor.sheet) { n in
            ThemeSheet(editor: editor, naming: n) { editor.sheet = nil }
        }
        .overlay {
            if UIScript.isActive, let n = editor.sheet {
                ZStack {
                    Color.black.opacity(0.2)
                    ThemeSheet(editor: editor, naming: n) { editor.sheet = nil }
                        .id(n.id)
                        .background(RoundedRectangle(cornerRadius: 10).fill(.background))
                }
            }
        }
        .background(UndoShortcuts(editor: editor))
    }

    // MARK: The list

    private var themeList: some View {
        VStack(spacing: 0) {
            List(selection: Binding(
                get: { editor.selected },
                set: { name in if let name { Task { await editor.select(name) } } }
            )) {
                Section(L("Built-in themes")) {
                    ForEach(editor.builtinEntries) { listRow($0).tag(Optional($0.name)) }
                }
                Section(L("My themes")) {
                    ForEach(editor.userEntries) { listRow($0).tag(Optional($0.name)) }
                }
            }
            .listStyle(.sidebar)
            // A `.toml` dropped on the list is imported (section 12.8).
            .dropDestination(for: URL.self) { urls, _ in
                guard let url = urls.first(where: { $0.pathExtension == "toml" }) else { return false }
                importFile(url)
                return true
            }
            .uiTarget("prefs-theme-list")
            Divider()
            listButtons
                .padding(6)
        }
    }

    private func listRow(_ e: ThemeEditor.Entry) -> some View {
        HStack(spacing: 6) {
            Text(e.displayName).lineLimit(1)
            Spacer()
            if let error = e.error {
                Image(systemName: "exclamationmark.octagon.fill")
                    .foregroundStyle(.red)
                    .help(error.text)
            }
            if e.name == editor.current {
                Image(systemName: "checkmark").foregroundStyle(.secondary)
                    .accessibilityLabel(L("Theme in use"))
            }
        }
        .uiTarget("prefs-theme-\(e.name)")
    }

    private var listButtons: some View {
        HStack(spacing: 4) {
            Menu {
                Section(L("New from")) {
                    ForEach(editor.parents) { p in
                        Button(p.displayName) { editor.sheet = .create(parent: p.name) }
                    }
                }
            } label: {
                Image(systemName: "plus")
            }
            .menuIndicator(.hidden)
            .fixedSize()
            .help(L("New theme"))
            .uiTarget("prefs-theme-new")
            Button(L("Duplicate")) { editor.sheet = .duplicate }
                .disabled(editor.selectedEntry == nil || editor.selectedEntry?.error != nil)
                .uiTarget("prefs-theme-duplicate")
            Spacer()
            let builtin = editor.selectedEntry?.builtin ?? true
            Menu {
                Button(L("Rename…")) { editor.sheet = .rename }.disabled(builtin)
                Button(L("Delete…")) { editor.sheet = .delete }.disabled(builtin)
                Button(L("Reveal in Finder")) { reveal() }.disabled(builtin)
                Divider()
                Button(L("Export…")) { exportSelected() }.disabled(editor.selectedEntry?.error != nil)
                Button(L("Import…")) { chooseImport() }
            } label: {
                Image(systemName: "ellipsis.circle")
            }
            .menuIndicator(.hidden)
            .fixedSize()
            .uiTarget("prefs-theme-more")
        }
        .controlSize(.small)
    }

    // MARK: The editor

    private var editorColumn: some View {
        VStack(alignment: .leading, spacing: 10) {
            header
            if let entry = editor.selectedEntry {
                if let problem = entry.error {
                    refused(entry, problem)
                } else {
                    if entry.builtin { builtinBanner(entry) }
                    ForEach(editor.generalWarnings, id: \.self) { w in
                        Label(w, systemImage: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                            .font(.callout)
                    }
                    filters
                    sections
                }
            }
            if let e = editor.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-theme-error")
            }
        }
        .padding()
    }

    /// The displayed name, "From Clean" (a click selects the parent) and
    /// "Use This Theme" (section 12.2).
    @ViewBuilder
    private var header: some View {
        if let entry = editor.selectedEntry {
            HStack(alignment: .firstTextBaseline) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(entry.displayName).font(.title2.weight(.semibold))
                        .uiTarget("prefs-theme-title")
                    if let parent = entry.parent {
                        Button(L("From %@", editor.displayName(parent))) {
                            Task { await editor.select(parent) }
                        }
                        .buttonStyle(.link)
                        .uiTarget("prefs-theme-parent")
                    }
                }
                Spacer()
                Button(L("Use This Theme")) { Task { await editor.use() } }
                    .disabled(entry.name == editor.current || entry.error != nil)
                    .uiTarget("prefs-theme-use")
            }
        }
    }

    /// A built-in theme: shown, not changed (section 12.2).
    private func builtinBanner(_ entry: ThemeEditor.Entry) -> some View {
        HStack {
            Image(systemName: "lock")
            Text(L("Built-in themes are not changed."))
            Spacer()
            Button(L("Create a Theme from %@", entry.displayName)) { editor.sheet = .create(parent: entry.name) }
                .uiTarget("prefs-theme-create-from")
        }
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 6).fill(Color.secondary.opacity(0.1)))
    }

    /// A refused theme: its error and its file, no controls (section 12.2).
    /// The editor comes back by itself once the file is fixed
    /// (`ThemesChanged`).
    private func refused(_ entry: ThemeEditor.Entry, _ problem: KeymapProblem) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(L("This theme is refused"), systemImage: "exclamationmark.octagon.fill")
                .foregroundStyle(.red)
                .font(.headline)
            Text(problem.text).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .uiTarget("prefs-theme-refused")
            HStack {
                Button(L("Open the File")) { openFile(entry) }
                Button(L("Reveal in Finder")) { reveal() }
            }
            Spacer()
        }
    }

    private var filters: some View {
        HStack {
            TextField(L("Search"), text: $editor.search)
                .textFieldStyle(.roundedBorder)
                .frame(maxWidth: 220)
                .uiTarget("prefs-theme-search")
            Toggle(L("Only modified values"), isOn: $editor.onlyModified)
                .disabled(!editor.editable)
                .uiTarget("prefs-theme-only-modified")
        }
    }

    private var sections: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(ThemeSection.allCases) { section in
                    let keys = editor.rows(section)
                    if !keys.isEmpty || (section == .colors && editor.showPaletteSection) {
                        ThemeSectionView(editor: editor, section: section, keys: keys, client: client)
                    }
                }
            }
            .padding(.trailing, 8)
        }
    }

    // MARK: Files

    private func fileURL(_ entry: ThemeEditor.Entry?) -> URL? {
        guard let f = entry?.file else { return nil }
        return URL(fileURLWithPath: f)
    }

    /// The file in the default text editor of the Mac.
    private func openFile(_ entry: ThemeEditor.Entry) {
        guard let url = fileURL(entry) else { return }
        client.openExternally(url)
    }

    /// The file selected in the Finder. UI script mode records its folder
    /// instead, through the core's stand-in.
    private func reveal() {
        guard let url = fileURL(editor.selectedEntry) else { return }
        if UIScript.isActive {
            client.openExternally(url.deletingLastPathComponent())
        } else {
            NSWorkspace.shared.activateFileViewerSelecting([url])
        }
    }

    /// Export…: a save panel, with "Include the values of …" when the
    /// parent is a theme of the user (section 12.8).
    private func exportSelected() {
        guard !UIScript.isActive else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "toml") ?? .plainText]
        panel.nameFieldStringValue = (editor.selected ?? "theme") + ".toml"
        let flatten = NSButton(checkboxWithTitle: "", target: nil, action: nil)
        if editor.exportOffersFlatten, let p = editor.selectedEntry?.parent {
            flatten.title = L("Include the values of “%@”", editor.displayName(p))
            flatten.state = .on
            panel.accessoryView = flatten
        }
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            Task { @MainActor in
                guard let r = await editor.export(flatten: editor.exportOffersFlatten && flatten.state == .on) else { return }
                do {
                    try r.text.write(to: url, atomically: true, encoding: .utf8)
                } catch {
                    editor.error = error.localizedDescription
                }
            }
        }
    }

    /// Import…: an open panel for a `.toml` file.
    private func chooseImport() {
        guard !UIScript.isActive else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "toml") ?? .plainText]
        panel.allowsMultipleSelection = false
        panel.begin { response in
            guard response == .OK, let url = panel.url else { return }
            MainActor.assumeIsolated { importFile(url) }
        }
    }

    /// The app reads the file and gives its text to the core, which checks
    /// it as a file of the folder (section 12.8).
    private func importFile(_ url: URL) {
        Task {
            do {
                let text = try String(contentsOf: url, encoding: .utf8)
                await editor.importFile(text: text, fileName: url.lastPathComponent)
            } catch {
                editor.error = error.localizedDescription
            }
        }
    }
}

/// ⌘Z and ⇧⌘Z (section 12.7): hidden buttons whose shortcuts the window
/// sends here while the tab is shown. Disabled with nothing to undo, so
/// that a text field keeps its own undo then.
struct UndoShortcuts: View {
    let editor: ThemeEditor

    var body: some View {
        ZStack {
            Button("") { Task { await editor.undo() } }
                .keyboardShortcut("z", modifiers: .command)
                .disabled(editor.undoStack.isEmpty)
            Button("") { Task { await editor.redo() } }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(editor.redoStack.isEmpty)
        }
        .opacity(0)
        .accessibilityHidden(true)
    }
}

/// One section of the editor, folded or not (section 12.5). The tab opens
/// with Fonts unfolded and the other sections folded, every time: a folded
/// section does not make its rows, and making the sixty rows of the editor
/// was most of the time the tab took to open. The state is the view's, not
/// the theme's, and is not remembered: a section unfolded once would
/// otherwise stay so, and the tab would grow slow again.
struct ThemeSectionView: View {
    let editor: ThemeEditor
    let section: ThemeSection
    let keys: [String]
    let client: any CoreCalling
    @State private var expanded: Bool

    /// Swift note: a `@State` is given its first value in `init`, through
    /// its storage `_expanded`, rather than in `onAppear`: the first layout
    /// already has it, and does not make the rows of a section about to be
    /// folded.
    init(editor: ThemeEditor, section: ThemeSection, keys: [String], client: any CoreCalling) {
        self.editor = editor
        self.section = section
        self.keys = keys
        self.client = client
        _expanded = State(initialValue: ThemeSectionView.unfoldedAtFirst(section))
    }

    /// The section unfolded when the tab opens.
    static func unfoldedAtFirst(_ section: ThemeSection) -> Bool { section == .fonts }

    /// A search or "Only modified values" unfolds every section, so that
    /// the rows they keep are seen: a folded section would hide them.
    static func shown(expanded: Bool, search: String, onlyModified: Bool) -> Bool {
        expanded || !search.isEmpty || onlyModified
    }
    /// Individual color rows under Colors start folded so most users pick a
    /// palette without wading through 18 color pickers; search or "Only
    /// modified values" expands them automatically.
    @State private var colorsExpanded = false

    private var showIndividualColors: Bool {
        colorsExpanded || !editor.search.isEmpty || editor.onlyModified
    }

    var body: some View {
        DisclosureGroup(isExpanded: Binding(
            get: { ThemeSectionView.shown(expanded: expanded, search: editor.search, onlyModified: editor.onlyModified) },
            set: { expanded = $0 }
        )) {
            VStack(alignment: .leading, spacing: 8) {
                if section == .colors {
                    if editor.showPaletteSection {
                        ThemePalettePicker(editor: editor, client: client)
                    }
                    if !keys.isEmpty {
                        DisclosureGroup(isExpanded: Binding(
                            get: { showIndividualColors },
                            set: { colorsExpanded = $0 }
                        )) {
                            VStack(alignment: .leading, spacing: 8) {
                                if editor.editable {
                                    Text(L("Editing a color below only changes this theme. Choosing another palette resets custom colors."))
                                        .font(.caption)
                                        .foregroundStyle(.secondary)
                                }
                                ForEach(ThemeColorGroup.allCases, id: \.self) { group in
                                    let rows = keys.filter(group.keys.contains)
                                    if !rows.isEmpty {
                                        Text(group.title).font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                                            .padding(.top, 4)
                                        ForEach(rows, id: \.self) { ThemeKeyRow(editor: editor, key: $0) }
                                    }
                                }
                            }
                            .padding(.top, 6)
                        } label: {
                            let n = editor.ownCount(.colors)
                            Text(n == 0 ? L("Customize individual colors") : L("Customize individual colors · %lld modified", n))
                                .font(.subheadline.weight(.medium))
                                .uiTarget("prefs-theme-colors-disclosure")
                        }
                        .padding(.top, 4)
                    }
                } else {
                    ForEach(keys, id: \.self) { ThemeKeyRow(editor: editor, key: $0) }
                }
            }
            .padding(.top, 6)
            // Made only while unfolded: a UI script reads which sections
            // have their rows (`prefs_theme_unfolded`).
            .onAppear { if UIScript.isActive { UIScript.themeUnfolded.insert(section.rawValue) } }
            .onDisappear { if UIScript.isActive { UIScript.themeUnfolded.remove(section.rawValue) } }
        } label: {
            // The whole title folds and unfolds the section, not only its
            // chevron, which is all a `DisclosureGroup` of macOS answers.
            Button { expanded.toggle() } label: {
                Text(title).font(.headline)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .uiTarget("prefs-theme-section-\(section.rawValue)")
        }
    }

    /// "List · 2 modified".
    private var title: String {
        let n = editor.ownCount(section)
        return n == 0 ? section.title : L("%1$@ · %2$lld modified", section.title, n)
    }
}

/// Visual color palette selector shown at the top of the Colors section in
/// Settings > Appearance: lets users pick one palette for both Light & Dark,
/// or separate palettes for Light and Dark, with live color swatch previews.
struct ThemePalettePicker: View {
    let editor: ThemeEditor
    let client: any CoreCalling

    private var mode: ThemeEditor.PaletteMode { editor.paletteMode }

    private var previewIsDark: Bool {
        switch mode {
        case .light: false
        case .dark: true
        case .both: editor.previewDark
        }
    }

    private var swatchAppearance: NSAppearance {
        NSAppearance(named: previewIsDark ? .darkAqua : .aqua) ?? NSApplication.shared.effectiveAppearance
    }

    private var validPalettes: [PaletteEntry] { editor.palettes.filter { $0.error == nil } }
    private var refusedPalettes: [PaletteEntry] { editor.palettes.filter { $0.error != nil } }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(L("Color palette"))
                    .font(.subheadline.weight(.semibold))
                Spacer()
                Picker("", selection: Binding(
                    get: { editor.paletteMode },
                    set: { newMode in
                        editor.paletteMode = newMode
                        if newMode == .light { editor.previewAppearance = .light }
                        else if newMode == .dark { editor.previewAppearance = .dark }
                    }
                )) {
                    Text(L("Light & Dark")).tag(ThemeEditor.PaletteMode.both)
                    Text(L("Light")).tag(ThemeEditor.PaletteMode.light)
                    Text(L("Dark")).tag(ThemeEditor.PaletteMode.dark)
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .controlSize(.small)
                .fixedSize()
                .uiPicker("prefs-palette-mode", titles: [L("Light & Dark"), L("Light"), L("Dark")]) { i in
                    let m = ThemeEditor.PaletteMode.allCases[i]
                    editor.paletteMode = m
                    if m == .light { editor.previewAppearance = .light }
                    else if m == .dark { editor.previewAppearance = .dark }
                }
                if editor.hasOwnPalette {
                    Button {
                        Task { await editor.setPalette(light: nil, dark: nil) }
                    } label: {
                        Image(systemName: "arrow.uturn.backward")
                    }
                    .buttonStyle(.borderless)
                    .disabled(!editor.editable)
                    .help(L("Reset palette to parent theme"))
                    .uiTarget("prefs-palette-reset")
                }
            }

            if let active = editor.theme?.palette {
                HStack(spacing: 4) {
                    if active.light == active.dark {
                        Text(L("Active palette: %@", editor.paletteDisplayName(active.light)))
                    } else {
                        Text(L("Light: %1$@ · Dark: %2$@", editor.paletteDisplayName(active.light), editor.paletteDisplayName(active.dark)))
                    }
                    if let origin = editor.theme?.paletteOrigin, origin != editor.theme?.name, origin != "config" {
                        Text(L("(from %@)", editor.displayName(origin)))
                    }
                }
                .font(.caption)
                .foregroundStyle(.secondary)
            }

            let columns = [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)]
            LazyVGrid(columns: columns, spacing: 6) {
                ForEach(validPalettes) { p in
                    paletteCard(p)
                }
            }

            ForEach(refusedPalettes) { p in
                if let err = p.error {
                    Label("\(p.shownName): \(err.text)", systemImage: "exclamationmark.triangle.fill")
                        .font(.caption)
                        .foregroundStyle(.orange)
                }
            }

            HStack(spacing: 6) {
                Text(L("Drop .toml palette files in palettes/ to add more."))
                    .font(.caption)
                    .foregroundStyle(.secondary)
                if !editor.palettesPath.isEmpty {
                    Button(L("Open Folder")) { openPalettesFolder() }
                        .buttonStyle(.link)
                        .font(.caption)
                        .uiTarget("prefs-palette-open-folder")
                }
            }
        }
        .padding(.bottom, 4)
    }

    private func isActive(_ p: PaletteEntry) -> Bool {
        guard let active = editor.theme?.palette else { return false }
        switch mode {
        case .both: return active.light == p.name && active.dark == p.name
        case .light: return active.light == p.name
        case .dark: return active.dark == p.name
        }
    }

    private func paletteCard(_ p: PaletteEntry) -> some View {
        let active = isActive(p)
        let swatches = p.preview(dark: previewIsDark)
        let appearance = swatchAppearance
        return Button {
            selectPalette(p)
        } label: {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 4) {
                    Text(p.shownName)
                        .font(.callout.weight(active ? .semibold : .regular))
                        .foregroundStyle(.primary)
                        .lineLimit(1)
                    if !p.builtin {
                        Text(L("User"))
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 2)
                    if active {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(Color.accentColor)
                    }
                }
                HStack(spacing: 3) {
                    ForEach(Array(swatches.enumerated()), id: \.offset) { _, spec in
                        RoundedRectangle(cornerRadius: 3, style: .continuous)
                            .fill(Color(nsColor: ThemeColor.resolveSpec(spec, for: appearance)))
                            .overlay(
                                RoundedRectangle(cornerRadius: 3, style: .continuous)
                                    .strokeBorder(Color.primary.opacity(0.14), lineWidth: 0.5)
                            )
                            .frame(height: 13)
                    }
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(active ? Color.accentColor.opacity(0.10) : Color.secondary.opacity(0.06))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(active ? Color.accentColor : Color.secondary.opacity(0.22), lineWidth: active ? 1.5 : 0.75)
            )
            .opacity(editor.editable ? 1 : 0.65)
        }
        .buttonStyle(.plain)
        .disabled(!editor.editable)
        .uiTarget("prefs-palette-\(p.name)")
    }

    private func selectPalette(_ p: PaletteEntry) {
        let current = editor.theme?.palette
        let fallback = editor.previewTheme.map(PaletteChooser.defaultPalette(for:)) ?? "clean"
        let light: String
        let dark: String
        switch mode {
        case .both:
            light = p.name
            dark = p.name
        case .light:
            light = p.name
            dark = current?.dark ?? fallback
        case .dark:
            light = current?.light ?? fallback
            dark = p.name
        }
        Task { await editor.setPalette(light: light, dark: dark) }
    }

    private func openPalettesFolder() {
        let url = URL(fileURLWithPath: editor.palettesPath)
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        if UIScript.isActive {
            client.openExternally(url)
        } else {
            NSWorkspace.shared.open(url)
        }
    }
}

/// The sheet of New, Duplicate and Rename, or of Delete.
struct ThemeSheet: View {
    let editor: ThemeEditor
    let naming: ThemeEditor.Sheet
    let close: () -> Void

    var body: some View {
        if case .delete = naming {
            ThemeDeleteSheet(editor: editor, close: close)
        } else {
            ThemeNameSheet(editor: editor, naming: naming, close: close)
        }
    }
}

/// "Delete the theme “Sépia”?" (section 12.4): its file goes to the Trash.
/// A theme others extend cannot go: the sheet names them, and only
/// cancels.
struct ThemeDeleteSheet: View {
    let editor: ThemeEditor
    let close: () -> Void

    var body: some View {
        let children = editor.children
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Delete the theme “%@”?", editor.selectedEntry?.displayName ?? "")).font(.headline)
            if children.isEmpty {
                Text(L("Its file will be moved to the Trash."))
            } else {
                Text(L("Other themes extend it: %@", children.map(\.displayName).joined(separator: ", ")))
                    .foregroundStyle(.red)
                    .uiTarget("prefs-theme-delete-children")
            }
            HStack {
                Spacer()
                Button(L("Cancel"), role: .cancel, action: close).keyboardShortcut(.cancelAction)
                    .uiTarget("prefs-theme-delete-cancel")
                Button(L("Delete"), role: .destructive) {
                    Task {
                        await editor.delete()
                        close()
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!children.isEmpty)
                .uiTarget("prefs-theme-delete-ok")
            }
        }
        .padding(20)
        .frame(width: 360)
    }
}

/// The name sheet of New, Duplicate and Rename (section 12.3): filled in,
/// and a name already taken said under the field.
struct ThemeNameSheet: View {
    let editor: ThemeEditor
    let naming: ThemeEditor.Sheet
    let close: () -> Void
    @State private var name = ""
    @State private var busy = false

    private var except: String? {
        if case .rename = naming { return editor.selected }
        return nil
    }

    private var problem: String? {
        let trimmed = name.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty || trimmed.count > 40 { return L("1 to 40 characters") }
        if editor.nameTaken(trimmed, except: except) { return L("A theme already has this name") }
        return nil
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title).font(.headline)
            TextField(L("Name"), text: $name)
                .frame(width: 280)
                .onSubmit(validate)
                .uiTarget("prefs-theme-name-field")
            Text(problem ?? " ").font(.caption).foregroundStyle(.red)
                .uiTarget("prefs-theme-name-problem")
            HStack {
                Spacer()
                Button(L("Cancel"), role: .cancel, action: close).keyboardShortcut(.cancelAction)
                Button(action: validate) { Text(button) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(problem != nil || busy)
                    .uiTarget("prefs-theme-name-ok")
            }
        }
        .padding(20)
        .onAppear { name = initial }
    }

    private var title: String {
        switch naming {
        case .create(let p): L("New theme from %@", editor.displayName(p))
        case .duplicate: L("Duplicate “%@”", editor.selectedEntry?.displayName ?? "")
        case .rename, .delete: L("Rename “%@”", editor.selectedEntry?.displayName ?? "")
        }
    }

    private var button: String {
        switch naming {
        case .create, .duplicate: L("Create")
        case .rename, .delete: L("Rename")
        }
    }

    private var initial: String {
        switch naming {
        case .create: editor.freeName(L("New theme"))
        case .duplicate: editor.freeName(L("Copy of %@", editor.selectedEntry?.displayName ?? ""))
        case .rename, .delete: editor.selectedEntry?.displayName ?? ""
        }
    }

    private func validate() {
        guard problem == nil, !busy else { return }
        busy = true
        let shown = name.trimmingCharacters(in: .whitespaces)
        Task {
            let done: Bool = switch naming {
            case .create(let p): await editor.create(shown, extends: p)
            case .duplicate: await editor.duplicate(shown)
            case .rename, .delete: await editor.rename(shown)
            }
            busy = false
            if done { close() }
        }
    }
}

/// The right column (section 12.7): the appearance of the preview and the
/// text size, global.
struct ThemePreviewColumn: View {
    @Environment(AppModel.self) private var model
    @Bindable var editor: ThemeEditor
    /// Made when the column first appears: a model of its own, on the
    /// invented mails (`ThemePreviewRenderer`).
    @State private var renderer: ThemePreviewRenderer?
    @State private var windowImage: NSImage?
    @State private var menuImage: NSImage?
    /// The appearance of the Preferences: "System" draws the preview in it,
    /// and draws it again when it changes.
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Picker("", selection: $editor.previewAppearance) {
                Text(L("Light")).tag(ThemeEditor.PreviewAppearance.light)
                Text(L("Dark")).tag(ThemeEditor.PreviewAppearance.dark)
                Text(L("System")).tag(ThemeEditor.PreviewAppearance.system)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .uiTarget("prefs-theme-preview-appearance")
            HStack {
                Text(L("Text size: %lld pt, for every theme", Int(model.textSize.size.rounded())))
                    .font(.callout)
                Spacer()
                Button { model.changeTextSize(.smaller) } label: { Image(systemName: "minus") }
                    .help(L("Smaller text"))
                Button { model.changeTextSize(.bigger) } label: { Image(systemName: "plus") }
                    .help(L("Bigger text"))
            }
            pictures
            Spacer(minLength: 0)
        }
        .padding()
        .task {
            let r = ThemePreviewRenderer()
            await r.load(like: model)
            renderer = r
            redraw()
        }
        // Each change, a step of a drag included: the values not written yet
        // are in `previewTheme` (section 12.7).
        .onChange(of: editor.previewTheme) { _, _ in redraw() }
        .onChange(of: editor.previewAppearance) { _, _ in redraw() }
        .onChange(of: model.textSize.size) { _, _ in redraw() }
        .onChange(of: colorScheme) { _, _ in redraw() }
    }

    /// The window made small, then the menu Move open under it, at the
    /// same scale: what the section Menus and panels changes.
    @ViewBuilder private var pictures: some View {
        if let windowImage {
            let scale = ThemePreviewColumn.width / ThemePreviewRenderer.windowSize.width
            VStack(alignment: .leading, spacing: 12) {
                Image(nsImage: windowImage)
                    .resizable()
                    .interpolation(.high)
                    .frame(width: ThemePreviewColumn.width, height: windowImage.size.height * scale)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(.separator))
                    .uiTarget("prefs-theme-preview")
                if let menuImage {
                    // The menu twice as large as the window: at the window's
                    // scale its rows could not be read.
                    let menuScale = min(1, scale * 2)
                    Image(nsImage: menuImage)
                        .resizable()
                        .interpolation(.high)
                        .frame(width: menuImage.size.width * menuScale, height: menuImage.size.height * menuScale)
                        .uiTarget("prefs-theme-preview-menu")
                }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L("Preview of the theme"))
        } else if editor.theme != nil {
            ProgressView().controlSize(.small).frame(width: ThemePreviewColumn.width, height: 200)
        }
    }

    /// The width of the window made small: the column's, less its margins.
    static let width: CGFloat = 328

    private var appearance: NSAppearance? {
        switch editor.previewAppearance {
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        case .system: NSApp.effectiveAppearance
        }
    }

    /// Draws the preview again, in the theme being edited.
    private func redraw() {
        guard let renderer, let theme = editor.previewTheme else {
            windowImage = nil
            menuImage = nil
            return
        }
        windowImage = renderer.window(theme, appearance: appearance)
        menuImage = renderer.menu(theme, appearance: appearance)
        editor.previewDrawn += 1
    }
}
