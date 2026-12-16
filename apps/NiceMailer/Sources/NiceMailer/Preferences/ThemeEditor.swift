import AppKit
import Observation

/// The model of the Appearance tab (`specifications/themes.md`, section 12):
/// the themes listed, the one selected and its values, the writes and
/// their undoing. The core writes every file (section 12.9): this model
/// only calls it, and reads the theme it answers.
///
/// Swift note: `@MainActor` keeps every use of the model on the main
/// thread, where SwiftUI reads it; `@Observable` redraws a view when a
/// property its `body` read changes.
@MainActor
@Observable
final class ThemeEditor {
    // MARK: What the core gives

    /// One theme of `theme_list` (`nm_api::ThemeEntry`).
    struct Entry: Decodable, Equatable, Identifiable {
        let name: String
        /// The name shown; the file's name for a core without it.
        let displayName: String
        /// `builtin` or `user`.
        let origin: String
        let file: String?
        let parent: String?
        /// Why it cannot be used: its file, or one it extends, is refused.
        let error: KeymapProblem?
        var id: String { name }
        var builtin: Bool { origin == "builtin" }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            name = try c.decode(String.self, forKey: .name)
            let shown = try c.decodeIfPresent(String.self, forKey: .displayName) ?? ""
            displayName = shown.isEmpty ? name : shown
            origin = try c.decode(String.self, forKey: .origin)
            file = try c.decodeIfPresent(String.self, forKey: .file)
            parent = try c.decodeIfPresent(String.self, forKey: .parent)
            error = try c.decodeIfPresent(KeymapProblem.self, forKey: .error)
        }

        private enum CodingKeys: String, CodingKey { case name, displayName, origin, file, parent, error }
    }

    private struct ListView: Decodable {
        let selected: String
        let themes: [Entry]
    }

    /// A pair of colors below the contrast of WCAG AA (`nm_api::ThemeContrast`).
    struct Contrast: Equatable {
        let key: String
        let otherKey: String
        /// `light` or `dark`.
        let appearance: String
        let ratio: Double
    }

    /// A theme as `theme_get` gives it, its values by dotted key.
    struct Theme: Equatable {
        let name: String
        let displayName: String
        let file: String?
        let parent: String?
        let chain: [String]
        let error: KeymapProblem?
        let warnings: [KeymapProblem]
        /// The theme of the chain that sets each key, by folded key
        /// (`ThemeJSON.folded`).
        let origins: [String: String]
        let contrast: [Contrast]
        let notices: [String]
        /// Dynamic light/dark palette active on this theme (if any).
        let palette: ThemePaletteRef?
        /// Where `palette` comes from: a theme name in the chain or `"config"`.
        let paletteOrigin: String?
        /// Every key of the catalog the core gave a value for.
        let values: [String: ThemeValue]
        /// The whole answer of `theme_get`, from which the preview's theme
        /// is decoded.
        let json: ThemeJSON

        init(json: ThemeJSON, catalog: ThemeCatalog) {
            name = json["name"]?.string ?? ""
            let shown = json["display_name"]?.string ?? ""
            displayName = shown.isEmpty ? name : shown
            file = json["file"]?.string
            parent = json["parent"]?.string
            if case .array(let a) = json["chain"] { chain = a.compactMap(\.string) } else { chain = [name] }
            error = json["error"].flatMap(Theme.problem)
            if case .array(let a) = json["warnings"] { warnings = a.compactMap(Theme.problem) } else { warnings = [] }
            var o: [String: String] = [:]
            if case .object(let d) = json["origins"] {
                for (k, v) in d { if let s = v.string { o[ThemeJSON.folded(k)] = s } }
            }
            origins = o
            if case .array(let a) = json["contrast"] {
                contrast = a.compactMap { c in
                    guard let k = c["key"]?.string, let other = c["other_key"]?.string,
                          let app = c["appearance"]?.string, case .number(let r)? = c["ratio"] else { return nil }
                    return Contrast(key: k, otherKey: other, appearance: app, ratio: r)
                }
            } else {
                contrast = []
            }
            if case .array(let a) = json["notices"] { notices = a.compactMap(\.string) } else { notices = [] }
            if let p = json["palette"], let l = p["light"]?.string, let d = p["dark"]?.string {
                palette = ThemePaletteRef(light: l, dark: d)
            } else {
                palette = nil
            }
            paletteOrigin = json["palette_origin"]?.string
            var v: [String: ThemeValue] = [:]
            for k in catalog.keys {
                if let j = json[k.table]?[k.name], let value = ThemeValue(json: j, kind: k.kind) { v[k.key] = value }
            }
            values = v
            self.json = json
        }

        /// A `ConfigProblem` of the JSON.
        static func problem(_ j: ThemeJSON) -> KeymapProblem? {
            guard let message = j["message"]?.string else { return nil }
            var line: Int?
            if case .number(let n)? = j["line"] { line = Int(n) }
            return KeymapProblem(file: j["file"]?.string, line: line, key: j["key"]?.string, message: message)
        }

        /// The theme of the chain that sets `key`.
        func origin(_ key: String) -> String? { origins[ThemeJSON.folded(key)] }
    }

    // MARK: State

    private let client: any CoreCalling
    /// Applies the theme `config_set_theme` answers, as the picker `v` `t`
    /// does (`AppModel.theme`).
    private let apply: (ThemeView) -> Void

    private(set) var catalog: ThemeCatalog?
    private(set) var entries: [Entry] = []
    /// Available color palettes (built-in + user files from `palettes/`).
    private(set) var palettes: [PaletteEntry] = []
    /// Path to the user `palettes/` directory next to `config.toml`.
    private(set) var palettesPath = ""
    /// `ui.theme` of `config.toml`: the theme in effect.
    private(set) var current = ""
    /// The theme selected in the list: shown, not applied (section 12.2).
    private(set) var selected: String?
    /// The selected theme as the core resolved it; nil for a refused one.
    private(set) var theme: Theme?
    /// Its parent, resolved: the values ↺ goes back to, and the one an
    /// integer-or-zero switch takes back (section 12.6).
    private(set) var parentTheme: Theme?
    private(set) var loaded = false
    /// What went wrong at the last action, said under the editor.
    var error: String?

    /// The sheet shown over the tab: a displayed name to give (New,
    /// Duplicate, Rename, section 12.3), or a deletion to confirm (12.4).
    var sheet: Sheet?

    enum Sheet: Identifiable {
        case create(parent: String)
        case duplicate
        case rename
        case delete
        var id: String {
            switch self {
            case .create(let p): "create-\(p)"
            case .duplicate: "duplicate"
            case .rename: "rename"
            case .delete: "delete"
            }
        }
    }

    /// The text of the last export, for the UI scripts, which cannot use
    /// the save panel.
    var lastExport: String?

    /// The search field of the editor (section 12.5).
    var search = ""
    /// "Only modified values".
    var onlyModified = false

    /// The appearance of the preview alone (section 12.7): "System" by
    /// default. A light-and-dark color made one keeps the half it shows.
    enum PreviewAppearance: Hashable { case light, dark, system }
    var previewAppearance = PreviewAppearance.system
    /// Which appearance(s) clicking a palette card updates in Settings >
    /// Appearance (`ThemePalettePicker`).
    enum PaletteMode: String, CaseIterable { case both, light, dark }
    var paletteMode: PaletteMode = .both
    /// How many times the preview was drawn: the UI scripts wait for a
    /// drawing after a change (`prefs_theme_preview`).
    var previewDrawn = 0

    /// The preview shows the dark appearance.
    var previewDark: Bool {
        switch previewAppearance {
        case .light: false
        case .dark: true
        case .system: NSApplication.shared.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        }
    }

    /// The values shown while a slider is dragged or the color panel
    /// moves, before they are written (section 12.7).
    private(set) var preview: [String: ThemeValue] = [:]
    /// The last value other than 0 of each integer-or-zero key during the
    /// session (section 12.6).
    private var lastNonZero: [String: Int] = [:]
    /// Pending writes of the color panel (`colorPanelChanged`).
    @ObservationIgnored private var panelWrites: [String: Task<Void, Never>] = [:]

    /// One edit in the editor's undo stack: either a single key write or a
    /// palette assignment (which resets manual `[colors]` overrides and stores
    /// them so ⌘Z restores both the previous palette and every custom color).
    enum Change: Equatable {
        case key(theme: String, key: String, before: ThemeValue?, after: ThemeValue?)
        case palette(
            theme: String,
            beforePalette: ThemePaletteRef?,
            beforeColors: [String: ThemeValue],
            afterPalette: ThemePaletteRef?
        )
    }

    /// ⌘Z and ⇧⌘Z (section 12.7): the writes of values since the tab
    /// opened. Creations, renamings, deletions and imports are not undone.
    private(set) var undoStack: [Change] = []
    private(set) var redoStack: [Change] = []

    /// The delay of the macOS color panel, which has no release: its color
    /// is written this long after its last change (section 12.7).
    static let panelDelay: Duration = .milliseconds(400)

    init(client: any CoreCalling, apply: @escaping (ThemeView) -> Void = { _ in }) {
        self.client = client
        self.apply = apply
    }

    // MARK: Reading

    /// The catalog, the list and the theme in effect, selected.
    func load(select name: String? = nil) async {
        do {
            if catalog == nil { catalog = try await client.call("theme_catalog", [:]) }
            try await loadList()
            await loadPalettes()
            loaded = true
            await select(name ?? current)
        } catch {
            self.error = error.localizedDescription
        }
    }

    func loadPalettes() async {
        do {
            let list: PaletteListView = try await client.call("palette_list", [:])
            palettes = list.palettes
            palettesPath = list.path
        } catch {
            // Keep existing palette list if an older core lacks `palette_list`.
        }
    }

    /// `PalettesChanged` arrived (e.g. user dropped a `.toml` file in `palettes/`).
    func palettesChanged() async {
        guard loaded else { return }
        await loadPalettes()
        if let s = selected { await select(s) }
    }

    private func loadList() async throws {
        let list: ListView = try await client.call("theme_list", [:])
        entries = list.themes
        current = list.selected
    }

    /// Shows `name`: the theme resolved, and its parent.
    func select(_ name: String) async {
        // The same theme read again (a change of its file): the forms of
        // its colors stay as chosen.
        if selected != name { pairForms = [] }
        selected = name
        preview = [:]
        guard let catalog else { return }
        guard let entry = entry(name), entry.error == nil else {
            theme = nil
            parentTheme = nil
            return
        }
        do {
            let json: ThemeJSON = try await client.call("theme_get", ["name": name])
            // Another theme may have been chosen meanwhile.
            guard selected == name else { return }
            let t = Theme(json: json, catalog: catalog)
            theme = t
            if let parent = t.parent {
                let p: ThemeJSON = try await client.call("theme_get", ["name": parent])
                if selected == name { parentTheme = Theme(json: p, catalog: catalog) }
            } else {
                parentTheme = nil
            }
        } catch {
            if selected == name {
                theme = nil
                self.error = error.localizedDescription
            }
        }
    }

    /// The core said themes of the folder changed (`ThemesChanged`, section
    /// 12.10), by the editor or by hand: the list is read again, and the
    /// theme shown when it is one of them. A theme that went away leaves
    /// the selection on the theme in effect.
    func themesChanged(_ names: [String]) async {
        guard loaded else { return }
        do { try await loadList() } catch { return }
        guard let s = selected else { return }
        if entry(s) == nil {
            await select(current)
        } else if names.isEmpty || names.contains(s) || theme == nil || (theme?.parent).map(names.contains) == true {
            await select(s)
        }
    }

    /// The theme in effect changed (`ThemeChanged`): its check mark moves.
    func themeChanged() async {
        guard loaded else { return }
        try? await loadList()
    }

    func entry(_ name: String) -> Entry? { entries.first { $0.name == name } }

    /// The two groups of the list (section 12.2): the built-in themes in
    /// the order of the core, then the user's by name, case and accents
    /// aside.
    var builtinEntries: [Entry] { entries.filter(\.builtin) }
    var userEntries: [Entry] {
        entries.filter { !$0.builtin }.sorted { ThemeEditor.fold($0.displayName) < ThemeEditor.fold($1.displayName) }
    }

    /// The themes a new one can extend: every valid one, built in first.
    var parents: [Entry] { (builtinEntries + userEntries).filter { $0.error == nil } }

    var selectedEntry: Entry? { selected.flatMap(entry) }

    /// The selected theme can be changed: a theme of the user, not
    /// refused. A built-in theme is shown, its controls disabled.
    var editable: Bool {
        guard let e = selectedEntry else { return false }
        return !e.builtin && e.error == nil && theme != nil
    }

    // MARK: Values

    /// The value shown for `key`: the one being dragged, else the theme's.
    func value(_ key: String) -> ThemeValue? {
        let v = preview[key] ?? theme?.values[key]
        // Turned into light and dark, both halves still the same color:
        // the file cannot tell it from one color (the core gives both as
        // `{light, dark}`), the row keeps the form chosen.
        if pairForms.contains(key), case .color(.same(let h))? = v { return .color(.pair(light: h, dark: h)) }
        return v
    }

    /// The colors turned into "Light and dark" during the session, whose
    /// halves are still equal (`value`).
    private(set) var pairForms: Set<String> = []

    /// The selected theme as the preview draws it (section 12.7): its
    /// values with those of a drag or of the color panel not written yet,
    /// decoded as the app's theme. `nil` for a refused theme.
    var previewTheme: ThemeView? {
        guard let t = theme, let catalog else { return nil }
        var json = t.json
        var preview = preview
        // The mails follow the text when it changes, as the core will say
        // once it is written (`colors.reading_text`).
        if let text = preview["colors.text"], preview["colors.reading_text"] == nil, !isOwn("colors.reading_text") {
            preview["colors.reading_text"] = text
        }
        for (key, value) in preview {
            guard let k = catalog.key(key) else { continue }
            json = json.setting(k.table, k.name, to: ThemeJSON(value))
        }
        guard let data = try? JSONEncoder().encode(json) else { return nil }
        return try? CoreClient.decoder.decode(ThemeView.self, from: data)
    }

    /// The selected theme's file writes `key` (section 12.5): a dot before
    /// its label, ↺ at the end of its row.
    ///
    /// While another theme is being read (`select`), the rows still show
    /// the previous one: a built-in theme writes every key itself, and
    /// judged by the entry selected, a theme of the user, every row got the
    /// dot for a moment. Nothing is own until the theme shown is the one
    /// selected.
    func isOwn(_ key: String) -> Bool {
        guard let t = theme, showsSelected, !(selectedEntry?.builtin ?? true) else { return false }
        return t.origin(key) == t.name
    }

    /// The theme shown is the one selected: false while `select` waits for
    /// the core, the previous theme kept on screen rather than an empty
    /// editor.
    var showsSelected: Bool { theme?.name == selected }

    /// The theme `key`'s value comes from.
    func origin(_ key: String) -> String? { theme?.origin(key) }

    /// The tooltip of the label of `key` (`themes.md`, section 12.5): what
    /// the option does and what each choice does, what its unit adds, then,
    /// for a value the theme does not write itself, where it comes from
    /// ("Value of Clean").
    ///
    /// One tooltip per row, on the label. The row used to carry a second
    /// one around the label's, empty for a key the theme writes. Which of
    /// two nested `.help` shows is not documented, and the explanations did
    /// not show: the origin now joins the explanation in a single tooltip.
    func labelHelp(_ key: String) -> String {
        var help = ThemeKeyText.help(key, fallback: catalog?.key(key)?.role ?? "")
        if !isOwn(key), editable, showsSelected, let o = origin(key) {
            help += "\n\n" + L("Value of %@", originDisplayName(o))
        }
        return help
    }

    /// The value ↺ goes back to: the parent's, or, for the text of the
    /// mails, the theme's own text, which it follows.
    func inherited(_ key: String) -> ThemeValue? {
        if key == "colors.reading_text", isOwn("colors.text") { return theme?.values["colors.text"] }
        return parentTheme?.values[key]
    }

    /// The displayed name of a theme of the list.
    func displayName(_ name: String) -> String { entry(name)?.displayName ?? name }

    /// Displayed name of a palette id (`"tokyo-night"` → `"Tokyo Night"`).
    func paletteDisplayName(_ id: String) -> String {
        palettes.first { $0.name == id }?.shownName ?? id
    }

    /// Human-readable origin label for `origin(key)`, turning `"palette:…"`
    /// into `"Palette …"` while delegating theme names to `displayName`.
    func originDisplayName(_ origin: String) -> String {
        // The text of the mails that follows the text of the theme.
        if origin == "colors.text" { return ThemeKeyText.label(origin) ?? origin }
        guard origin.hasPrefix("palette:") else { return displayName(origin) }
        let spec = String(origin.dropFirst("palette:".count))
        if let slash = spec.firstIndex(of: "/") {
            let l = String(spec[..<slash])
            let d = String(spec[spec.index(after: slash)...])
            return L("Palette %1$@ / %2$@", paletteDisplayName(l), paletteDisplayName(d))
        }
        return L("Palette %@", paletteDisplayName(spec))
    }

    /// Whether the selected user theme explicitly writes its own `palette`.
    var hasOwnPalette: Bool {
        guard editable, let t = theme else { return false }
        return t.palette != nil && t.paletteOrigin == t.name
    }

    /// Whether the palette selector card grid should be shown inside the Colors
    /// section under the current search / "Only modified values" filters.
    var showPaletteSection: Bool {
        guard theme != nil else { return false }
        if onlyModified && !hasOwnPalette { return false }
        let words = ThemeEditor.fold(search).split(separator: " ").map(String.init)
        if words.isEmpty { return true }
        let haystack = ThemeEditor.fold(
            ([L("Color palette"), "palette"] + palettes.map(\.shownName) + palettes.map(\.name)).joined(separator: " ")
        )
        return words.allSatisfy(haystack.contains)
    }

    /// Shows `value` for `key` without writing it: a step of a slider.
    func preview(_ key: String, _ value: ThemeValue) {
        guard editable else { return }
        preview[key] = value
    }

    /// Drops what `preview` showed: the drag was cancelled.
    func endPreview(_ key: String) { preview[key] = nil }

    /// Writes `value` for `key` in the selected theme's file: a switch, a
    /// segment, a slider released, a field validated (section 12.7). Undone
    /// by ⌘Z.
    func set(_ key: String, _ value: ThemeValue) async {
        guard editable, let t = theme else { return }
        if let n = value.int, n != 0, case .integerOrZero = control(key) { lastNonZero[key] = n }
        // The form of a color changes even when its file would not: one
        // color made light and dark with the same halves, and back.
        if case .color(let c) = value {
            if case .pair = c { pairForms.insert(key) } else { pairForms.remove(key) }
        }
        // The same value as the theme's own: nothing to write.
        if isOwn(key), t.values[key] == value {
            preview[key] = nil
            return
        }
        let before = isOwn(key) ? t.values[key] : nil
        if await write(t.name, key, value) {
            undoStack.append(.key(theme: t.name, key: key, before: before, after: value))
            redoStack = []
        }
        preview[key] = nil
    }

    /// ↺: the key goes back to the parent's value (`theme_unset`).
    func revert(_ key: String) async {
        guard editable, let t = theme, isOwn(key) else { return }
        let before = t.values[key]
        if await write(t.name, key, nil) {
            undoStack.append(.key(theme: t.name, key: key, before: before, after: nil))
            redoStack = []
        }
    }

    /// Assigns (or clears when both `light` and `dark` are `nil`) a color
    /// palette on the selected user theme, resetting any manually customized
    /// `[colors]` overrides. Undone by ⌘Z (restoring both the previous palette
    /// and every previously customized color).
    func setPalette(light: String?, dark: String?) async {
        guard editable, let t = theme else { return }
        let next: ThemePaletteRef? = {
            switch (light, dark) {
            case (nil, nil): nil
            case (let l?, let d?): ThemePaletteRef(light: l, dark: d)
            case (let l?, nil): ThemePaletteRef(light: l, dark: l)
            case (nil, let d?): ThemePaletteRef(light: d, dark: d)
            }
        }()
        let beforePalette: ThemePaletteRef? = (t.paletteOrigin == t.name) ? t.palette : nil
        var beforeColors: [String: ThemeValue] = [:]
        for key in ThemeSection.colors.keys where isOwn(key) {
            if let v = t.values[key] { beforeColors[key] = v }
        }
        if beforePalette == next && beforeColors.isEmpty { return }
        if await writePalette(t.name, next, restoreColors: [:]) {
            undoStack.append(.palette(theme: t.name, beforePalette: beforePalette, beforeColors: beforeColors, afterPalette: next))
            redoStack = []
        }
        for key in ThemeSection.colors.keys { preview[key] = nil }
    }

    /// A color of the macOS color panel, shown at once and written
    /// `panelDelay` after the last one (section 12.7).
    func colorPanelChanged(_ key: String, _ value: ThemeValue) {
        guard editable else { return }
        preview[key] = value
        panelWrites[key]?.cancel()
        panelWrites[key] = Task { [weak self] in
            try? await Task.sleep(for: ThemeEditor.panelDelay)
            guard !Task.isCancelled, let self else { return }
            self.panelWrites[key] = nil
            await self.set(key, value)
        }
    }

    func undo() async {
        guard let c = undoStack.popLast() else { return }
        let ok: Bool
        switch c {
        case .key(let theme, let key, let before, _):
            ok = await write(theme, key, before)
        case .palette(let theme, let beforePalette, let beforeColors, _):
            ok = await writePalette(theme, beforePalette, restoreColors: beforeColors)
        }
        if ok { redoStack.append(c) } else { undoStack.append(c) }
    }

    func redo() async {
        guard let c = redoStack.popLast() else { return }
        let ok: Bool
        switch c {
        case .key(let theme, let key, _, let after):
            ok = await write(theme, key, after)
        case .palette(let theme, _, _, let afterPalette):
            ok = await writePalette(theme, afterPalette, restoreColors: [:])
        }
        if ok { undoStack.append(c) } else { redoStack.append(c) }
    }

    /// Calls `theme_set_palette` and optionally re-applies saved color
    /// overrides (for undoing a palette change).
    private func writePalette(_ name: String, _ palette: ThemePaletteRef?, restoreColors: [String: ThemeValue]) async -> Bool {
        guard let catalog else { return false }
        var params: [String: Any] = ["name": name]
        if let palette {
            params["light"] = palette.light
            params["dark"] = palette.dark
        }
        do {
            var json: ThemeJSON = try await client.call("theme_set_palette", params)
            if !restoreColors.isEmpty {
                let batch: [[String: Any]] = restoreColors.compactMap { key, val in
                    guard let k = catalog.key(key) else { return nil }
                    return ["key": key, "value": val.json(kind: k.kind)]
                }
                if !batch.isEmpty {
                    json = try await client.call("theme_set", ["name": name, "values": batch])
                }
            }
            if selected == name { theme = Theme(json: json, catalog: catalog) }
            error = nil
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    /// The history goes when the Preferences close (section 12.7).
    func forgetHistory() {
        undoStack = []
        redoStack = []
    }

    /// `theme_set` of `value`, or `theme_unset` for nil; the theme answered
    /// is shown when it is the selected one.
    private func write(_ name: String, _ key: String, _ value: ThemeValue?) async -> Bool {
        guard let catalog, let k = catalog.key(key) else { return false }
        if case .color(.pair)? = value { pairForms.insert(key) } else { pairForms.remove(key) }
        do {
            let json: ThemeJSON
            if let value {
                json = try await client.call("theme_set", ["name": name, "values": [["key": key, "value": value.json(kind: k.kind)]]])
            } else {
                json = try await client.call("theme_unset", ["name": name, "keys": [key]])
            }
            if selected == name { theme = Theme(json: json, catalog: catalog) }
            error = nil
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    // MARK: Integer or zero

    /// The value an integer-or-zero key takes when its switch is turned
    /// off (section 12.6): its last value other than 0 of the session,
    /// else the parent's when it is not 0, else the key's own default.
    func nonZeroValue(_ key: String, range: ClosedRange<Int>) -> Int {
        if let n = lastNonZero[key], n != 0 { return n }
        if let n = inherited(key)?.int, n != 0 { return n }
        return ThemeKeyText.zeroFallback(key, range: range)
    }

    /// The switch of an integer-or-zero key: on writes 0, off the value of
    /// `nonZeroValue`.
    func setZero(_ key: String, _ on: Bool, range: ClosedRange<Int>) async {
        if on, let n = value(key)?.int, n != 0 { lastNonZero[key] = n }
        await set(key, .number(Double(on ? 0 : nonZeroValue(key, range: range))))
    }

    // MARK: The rows

    func control(_ key: String) -> ThemeControl? { catalog?.key(key).map(ThemeControl.of) }

    func label(_ key: String) -> String { ThemeKeyText.label(key) ?? key }

    /// The keys of `section` the editor shows: those of the catalog, kept
    /// by the search (label, help or name of the key) and by "Only
    /// modified values".
    func rows(_ section: ThemeSection) -> [String] {
        rows(section.keys)
    }

    func rows(_ keys: [String]) -> [String] {
        // A refused theme has no values to show: its error stands instead.
        guard theme != nil else { return [] }
        let words = ThemeEditor.fold(search).split(separator: " ").map(String.init)
        return keys.filter { key in
            guard let k = catalog?.key(key) else { return false }
            if onlyModified && !isOwn(key) { return false }
            if words.isEmpty { return true }
            let text = ThemeEditor.fold([label(key), ThemeKeyText.help(key, fallback: k.role), key].joined(separator: " "))
            return words.allSatisfy(text.contains)
        }
    }

    /// The keys of `section` the selected theme writes ("List · 2
    /// modified").
    func ownCount(_ section: ThemeSection) -> Int { section.keys.filter(isOwn).count }

    /// The warnings of the core on `key` (section 12.5): unknown values,
    /// missing fonts, and each pair of colors below 4.5:1 the key is in.
    func warnings(_ key: String) -> [String] {
        guard let t = theme else { return [] }
        let folded = ThemeJSON.folded(key)
        // The contrast is also among the warnings, in the core's English:
        // said here from `contrast`, with the other key's label, once.
        var out = t.warnings.filter { $0.key.map(ThemeJSON.folded) == folded && !$0.message.hasPrefix("contrast ") }.map(\.message)
        for c in t.contrast where c.key == key || c.otherKey == key {
            let other = c.key == key ? c.otherKey : c.key
            let ratio = (c.ratio * 10).rounded(.down) / 10
            let appearance = c.appearance == "dark" ? L("in dark") : L("in light")
            out.append(L("Contrast %1$@:1 with %2$@, %3$@ (4.5:1 recommended)",
                         ratio.formatted(.number.precision(.fractionLength(1)).locale(uiLocale)), label(other), appearance))
        }
        return out
    }

    /// The warnings on no key: shown under the header of the editor.
    var generalWarnings: [String] {
        theme?.warnings.filter { $0.key == nil }.map(\.message) ?? []
    }

    // MARK: Themes

    /// The theme named so, case and accents aside, other than `except`:
    /// the sheet says the name is taken before the core refuses it.
    func nameTaken(_ shown: String, except: String? = nil) -> Bool {
        let f = ThemeEditor.fold(shown)
        return entries.contains { $0.name != except && ThemeEditor.fold($0.displayName) == f }
    }

    /// `New theme`, then `New theme 2`… the first one free.
    func freeName(_ base: String) -> String {
        if !nameTaken(base) { return base }
        var n = 2
        while nameTaken("\(base) \(n)") { n += 1 }
        return "\(base) \(n)"
    }

    /// Lowercase, without accents, spaces collapsed: as the core compares
    /// displayed names (`edit::fold`).
    static func fold(_ s: String) -> String {
        s.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }

    /// "New from `parent`" (section 12.3): the new theme is selected, not
    /// applied. Returns whether it was made.
    @discardableResult
    func create(_ displayName: String, extends parent: String) async -> Bool {
        await named { try await self.client.call("theme_create", ["display_name": displayName, "extends": parent]) }
    }

    /// Duplicate: a built-in theme is "New from" it; a theme of the user
    /// is copied with its parent and values.
    @discardableResult
    func duplicate(_ displayName: String) async -> Bool {
        guard let e = selectedEntry else { return false }
        if e.builtin { return await create(displayName, extends: e.name) }
        return await named { try await self.client.call("theme_duplicate", ["name": e.name, "display_name": displayName]) }
    }

    @discardableResult
    func rename(_ displayName: String) async -> Bool {
        guard let e = selectedEntry, !e.builtin else { return false }
        return await named { try await self.client.call("theme_rename", ["name": e.name, "display_name": displayName]) }
    }

    /// Imports a file chosen or dropped (section 12.8): the core checks it
    /// as a file of the folder; the theme is selected, not applied.
    @discardableResult
    func importFile(text: String, fileName: String) async -> Bool {
        await named { try await self.client.call("theme_import", ["text": text, "file_name": fileName]) }
    }

    private struct NameResult: Decodable { let name: String }

    /// Runs a method that answers the name of a theme, then selects it.
    private func named(_ call: () async throws -> NameResult) async -> Bool {
        do {
            let r = try await call()
            try await loadList()
            error = nil
            await select(r.name)
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    /// Delete (section 12.4): the file goes to the Trash. The core puts the
    /// theme in effect on the parent first when it was this one, and
    /// refuses a theme others extend.
    @discardableResult
    func delete() async -> Bool {
        guard let e = selectedEntry, !e.builtin else { return false }
        do {
            struct Empty: Decodable {}
            let _: Empty? = try await client.call("theme_delete", ["name": e.name])
            try await loadList()
            error = nil
            await select(e.parent.flatMap(entry) != nil ? e.parent! : current)
            return true
        } catch {
            self.error = error.localizedDescription
            return false
        }
    }

    /// The themes that extend the selected one: deleting it is refused,
    /// and the question says why before the core does.
    var children: [Entry] { entries.filter { $0.parent == selected && selected != nil } }

    /// "Use This Theme": written in `config.toml`, applied at once.
    func use() async {
        guard let s = selected else { return }
        do {
            let view: ThemeView = try await client.call("config_set_theme", ["name": s])
            apply(view)
            current = s
            error = nil
        } catch {
            self.error = error.localizedDescription
        }
    }

    /// The text of the selected theme's file to save elsewhere (section
    /// 12.8); `flatten` writes the values of the user's parents in it.
    func export(flatten: Bool) async -> (text: String, fileName: String)? {
        guard let s = selected else { return nil }
        struct Result: Decodable { let text: String; let fileName: String }
        do {
            let r: Result = try await client.call("theme_export", ["name": s, "flatten": flatten])
            return (r.text, r.fileName)
        } catch {
            self.error = error.localizedDescription
            return nil
        }
    }

    /// The parent of the selected theme is one of the user's: an export
    /// offers to write its values in (section 12.8).
    var exportOffersFlatten: Bool {
        guard let p = selectedEntry?.parent, let e = entry(p) else { return false }
        return !e.builtin
    }
}
