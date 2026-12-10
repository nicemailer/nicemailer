import AppKit
import SwiftUI

// Taking a key as such, for Settings > Shortcuts (`raccourcis.md`, section
// 12.3): the next key pressed, with its modifiers, spelled as the app
// spells the keys of `keymap.toml` (`KeyChord`), and not run: neither ⌘R,
// nor ⌘,, nor ⌘W, nor a key of the theme.
//
// A view that has the keyboard while it waits, rather than a monitor of
// the app's events (the plan's first idea): AppKit gives a key press to the
// first responder of the key window, and a key with ⌘ to the views of that
// window before the menus (`performKeyEquivalent`). A view that answers
// "taken" to both sees every key first, without a monitor to install and
// to remember to remove, and loses the keyboard (a click elsewhere, the
// window put behind) through the usual `resignFirstResponder`. The
// monitor of the main window leaves the keys of other windows alone
// (`KeyRouting.isForMainWindow`).

enum KeyCapture {
    /// What a key press does during a capture.
    enum Outcome: Equatable {
        /// The key to take, spelled as in the file.
        case key(String)
        /// Escape: the capture stops, nothing taken. It cannot be taken,
        /// which is its rule (section 4.4).
        case cancel
        /// ⌘Q: left to AppKit, which quits, even during a capture.
        case passThrough
    }

    /// The outcome of a key press. Pure, for the tests: the parts of the
    /// event as `KeyChord.spell` reads them.
    static func outcome(characters: String?, ignoringModifiers: String?, keyCode: UInt16,
                        flags: NSEvent.ModifierFlags) -> Outcome {
        let mods = flags.intersection([.command, .control, .option, .shift])
        if keyCode == KeyCode.escape, mods.isEmpty { return .cancel }
        let spelling = KeyChord.spell(characters: characters, ignoringModifiers: ignoringModifiers, keyCode: keyCode, flags: flags)
        if spelling == "cmd-q" { return .passThrough }
        // A key AppKit could not spell (a dead key alone, a key of an
        // unusual keyboard): nothing to take, the capture waits.
        if spelling.isEmpty { return .passThrough }
        return .key(spelling)
    }

    static func outcome(_ event: NSEvent) -> Outcome {
        outcome(characters: event.characters, ignoringModifiers: event.charactersIgnoringModifiers,
                keyCode: event.keyCode, flags: event.modifierFlags)
    }
}

/// The pastille that waits for a key: "Press a key…", with the focus
/// ring. It takes the keyboard as soon as it is shown.
struct KeyCaptureChip: NSViewRepresentable {
    let onKey: (String) -> Void
    let onCancel: () -> Void
    /// The chip has the keyboard: the next key is its.
    var onFocus: () -> Void = {}

    func makeNSView(context: Context) -> KeyCaptureChipView {
        KeyCaptureChipView()
    }

    func updateNSView(_ v: KeyCaptureChipView, context: Context) {
        v.onKey = onKey
        v.onCancel = onCancel
        v.onFocus = onFocus
    }
}

/// The view of `KeyCaptureChip`.
final class KeyCaptureChipView: NSTextField {
    var onKey: ((String) -> Void)?
    var onCancel: (() -> Void)?
    var onFocus: (() -> Void)?
    /// Once a key is taken or the capture abandoned, the view says nothing
    /// more: SwiftUI removes it a moment later, and the keyboard it gives
    /// back must not cancel what was just taken.
    private var done = false
    private var resignObserver: NSObjectProtocol?

    override init(frame: NSRect) {
        super.init(frame: frame)
        isEditable = false
        isSelectable = false
        isBezeled = true
        bezelStyle = .roundedBezel
        drawsBackground = true
        backgroundColor = .textBackgroundColor
        focusRingType = .exterior
        placeholderString = L("Press a key")
        stringValue = ""
        setAccessibilityRole(.button)
        setAccessibilityLabel(L("Press a key"))
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var acceptsFirstResponder: Bool { true }
    override var intrinsicContentSize: NSSize {
        NSSize(width: 110, height: super.intrinsicContentSize.height)
    }

    override func drawFocusRingMask() {
        NSBezierPath(roundedRect: bounds, xRadius: 5, yRadius: 5).fill()
    }

    override var focusRingMaskBounds: NSRect { bounds }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let o = resignObserver { NotificationCenter.default.removeObserver(o) }
        resignObserver = nil
        guard let window else { return }
        // The window put behind another one: the capture stops (section
        // 12.3), the next key being for that other window.
        resignObserver = NotificationCenter.default.addObserver(
            forName: NSWindow.didResignKeyNotification, object: window, queue: .main
        ) { [weak self] _ in
            // Swift note: the observer's closure is not isolated to the main
            // actor for the compiler, though `.main` runs it there:
            // `assumeIsolated` says so, and checks it.
            MainActor.assumeIsolated { self?.finish(nil) }
        }
        // Takes the keyboard once SwiftUI has placed the view: asked at
        // once, the window may still be laying out the row.
        DispatchQueue.main.async { [weak self] in
            guard let self, let w = self.window, !self.done else { return }
            w.makeFirstResponder(self)
        }
    }

    deinit {
        if let o = resignObserver { NotificationCenter.default.removeObserver(o) }
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
    }

    override func becomeFirstResponder() -> Bool {
        onFocus?()
        return true
    }

    override func resignFirstResponder() -> Bool {
        // A click elsewhere: the capture stops.
        finish(nil)
        return true
    }

    /// Keys with ⌘ or ⌃ arrive here before the menus of the app.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        guard !done, window?.firstResponder === self else { return super.performKeyEquivalent(with: event) }
        return take(event)
    }

    override func keyDown(with event: NSEvent) {
        guard !done else { return super.keyDown(with: event) }
        if !take(event) { super.keyDown(with: event) }
    }

    /// Whether the key was used.
    private func take(_ event: NSEvent) -> Bool {
        switch KeyCapture.outcome(event) {
        case .passThrough:
            return false
        case .cancel:
            finish(nil)
        case .key(let spelling):
            finish(spelling)
        }
        return true
    }

    /// Ends the capture once: a key taken, or `nil` for nothing.
    private func finish(_ key: String?) {
        guard !done else { return }
        done = true
        if let key { onKey?(key) } else { onCancel?() }
    }
}
