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

    // A drag lands in a *slot*, a place between two elements: slot 0 is
    // before the first, slot `count` after the last. Thinking in slots
    // rather than in "the token dropped on" is what lets a block go before
    // any other, whichever way it travels: dropped on a token, it used to
    // take that token's index, which puts it after the token when it comes
    // from the left (the indices shift once it leaves its place).

    /// What is dragged, written in the text the drag carries: a token of
    /// the strip (`move:<index>`) or a block of "Add" (`add:<name>`).
    enum Drag: Equatable {
        case move(Int)
        case add(String)

        init?(payload: String) {
            if payload.hasPrefix("move:"), let i = Int(payload.dropFirst(5)) { self = .move(i) }
            else if payload.hasPrefix("add:"), payload.count > 4 { self = .add(String(payload.dropFirst(4))) }
            else { return nil }
        }

        var payload: String {
            switch self {
            case .move(let i): "move:\(i)"
            case .add(let name): "add:" + name
            }
        }
    }

    /// The slot a pointer at `x` points to: before the first element whose
    /// middle is right of it. `frames` are the elements' frames, in order,
    /// in the strip's coordinates.
    static func slot(at x: CGFloat, frames: [CGRect]) -> Int {
        frames.firstIndex { x < $0.midX } ?? frames.count
    }

    /// Where the insertion mark of `slot` is drawn: halfway between the two
    /// elements around it, or just outside the first or the last.
    static func caretX(_ slot: Int, frames: [CGRect], padding: CGFloat) -> CGFloat {
        guard let first = frames.first, let last = frames.last else { return padding }
        if slot <= 0 { return first.minX - 2 }
        if slot >= frames.count { return last.maxX + 2 }
        return (frames[slot - 1].maxX + frames[slot].minX) / 2
    }

    /// Whether moving the element at `from` into `slot` leaves it where it
    /// is: the two slots on each side of it. No mark is drawn there.
    static func isInPlace(_ from: Int, slot: Int) -> Bool { slot == from || slot == from + 1 }

    /// The element at `from` moved into `slot`, counted before the move.
    static func moving(_ from: Int, toSlot slot: Int, in strip: [String]) -> [String] {
        moving(from, to: slot > from ? slot - 1 : slot, in: strip)
    }

    /// The strip after a drop on it, in `slot`.
    static func dropping(_ drag: Drag, inSlot slot: Int, on strip: [String], catalog: ThemeCatalog) -> [String] {
        switch drag {
        case .move(let from): moving(from, toSlot: slot, in: strip)
        case .add(let name): adding(name, at: slot, to: strip, catalog: catalog)
        }
    }

    /// The strip after a drop on "Add": a token brought back there leaves
    /// the strip; a block of "Add" dropped on "Add" changes nothing.
    static func droppingOnTray(_ drag: Drag, from strip: [String]) -> [String] {
        if case .move(let i) = drag { return removing(i, from: strip) }
        return strip
    }
}

/// The controls of the reader's title line (`reader.title_actions`,
/// section 12.6): the names checked, in order, then the hidden ones. The
/// gap `|` is no control: it is added as often as wanted, and removed by
/// its place. The spring `->` neither: it is added once at most (the core
/// refuses a second).
enum TitleActionList {
    /// The gap between two groups, as in the bar (section 6.1).
    static let gap = "|"
    /// The spring: what follows it goes to the right end of the line.
    static let spring = "->"

    /// A gap at the end of the shown names, to be dragged where it goes.
    static func addingGap(to shown: [String]) -> [String] { shown + [gap] }

    /// The spring at the end of the shown names, to be dragged where it
    /// goes; unchanged if it is already there.
    static func addingSpring(to shown: [String]) -> [String] {
        shown.contains(spring) ? shown : shown + [spring]
    }

    /// The shown names without the one at `index` (a gap: they are alike).
    static func removing(_ index: Int, from shown: [String]) -> [String] {
        guard shown.indices.contains(index) else { return shown }
        var s = shown
        s.remove(at: index)
        return s
    }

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
        // The strip of the blocks imitates the bar on one line: beside the
        // label it would have 290 points, not enough for a bar. It takes
        // the whole width, under the label and the buttons of the row.
        let wide = k.map { ThemeControl.of($0) == .blocks } ?? false
        VStack(alignment: .leading, spacing: 6) {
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
                    .frame(width: wide ? nil : 150, alignment: .leading)
                    // The whole 150 points answer the pointer, not only
                    // the letters: a short label ("Zebra") is easy to hit.
                    .contentShape(Rectangle())
                    .help(editor.labelHelp(key))
                if let k, !wide {
                    control(k)
                } else if wide {
                    Spacer()
                }
                trailing(own: own, warnings: warnings, k: k)
            }
            if let k, wide {
                // Under the label, from its left edge (past the dot).
                control(k).padding(.leading, 14)
            }
            // What the value chosen costs the user (loading every remote
            // image): in full and as long as it is chosen. A dialog would be
            // closed and forgotten, a tooltip never read.
            if let caution = ThemeKeyText.caution(key, editor.value(key)?.string) {
                // The triangle alone is orange: orange words on the grey of
                // the window are hard to read.
                Label {
                    Text(caution)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
                }
                    .font(.callout)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.leading, 14)
                    .uiTarget("prefs-theme-caution-\(key)")
            }
        }
        // No `.help` here: it would win over the label's (`labelHelp`).
        .uiTarget("prefs-theme-row-\(key)")
    }

    private func control(_ k: ThemeCatalog.Key) -> some View {
        ThemeKeyControl(editor: editor, key: k)
            .disabled(!editor.editable)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The warning triangle and ↺, at the right end of the row.
    @ViewBuilder private func trailing(own: Bool, warnings: [String], k: ThemeCatalog.Key?) -> some View {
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

    /// "Back to the value of Clean: 8 pt" (or "Reset to palette color" when a
    /// color key reverts to the theme's active palette).
    private func revertHelp(_ k: ThemeCatalog.Key?) -> String {
        if key.hasPrefix("colors."), editor.theme?.palette != nil {
            return L("Reset to palette color")
        }
        let parent = editor.theme?.parent.map(editor.displayName) ?? ""
        guard let k, let v = editor.inherited(key) else { return L("Back to the value of %@", parent) }
        return L("Back to the value of %1$@: %2$@", parent, display(v, k))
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

/// A segmented control, written at once; a pop-up menu when the segments
/// do not fit beside the label.
///
/// The segments of a macOS segmented control are all as wide as the widest:
/// one long word ("En mode sombre") widens the others, and the width grows
/// with the text size and the language. Rather than ask every translation
/// to be short, the control takes the narrower form when it must.
///
/// Swift note: `ViewThatFits` shows the first child whose ideal width fits
/// the width offered; `.fixedSize()` makes the segmented control ask for
/// its whole width, so it is never squeezed into truncated segments.
struct ChoiceControl: View {
    let editor: ThemeEditor
    let key: String
    let values: [String]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            picker.pickerStyle(.segmented).fixedSize()
            picker.pickerStyle(.menu).fixedSize()
                .onAppear { if UIScript.isActive { UIScript.themeMenuChoices.insert(key) } }
                .onDisappear { if UIScript.isActive { UIScript.themeMenuChoices.remove(key) } }
        }
        // A UI script chooses a segment by its title (`select`).
        .uiPicker("prefs-theme-control-\(key)", titles: values.map { ThemeKeyText.choice(key, $0) }) { i in
            Task { await editor.set(key, .string(values[i])) }
        }
    }

    /// The same picker for both forms: only its style differs.
    private var picker: some View {
        Picker("", selection: Binding(
            get: { editor.value(key)?.string ?? "" },
            set: { v in Task { await editor.set(key, .string(v)) } }
        )) {
            ForEach(values, id: \.self) { v in
                Text(ThemeKeyText.choice(key, v)).tag(v)
            }
        }
        .labelsHidden()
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

/// The strip of the blocks of the bar (section 12.6), drawn like the bar
/// on one line: each block with its icon and its name under it, the gap as
/// a narrow space, the spring as a stretch that sends what follows to the
/// right end, as in the window.
///
/// - A token is dragged to move it; while it is dragged, a mark shows the
///   slot it will land in (`BlockStrip.slot`), before or after any token.
/// - Brought back onto "Add", or with its × (on hover or once chosen), a
///   token leaves the strip.
/// - "Add" puts a block at the end with a click, or in the slot where it
///   is dropped.
/// - Keyboard: the arrows choose a token, ⌘← ⌘→ move it, Delete removes it.
///
/// When the names do not fit on one line (a long strip, or a language with
/// long words), the strip shows the icons alone, as the bar does in a
/// narrow window; a token's name stays in its help.
struct BlocksControl: View {
    let editor: ThemeEditor
    let key: String
    @State private var chosen: Int?
    @State private var hovered: Int?
    @FocusState private var focused: Bool
    /// The frames of the tokens in the strip's coordinates, by index,
    /// measured as they are laid out; the drop turns a pointer into a slot
    /// with them.
    @State private var frames: [Int: CGRect] = [:]
    /// The slot under the pointer during a drag over the strip, nil when
    /// none is.
    @State private var slot: Int?
    /// What is being dragged, kept when the drag starts: it says which
    /// token to dim, and where not to draw the mark (a token's own slots).
    /// Only looks at it while the pointer is over the strip or "Add".
    @State private var dragging: BlockStrip.Drag?
    @State private var trayTargeted = false

    private static let space = "blocks-strip"
    private var strip: [String] { editor.value(key)?.strings ?? [] }

    /// The frames of the tokens shown, in order.
    private var orderedFrames: [CGRect] { strip.indices.compactMap { frames[$0] } }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            bar
            if let catalog = editor.catalog, editor.editable {
                tray(catalog)
            }
            Text(L("A block left out is hidden, not turned off: its key still works."))
                .font(.caption).foregroundStyle(.secondary)
        }
    }

    // MARK: The strip

    private var bar: some View {
        // SwiftUI note: `ViewThatFits` shows the first of its views whose
        // ideal width fits; the names come first, the icons alone second.
        ViewThatFits(in: .horizontal) {
            tokens(labels: true)
            tokens(labels: false)
        }
        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
        .padding(4)
        .coordinateSpace(name: Self.space)
        .overlay(alignment: .topLeading) { caret }
        .background(
            RoundedRectangle(cornerRadius: 7)
                .fill(Color(nsColor: .controlBackgroundColor))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(slot != nil ? Color.accentColor : Color.secondary.opacity(0.4), lineWidth: slot != nil ? 2 : 1)
        )
        .focusable()
        .focused($focused)
        .onKeyPress(keys: [.leftArrow, .rightArrow, .delete, .deleteForward]) { press in
            handle(press)
        }
        // SwiftUI note: a `DropDelegate` is told where the pointer is at
        // every move of a drag (`dropUpdated`), which `dropDestination`
        // only says on release: the mark needs the former.
        .onDrop(of: [.plainText], delegate: StripDropDelegate(
            frames: { orderedFrames },
            slot: $slot,
            perform: { payload, slot in
                dragging = nil
                guard let drag = BlockStrip.Drag(payload: payload), let catalog = editor.catalog else { return }
                write(BlockStrip.dropping(drag, inSlot: slot, on: strip, catalog: catalog))
                if case .move = drag { chosen = nil }
            }
        ))
        .animation(.easeOut(duration: 0.12), value: slot)
        .uiTarget("prefs-theme-blocks")
    }

    private func tokens(labels: Bool) -> some View {
        HStack(spacing: 3) {
            ForEach(Array(strip.enumerated()), id: \.offset) { i, name in
                token(name, index: i, labels: labels)
            }
        }
    }

    /// The insertion mark: an accent bar in the slot the drop would land
    /// in, none where the token being moved already is.
    @ViewBuilder private var caret: some View {
        let frames = orderedFrames
        if let slot, !frames.isEmpty, !isOwnSlot(slot) {
            let x = BlockStrip.caretX(slot, frames: frames, padding: 4)
            let top = frames.map(\.minY).min() ?? 4
            let bottom = frames.map(\.maxY).max() ?? 40
            Capsule()
                .fill(Color.accentColor)
                .frame(width: 3, height: bottom - top + 6)
                .offset(x: x - 1.5, y: top - 3)
                .allowsHitTesting(false)
        }
    }

    private func isOwnSlot(_ slot: Int) -> Bool {
        if case .move(let from) = dragging { return BlockStrip.isInPlace(from, slot: slot) }
        return false
    }

    private func token(_ name: String, index: Int, labels: Bool) -> some View {
        let separator = name == StatusLayout.gap || name == StatusLayout.spring
        let selected = chosen == index && focused
        let moving = slot != nil && dragging == .move(index)
        return element(name, labels: labels)
            .padding(.horizontal, 6).padding(.vertical, 4)
            .background {
                // A block is a filled button, the gap and the spring a
                // dashed outline: room between blocks, not a block.
                let shape = RoundedRectangle(cornerRadius: 5)
                if selected {
                    shape.fill(Color.accentColor.opacity(0.3))
                } else if separator {
                    shape.strokeBorder(Color.secondary.opacity(0.45), style: StrokeStyle(lineWidth: 1, dash: [3, 2]))
                } else {
                    shape.fill(Color.secondary.opacity(0.14))
                }
            }
            .overlay(alignment: .topTrailing) {
                if editor.editable, hovered == index || chosen == index {
                    removeButton(index)
                }
            }
            .opacity(moving ? 0.35 : 1)
            .help(ThemeKeyText.block(name))
            .contentShape(Rectangle())
            .onHover { hovered = $0 ? index : (hovered == index ? nil : hovered) }
            .onTapGesture { chosen = index; focused = true }
            // SwiftUI note: `onDrag` runs its closure when the drag starts,
            // which `draggable` does not tell: the control notes what is
            // dragged there.
            .onDrag {
                dragging = .move(index)
                return NSItemProvider(object: BlockStrip.Drag.move(index).payload as NSString)
            }
            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: { frames[index] = $0 }
            .uiTarget("prefs-theme-block-\(index)")
    }

    /// The face of an element: icon over name for a block, a dashed bar for
    /// the gap, arrows to the right end for the spring.
    @ViewBuilder private func element(_ name: String, labels: Bool) -> some View {
        VStack(spacing: 2) {
            Group {
                switch name {
                case StatusLayout.gap:
                    Rectangle()
                        .fill(Color.secondary.opacity(0.6))
                        .frame(width: 1)
                        .padding(.horizontal, 3)
                case StatusLayout.spring:
                    SpringGlyph()
                default:
                    Image(systemName: ThemeKeyText.blockIcon(name))
                        .font(.system(size: 13))
                }
            }
            .frame(height: 16)
            if labels {
                Text(ThemeKeyText.block(name))
                    .font(.system(size: 9))
                    .foregroundStyle(name == StatusLayout.gap || name == StatusLayout.spring ? .secondary : .primary)
                    .lineLimit(1)
                    .fixedSize()
            }
        }
        // The spring takes the room left, as in the bar; it keeps enough of
        // it to be seen and dropped on.
        .frame(minWidth: name == StatusLayout.spring ? (labels ? 44 : 30) : nil,
               idealWidth: name == StatusLayout.spring ? (labels ? 44 : 30) : nil,
               maxWidth: name == StatusLayout.spring ? .infinity : nil)
    }

    private func removeButton(_ index: Int) -> some View {
        Button {
            write(BlockStrip.removing(index, from: strip))
            chosen = nil; hovered = nil
        } label: {
            Image(systemName: "xmark.circle.fill")
                .symbolRenderingMode(.palette)
                .foregroundStyle(.white, Color.secondary)
                .font(.system(size: 11))
        }
        .buttonStyle(.plain)
        .offset(x: 5, y: -5)
        .help(L("Remove"))
        .uiTarget("prefs-theme-block-remove-\(index)")
    }

    // MARK: "Add"

    /// The blocks not in the strip and the two separators, to click or to
    /// drag in; a token dragged back here leaves the strip.
    private func tray(_ catalog: ThemeCatalog) -> some View {
        FlowLayout(spacing: 4) {
            Text(L("Add:")).font(.caption).foregroundStyle(.secondary)
            ForEach(BlockStrip.available(strip, catalog: catalog), id: \.self) { name in
                Button { write(BlockStrip.adding(name, to: strip, catalog: catalog)) } label: {
                    Label(ThemeKeyText.block(name), systemImage: ThemeKeyText.blockIcon(name)).font(.caption)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .onDrag {
                    dragging = .add(name)
                    return NSItemProvider(object: BlockStrip.Drag.add(name).payload as NSString)
                }
                .uiTarget("prefs-theme-block-add-\(name == StatusLayout.gap ? "gap" : name == StatusLayout.spring ? "spring" : name)")
            }
        }
        .padding(6)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            // Lit while a token of the strip is over it: let go, it leaves.
            let removing = trayTargeted && { if case .move = dragging { true } else { false } }()
            RoundedRectangle(cornerRadius: 7)
                .strokeBorder(removing ? Color.accentColor : Color.clear, style: StrokeStyle(lineWidth: 2, dash: [4, 3]))
                .background(RoundedRectangle(cornerRadius: 7).fill(removing ? Color.accentColor.opacity(0.08) : Color.clear))
        }
        .onDrop(of: [.plainText], isTargeted: $trayTargeted) { providers in
            BlocksControl.loadPayload(providers) { payload in
                dragging = nil
                guard let drag = BlockStrip.Drag(payload: payload) else { return }
                write(BlockStrip.droppingOnTray(drag, from: strip))
                chosen = nil
            }
        }
        .uiTarget("prefs-theme-blocks-tray")
    }

    // MARK: Keys and writing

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

    /// The text a drop carries, given to `then` on the main thread: an
    /// item provider loads its data in the background and calls back there.
    /// False when the drop carries no text.
    static func loadPayload(_ providers: [NSItemProvider], then: @escaping (String) -> Void) -> Bool {
        guard let provider = providers.first(where: { $0.canLoadObject(ofClass: NSString.self) }) else { return false }
        _ = provider.loadObject(ofClass: NSString.self) { object, _ in
            guard let text = object as? NSString else { return }
            let payload = text as String
            DispatchQueue.main.async { then(payload) }
        }
        return true
    }
}

/// The drop on the strip: the slot under the pointer, followed at each move
/// of the drag for the mark, and the drop itself in that slot.
private struct StripDropDelegate: DropDelegate {
    /// Read at each move: the tokens may have moved since the delegate was
    /// made (the strip changes width when the names give way to the icons).
    let frames: () -> [CGRect]
    @Binding var slot: Int?
    let perform: (String, Int) -> Void

    func validateDrop(info: DropInfo) -> Bool { info.hasItemsConforming(to: [.plainText]) }

    func dropEntered(info: DropInfo) { slot = BlockStrip.slot(at: info.location.x, frames: frames()) }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        slot = BlockStrip.slot(at: info.location.x, frames: frames())
        return DropProposal(operation: .move)
    }

    func dropExited(info: DropInfo) { slot = nil }

    func performDrop(info: DropInfo) -> Bool {
        let target = BlockStrip.slot(at: info.location.x, frames: frames())
        slot = nil
        return BlocksControl.loadPayload(info.itemProviders(for: [.plainText])) { perform($0, target) }
    }
}

/// The spring: a dashed line between two arrows pointing at the ends, as
/// the room it takes in the bar.
private struct SpringGlyph: View {
    var body: some View {
        HStack(spacing: 1) {
            Image(systemName: "chevron.left").font(.system(size: 8, weight: .semibold))
            Line()
                .stroke(style: StrokeStyle(lineWidth: 1, dash: [3, 2]))
                .frame(height: 1)
            Image(systemName: "chevron.right").font(.system(size: 8, weight: .semibold))
        }
        .foregroundStyle(.secondary)
    }

    private struct Line: Shape {
        func path(in rect: CGRect) -> Path {
            Path { p in
                p.move(to: CGPoint(x: rect.minX, y: rect.midY))
                p.addLine(to: CGPoint(x: rect.maxX, y: rect.midY))
            }
        }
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
                // By place: a gap may come back.
                ForEach(Array(shown.enumerated()), id: \.offset) { i, name in
                    Group {
                        if name == TitleActionList.gap || name == TitleActionList.spring {
                            separatorRow(i, name)
                        } else {
                            row(name, on: true)
                        }
                    }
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
            Button(L("Add a space")) { write(TitleActionList.addingGap(to: shown)) }
                .help(L("A space between two groups of controls, put at the end: drag it where it goes."))
                .uiTarget("prefs-theme-title-add-gap")
            Button(L("Add a spring")) { write(TitleActionList.addingSpring(to: shown)) }
                .help(L("The controls after the spring go to the right end of the line, those before it follow the subject. Put at the end: drag it where it goes."))
                .disabled(shown.contains(TitleActionList.spring))
                .uiTarget("prefs-theme-title-add-spring")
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

    /// A gap or the spring: its name, and a button that removes it, in
    /// place of the check box of a control. A gap is found by its place
    /// (`prefs-theme-title-gap-3`), the spring, alone, by its name.
    private func separatorRow(_ i: Int, _ name: String) -> some View {
        let isGap = name == TitleActionList.gap
        let remove = isGap ? L("Remove this space") : L("Remove the spring")
        return HStack {
            Button {
                write(TitleActionList.removing(i, from: shown))
            } label: {
                Image(systemName: "minus.circle")
            }
            .buttonStyle(.borderless)
            .help(remove)
            .accessibilityLabel(remove)
            .uiTarget(isGap ? "prefs-theme-title-gap-\(i)" : "prefs-theme-title-spring")
            Text(ThemeKeyText.titleAction(name)).foregroundStyle(.secondary)
            Spacer()
            Image(systemName: "line.3.horizontal").foregroundStyle(.secondary)
        }
    }

    private func write(_ next: [String]) {
        guard next != shown else { return }
        Task { await editor.set(key, .strings(next)) }
    }
}
