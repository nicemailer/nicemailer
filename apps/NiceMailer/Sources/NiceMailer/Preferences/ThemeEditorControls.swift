import AppKit
import SwiftUI

// The control of each type of key (`specifications/themes.md`, section
// 12.6). They are the standard controls of the Mac, as in every tab of the
// Preferences. Each one shows `ThemeEditor.value` (the value being dragged,
// else the theme's) and writes through the editor: at once for a switch, a
// segment or a menu, on release for a slider, on validation for a field.

// MARK: - Lists of names, as pure functions

/// The strip of the blocks of the bar (`window.blocks`, section 12.6): a
/// block appears once at most, the gap and the spring as often as wanted.
enum BlockStrip {
    /// What "Add" offers: the blocks not in the strip, then the gap and
    /// the spring, always there.
    static func available(_ strip: [String], catalog: ThemeCatalog) -> [String] {
        catalog.blocks.filter { !strip.contains($0) } + [catalog.blockGap, catalog.blockSpring]
    }

    /// `name` added at `index` (at the end for nil); a block already in the
    /// strip is not added twice.
    static func adding(_ name: String, at index: Int? = nil, to strip: [String], catalog: ThemeCatalog) -> [String] {
        if catalog.blocks.contains(name) && strip.contains(name) { return strip }
        var s = strip
        s.insert(name, at: min(max(index ?? s.count, 0), s.count))
        return s
    }

    /// The element at `from` moved to `to` (its new index).
    static func moving(_ from: Int, to: Int, in strip: [String]) -> [String] {
        guard strip.indices.contains(from) else { return strip }
        var s = strip
        let item = s.remove(at: from)
        s.insert(item, at: min(max(to, 0), s.count))
        return s
    }

    static func removing(_ index: Int, from strip: [String]) -> [String] {
        guard strip.indices.contains(index) else { return strip }
        var s = strip
        s.remove(at: index)
        return s
    }
}

/// The controls of the reader's title line (`reader.title_actions`,
/// section 12.6): the names checked, in order, then the hidden ones.
enum TitleActionList {
    /// The hidden names, in the catalog's order.
    static func hidden(_ shown: [String], all: [String]) -> [String] { all.filter { !shown.contains($0) } }

    /// Checking a hidden name puts it at the end of the shown ones;
    /// unchecking one sends it to the hidden ones.
    static func toggling(_ name: String, in shown: [String]) -> [String] {
        shown.contains(name) ? shown.filter { $0 != name } : shown + [name]
    }

    /// The shown names reordered as a drag in their list says.
    static func moving(_ offsets: IndexSet, to offset: Int, in shown: [String]) -> [String] {
        var s = shown
        s.move(fromOffsets: offsets, toOffset: offset)
        return s
    }
}

// MARK: - The row of a key

/// One row of the editor (section 12.5): a dot when the theme writes the
/// key, the label with its help, the control, the warnings, and ↺.
struct ThemeKeyRow: View {
    @Bindable var editor: ThemeEditor
    let key: String

    var body: some View {
        let own = editor.isOwn(key)
        let warnings = editor.warnings(key)
        let k = editor.catalog?.key(key)
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle()
                .fill(own ? Color.accentColor : Color.clear)
                .frame(width: 6, height: 6)
                .accessibilityHidden(!own)
            // 150 points, on two lines if need be: with the control, the
            // row holds in the 500 points of the editor (section 12.2).
            Text(editor.label(key))
                .lineLimit(2)
                .fixedSize(horizontal: false, vertical: true)
                .frame(width: 150, alignment: .leading)
                .help(ThemeKeyText.help(key, fallback: k?.role ?? ""))
            if let k {
                ThemeKeyControl(editor: editor, key: k)
                    .disabled(!editor.editable)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if !warnings.isEmpty {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
                    .help(warnings.joined(separator: "\n"))
                    .uiTarget("prefs-theme-warning-\(key)")
            }
            Button {
                Task { await editor.revert(key) }
            } label: {
                Image(systemName: "arrow.uturn.backward")
            }
            .buttonStyle(.borderless)
            .opacity(own ? 1 : 0)
            .disabled(!own || !editor.editable)
            .help(revertHelp(k))
            .uiTarget("prefs-theme-revert-\(key)")
        }
        .help(own ? "" : inheritedHelp)
        .uiTarget("prefs-theme-row-\(key)")
    }

    /// "Back to the value of Clean: 8 pt".
    private func revertHelp(_ k: ThemeCatalog.Key?) -> String {
        let parent = editor.theme?.parent.map(editor.displayName) ?? ""
        guard let k, let v = editor.inherited(key) else { return L("Back to the value of %@", parent) }
        return L("Back to the value of %1$@: %2$@", parent, display(v, k))
    }

    /// "Value of Clean".
    private var inheritedHelp: String {
        guard let o = editor.origin(key), editor.editable else { return "" }
        return L("Value of %@", editor.displayName(o))
    }

    private func display(_ v: ThemeValue, _ k: ThemeCatalog.Key) -> String {
        switch ThemeControl.of(k) {
        case .integer, .integerOrZero: v.int.map { ThemeKeyText.number($0, key: key) } ?? ""
        case .choice: v.string.map { ThemeKeyText.choice(key, $0) } ?? ""
        default: v.text(kind: k.kind)
        }
    }
}

/// The control the type of a key calls for.
struct ThemeKeyControl: View {
    @Bindable var editor: ThemeEditor
    let key: ThemeCatalog.Key

    var body: some View {
        switch ThemeControl.of(key) {
        case .choice(let values) where !values.isEmpty: ChoiceControl(editor: editor, key: key.key, values: values)
        case .choice: Text(editor.value(key.key).map { $0.text(kind: key.kind) } ?? "").foregroundStyle(.secondary)
        case .toggle: ToggleControl(editor: editor, key: key.key)
        case .integer(let r): IntegerControl(editor: editor, key: key.key, range: r)
        case .integerOrZero(let r): IntegerOrZeroControl(editor: editor, key: key.key, range: r)
        case .percent(let r): PercentControl(editor: editor, key: key.key, range: r)
        case .columns: ColumnsControl(editor: editor, key: key.key)
        case .color: ColorControl(editor: editor, key: key.key)
        case .font: FontControl(editor: editor, key: key.key)
        case .blocks: BlocksControl(editor: editor, key: key.key)
        case .names(let all): TitleActionsControl(editor: editor, key: key.key, all: all)
        }
    }
}

// MARK: - Choices, switches, columns

/// A segmented control, written at once.
struct ChoiceControl: View {
    let editor: ThemeEditor
    let key: String
    let values: [String]

    var body: some View {
        Picker("", selection: Binding(
            get: { editor.value(key)?.string ?? "" },
            set: { v in Task { await editor.set(key, .string(v)) } }
        )) {
            ForEach(values, id: \.self) { v in
                Text(ThemeKeyText.choice(key, v)).tag(v)
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
        // A UI script chooses a segment by its title (`select`).
        .uiPicker("prefs-theme-control-\(key)", titles: values.map { ThemeKeyText.choice(key, $0) }) { i in
            Task { await editor.set(key, .string(values[i])) }
        }
    }
}

/// A switch, as in System Settings.
struct ToggleControl: View {
    let editor: ThemeEditor
    let key: String

    var body: some View {
        Toggle("", isOn: Binding(
            get: { editor.value(key)?.bool ?? false },
            set: { v in Task { await editor.set(key, .bool(v)) } }
        ))
        .toggleStyle(.switch)
        .labelsHidden()
        .uiTarget("prefs-theme-control-\(key)")
    }
}

/// "1", "2", "3": the columns of a first window.
struct ColumnsControl: View {
    let editor: ThemeEditor
    let key: String

    var body: some View {
        Picker("", selection: Binding(
            get: { editor.value(key)?.int ?? 1 },
            set: { v in Task { await editor.set(key, .number(Double(v))) } }
        )) {
            ForEach(1...3, id: \.self) { Text("\($0)").tag($0) }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .fixedSize()
        .uiPicker("prefs-theme-control-\(key)", titles: ["1", "2", "3"]) { i in
            Task { await editor.set(key, .number(Double(i + 1))) }
        }
    }
}

// MARK: - Numbers

/// A slider, a field and arrows, in steps of 1 (section 12.6). The slider
/// shows each step in the preview and writes on release; the field
/// writes on Return or on leaving it; the arrows write at once.
struct IntegerControl: View {
    let editor: ThemeEditor
    let key: String
    let range: ClosedRange<Int>
    /// Greyed: the integer-or-zero switch says 0.
    var off = false
    /// The value shown when `off`.
    var shownWhenOff: Int?

    @State private var text = ""
    @FocusState private var editing: Bool

    private var value: Int { off ? (shownWhenOff ?? range.lowerBound) : (editor.value(key)?.int ?? range.lowerBound) }

    var body: some View {
        HStack(spacing: 4) {
            Text("\(range.lowerBound)").font(.caption).foregroundStyle(.secondary)
            Slider(
                value: Binding(
                    get: { Double(value) },
                    set: { editor.preview(key, .number($0.rounded())) }
                ),
                // No `step`: macOS would draw a tick per value, 35 of
                // them for the height of the bar. The setter rounds.
                in: Double(range.lowerBound)...Double(range.upperBound),
                onEditingChanged: { dragging in
                    // Released: the value shown is written, once.
                    if !dragging, let v = editor.value(key) { Task { await editor.set(key, v) } }
                }
            )
            .frame(width: 100)
            .uiTarget("prefs-theme-slider-\(key)")
            Text("\(range.upperBound)").font(.caption).foregroundStyle(.secondary)
            TextField("", text: $text)
                .frame(width: 60)
                .multilineTextAlignment(.trailing)
                .focused($editing)
                .onSubmit(commit)
                .onChange(of: editing) { _, now in if !now { commit() } }
                .uiTarget("prefs-theme-field-\(key)")
            Stepper("", onIncrement: { step(1) }, onDecrement: { step(-1) })
                .labelsHidden()
        }
        .disabled(off)
        .onAppear { text = ThemeKeyText.number(value, key: key) }
        .onChange(of: value) { _, v in if !editing { text = ThemeKeyText.number(v, key: key) } }
    }

    /// The field validated: brought into the bounds, or the previous value
    /// back for a text that is no number.
    private func commit() {
        guard let n = ThemeNumbers.integer(text, range: range) else {
            text = ThemeKeyText.number(value, key: key)
            return
        }
        text = ThemeKeyText.number(n, key: key)
        Task { await editor.set(key, .number(Double(n))) }
    }

    private func step(_ by: Int) {
        let n = min(max(value + by, range.lowerBound), range.upperBound)
        Task { await editor.set(key, .number(Double(n))) }
    }
}

/// A switch saying what 0 means, then the integer control (section 12.6):
/// on, the slider is greyed and 0 is written; off, the slider takes back
/// the last value other than 0.
struct IntegerOrZeroControl: View {
    let editor: ThemeEditor
    let key: String
    let range: ClosedRange<Int>

    var body: some View {
        let zero = (editor.value(key)?.int ?? 0) == 0
        // The switch on a line of its own, above the slider: beside it, its
        // words were squeezed to a letter a line in a narrow window.
        VStack(alignment: .leading, spacing: 4) {
            Toggle(ThemeKeyText.zeroLabel(key), isOn: Binding(
                get: { zero },
                set: { on in Task { await editor.setZero(key, on, range: range) } }
            ))
            .toggleStyle(.switch)
            .controlSize(.small)
            .fixedSize()
            .uiTarget("prefs-theme-zero-\(key)")
            IntegerControl(editor: editor, key: key, range: range, off: zero,
                           shownWhenOff: editor.nonZeroValue(key, range: range))
        }
    }
}

/// A slider and a field in percent, in steps of 0.05 (section 12.6).
struct PercentControl: View {
    let editor: ThemeEditor
    let key: String
    let range: ClosedRange<Double>

    @State private var text = ""
    @FocusState private var editing: Bool

    private var value: Double { editor.value(key)?.number ?? range.lowerBound }

    var body: some View {
        HStack(spacing: 4) {
            Text(ThemeNumbers.percentText(range.lowerBound)).font(.caption).foregroundStyle(.secondary)
            Slider(
                value: Binding(
                    get: { value },
                    set: { editor.preview(key, .number(ThemeNumbers.snapped($0, range: range))) }
                ),
                in: range,
                onEditingChanged: { dragging in
                    if !dragging, let v = editor.value(key) { Task { await editor.set(key, v) } }
                }
            )
            .frame(width: 100)
            .uiTarget("prefs-theme-slider-\(key)")
            Text(ThemeNumbers.percentText(range.upperBound)).font(.caption).foregroundStyle(.secondary)
            TextField("", text: $text)
                .frame(width: 60)
                .multilineTextAlignment(.trailing)
                .focused($editing)
                .onSubmit(commit)
                .onChange(of: editing) { _, now in if !now { commit() } }
                .uiTarget("prefs-theme-field-\(key)")
        }
        .onAppear { text = ThemeNumbers.percentText(value) }
        .onChange(of: value) { _, v in if !editing { text = ThemeNumbers.percentText(v) } }
    }

    private func commit() {
        guard let v = ThemeNumbers.percent(text, range: range) else {
            text = ThemeNumbers.percentText(value)
            return
        }
        text = ThemeNumbers.percentText(v)
        Task { await editor.set(key, .number(v)) }
    }
}

// MARK: - Colors

/// The form menu, then one or two swatches (section 12.6).
struct ColorControl: View {
    let editor: ThemeEditor
    let key: String
    private var color: ThemeColorValue { editor.value(key)?.color ?? .same("#000000") }

    var body: some View {
        HStack(spacing: 8) {
            Picker("", selection: Binding(
                get: { color.form },
                set: { form in
                    let next = color.converted(to: form, dark: editor.previewDark)
                    Task { await editor.set(key, .color(next)) }
                }
            )) {
                Text(L("Same color")).tag(ThemeColorValue.Form.same)
                Text(L("Light and dark")).tag(ThemeColorValue.Form.pair)
                Text(L("System color")).tag(ThemeColorValue.Form.system)
            }
            .labelsHidden()
            .fixedSize()
            .uiPicker("prefs-theme-form-\(key)", titles: [L("Same color"), L("Light and dark"), L("System color")]) { i in
                let form: ThemeColorValue.Form = [.same, .pair, .system][i]
                Task { await editor.set(key, .color(color.converted(to: form, dark: editor.previewDark))) }
            }
            switch color {
            case .same:
                ColorSwatch(editor: editor, key: key, dark: nil)
            case .pair:
                ColorSwatch(editor: editor, key: key, dark: false)
                ColorSwatch(editor: editor, key: key, dark: true)
            case .system(let name):
                ColorSwatch(editor: editor, key: key, dark: nil)
                Text(ThemeKeyText.systemColor(name)).foregroundStyle(.secondary)
            }
        }
    }
}

/// One swatch of a color row: a click opens the swatches (section 12.6).
/// `dark`: the half of a light-and-dark color it shows; nil for one color.
struct ColorSwatch: View {
    let editor: ThemeEditor
    let key: String
    let dark: Bool?
    @State private var open = false

    /// The appearance it shows: its half, else the preview's.
    private var isDark: Bool { dark ?? editor.previewDark }

    var body: some View {
        let color = editor.value(key)?.color ?? .same("#000000")
        // A popover is a window of its own, which a UI script cannot click:
        // there, the swatches open under the button, in the window.
        VStack(alignment: .leading, spacing: 6) {
            button(color)
            if open, UIScript.isActive {
                ColorSwatches(editor: editor, key: key, dark: dark, isDark: isDark) { open = false }
                    .background(RoundedRectangle(cornerRadius: 8).fill(.background).shadow(radius: 3))
            }
        }
    }

    private func button(_ color: ThemeColorValue) -> some View {
        Button { open.toggle() } label: {
            HStack(spacing: 4) {
                if let dark { Text(dark ? "☾" : "☀︎").font(.caption) }
                RoundedRectangle(cornerRadius: 4)
                    .fill(Color(nsColor: NSColor(hex: color.hex(dark: isDark)) ?? .black))
                    .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.secondary.opacity(0.5)))
                    .frame(width: 34, height: 18)
            }
        }
        .buttonStyle(.plain)
        .help(color.hex(dark: isDark))
        .uiTarget("prefs-theme-swatch-\(key)\(dark.map { $0 ? "-dark" : "-light" } ?? "")")
        .popover(isPresented: UIScript.isActive ? .constant(false) : $open, arrowEdge: .bottom) {
            ColorSwatches(editor: editor, key: key, dark: dark, isDark: isDark) { open = false }
        }
    }
}

/// The popover of a swatch: the colors of the theme, those of macOS, a
/// hexadecimal field and the color panel of macOS (section 12.6).
struct ColorSwatches: View {
    let editor: ThemeEditor
    let key: String
    let dark: Bool?
    let isDark: Bool
    let close: () -> Void
    @State private var hex = ""

    private var color: ThemeColorValue { editor.value(key)?.color ?? .same("#000000") }

    /// The distinct colors the theme already uses, in this appearance.
    private var themeColors: [String] {
        var seen = Set<String>()
        return ThemeColorGroup.allCases.flatMap(\.keys).compactMap { editor.value($0)?.color?.hex(dark: isDark) }
            .filter { seen.insert($0.uppercased()).inserted }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(L("Colors of this theme")).font(.caption).foregroundStyle(.secondary)
            grid(themeColors.enumerated().map { i, h in (h, h, "prefs-theme-pick-\(i)", { choose(.hex(h)) }) })
            Text(L("System colors")).font(.caption).foregroundStyle(.secondary)
            grid((editor.catalog?.systemColors ?? []).map { name in
                (ThemeColorValue.system(name).hex(dark: isDark), ThemeKeyText.systemColor(name), "prefs-theme-system-\(name)",
                 { choose(.system(name)) })
            })
            HStack {
                TextField("", text: $hex, prompt: Text(verbatim: "#RRGGBB"))
                    .font(.body.monospaced())
                    .foregroundStyle(ThemeHex.normalized(hex) == nil && !hex.isEmpty ? .red : .primary)
                    .frame(width: 120)
                    .onSubmit { if let h = ThemeHex.normalized(hex) { choose(.hex(h)) } }
                    .uiTarget("prefs-theme-hex")
                Spacer()
                Button(L("Other Colors…")) { openPanel() }
                    .uiTarget("prefs-theme-panel")
            }
        }
        .padding(12)
        .frame(width: 300)
        .onAppear { hex = color.hex(dark: isDark) }
    }

    private enum Choice { case hex(String), system(String) }

    private func choose(_ c: Choice) {
        let next: ThemeColorValue = switch c {
        case .hex(let h): color.setting(ThemeHex.normalized(h) ?? h, dark: dark)
        // A color of macOS makes the key a system color (section 12.6).
        case .system(let name): .system(name)
        }
        Task { await editor.set(key, .color(next)) }
        close()
    }

    @ViewBuilder
    /// The swatches: a color, its name, the target of a UI script and what
    /// a click does.
    private func grid(_ items: [(String, String, String, () -> Void)]) -> some View {
        LazyVGrid(columns: Array(repeating: GridItem(.fixed(22), spacing: 6), count: 10), alignment: .leading, spacing: 6) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                Button(action: item.3) {
                    RoundedRectangle(cornerRadius: 4)
                        .fill(Color(nsColor: NSColor(hex: item.0) ?? .black))
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.secondary.opacity(0.4)))
                        .frame(width: 22, height: 22)
                }
                .buttonStyle(.plain)
                .help(item.1)
                .uiTarget(item.2)
            }
        }
    }

    /// The color panel of macOS, with the opacity. Each change is shown
    /// at once and written 400 ms after the last one. Not in UI script
    /// mode: the panel would come on the screen of the person running it.
    private func openPanel() {
        guard !UIScript.isActive else { return }
        let panel = NSColorPanel.shared
        panel.showsAlpha = true
        panel.color = NSColor(hex: color.hex(dark: isDark)) ?? .black
        ColorPanelTarget.shared.onChange = { [editor, key, dark] c in
            let current = editor.value(key)?.color ?? .same("#000000")
            editor.colorPanelChanged(key, .color(current.setting(ThemeHex.of(c), dark: dark)))
        }
        panel.setTarget(ColorPanelTarget.shared)
        panel.setAction(#selector(ColorPanelTarget.changed(_:)))
        panel.orderFront(nil)
        close()
    }
}

/// The target of the macOS color panel, which calls an Objective-C
/// selector rather than a closure.
///
/// Swift note: `@objc` exposes the method to the Objective-C runtime that
/// `NSColorPanel` uses to call its action.
@MainActor
final class ColorPanelTarget: NSObject {
    static let shared = ColorPanelTarget()
    var onChange: ((NSColor) -> Void)?

    @objc func changed(_ sender: NSColorPanel) { onChange?(sender.color) }
}

// MARK: - Fonts

/// A button with the font's name written in it; a click opens the list of
/// fonts (section 12.6).
struct FontControl: View {
    let editor: ThemeEditor
    let key: String
    @State private var open = false

    var body: some View {
        let name = editor.value(key)?.string ?? "system"
        VStack(alignment: .leading, spacing: 6) {
            button(name)
            // In a UI script, under the button rather than in a popover
            // (`ColorSwatch`).
            if open, UIScript.isActive {
                FontList(editor: editor, key: key) { open = false }
                    .background(RoundedRectangle(cornerRadius: 8).fill(.background).shadow(radius: 3))
            }
        }
    }

    private func button(_ name: String) -> some View {
        let missing = !Fonts.isAvailable(name)
        return Button { open.toggle() } label: {
            Text(missing ? L("%@ (missing)", name) : FontList.title(name, catalog: editor.catalog))
                .font(Font(Fonts.named(name, size: NSFont.systemFontSize)))
                .foregroundStyle(missing ? .red : .primary)
                .lineLimit(1)
                .frame(minWidth: 160, alignment: .leading)
        }
        .help(missing ? L("Not installed on this Mac: the system font stands in") : "")
        .uiTarget("prefs-theme-font-\(key)")
        .popover(isPresented: UIScript.isActive ? .constant(false) : $open, arrowEdge: .bottom) {
            FontList(editor: editor, key: key) { open = false }
        }
    }
}

/// The list of fonts: those of the system, those of the app, then every
/// family of the Mac, with a search and a filter (section 12.6).
struct FontList: View {
    let editor: ThemeEditor
    let key: String
    let close: () -> Void
    @State private var search = ""
    @State private var filter = Filter.all

    enum Filter: Hashable { case all, monospaced, proportional }

    /// The name the button shows: the words of a font of the system.
    static func title(_ name: String, catalog: ThemeCatalog?) -> String {
        name.hasPrefix("system") ? ThemeKeyText.systemFont(name) : name
    }

    /// The families of the Mac, monospaced or not, read once: asking
    /// AppKit for hundreds of fonts each time the list opens is slow.
    @MainActor static let families: [(name: String, mono: Bool)] = NSFontManager.shared.availableFontFamilies.map { family in
        let font = NSFontManager.shared.font(withFamily: family, traits: [], weight: 5, size: 12)
        return (family, font?.isFixedPitch ?? false)
    }

    /// The names the list shows for `filter` and `search`.
    static func names(system: [String], search: String, filter: Filter) -> [String] {
        let bundled = [Fonts.readingFamily]
        let all: [(String, Bool)] = system.map { ($0, $0 == "system-mono") } + bundled.map { ($0, true) }
            + families.filter { !bundled.contains($0.name) }.map { ($0.name, $0.mono) }
        let words = ThemeEditor.fold(search)
        return all.filter { name, mono in
            switch filter {
            case .all: break
            case .monospaced: if !mono { return false }
            case .proportional: if mono { return false }
            }
            return words.isEmpty || ThemeEditor.fold(title(name, catalog: nil)).contains(words) || ThemeEditor.fold(name).contains(words)
        }.map(\.0)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField(L("Search"), text: $search)
                .textFieldStyle(.roundedBorder)
                .uiTarget("prefs-theme-font-search")
            Picker("", selection: $filter) {
                Text(L("All")).tag(Filter.all)
                Text(L("Monospaced")).tag(Filter.monospaced)
                Text(L("Proportional")).tag(Filter.proportional)
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .uiPicker("prefs-theme-font-filter", titles: [L("All"), L("Monospaced"), L("Proportional")]) { i in
                filter = [Filter.all, .monospaced, .proportional][i]
            }
            // A plain stack in a scroll view rather than a `List`, whose rows
            // take a click for a selection before their button sees it.
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(FontList.names(system: editor.catalog?.systemFonts ?? [], search: search, filter: filter), id: \.self) { name in
                        fontRow(name)
                    }
                }
            }
            .frame(height: 300)
        }
        .padding(12)
        .frame(width: 320)
    }

    private func fontRow(_ name: String) -> some View {
                Button {
                    Task { await editor.set(key, .string(name)) }
                    close()
                } label: {
                    Text(FontList.title(name, catalog: editor.catalog))
                        .font(Font(Fonts.named(name, size: NSFont.systemFontSize + 1)))
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.vertical, 2)
                .uiTarget("prefs-theme-font-row-\(name)")
    }
}

// MARK: - Blocks

/// The strip of the blocks of the bar (section 12.6): a token per element,
/// in order. A token is dragged to move it, and out of the strip or by its
/// × to remove it; "Add" puts a block at the end with a click, or where it
/// is dropped. Keyboard: the arrows choose a token, ⌘← ⌘→ move it, Delete
/// removes it.
struct BlocksControl: View {
    let editor: ThemeEditor
    let key: String
    @State private var chosen: Int?
    @FocusState private var focused: Bool

    private var strip: [String] { editor.value(key)?.strings ?? [] }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            FlowLayout(spacing: 4) {
                ForEach(Array(strip.enumerated()), id: \.offset) { i, name in
                    token(name, index: i)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(4)
            .background(RoundedRectangle(cornerRadius: 6).strokeBorder(.secondary.opacity(0.4)))
            .focusable()
            .focused($focused)
            .onKeyPress(keys: [.leftArrow, .rightArrow, .delete, .deleteForward]) { press in
                handle(press)
            }
            .dropDestination(for: String.self) { items, _ in
                // Dropped on the strip, not on a token: at the end.
                guard let item = items.first else { return false }
                write(place(item, at: nil))
                return true
            }
            .uiTarget("prefs-theme-blocks")
            if let catalog = editor.catalog, editor.editable {
                FlowLayout(spacing: 4) {
                    Text(L("Add:")).font(.caption).foregroundStyle(.secondary)
                    ForEach(BlockStrip.available(strip, catalog: catalog), id: \.self) { name in
                        Button { write(BlockStrip.adding(name, to: strip, catalog: catalog)) } label: {
                            Label(ThemeKeyText.block(name), systemImage: ThemeKeyText.blockIcon(name)).font(.caption)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .draggable("add:" + name)
                        .uiTarget("prefs-theme-block-add-\(name == "|" ? "gap" : name == "->" ? "spring" : name)")
                    }
                }
            }
            Text(L("A block left out is hidden, not turned off: its key still works."))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private func token(_ name: String, index: Int) -> some View {
        HStack(spacing: 3) {
            Image(systemName: ThemeKeyText.blockIcon(name))
            Text(ThemeKeyText.block(name))
            if editor.editable {
                Button { write(BlockStrip.removing(index, from: strip)) } label: { Image(systemName: "xmark") }
                    .buttonStyle(.borderless)
                    .font(.caption2)
                    .help(L("Remove"))
                    .uiTarget("prefs-theme-block-remove-\(index)")
            }
        }
        .font(.caption)
        .lineLimit(1)
        .fixedSize()
        .padding(.horizontal, 6).padding(.vertical, 3)
        .background(RoundedRectangle(cornerRadius: 5).fill(chosen == index && focused ? Color.accentColor.opacity(0.3) : Color.secondary.opacity(0.12)))
        .draggable("move:\(index)")
        .dropDestination(for: String.self) { items, _ in
            guard let item = items.first else { return false }
            write(place(item, at: index))
            return true
        }
        .onTapGesture { chosen = index; focused = true }
        .uiTarget("prefs-theme-block-\(index)")
    }

    /// What a drop does: `move:<index>` moves a token, `add:<name>` adds
    /// a block where it is dropped.
    private func place(_ item: String, at index: Int?) -> [String] {
        guard let catalog = editor.catalog else { return strip }
        if item.hasPrefix("move:"), let from = Int(item.dropFirst(5)) {
            return BlockStrip.moving(from, to: index ?? strip.count - 1, in: strip)
        }
        if item.hasPrefix("add:") {
            return BlockStrip.adding(String(item.dropFirst(4)), at: index, to: strip, catalog: catalog)
        }
        return strip
    }

    private func handle(_ press: KeyPress) -> KeyPress.Result {
        guard editor.editable, !strip.isEmpty else { return .ignored }
        let i = min(chosen ?? 0, strip.count - 1)
        switch press.key {
        case .leftArrow where press.modifiers.contains(.command):
            write(BlockStrip.moving(i, to: i - 1, in: strip)); chosen = max(i - 1, 0)
        case .rightArrow where press.modifiers.contains(.command):
            write(BlockStrip.moving(i, to: i + 1, in: strip)); chosen = min(i + 1, strip.count - 1)
        case .leftArrow: chosen = max(i - 1, 0)
        case .rightArrow: chosen = min(i + 1, strip.count - 1)
        case .delete, .deleteForward:
            write(BlockStrip.removing(i, from: strip)); chosen = min(i, strip.count - 2)
        default: return .ignored
        }
        return .handled
    }

    private func write(_ next: [String]) {
        guard next != strip else { return }
        Task { await editor.set(key, .strings(next)) }
    }
}

// MARK: - Controls of the title line

/// A row per control of the reader's title line, with a checkbox: the
/// checked ones on top give the order written, dragged into place;
/// unchecked, a control goes to "Hidden" (section 12.6). A stack rather
/// than a `List`: the rows of a list take a click for a selection before
/// their checkbox sees it.
struct TitleActionsControl: View {
    let editor: ThemeEditor
    let key: String
    let all: [String]

    private var shown: [String] { editor.value(key)?.strings ?? [] }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Array(shown.enumerated()), id: \.element) { i, name in
                    row(name, on: true)
                        .draggable("title:\(i)")
                        .dropDestination(for: String.self) { items, _ in
                            guard let item = items.first, item.hasPrefix("title:"), let from = Int(item.dropFirst(6)) else { return false }
                            // Dropped on a row: it takes that row's place.
                            write(TitleActionList.moving(IndexSet(integer: from), to: from < i ? i + 1 : i, in: shown))
                            return true
                        }
                }
                let hidden = TitleActionList.hidden(shown, all: all)
                if !hidden.isEmpty {
                    Text(L("Hidden controls")).font(.caption).foregroundStyle(.secondary).padding(.top, 6)
                    ForEach(hidden, id: \.self) { name in row(name, on: false) }
                }
            }
            .padding(8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 6).strokeBorder(.secondary.opacity(0.4)))
            .uiTarget("prefs-theme-title-actions")
            Text(L("A control left out is hidden, not turned off: its key still works."))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    private func row(_ name: String, on: Bool) -> some View {
        HStack {
            Toggle(ThemeKeyText.titleAction(name), isOn: Binding(
                get: { on },
                set: { _ in write(TitleActionList.toggling(name, in: shown)) }
            ))
            .uiTarget("prefs-theme-title-action-\(name)")
            Spacer()
            if on { Image(systemName: "line.3.horizontal").foregroundStyle(.secondary) }
        }
    }

    private func write(_ next: [String]) {
        guard next != shown else { return }
        Task { await editor.set(key, .strings(next)) }
    }
}
