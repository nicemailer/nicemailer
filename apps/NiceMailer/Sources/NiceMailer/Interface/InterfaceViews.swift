import AppKit
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// Views of the geek theme (`ui.md`): an IDE-like window without rounded
// zones, scroll bars or animations; a compact status bar; Helix-style
// menus and pickers.

/// Root of the geek theme. Installs the keyboard monitor and lays out the
/// columns, the status bar and the overlays.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @State private var controller: InterfaceController?
    /// The AppKit event monitor, removed when the view goes away.
    @State private var monitor: Any?
    /// The window of this view: the monitor takes only its keys.
    @State private var mainWindow = MainWindowReference()

    var body: some View {
        Group {
            if let controller {
                WindowContent(controller: controller)
            } else {
                Palette.background
            }
        }
        .background(MainWindowReader(reference: mainWindow))
        .onAppear {
            let c = InterfaceController(model: model)
            controller = c
            // The editor of the replies' text (`EditorWebView.swift`), made
            // by the model once the first list is shown (`ensureEditor`).
            // The model and the controller live as long as the app.
            let m = model
            model.makeEditor = { [weak c] in
                let bridge = EditorBridge.shared
                bridge.onChanged = { content in m.editorChanged(content) }
                bridge.onState = { state in c?.editorStateChanged(state) }
                bridge.onLeave = { c?.leaveText() }
                bridge.onFiles = { urls in Task { await m.attach(urls) } }
                return bridge
            }
            if model.startupPhase == .ready { model.ensureEditor() }
            // From Settings > AI: the History of the agents, in this
            // window brought to the front (never in UI script mode, which
            // keeps the app in the background).
            let window = mainWindow
            model.showAgentHistory = { [weak c] in
                c?.showAgentHistory()
                if !UIScript.isActive { window.window?.makeKeyAndOrderFront(nil) }
            }
            // Swift note: the closure receives every key-down event of the
            // app, in all its windows, before the views do. Returning nil
            // swallows the event; returning it lets AppKit go on (menus,
            // ⌘ shortcuts, the fields of the other windows: `KeyRouting`).
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
                c.route(event, mainWindow: window.window)
            }
            // Automated UI test, when `NICEMAILER_UI_SCRIPT` is set.
            UIScript.start(model: model, controller: c)
        }
        .onDisappear {
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
        }
    }
}

/// The window content, once the controller exists. Also drawn, on a fixed
/// set of mails, by the preview of Settings > Appearance
/// (`ThemePreviewRenderer`): the same views, which cannot diverge.
struct WindowContent: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        // Rebuilt from scratch when a text size or the theme changes
        // (`.id`): every size and width derives from the sizes, every color
        // from the theme, and rebuilding is more reliable than counting on
        // lazy rows to notice the change.
        let textSize = "\(TextSize.shared.size)-\(TextSize.shared.statusBarSize)-\(model.theme.revision)"
        VStack(spacing: 0) {
            // The status bar (or toolbar, `window.bar_type`) is always at
            // the top of the window.
            StatusBarView(controller: controller)
            ZStack(alignment: .bottomTrailing) {
                content
                clickCatcher
                overlay
            }
        }
        .background(Palette.background)
        .foregroundStyle(Palette.text)
        .font(.interface())
        // `ui.md`: no millisecond lost in geek. Turning animations off for
        // the whole tree also removes SwiftUI's default fades. A theme
        // that animates (`[motion]`) keeps its own, given where they apply.
        .transaction { t in
            if !Look.animates { t.animation = nil; t.disablesAnimations = true }
        }
        .animation(Look.sidebarAnimation, value: controller.columns)
        // The layout of a theme arrived from the core (`window.default_columns`).
        .onChange(of: model.theme.revision, initial: true) { _, _ in controller.applyThemeLayout() }
        .animation(Look.popupAnimation, value: controller.overlay)
        // The reminder of the keys in the blocks of the bar: the user's
        // choice (`v` `?`), else the theme's (`InterfaceController.keyHints`).
        .environment(\.keyHints, controller.keyHints)
        .id(textSize)
    }

    @ViewBuilder private var content: some View {
        if case .maintenance(let text, _) = model.status {
            // NiceMailer updated, or the mailbox upgraded: say so, the app
            // waits.
            UpgradingView(message: text).font(.interface(12))
        } else if case .failed(let message) = model.status, !UIScript.isActive {
            // No core: what to do, and the button that allows it.
            ConnectionErrorView(message: message).font(.interface(12))
        } else {
            screenContent
        }
    }

    @ViewBuilder private var screenContent: some View {
        switch controller.screen {
        case .mail:
            MailColumns(controller: controller)
        case .contacts:
            ContactsScreen(controller: controller)
        case .history:
            HistoryScreen(controller: controller)
        case .tags:
            NamesScreen(
                controller: controller, title: L("Tags"),
                rows: controller.screenTags.map { ($0.name, L("%lld mails", $0.messageCount)) })
        case .groups:
            NamesScreen(
                controller: controller, title: L("Groups"),
                rows: controller.groups.map { ($0.name, L("%lld members", $0.memberCount)) })
        case .files:
            FilesColumns(controller: controller)
        }
    }

    /// Under an open menu, picker or help, a transparent layer over the
    /// whole content: a click outside the panel lands on it and closes the
    /// panel (`clickOutsideOverlay`), instead of reaching the list or the
    /// reader under it. The status bar is not covered: a click on one of
    /// its blocks opens that block's menu or picker directly.
    @ViewBuilder private var clickCatcher: some View {
        if controller.closesOnClickOutside {
            Color.clear
                .contentShape(Rectangle())
                .onTapGesture { controller.clickOutsideOverlay() }
                // For the UI scripts: a spot in the top-right corner,
                // which no panel covers (pickers and help are centered,
                // with a margin; menus drop from the status bar's left part).
                .overlay(alignment: .topTrailing) {
                    Color.clear.frame(width: 16, height: 16).padding(8).uiTarget("outside-panel")
                }
        }
    }

    @ViewBuilder private var overlay: some View {
        // A question (a suspect move to confirm, a decision to choose)
        // comes before any other panel, in the bottom-right corner —
        // except the one the screen draws where its answer belongs
        // ("Send from", in place of the line "From" of the reply).
        if let choice = controller.activeChoice, !drawnInPlace(choice) {
            ChoicePanel(controller: controller, choice: choice)
                .padding(12)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottomTrailing)
        } else if let run = model.aiRun {
            // The result of a prompt takes the place of the palette it was
            // chosen in, the same box at the same place, for a reply as for
            // a mail: where the eyes already are (`ia.md`, section 11).
            // Its top is the palette's top (the picker is centred in the
            // window, at a fixed height), and it grows downward as the
            // answer streams in, without moving what is already read.
            GeometryReader { geo in
                let scale = TextSize.shared.scale
                let top = max(0, (geo.size.height - PickerPopup.height(.ai, scale: scale)) / 2)
                AIPanel(run: run, maxTextHeight: geo.size.height - top - 120 * scale)
                    .frame(width: PickerPopup.width(.ai, available: geo.size.width, scale: scale))
                    .popupChrome()
                    .uiTarget("ai-panel-box")
                    .padding(.top, top)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        } else {
            menusAndPickers
        }
    }

    /// Choices a screen draws itself, at the place they are about: in the
    /// headers of the reply being written, ⌥⌘F replaces the line "From"
    /// and ⇧⌘↩ the line "After sending: …" (`reponse.md`, sections 4 ter
    /// and 8), so the corner leaves them alone.
    private func drawnInPlace(_ choice: InterfaceController.Choice) -> Bool {
        (choice == .sendFrom || choice == .sendThen || choice == .filing) && model.composer != nil
    }

    @ViewBuilder private var menusAndPickers: some View {
        switch controller.overlay {
        case .menu(let prefix):
            let menu = KeyMenu.of(prefix, controller: controller)
            // The menu never takes more than the window's content height
            // (`KeyMenu.available`): in a short window its rows scroll
            // inside it instead of the menu growing past the window, which
            // pushed the status bar out of sight.
            GeometryReader { geo in
                if let x = controller.menuBlockX[prefix] {
                    // Each menu drops down under its block of the status bar
                    // (`ui.md`).
                    //
                    // A block near the right end (Save in the toolbar of
                    // regular) would push the menu out of the window: its right
                    // part cut, and the layer of the overlay widened past the
                    // window, which moved the blocks, which moved the menu again
                    // (a layout loop, and the columns of the list shifted). The
                    // room before the menu is a spacer that gets at most `x - 6`
                    // and never more than what the menu and a margin leave: the
                    // menu is pushed back to the left just enough to stay whole.
                    //
                    // Swift note: `layoutPriority(1)` makes the HStack serve the
                    // spacer first, once the menu (fixed size) has its width;
                    // the last spacer takes what is left.
                    HStack(spacing: 0) {
                        Spacer(minLength: 0).frame(maxWidth: max(0, x - 6)).layoutPriority(1)
                        // 4 points less than the window's content: the
                        // `.padding(.vertical, 2)` below.
                        menu.capped(at: geo.size.height - 4)
                        // At least a margin before the window's edge, as a menu
                        // of macOS keeps.
                        Spacer(minLength: 8)
                    }
                    .padding(.vertical, 2)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
                } else {
                    // No block to drop from (a user menu, or another screen):
                    // bottom-right corner, as in Helix.
                    menu.capped(at: geo.size.height - 24).padding(12)
                }
            }
        case .help:
            HelpPanel(groups: Help.groups(controller.keymap, chain: controller.helpChain,
                                          severalAccounts: controller.hasSeveralAccounts,
                                          imagesOffered: controller.model.imagesOffered,
                                          order: controller.model.folderOrder))
        case .picker(let kind):
            // Swift note: a `GeometryReader` gives its content the size it
            // is offered, here the window's content: the links panel takes
            // as much of its width as is useful.
            GeometryReader { geometry in
                PickerPopup(controller: controller, kind: kind,
                            width: PickerPopup.width(kind, available: geometry.size.width, scale: TextSize.shared.scale),
                            available: geometry.size.height)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        case .none, .contactFilter, .filesFilter, .choice:
            EmptyView()
        }
    }

}

extension KeyMenu {
    /// The menu of a block of the status bar (`m`, `;`, `v`, `s`), as the
    /// window draws it open; the preview of Settings > Appearance draws
    /// the same one.
    static func of(_ prefix: InterfaceController.Prefix, controller: InterfaceController) -> KeyMenu {
        KeyMenu(title: prefix.title,
                entries: controller.menuEntries(prefix).map {
                    .init(key: $0.key, label: $0.label, muted: $0.disabled, gapBefore: $0.gapBefore, detail: $0.detail,
                          detailMuted: $0.detailStyle == .info, virtual: $0.virtual)
                },
                highlighted: controller.menuIndex,
                onSelect: { controller.chooseMenuEntry($0) },
                onHover: { controller.hoverMenu($0, inside: $1) })
    }
}

extension InterfaceController.Prefix {
    /// The title of its menu, and the name of its block in the status bar
    /// when the theme names the blocks (`window.block_labels`).
    var title: String {
        switch self {
        case .move: L("Move")
        case .goto: L("Go to")
        case .save: L("Save")
        // Verbs, as Move and Save: what the menu does (November 2026;
        // "Display" before).
        case .view: L("Show")
        // A menu of the user (`[menu.<name>]`): its name.
        case .user(let name): name
        }
    }
}

// MARK: - Clicks

/// Modifier held during a click.
enum ClickModifiers {
    case none, command, shift
}

extension View {
    /// A click that tells which modifier was held.
    ///
    /// Why not `onTapGesture` and the keyboard state: SwiftUI runs the tap
    /// action after the click was processed, when `NSApp.currentEvent` no
    /// longer describes it. Taps filtered by modifier (`.modifiers(.command)`)
    /// read the modifiers of the click itself. `exclusively(before:)` tries
    /// them in order, so a ⌘-click is not also seen as a plain click.
    func onClick(_ action: @escaping (ClickModifiers) -> Void) -> some View {
        gesture(
            TapGesture().modifiers(.command).onEnded { action(.command) }
                .exclusively(before: TapGesture().modifiers(.shift).onEnded { action(.shift) })
                .exclusively(before: TapGesture().onEnded { action(.none) })
        )
    }
}

// MARK: - Status bar

/// The single most urgent message the status bar or toolbar shows right now
/// (error, flash, connection status, account alert, refused config/keymap/theme,
/// startup phase, AI sort progress, or AI suggestion reason).
struct StatusMessage: Equatable {
    enum Tone: Equatable { case muted, error, accent }
    let text: String
    let tone: Tone
    /// Non-nil when clicking the message opens that account's settings.
    var alertAccountKey: String? = nil
    /// Truncation mode when a line still overflows the available width.
    var truncation: Text.TruncationMode = .middle

    var color: Color {
        switch tone {
        case .muted: Palette.muted
        case .error: Palette.error
        case .accent: Palette.accentText
        }
    }

    /// Computes the most urgent message currently active in `model` / `controller`.
    @MainActor
    static func current(model: AppModel, controller: InterfaceController) -> StatusMessage? {
        if let error = model.lastError {
            return StatusMessage(text: error, tone: .error, truncation: .tail)
        } else if let flash = model.flash {
            return StatusMessage(text: flash, tone: .muted, truncation: .middle)
        } else if case .failed(let message) = model.status {
            return StatusMessage(text: message, tone: .error, truncation: .tail)
        } else if case .maintenance(_, let short) = model.status {
            return StatusMessage(text: short, tone: .muted, truncation: .tail)
        } else if let alert = model.accountAlertLine, let first = model.accountAlerts.first {
            return StatusMessage(text: alert, tone: .error, alertAccountKey: first.key, truncation: .middle)
        } else if let line = model.syncAuthorAlertLine, let first = model.syncAuthorAlerts.first {
            // A Mac never seen before shares the settings of an account
            // (`docs/config-sync.md`, "State"): its changes apply already,
            // and a click opens the account, where they can be refused.
            let key = model.alertAccounts.first { $0.id == first.accountId }?.key ?? first.key
            return StatusMessage(text: line, tone: .accent, alertAccountKey: key, truncation: .middle)
        } else if let problem = model.configProblem {
            // `config.toml` or `accounts.toml` refused (`configuration.md`,
            // section 4): the previous settings stay (or defaults at start)
            // until the file is fixed.
            return StatusMessage(text: L("Configuration refused: %@", problem.text), tone: .error, truncation: .middle)
        } else if let problem = model.keymapProblem {
            // `keymap.toml` refused: the previous keys stay, and this
            // stays until the file is fixed (`raccourcis.md`, 3).
            return StatusMessage(text: L("keymap.toml refused, previous keys kept: %@", problem.text), tone: .error, truncation: .middle)
        } else if let problem = model.themeProblem {
            // A file of the theme refused: its last valid version
            // stays, and this stays until the file is fixed
            // (`themes.md`, section 3).
            return StatusMessage(text: L("Theme file refused, last valid version kept: %@", problem.text), tone: .error, truncation: .middle)
        } else if let starting = model.startupPhase.message {
            return StatusMessage(text: starting, tone: .muted, truncation: .tail)
        } else if let sort = model.aiSort {
            return StatusMessage(text: AI.sortLine(sort), tone: .accent, truncation: .tail)
        } else if controller.screen == .mail, model.composer == nil, !model.marked.isEmpty,
                  case let groups = AI.suggestionGroups(model.threads.filter { model.marked.contains($0.id) }, suggestions: model.aiSuggestions),
                  !groups.isEmpty {
            // Rows marked after a sorting (⌘A): what Return would do, so
            // that applying them all is offered, not to be guessed.
            return StatusMessage(text: AI.markedSuggestionsLine(groups, keymap: model.keymap, names: model.folderNames), tone: .accent, truncation: .tail)
        } else if controller.screen == .mail, model.composer == nil, let s = model.selectedSuggestion {
            // Why the AI suggests a target for the mail under the cursor.
            return StatusMessage(text: AI.suggestionLine(s, keymap: model.keymap, names: model.folderNames), tone: .accent, truncation: .tail)
        }
        return nil
    }
}

/// Pure layout rules for stacking status bar / toolbar messages on up to two
/// lines in bars tall enough to fit them (`Look.twoLineMessages`: `regular`
/// and `clean`).
enum StatusMessageLayout {
    /// Minimum length before a two-clause `" · "` message splits onto two
    /// lines. Short pairs like `"Sending in 5 s · z to cancel"` stay on one
    /// line when alone; longer compound messages (or any message with 3+
    /// clauses, such as move + sender decision + undo) split cleanly at a
    /// `" · "` boundary so the bar never cramps them onto one clipped line.
    static let splitThreshold = 45

    /// Splits `text` into `(first, second)`:
    /// - When `text` has clauses separated by `" · "` and either exceeds
    ///   `threshold` characters or has 3+ clauses, breaks at the `" · "`
    ///   boundary that minimizes `max(line1.count, line2.count)` (ties break
    ///   earlier so the primary action stays on line 1 and the follow-up
    ///   clauses stay together on line 2). The `" · "` at the break is dropped
    ///   so line 2 starts cleanly with the next clause.
    /// - Otherwise returns `(text, nil)`; in two-line mode, SwiftUI still
    ///   allows natural wrapping up to 2 lines if the center zone is narrow.
    static func lines(_ text: String, threshold: Int = splitThreshold) -> (first: String, second: String?) {
        let sep = " · "
        let parts = text.components(separatedBy: sep)
        guard parts.count >= 2, text.count > threshold || parts.count >= 3 else {
            return (text, nil)
        }
        var bestSplit = 1
        var bestMax = Int.max
        for i in 1..<parts.count {
            let left = parts[0..<i].joined(separator: sep)
            let right = parts[i..<parts.count].joined(separator: sep)
            let longest = max(left.count, right.count)
            if longest < bestMax {
                bestMax = longest
                bestSplit = i
            }
        }
        let first = parts[0..<bestSplit].joined(separator: sep)
        let second = parts[bestSplit..<parts.count].joined(separator: sep)
        return (first, second)
    }

    /// Whether background sync/import progress should be shown in the top bar:
    /// an action feedback message (move, send, undo, error…) temporarily takes
    /// its place for readability, and sync progress returns as soon as the
    /// message clears.
    static func showsSync(syncLine: String?, message: String?) -> Bool {
        syncLine != nil && message == nil
    }

    /// How many lines the status area explicitly stacks (0, 1 or 2), used
    /// both for layout and for UI script assertions (`status_message_lines`).
    /// Note: pass `hasSecondary` excluding `syncLine` whenever `message != nil`,
    /// since an action message replaces sync progress rather than stacking with it.
    static func explicitLines(message: String?, hasSecondary: Bool, twoLines: Bool) -> Int {
        switch (message, hasSecondary) {
        case (nil, false): return 0
        case (nil, true): return 1
        case (let text?, false):
            guard twoLines else { return 1 }
            return lines(text).second != nil ? 2 : 1
        case (_?, true):
            return twoLines ? 2 : 1
        }
    }
}

/// Renders a `StatusMessage` on one line or split cleanly across two lines.
private struct StatusMessageView: View {
    let message: StatusMessage
    let twoLines: Bool
    let alignment: HorizontalAlignment
    let onOpenAccount: (String) -> Void

    private var textAlignment: TextAlignment {
        switch alignment {
        case .leading: .leading
        case .trailing: .trailing
        default: .center
        }
    }

    @ViewBuilder private var content: some View {
        if twoLines {
            let split = StatusMessageLayout.lines(message.text)
            if let second = split.second {
                VStack(alignment: alignment, spacing: 1) {
                    Text(split.first)
                        .lineLimit(1)
                        .truncationMode(message.truncation)
                    Text(second)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
                .foregroundStyle(message.color)
            } else {
                Text(split.first)
                    .foregroundStyle(message.color)
                    .lineLimit(2)
                    .multilineTextAlignment(textAlignment)
                    .truncationMode(message.truncation)
            }
        } else {
            Text(message.text)
                .foregroundStyle(message.color)
                .lineLimit(1)
                .truncationMode(message.truncation)
        }
    }

    var body: some View {
        if let key = message.alertAccountKey {
            // An account that cannot connect (a refused password, most
            // often): said here until it connects again, and a click opens
            // its settings (`docs/accounts.md`, "In the app").
            Button { onOpenAccount(key) } label: { content }
                .buttonStyle(.plain)
                .help(L("Open the settings of this account"))
                .uiTarget("status-account-alert")
        } else {
            content
        }
    }
}

/// Compact status bar (`ui.md`). Each element opens with one key and a
/// click: the account with `@`, the folder with `;`, the menus `v` `m` `s`,
/// and, at the right end, the list of keys with `?`.
struct StatusBarView: View {
    @Environment(AppModel.self) private var model
    /// SwiftUI note: the action that opens the `Settings` scene, as the app
    /// menu's "Settings…" does (macOS 14 and later).
    @Environment(\.openSettings) private var openSettings
    let controller: InterfaceController

    /// The Preferences, on the account `key`. UI script mode opens its own
    /// window, off screen (`UIScript.openPreferences`): its `Settings` scene
    /// is empty.
    private func openAccountSettings(_ key: String) {
        model.requestAccountSettings(key)
        if UIScript.isActive {
            UIScript.openPreferences()
        } else {
            openSettings()
        }
    }

    var body: some View {
        // regular: a macOS toolbar, whose buttons are the same blocks
        // (`window.bar_type = "toolbar"`, `ToolbarView`); geek and clean:
        // the status bar.
        Group {
            if Look.toolbar {
                ToolbarView(controller: controller, message: currentMessage, onOpenAccount: openAccountSettings)
            } else {
                statusBar
            }
        }
        // "Edit Themes…" of the picker `v` `t` opens the Preferences from
        // the controller, which has no `openSettings` of its own.
        .onAppear { [openSettings, model] in model.openSettingsAction = { openSettings() } }
    }

    var currentMessage: StatusMessage? {
        StatusMessage.current(model: model, controller: controller)
    }

    /// Background sync/import progress shown only while no primary feedback
    /// message is active (`StatusMessageLayout.showsSync`).
    private var visibleSyncLine: String? {
        StatusMessageLayout.showsSync(syncLine: model.syncLine, message: currentMessage?.text) ? model.syncLine : nil
    }

    /// Whether a visible secondary status (sync progress when no message is
    /// shown, marked count, or modified sort) is active.
    private var hasSecondaryStatus: Bool {
        visibleSyncLine != nil || !model.marked.isEmpty || model.sort == "modified"
    }

    /// Whether the list shows mail (a folder, or a tag, group or contact
    /// list), where the attributes and the menus of the mail apply.
    private var listsMail: Bool {
        controller.screen == .mail && (model.listFilter != nil || !model.listedFolderIds.isEmpty)
    }

    /// Whether the block `name` has something to show now: no account
    /// block with a single account, no attributes off a list of mail, no
    /// `m` and `s` in Quarantine (its targets are at the right end). On the
    /// Files screen too, `s` opens the Save menu (its files rows,
    /// `fichiers.md`, section 7): the block shows its icon there.
    private func draws(_ name: String) -> Bool {
        switch name {
        case "folder", "help": true
        case "account": listsMail && model.listFilter == nil && controller.hasSeveralAccounts
        case "attributes": listsMail || controller.screen == .files
        case "view", "ai": controller.screen == .mail || (controller.screen == .files && name == "view")
        case "move": controller.screen == .mail && controller.directTargets.isEmpty
        case "save": (controller.screen == .mail && controller.directTargets.isEmpty) || controller.screen == .files
        default: false
        }
    }

    /// The status bar, in the first of its three fits that holds in the
    /// width of the window (`BarFit`): whole, then with narrow gaps, then
    /// with the actions by their icon alone.
    ///
    /// Swift note: `ViewThatFits` measures each of its children at its
    /// ideal width (what it would take with no limit) and draws the first
    /// one that fits the width it is offered, or the last one when none
    /// does. Only the one drawn appears: the others are measured, never
    /// shown, so their `onAppear` never runs.
    private var statusBar: some View {
        ViewThatFits(in: .horizontal) {
            statusBar(.full)
            statusBar(.tight)
            statusBar(.icons)
        }
    }

    private func statusBar(_ fit: BarFit) -> some View {
        // The blocks in the order of the theme (`window.blocks`), the gaps
        // only between two blocks shown (`StatusLayout`).
        let items = StatusLayout.items(Look.theme.window.blocks, draws: draws)
        // Pills carry their own room: closer together (`window.block_style`).
        return HStack(spacing: Self.spacing) {
            ForEach(Array(items.enumerated()), id: \.offset) { _, item in
                statusItem(item, fit)
            }
        }
        // Which fit is drawn, for the UI scripts (`status_fit`).
        .onAppear { if UIScript.isActive { UIScript.statusFit = fit.rawValue } }
        .font(.interfaceBar(Look.pillBlocks ? 12 : 11))
        .padding(.horizontal, Look.pillBlocks ? barScaled(10) : 6)
        // The window's buttons over its left end (`window.title_bar =
        // "merged"`): room for them, and the height of a title bar, so
        // that they sit in its middle.
        .padding(.leading, model.titleBarMode == .merged ? Look.mergedButtonsWidth : 0)
        // Its height (`window.bar_height`: 20 pt in geek).
        .frame(height: model.titleBarMode == .merged ? Look.mergedBarHeight : Look.barHeight)
        // Its empty parts move the window, as a title bar does: the title
        // bar is hidden by default (`WindowChrome`).
        .background(ZStack { Palette.statusBar; WindowDragArea(onClick: controller.clickBarBackground) })
        // A line between the bar and the mails (`window.bar_line`).
        .overlay(alignment: .bottom) {
            if Look.barLine { Palette.separator.frame(height: 1) }
        }
    }

    /// The space between two elements of the bar.
    private static var spacing: CGFloat { Look.pillBlocks ? 2 : 10 }

    /// One element of the status bar, in the fit `fit` (`BarFit`).
    @ViewBuilder
    private func statusItem(_ item: String, _ fit: BarFit) -> some View {
        switch item {
        case StatusLayout.gap:
            // A wide gap between two groups: with the spacing of the bar on
            // each side, 28 points apart at a 12 pt text. Narrowed to the
            // spacing of the bar when the window is too narrow for it.
            Color.clear.frame(width: fit.wideGaps ? max(0, barScaled(28) - Self.spacing) : 0, height: 1)
        case StatusLayout.spring:
            // The chips of the screens, the room left, then what the app
            // says, on the right.
            screenChips
            // Empty: a click there reaches the drag area under the bar
            // (`clickBarBackground`). Its place, for the UI scripts.
            Spacer(minLength: 8).uiTarget("status-empty", barType: "status_bar")
            // A message never asks for room: it takes what the blocks
            // leave and is cut, rather than making the bar give up its
            // labels while it shows (`idealWidth: 0` is the width
            // `ViewThatFits` measures; drawn, it takes its own width).
            if Look.twoLineMessages {
                stackedRightStatus
                    .frame(idealWidth: 0, alignment: .trailing)
                quarantineTargets(fit)
            } else {
                if let msg = currentMessage {
                    StatusMessageView(message: msg, twoLines: false, alignment: .trailing, onOpenAccount: openAccountSettings)
                        .frame(idealWidth: 0, alignment: .trailing)
                }
                rightEnd(fit)
            }
        case "account":
            // The account ("all" for the unified view), with its icon and
            // the key that opens its picker; a click opens it too.
            StatusBlock(icon: "at", text: model.scopeName, key: controller.keyLabel(.pickerAccounts),
                        strong: true, active: controller.overlay == .picker(.accounts))
                .onTapGesture { controller.openPickerFromStatusBar(.accounts) }
                .uiTarget("status-account", barType: "status_bar")
                // Last: the HStack of the bar reads the priority of its
                // own children only, not of a view inside them.
                .modifier(BarPlace(fit: fit, place: true))
        case "folder":
            if listsMail, model.listFilter == nil {
                StatusBlock(icon: InterfaceController.Prefix.goto.icon, text: model.currentFolderName,
                            key: controller.menuKeyLabel(.goto), strong: true, active: controller.overlay == .menu(.goto),
                            textTarget: "bar-folder-text")
                    .menuAnchor(.goto, controller)
                    .onTapGesture { controller.openMenuFromStatusBar(.goto) }
                    .uiTarget("status-folder", barType: "status_bar")
                    .modifier(BarPlace(fit: fit, place: true))
            } else {
                // A tag, group or contact list ("tag: Clients"), or a screen.
                Text(controller.locationLabel)
                    .lineLimit(1)
                    .modifier(BarPlace(fit: fit, place: true))
            }
        case "attributes":
            // Attributes narrowing the list, also in a tag, group or
            // contact list ("unread mails of the group"): the magnifier
            // opens the selector (`F`); each active attribute is a chip,
            // removed by a click.
            StatusBlock(icon: "magnifyingglass", text: "", key: controller.keyLabel(.pickerAttributes), label: L("Filter"),
                        active: controller.overlay == .picker(.attributes), showsLabel: fit.labels)
                .fixedSize(horizontal: true, vertical: false)
                .onTapGesture { controller.openPickerFromStatusBar(.attributes) }
                .uiTarget("status-attributes", barType: "status_bar")
            ForEach(controller.screen == .files ? [] : model.attributes.chips) { chip in
                Text(chip.label + " ×")
                    .lineLimit(1)
                    .foregroundStyle(Palette.accentText)
                    .padding(.horizontal, barScaled(4))
                    .overlay(Rectangle().stroke(Palette.accent.opacity(0.5), lineWidth: 1))
                    .contentShape(Rectangle())
                    .onTapGesture { model.attributes.remove(chip.id) }
                    .uiTarget("chip-\(chip.id)")
                    .modifier(BarPlace(fit: fit, place: false))
            }
        case "view", "move", "save":
            // A menu of a prefix, an icon and the key; the menu drops down
            // from the block.
            let p = InterfaceController.Prefix(name: item)
            StatusBlock(icon: p.icon, text: "", key: controller.menuKeyLabel(p), label: p.title,
                        active: controller.overlay == .menu(p), showsLabel: fit.labels)
                .fixedSize(horizontal: true, vertical: false)
                .menuAnchor(p, controller)
                .onTapGesture { controller.openMenuFromStatusBar(p) }
                .uiTarget("status-\(p.uiID)", barType: "status_bar")
        case "ai":
            // The AI, with the actions on the current mail: its palette
            // works on the mail (or the reply) as `m` and `s` do.
            StatusBlock(icon: "sparkles", text: "",
                        key: controller.aiKeyLabel(composing: model.composer != nil), label: L("AI"),
                        active: controller.overlay == .picker(.ai), showsLabel: fit.labels)
                .fixedSize(horizontal: true, vertical: false)
                .onTapGesture { controller.openAIFromStatusBar() }
                .help(L("AI assistance"))
                .accessibilityLabel(L("AI assistance"))
                .uiTarget("status-ai", barType: "status_bar")
        case "help":
            // At the right end on every screen, a reminder that `?` exists,
            // for whoever has not learned it yet; a click opens it too.
            StatusBlock(icon: "questionmark.circle", text: "", key: controller.keyLabel(.helpShow),
                        active: controller.overlay == .help)
                .fixedSize(horizontal: true, vertical: false)
                .onTapGesture { controller.toggleHelpFromStatusBar() }
                .help(L("Keys"))
                .uiTarget("status-help", barType: "status_bar")
        default:
            EmptyView()
        }
    }

    /// The filters of the contacts and history screens, and the contacts
    /// filter being typed: before the room left, after the blocks.
    @ViewBuilder
    private var screenChips: some View {
        if let query = controller.contactsFilterChip {
            // The contacts filter, kept while browsing: a chip, removed by
            // a click (`ui.md`, "Écran contacts").
            Text("/" + query + " ×")
                .lineLimit(1)
                .truncationMode(.middle)
                .foregroundStyle(Palette.accentText)
                .padding(.horizontal, barScaled(4))
                .overlay(Rectangle().stroke(Palette.accent.opacity(0.5), lineWidth: 1))
                .contentShape(Rectangle())
                .onTapGesture { controller.clearContactsFilter() }
                .help(L("Contacts filtered on “%@”: click to show them all", query))
                .accessibilityLabel(L("Contacts filtered on “%@”: click to show them all", query))
                .uiTarget("chip-contacts")
        }
        if let who = controller.historySourceChip {
            // The History screen filtered on who did it: a chip, removed
            // by a click (`ui.md`, "Écran historique").
            Text(verbatim: who + " ×")
                .lineLimit(1)
                .foregroundStyle(Palette.accentText)
                .padding(.horizontal, barScaled(4))
                .overlay(Rectangle().stroke(Palette.accent.opacity(0.5), lineWidth: 1))
                .contentShape(Rectangle())
                .onTapGesture { controller.filterHistory(.everyone) }
                .help(L("History filtered on %@: click to show every action", who))
                .accessibilityLabel(L("History filtered on %@: click to show every action", who))
                .uiTarget("chip-history")
        }
        if case .contactFilter = controller.overlay {
            HStack(spacing: 0) {
                Text("/")
                CaretText(line: controller.contactsLine)
            }
            .foregroundStyle(Palette.accentText)
        }
        // The Files screen: its perimeter as pastilles, each removed by a
        // click (`fichiers.md`, section 2) — the folder, the tag, group or
        // contact listed, then the search and the attributes, then the
        // screen's own filters — and its `/` input line while it is open.
        if controller.screen == .files {
            ForEach(controller.filesChips) { chip in
                Text(chip.label + " ×")
                    .lineLimit(1)
                    .foregroundStyle(Palette.accentText)
                    .padding(.horizontal, barScaled(4))
                    .overlay(Rectangle().stroke(Palette.accent.opacity(0.5), lineWidth: 1))
                    .contentShape(Rectangle())
                    .onTapGesture { controller.removeFilesChip(chip.id) }
                    .help(L("Click to widen the list"))
                    .uiTarget("chip-files-\(chip.id)")
            }
            if case .filesFilter = controller.overlay {
                HStack(spacing: 0) {
                    Text("/")
                    CaretText(line: controller.filesLine)
                }
                .foregroundStyle(Palette.accentText)
                .uiTarget("files-filter-line")
            }
        }
    }

    /// Stacked status area for tall status bars (`clean`, `bar_height >= 36`):
    /// stacks a primary message above background sync / marked / sort when
    /// both are shown, or breaks a long message cleanly onto two lines.
    @ViewBuilder
    private var stackedRightStatus: some View {
        let msg = currentMessage
        if let msg, hasSecondaryStatus {
            VStack(alignment: .trailing, spacing: 1) {
                StatusMessageView(message: msg, twoLines: false, alignment: .trailing, onOpenAccount: openAccountSettings)
                secondaryStatusRow
            }
            .font(.interfaceBar(11))
        } else if let msg {
            StatusMessageView(message: msg, twoLines: true, alignment: .trailing, onOpenAccount: openAccountSettings)
                .font(.interfaceBar(11))
        } else if hasSecondaryStatus {
            secondaryStatusRow
        }
    }

    @ViewBuilder
    private var secondaryStatusRow: some View {
        HStack(spacing: barScaled(8)) {
            if let sync = visibleSyncLine {
                HStack(spacing: barScaled(4)) {
                    Image(systemName: "arrow.down.circle")
                        .accessibilityHidden(true)
                    Text(sync)
                }
                .foregroundStyle(Palette.muted)
                .lineLimit(1)
                .uiTarget("status-sync")
            }
            if !model.marked.isEmpty {
                Text(L("%lld marked", model.marked.count)).foregroundStyle(Palette.markedBar).lineLimit(1)
            }
            if model.sort == "modified" {
                Text(L("by modification")).foregroundStyle(Palette.muted).lineLimit(1)
            }
        }
    }

    /// The right end, after the message: the synchronization in progress (when
    /// no feedback message is shown), the marks, the sort, the move targets of
    /// Quarantine. They are not blocks: a theme cannot hide them (`themes.md`,
    /// section 6.1).
    @ViewBuilder
    private func rightEnd(_ fit: BarFit) -> some View {
        if let sync = visibleSyncLine {
            // The first synchronization of an account, never cut: the app
            // must not look frozen (`ui.md`, "Avancement").
            HStack(spacing: barScaled(4)) {
                Image(systemName: "arrow.down.circle")
                    .accessibilityHidden(true)
                Text(sync)
            }
            .foregroundStyle(Palette.muted)
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .uiTarget("status-sync")
        }
        if !model.marked.isEmpty {
            Text(L("%lld marked", model.marked.count)).foregroundStyle(Palette.markedBar)
        }
        if model.sort == "modified" { Text(L("by modification")).foregroundStyle(Palette.muted) }
        quarantineTargets(fit)
    }
}

/// How the status bar fits a window too narrow for all of it, from the
/// most complete to the most compact (`docs/themes.md`, "Narrow windows").
/// The bar is drawn in the first one that fits, so a wide window never
/// loses anything.
///
/// Before, every text of the bar could shrink, and SwiftUI's `HStack`
/// offers its flexible children equal shares of the room: in Quarantine,
/// whose move targets take half the bar, "Quarantine" was cut to "Qu…" in
/// a 1280 pt window that had room for it. Now a block keeps its width,
/// and the bar gives up, in this order, what says the least:
enum BarFit: String, CaseIterable {
    /// Every block whole, the groups set apart by wide gaps.
    case full
    /// The gaps between groups narrowed to the spacing of the bar.
    case tight
    /// Also the actions (filter, show, move, save, AI) by their icon
    /// alone, their name and key in the tooltip, as the buttons of the
    /// reader's title line. Only here may a text be cut: the chips and
    /// the move targets of Quarantine first, the account and the folder
    /// last of all, as they say where the list is.
    case icons

    var wideGaps: Bool { self == .full }
    /// Whether the actions show their name (when the theme gives them one,
    /// `window.block_labels`).
    var labels: Bool { self != .icons }
}

/// The width of a text of the status bar in a fit (`BarFit`): its own
/// width, never cut, while the bar fits; in the last fit, a text that may
/// be cut if nothing else is left, the place of the list (`place`: the
/// account, the folder) after the others.
private struct BarPlace: ViewModifier {
    let fit: BarFit
    let place: Bool

    func body(content: Content) -> some View {
        if fit == .icons {
            content.layoutPriority(place ? 1 : 0)
        } else {
            content.fixedSize(horizontal: true, vertical: false)
        }
    }
}

/// The order of the blocks of the status bar (`window.blocks`,
/// `themes.md`, section 6.1), as a pure function, tested alone.
enum StatusLayout {
    /// A wide gap between two groups of blocks.
    static let gap = "|"
    /// The room left: what follows goes to the right end, after the
    /// messages of the app.
    static let spring = "->"

    /// The elements to draw: the blocks of `blocks` that `draws` says have
    /// something to show, in that order; a gap only between two blocks
    /// drawn, never next to the spring; the spring once, at the end when
    /// the theme leaves it out (the messages of the app always show).
    static func items(_ blocks: [String], draws: (String) -> Bool) -> [String] {
        var out: [String] = []
        var pendingGap = false
        var hasSpring = false
        for b in blocks {
            switch b {
            case gap:
                pendingGap = true
            case spring:
                guard !hasSpring else { continue }
                hasSpring = true
                pendingGap = false
                out.append(b)
            default:
                guard draws(b) else { continue }
                if pendingGap, let last = out.last, last != spring { out.append(gap) }
                pendingGap = false
                out.append(b)
            }
        }
        if !hasSpring { out.append(spring) }
        return out
    }
}

extension StatusBarView {
    /// In Quarantine, the move targets with their key (`directTargets`),
    /// aligned at the right end of the bar, just before `?`: the move
    /// arrow once, then "Inbox i  Newsletter n …". On the right they stay
    /// in the same place whatever the account, the folder name and the
    /// chips on the left, so the eye finds them without searching. The
    /// messages (result of a move) come before them, on their left.
    /// Empty elsewhere.
    ///
    /// They keep their width while the bar fits (`BarFit`). In the last
    /// fit their names may be cut, before the folder's: a window too narrow
    /// for them kept no room at all for "Quarantine", and could not be made
    /// narrower than the targets.
    @ViewBuilder
    fileprivate func quarantineTargets(_ fit: BarFit) -> some View {
        let targets = controller.directTargets
        if !targets.isEmpty {
            HStack(spacing: barScaled(8)) {
                Image(systemName: InterfaceController.Prefix.move.icon)
                    .font(.system(size: barScaled(10), weight: .semibold))
                    .foregroundStyle(Palette.muted)
                    .accessibilityLabel(L("Move"))
                ForEach(targets, id: \.self) { role in
                    StatusBlock(icon: nil, text: model.folderNames.name(role),
                                key: KeyAction(rawValue: "move." + role).map(controller.keyLabel) ?? "")
                        .onTapGesture { controller.moveFromStatusBar(role) }
                        .uiTarget("status-target-\(role)")
                }
            }
            // A wide gap on each side: the targets are a group of their
            // own, apart from the messages and from `?`.
            .padding(.horizontal, barScaled(18))
            // Not squeezed while the bar fits: a long message on their
            // left is cut instead.
            .modifier(BarPlace(fit: fit, place: false))
        }
    }
}

/// How the toolbar of regular (`window.bar_type = "toolbar"`, `ToolbarView`)
/// adapts to a narrow window (`docs/themes.md`, "Narrow windows"): unlike the
/// status bar of the other themes, it never truncates a button's label to one
/// or two letters beside its icon — as soon as the full labels no longer fit,
/// every button collapses to its icon alone, with its name in the tooltip.
enum ToolbarFit: String, CaseIterable {
    /// Every button whole with its icon and label, never truncated.
    case full
    /// Every button as its icon alone, no text beside it.
    case icons

    /// Whether toolbar buttons draw their label beside their icon.
    var labels: Bool { self == .full }
}

/// How the blocks of a toolbar (`window.bar_type = "toolbar"`) are grouped
/// (`themes.md`, section 6.1), as a pure function, tested alone:
/// - `left`: navigation and view controls (`account`, `attributes`, `view`),
///   always aligned on the left right after the folder selector so they stay
///   at the same place whatever the screen or folder;
/// - `right`: actions on the current mail (`move`, `save`, `ai`; in
///   Quarantine, `move` and `save` are replaced by the target buttons);
/// - `help`: `?` at the far right end.
/// `"folder"` is always the title on the far left and is omitted here.
enum ToolbarLayout {
    static let leftBlocks: Set<String> = ["account", "attributes", "view"]

    struct Split: Equatable {
        let left: [String]
        let right: [String]
        let help: Bool
    }

    static func split(_ blocks: [String], draws: (String) -> Bool) -> Split {
        var left: [String] = []
        var right: [String] = []
        var help = false
        for b in blocks {
            guard b != "folder", b != StatusLayout.gap, b != StatusLayout.spring, draws(b) else { continue }
            if b == "help" {
                help = true
            } else if leftBlocks.contains(b) {
                left.append(b)
            } else {
                right.append(b)
            }
        }
        return Split(left: left, right: right, help: help)
    }

    /// SF Symbol for a Quarantine move target button in the Regular toolbar,
    /// shared with the folder column and list (`FolderIcon`).
    static func targetIcon(for role: String) -> String {
        FolderIcon.symbol(forRole: role)
    }

    /// All standard titles reachable from the `;` menu (workflow folders,
    /// virtual folders and screens), used to compute a constant horizontal
    /// width for the Regular toolbar's `;` title slot so Account, Filter and
    /// Show never shift when switching folder or screen.
    static func gotoTitles(names: FolderNames) -> [String] {
        let roles = ["inbox", "todo", "waiting", "archive", "newsletter",
                     "paperwork", "quarantine", "sent", "drafts",
                     "deleted", "junk", "banned"]
        return roles.map(names.name)
            + [names.name(of: .work), names.name(of: .allMail), names.name(of: .everything),
               L("Contacts"), L("Tags"), L("Groups"), L("Files"), L("History")]
    }

    /// Constant horizontal slot width reserved for the `;` menu button on the
    /// far left of the Regular toolbar: wide enough for the widest `;` menu
    /// title (plus chevron and button padding), clamped to `[minWidth, maxWidth]`.
    static func titleSlotWidth(titles: [String], measure: (String) -> CGFloat,
                               chromeWidth: CGFloat, minWidth: CGFloat, maxWidth: CGFloat) -> CGFloat {
        let widest = titles.map(measure).max() ?? 0
        return min(maxWidth, max(minWidth, ceil(widest + chromeWidth)))
    }
}

/// The command of the window in regular (`window.bar_type = "toolbar"`,
/// `themes.md`, section 6.1): a macOS toolbar.
///
/// Layout:
/// - Left: folder selector (or screen title), immediately followed by the
///   navigation controls (Account, Filter, Show) so they stay in the same
///   place across folders and screens, then any active filter chips;
/// - Center: flexible drag space and status messages / sync / marked count;
/// - Right: actions on the current mail (Move, Save, AI — or in Quarantine,
///   one button per move target followed by AI), and Help (`?`) at the end.
private struct ToolbarView: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController
    let message: StatusMessage?
    let onOpenAccount: (String) -> Void

    /// Background sync/import progress shown only when no action feedback
    /// message is taking its place (`StatusMessageLayout.showsSync`).
    private var visibleSyncLine: String? {
        StatusMessageLayout.showsSync(syncLine: model.syncLine, message: message?.text) ? model.syncLine : nil
    }

    private var hasSecondaryStatus: Bool {
        visibleSyncLine != nil || !model.marked.isEmpty || model.sort == "modified"
    }

    /// Drawn in the first fit that holds in the window's width (`ToolbarFit`):
    /// either every button with its full label, or every button as its icon
    /// alone (never partial truncated text beside an icon).
    var body: some View {
        ViewThatFits(in: .horizontal) {
            toolbar(.full)
            toolbar(.icons)
        }
    }

    /// Constant width reserved for the `;` menu button on the far left so
    /// Account, Filter and Show stay at the exact same horizontal position
    /// whatever folder or screen is selected.
    private var titleSlotWidth: CGFloat {
        let font = Fonts.interface(barScaled(15), weight: .bold)
        let titles = ToolbarLayout.gotoTitles(names: model.folderNames)
        return ToolbarLayout.titleSlotWidth(
            titles: titles,
            measure: { ($0 as NSString).size(withAttributes: [.font: font]).width },
            chromeWidth: barScaled(26) + 4,
            minWidth: barScaled(90),
            maxWidth: barScaled(190)
        )
    }

    private func toolbar(_ fit: ToolbarFit) -> some View {
        let listsMail = controller.screen == .mail && (model.listFilter != nil || !model.listedFolderIds.isEmpty)
        let layout = ToolbarLayout.split(Look.theme.window.blocks) { draws($0, listsMail) }
        let targets = controller.directTargets
        return HStack(spacing: 8) {
            folderTitle(listsMail: listsMail)
                .frame(width: titleSlotWidth, alignment: .leading)
                .padding(.trailing, barScaled(4))
                // Last: the HStack reads the priority of its direct children
                // only, so the title slot keeps its fixed width over the
                // center message and chips even in a narrow window.
                .layoutPriority(1)
            // Navigation controls aligned to the left, right after the folder
            // selector, so they stay at the same place whatever the screen.
            ForEach(layout.left, id: \.self) { item in
                button(item, fit: fit)
            }
            // Active filter chips on the mail list (Files shows its own
            // filters in its title line): placed after Show so adding or
            // removing a chip never shifts Account, Filter or Show.
            if controller.screen != .files {
                ForEach(model.attributes.chips) { chip in
                    ToolbarChip(id: chip.id, label: chip.label + " ×") {
                        model.attributes.remove(chip.id)
                    }
                    .modifier(ToolbarFlexibleFit(fit: fit, priority: 0))
                    .uiTarget("chip-\(chip.id)")
                }
            }
            // Center zone: empty drag area + status messages / sync / marked.
            // `idealWidth: 8` ensures `ViewThatFits` never drops button labels
            // because of a long flash message or background sync progress, and
            // stacking two lines leaves far more horizontal room for buttons.
            if message == nil && !hasSecondaryStatus {
                Spacer(minLength: 8).uiTarget("status-empty", barType: "toolbar")
            } else {
                ZStack {
                    Color.clear
                        .frame(minWidth: 8, idealWidth: 8, maxWidth: .infinity, maxHeight: .infinity)
                        .uiTarget("status-empty", barType: "toolbar")
                    centerStatus
                        .padding(.horizontal, 4)
                }
                .frame(minWidth: 8, idealWidth: 8, maxWidth: .infinity)
            }
            // Right action group: in Quarantine, move targets replace Move and
            // Save, followed by AI; elsewhere, Move, Save and AI.
            if !targets.isEmpty {
                ForEach(targets, id: \.self) { role in
                    quarantineTargetButton(role, fit: fit)
                }
            }
            ForEach(layout.right, id: \.self) { item in
                button(item, fit: fit)
            }
            if layout.help {
                button("help", fit: fit)
            }
        }
        // Which fit is drawn, for the UI scripts (`status_fit`).
        .onAppear { if UIScript.isActive { UIScript.statusFit = fit.rawValue } }
        .font(.interfaceBar(12))
        .padding(.horizontal, 12)
        .padding(.leading, model.titleBarMode == .merged ? Look.mergedButtonsWidth : 0)
        .frame(height: Look.mergedBarHeight)
        // Its empty parts move the window, as a title bar does.
        .background(ZStack { Palette.statusBar; WindowDragArea(onClick: controller.clickBarBackground) })
        .overlay(alignment: .bottom) { Palette.separator.frame(height: 1) }
    }

    /// `;` menu selector on the far left: always clickable with a downward
    /// chevron, hover highlight and active tint — both for mail folders and
    /// for non-folder panels (Contacts, Tags, Groups, Files, History, or a
    /// filtered tag/group/contact list).
    private func folderTitle(listsMail: Bool) -> some View {
        let title = (listsMail && model.listFilter == nil) ? model.currentFolderName : controller.locationLabel
        return ToolbarFolderButton(
            title: title,
            active: controller.overlay == .menu(.goto),
            action: { controller.openMenuFromStatusBar(.goto) }
        )
        .menuAnchor(.goto, controller, barType: "toolbar")
        .uiTarget("status-folder", barType: "toolbar")
    }

    /// Messages, synchronization progress, marked count and modified sort in
    /// the center zone: stacks on two lines when both a message and a secondary
    /// status (such as background import) are active, or when a single message
    /// is long (`StatusMessageLayout`), maximizing readability and button room.
    @ViewBuilder
    private var centerStatus: some View {
        let twoLines = Look.twoLineMessages
        if let message, hasSecondaryStatus, twoLines {
            VStack(alignment: .center, spacing: 1) {
                StatusMessageView(message: message, twoLines: false, alignment: .center, onOpenAccount: onOpenAccount)
                secondaryStatusLine
            }
            .font(.interfaceBar(11))
        } else if let message {
            StatusMessageView(message: message, twoLines: twoLines, alignment: .center, onOpenAccount: onOpenAccount)
                .font(.interfaceBar(11))
        } else if hasSecondaryStatus {
            secondaryStatusLine
                .font(.interfaceBar(11))
        }
    }

    @ViewBuilder
    private var secondaryStatusLine: some View {
        HStack(spacing: barScaled(8)) {
            if let sync = visibleSyncLine {
                HStack(spacing: barScaled(4)) {
                    Image(systemName: "arrow.down.circle")
                        .accessibilityHidden(true)
                    Text(sync)
                }
                .foregroundStyle(Palette.muted)
                .lineLimit(1)
                .uiTarget("status-sync", barType: "toolbar")
            }
            if !model.marked.isEmpty {
                Text(L("%lld marked", model.marked.count))
                    .foregroundStyle(Palette.markedBar)
                    .lineLimit(1)
            }
            if model.sort == "modified" {
                Text(L("by modification"))
                    .foregroundStyle(Palette.muted)
                    .lineLimit(1)
            }
        }
    }
}

/// Width policy for flexible items in `ToolbarView` (the folder title and
/// active filter chips): full width while `ToolbarFit.full` is measured;
/// allowed to shrink only in `ToolbarFit.icons` (folder title last, via
/// `priority: 1`). Buttons themselves always keep `.fixedSize` so their
/// labels are never truncated to one or two letters.
private struct ToolbarFlexibleFit: ViewModifier {
    let fit: ToolbarFit
    let priority: Double

    func body(content: Content) -> some View {
        if fit == .icons {
            content.layoutPriority(priority)
        } else {
            content.fixedSize(horizontal: true, vertical: false)
        }
    }
}

/// A button of the toolbar: a real button (keyboard focus, accessibility,
/// hover and active highlight, and a click AppKit delivers like any other).
extension ToolbarView {
    /// Whether the block `name` has something to show now (as in the
    /// status bar, `StatusBarView.draws`).
    func draws(_ name: String, _ listsMail: Bool) -> Bool {
        switch name {
        case "help": true
        case "account": listsMail && model.listFilter == nil && controller.hasSeveralAccounts
        // On the Files screen too, as in the status bar: its Filter, its
        // Display menu (the sort by column, `fichiers.md`, section 5) and
        // its Save menu (the selected files, or as a zip, section 7).
        case "attributes": listsMail || controller.screen == .files
        case "view": controller.screen == .mail || controller.screen == .files
        case "ai": controller.screen == .mail
        case "move": controller.screen == .mail && controller.directTargets.isEmpty
        case "save": (controller.screen == .mail && controller.directTargets.isEmpty) || controller.screen == .files
        default: false
        }
    }

    /// One Quarantine move target button in the Regular toolbar: SF Symbol +
    /// folder name in `.full`, icon alone with tooltip in `.icons`.
    private func quarantineTargetButton(_ role: String, fit: ToolbarFit) -> some View {
        let name = model.folderNames.name(role)
        let key = KeyAction(rawValue: "move." + role).map(controller.keyLabel) ?? ""
        return ToolbarItem(id: "target-\(role)", active: false, action: { controller.moveFromStatusBar(role) }) {
            StatusBlock(icon: ToolbarLayout.targetIcon(for: role), text: "", key: key, label: name, showsLabel: fit.labels)
        }
        .fixedSize(horizontal: true, vertical: false)
        .uiTarget("status-target-\(role)", barType: "toolbar")
    }

    /// One toolbar button, with full label in `.full` and icon alone in `.icons`.
    @ViewBuilder
    func button(_ item: String, fit: ToolbarFit) -> some View {
        switch item {
        case "account":
            ToolbarItem(id: "account", active: controller.overlay == .picker(.accounts),
                        action: { controller.openPickerFromStatusBar(.accounts) }) {
                if fit.labels {
                    StatusBlock(icon: "at", text: model.scopeName, key: controller.keyLabel(.pickerAccounts))
                } else {
                    StatusBlock(icon: "at", text: "", key: controller.keyLabel(.pickerAccounts),
                                label: model.scopeName, showsLabel: false)
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .uiTarget("status-account", barType: "toolbar")
        case "attributes":
            ToolbarItem(id: "attributes", active: controller.overlay == .picker(.attributes),
                        action: { controller.openPickerFromStatusBar(.attributes) }) {
                StatusBlock(icon: "line.3.horizontal.decrease", text: "", key: controller.keyLabel(.pickerAttributes),
                            label: L("Filter"), showsLabel: fit.labels)
            }
            .fixedSize(horizontal: true, vertical: false)
            .uiTarget("status-attributes", barType: "toolbar")
        case "view", "move", "save":
            let p = InterfaceController.Prefix(name: item)
            ToolbarItem(id: p.uiID, active: controller.overlay == .menu(p),
                        action: { controller.openMenuFromStatusBar(p) }) {
                StatusBlock(icon: p.icon, text: "", key: controller.menuKeyLabel(p), label: p.title,
                            showsLabel: fit.labels)
            }
            .fixedSize(horizontal: true, vertical: false)
            .menuAnchor(p, controller, barType: "toolbar")
            .uiTarget("status-\(p.uiID)", barType: "toolbar")
        case "ai":
            ToolbarItem(id: "ai", active: controller.overlay == .picker(.ai),
                        action: { controller.openAIFromStatusBar() }) {
                StatusBlock(icon: "sparkles", text: "", key: controller.aiKeyLabel(composing: model.composer != nil),
                            label: L("AI"), showsLabel: fit.labels)
            }
            .fixedSize(horizontal: true, vertical: false)
            .help(L("AI assistance"))
            .uiTarget("status-ai", barType: "toolbar")
        case "help":
            ToolbarItem(id: "help", active: controller.overlay == .help,
                        action: { controller.toggleHelpFromStatusBar() }) {
                StatusBlock(icon: "questionmark.circle", text: "", key: controller.keyLabel(.helpShow))
            }
            .fixedSize(horizontal: true, vertical: false)
            .help(L("Keys"))
            .uiTarget("status-help", barType: "toolbar")
        default:
            EmptyView()
        }
    }
}

/// A capsule toolbar button with hover and active visual feedback (Regular
/// theme only).
private struct ToolbarItem<Label: View>: View {
    let id: String
    var active = false
    let action: () -> Void
    @ViewBuilder let label: () -> Label

    /// Swift note: `@State` stores per-view hover state so hovering highlights
    /// only this button without rebuilding the rest of the toolbar.
    @State private var hovered = false

    var body: some View {
        Button(action: action, label: label)
            .buttonStyle(.plain)
            .toolbarCapsule(hovered: hovered, active: active)
            .onHover { inside in
                hovered = inside
                if UIScript.isActive {
                    if inside { UIScript.hoveredToolbar = id }
                    else if UIScript.hoveredToolbar == id { UIScript.hoveredToolbar = "" }
                }
            }
    }
}

/// The folder title button on the left of the Regular toolbar: shows a subtle
/// rounded highlight on hover and an accent tint while the folder menu (`;`)
/// is open.
private struct ToolbarFolderButton: View {
    let title: String
    let active: Bool
    let action: () -> Void

    @State private var hovered = false

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: 6, style: .continuous)
        Button(action: action) {
            HStack(spacing: 4) {
                Text(title)
                    .font(.interfaceBar(15, weight: .bold))
                    .lineLimit(1)
                    .uiTarget("bar-folder-text", barType: "toolbar")
                Image(systemName: "chevron.down")
                    .font(.system(size: barScaled(8), weight: .semibold))
                    .foregroundStyle(Palette.muted)
            }
            .padding(.horizontal, barScaled(6))
            .padding(.vertical, barScaled(4))
            .background(
                shape.fill(active ? Palette.accent.opacity(0.16)
                           : (hovered ? Palette.text.opacity(0.08) : Color.clear))
            )
            .overlay(
                shape.stroke(active ? Palette.accent.opacity(0.45) : Color.clear, lineWidth: 1)
            )
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .onHover { inside in
            hovered = inside
            if UIScript.isActive {
                if inside { UIScript.hoveredToolbar = "folder" }
                else if UIScript.hoveredToolbar == "folder" { UIScript.hoveredToolbar = "" }
            }
        }
    }
}

/// An active filter chip in the Regular toolbar, with capsule hover feedback.
private struct ToolbarChip: View {
    let id: String
    let label: String
    let action: () -> Void

    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            Text(label)
                .lineLimit(1)
                .foregroundStyle(Palette.accentText)
        }
        .buttonStyle(.plain)
        .toolbarCapsule(hovered: hovered, active: false)
        .onHover { inside in
            hovered = inside
            if UIScript.isActive {
                let tag = "chip-\(id)"
                if inside { UIScript.hoveredToolbar = tag }
                else if UIScript.hoveredToolbar == tag { UIScript.hoveredToolbar = "" }
            }
        }
    }
}

extension View {
    /// A button of the toolbar: a capsule around its icon and its name, with
    /// hover and active highlight so clickable buttons clearly react to the
    /// pointer in both light and dark appearances.
    @MainActor
    fileprivate func toolbarCapsule(hovered: Bool = false, active: Bool = false) -> some View {
        padding(.horizontal, barScaled(9))
            .frame(height: barScaled(24))
            .background(
                ZStack {
                    Capsule().fill(active ? Palette.accent.opacity(0.16) : Palette.popup)
                    if hovered && !active {
                        Capsule().fill(Palette.text.opacity(0.08))
                    }
                }
            )
            .overlay(
                Capsule().stroke(
                    active ? Palette.accent.opacity(0.5)
                    : (hovered ? Palette.text.opacity(0.25) : Palette.separator),
                    lineWidth: 1
                )
            )
            .contentShape(Capsule())
    }
}

/// One element of the status bar: an SF Symbol, a name, and a reminder of
/// the key that opens it (`ui.md`, status bar).
extension View {
    /// Records the left edge of a status bar block, where the menu of
    /// `prefix` drops down from.
    ///
    /// `barType`: the command of the window the block belongs to (the status
    /// bar or the toolbar): a block of the other one, still laid out while
    /// the window is rebuilt in a new theme, does not move the menu.
    ///
    /// The theme the block was drawn in is kept too (`ThemeStore.revision`):
    /// when the theme changes, the blocks of the previous one, clean's for
    /// geek's, still report a place as they go away, often 0, which sent the
    /// menu to the left edge of the window.
    @MainActor
    fileprivate func menuAnchor(_ prefix: InterfaceController.Prefix, _ controller: InterfaceController,
                                barType: String = "status_bar") -> some View {
        let revision = ThemeStore.shared.revision
        return background(GeometryReader { geo in
            Color.clear
                .onAppear { place(prefix, controller, barType, revision, geo.frame(in: .global)) }
                .onChange(of: geo.frame(in: .global)) { _, f in place(prefix, controller, barType, revision, f) }
        })
    }

    @MainActor
    private func place(_ prefix: InterfaceController.Prefix, _ controller: InterfaceController, _ barType: String,
                       _ revision: Int, _ frame: CGRect) {
        guard ThemeStore.shared.current.window.barType == barType, revision == ThemeStore.shared.revision,
              frame.width > 0 else { return }
        controller.menuBlockX[prefix] = frame.minX
    }
}

extension EnvironmentValues {
    /// Whether the blocks of the bar remind their key
    /// (`InterfaceController.keyHints`): given once by the window rather
    /// than to each of the many `StatusBlock`s of the status bar and the
    /// toolbar.
    ///
    /// Swift note: `@Entry` declares a value of the SwiftUI environment and
    /// its default; a view reads it with `@Environment(\.keyHints)`, and
    /// `.environment(\.keyHints, …)` sets it for every view below.
    @Entry var keyHints = false
}

private struct StatusBlock: View {
    @Environment(\.keyHints) private var keyHints
    /// `nil`: no icon (a move target of Quarantine, after the group's arrow).
    let icon: String?
    let text: String
    let key: String
    /// The name of a block of action, said beside its icon when the theme
    /// asks for it (`window.block_labels`).
    var label: String? = nil
    /// Where the list is (the account, the folder): in bold in a theme of
    /// pills (`window.block_style`), the actions in grey.
    var strong = false
    /// Its menu or picker is open: highlighted in a theme of pills.
    var active = false
    /// Whether `label` is drawn: false when the window is too narrow for
    /// it (`BarFit.icons`).
    var showsLabel = true
    /// The UI script target of `text` alone, to tell whether it is cut
    /// (`status_folder_whole`).
    var textTarget: String? = nil

    /// The name the block would draw, when it draws none: its tooltip
    /// then says it, with the key (the reminder of the key is not drawn
    /// in every theme, `window.key_hints`, nor once the user hid it).
    private var hiddenLabel: String? {
        guard text.isEmpty, let label, !(Look.blockLabels && showsLabel) else { return nil }
        return key.isEmpty ? label : L("%@ (%@)", label, key)
    }

    var body: some View {
        let pill = Look.pillBlocks && !Look.toolbar
        HStack(spacing: barScaled(pill ? 5 : 4)) {
            if let icon {
                Image(systemName: icon)
                    .font(.system(size: barScaled(pill ? 11 : 10), weight: pill ? .medium : .semibold))
                    .foregroundStyle(pill && strong ? Palette.text : Palette.muted)
            }
            if !text.isEmpty {
                Text(text).lineLimit(1)
                    .fontWeight(pill && strong ? .semibold : nil)
                    .foregroundStyle(pill && !strong ? Palette.muted : Palette.text)
                    .modifier(OptionalTarget(id: textTarget))
            }
            if text.isEmpty, Look.blockLabels, showsLabel, let label {
                Text(label).lineLimit(1).foregroundStyle(pill ? (active ? Palette.text : Palette.muted) : Palette.text)
            }
            // The reminder of the key, unless the theme leaves it out
            // (`window.key_hints`) or the user hid it (`v` `?`): the key
            // works either way.
            if keyHints {
                Text(key)
                    .font(.interfaceBar(9))
                    .foregroundStyle(Palette.muted)
                    .padding(.horizontal, barScaled(3))
                    // Square corners: the geek theme has no rounded shapes (`ui.md`).
                    .overlay(Rectangle().stroke(Palette.separator, lineWidth: 1))
            }
        }
        // A pill (clean): room around the block, highlighted while its
        // menu is open, as a tab of a web page.
        .padding(.horizontal, pill ? barScaled(9) : 0)
        .padding(.vertical, pill ? barScaled(4) : 0)
        .background(Capsule().fill(pill && active ? Palette.cursor : Color.clear))
        .contentShape(Rectangle())
        .modifier(OptionalHelp(text: hiddenLabel))
        .modifier(OptionalAccessibilityLabel(text: text.isEmpty && !showsLabel ? label : nil))
    }
}

/// A tooltip, or none.
private struct OptionalHelp: ViewModifier {
    let text: String?
    func body(content: Content) -> some View {
        if let text { content.help(text) } else { content }
    }
}

/// An accessibility label for an icon-only block when its text label is hidden.
private struct OptionalAccessibilityLabel: ViewModifier {
    let text: String?
    func body(content: Content) -> some View {
        if let text { content.accessibilityLabel(text) } else { content }
    }
}

/// A UI script target, or none (`uiTarget`).
private struct OptionalTarget: ViewModifier {
    let id: String?
    func body(content: Content) -> some View {
        if let id { content.uiTarget(id, barType: "status_bar") } else { content }
    }
}

// MARK: - Columns

/// How the width of the mail window is shared between the folder column
/// (in three columns), the mail list and the reading pane (`ui.md`, `v1`
/// `v2` `v3`): pure functions, tested on their own (`ListLayoutTests`).
///
/// The folder column is stored in points rather than as a window fraction:
/// widening the window on a large display should give the extra room to
/// the mail list and the reader, not stretch the sidebar. On display it is
/// clamped so that a narrower window always keeps room for the list and
/// the reader, without losing the wider width remembered for larger windows.
enum MailSplit {
    /// Where the folder column width is remembered (`AppDefaults.store`),
    /// next to `geek.listFraction`.
    static let folderWidthKey = "geek.folderWidth"
    /// Default width of the folder column in points, and the width `v` `r`
    /// (`view.reset_columns_width`) puts back in three columns.
    static let defaultFolderWidth: CGFloat = 190
    /// Narrowest folder column: keeps the key, the start of the folder name
    /// and the unread badge legible without colliding.
    static let folderMinimum: CGFloat = 120
    /// Widest folder column: room for long folder or group names even at
    /// large text sizes, without letting the sidebar take over a wide window.
    static let folderMaximum: CGFloat = 450
    /// Narrowest mail list beside the reader.
    static let listMinimum: CGFloat = 220
    /// Narrowest reading pane beside the mail list.
    static let readerMinimum: CGFloat = 260
    /// Width of each 1-point column separator (`Look.separator`).
    static let separatorWidth: CGFloat = 1

    /// Maximum width the folder column can take in a window `total` points
    /// wide while leaving the list and the reader their minimums (plus the
    /// two separators). Never smaller than `folderMinimum` so the range
    /// stays valid even in a very narrow window.
    static func maxFolderWidth(total: CGFloat) -> CGFloat {
        let room = total - listMinimum - readerMinimum - 2 * separatorWidth
        return max(folderMinimum, min(folderMaximum, room))
    }

    /// Displayed width of the folder column in a window `total` points wide.
    static func folderWidth(total: CGFloat, stored: CGFloat) -> CGFloat {
        let upper = maxFolderWidth(total: total)
        return max(folderMinimum, min(upper, stored))
    }

    /// Width stored when the user drags the folder separator to `x` (from
    /// the left edge of the columns): the width it would draw, so a drag
    /// past a limit stores the limit, not a value that would jump when the
    /// window gets wider (same rule as `FilesSplit.fraction(dragTo:total:)`).
    static func draggedFolderWidth(to x: CGFloat, total: CGFloat) -> CGFloat {
        guard total > 0 else { return defaultFolderWidth }
        return folderWidth(total: total, stored: x)
    }

    /// Width of the mail list in `rest` points (the window minus the folder
    /// column when shown).
    static func listWidth(columns: Int, rest: CGFloat, fraction: Double) -> CGFloat {
        guard columns > 1 else { return rest }
        return max(listMinimum, min(rest - readerMinimum, rest * CGFloat(fraction)))
    }

    /// List fraction stored when the user drags the separator between the
    /// mail list and the reader to `x` (from the left edge of the columns).
    static func draggedListFraction(to x: CGFloat, folderWidth: CGFloat, rest: CGFloat) -> Double {
        Double(max(0.15, min(0.7, (x - folderWidth) / max(rest, 1))))
    }
}

/// A 1-point column separator with a wider invisible hit zone, resize
/// cursor on hover, and drag gesture in the named coordinate space of its
/// parent columns (`MailColumns`).
///
/// Swift note: tracking `hovering` in `@State` and popping the cursor in
/// `.onDisappear` keeps `NSCursor.push` / `pop` balanced even when the
/// separator vanishes mid-hover (for example switching from three columns
/// to two with `v` `2`).
private struct SplitDivider: View {
    let target: String
    let space: String
    let onDrag: (CGFloat) -> Void
    @State private var hovering = false

    var body: some View {
        Look.separator.frame(width: MailSplit.separatorWidth)
            // A wider invisible zone makes the 1-point line easy to grab;
            // `zIndex(1)` keeps both halves of the 7-point handle above the
            // adjacent columns so the next column does not cover the right half.
            .overlay(
                Color.clear.frame(width: 7).contentShape(Rectangle())
                    .onHover { inside in
                        guard inside != hovering else { return }
                        hovering = inside
                        if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                    }
                    .uiTarget(target)
            )
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .named(space)).onChanged { g in
                onDrag(g.location.x)
            })
            .onDisappear {
                if hovering {
                    hovering = false
                    NSCursor.pop()
                }
            }
            .zIndex(1)
    }
}

/// 1, 2 or 3 columns (`ui.md`, `v1` `v2` `v3`), separated by 1-pixel lines;
/// both the folder separator (3 columns) and the list separator can be dragged.
private struct MailColumns: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        GeometryReader { geo in
            let folderWidth: CGFloat = controller.columns == 3
                ? MailSplit.folderWidth(total: geo.size.width, stored: controller.folderWidth) : 0
            let rest = geo.size.width - folderWidth
            let listWidth = MailSplit.listWidth(columns: controller.columns, rest: rest, fraction: controller.listFraction)
            HStack(spacing: 0) {
                if controller.columns == 1, controller.reading, model.selectedThreadId != nil || model.composer != nil {
                    // One column, Return pressed: the mail takes the whole
                    // window until Escape. j / k still move the cursor of
                    // the hidden list, so the next mail is one key away.
                    // When the list empties (last mail archived), the list
                    // comes back rather than an empty reader.
                    ReaderColumn(controller: controller)
                } else {
                    columns(total: geo.size.width, folderWidth: folderWidth, rest: rest, listWidth: listWidth)
                }
            }
        }
        .coordinateSpace(name: "columns")
    }

    /// The usual layout: folders (3 columns), list, and mail (2 or 3).
    @ViewBuilder
    private func columns(total: CGFloat, folderWidth: CGFloat, rest: CGFloat, listWidth: CGFloat) -> some View {
        if controller.columns == 3 {
            FolderColumn(controller: controller).frame(width: folderWidth).clipped()
            SplitDivider(target: "split-folders", space: "columns") { x in
                controller.folderWidth = MailSplit.draggedFolderWidth(to: x, total: total)
            }
        }
        ThreadColumn(controller: controller).frame(width: listWidth).clipped()
        if controller.columns > 1 {
            SplitDivider(target: "split-list", space: "columns") { x in
                controller.listFraction = MailSplit.draggedListFraction(to: x, folderWidth: folderWidth, rest: rest)
            }
            ReaderColumn(controller: controller)
        }
    }
}

/// Third column: the folders of the current view, under a single title:
/// "all" (the unified view) or the account's name (`ui.md`).
private struct FolderColumn: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(model.scopeName)
                    .lineLimit(1)
                    .foregroundStyle(Palette.muted)
                    .padding(.top, scaled(4)).padding(.bottom, scaled(2)).padding(.horizontal, Look.sidebarTextInset)
                    .contentShape(Rectangle())
                    .onTapGesture { controller.openPickerFromStatusBar(.accounts) }
                let folders = controller.scopeFolders
                ForEach(Array(folders.enumerated()), id: \.element.id) { i, f in
                    // The current folder on a fill of the accent (regular):
                    // its name, count and key take the text color of the
                    // selection, white, or they would be lost in the blue.
                    let onSelection = controller.isCurrent(f) && Look.strongSelection
                    let id = f.role.map { Role.name($0) } ?? f.virtual?.id ?? f.name
                    HStack(spacing: 6) {
                        // The key of the folder in the menu `;` (`goto.<role>`):
                        // first, or after the count when the theme puts the
                        // keys on the right (`layout.menu_keys`).
                        if !Look.menuKeysRight {
                            Text(controller.gotoKeyLabel(f))
                                .foregroundStyle(onSelection ? Palette.selectionText : Palette.muted)
                                .fixedSize()
                        }
                        if Look.folderIcons {
                            Image(systemName: FolderIcon.symbol(role: f.role, virtual: f.virtual))
                                .font(.system(size: scaled(12), weight: .medium))
                                .foregroundStyle(onSelection ? Palette.selectionText : (f.virtual != nil ? Palette.accentText : Palette.muted))
                                .frame(width: scaled(16), alignment: .center)
                                .accessibilityHidden(true)
                                .uiTarget("folder-icon-\(id)")
                            Text(f.name)
                                .foregroundStyle(onSelection ? Palette.selectionText : (f.virtual != nil ? Palette.accentText : Palette.text))
                                .lineLimit(1)
                                .uiTarget("folder-name-\(id)")
                        } else {
                            Group {
                                if f.virtual != nil {
                                    VirtualFolderLabel(name: f.name, color: onSelection ? Palette.selectionText : Palette.accentText)
                                } else {
                                    Text(f.name).foregroundStyle(onSelection ? Palette.selectionText : Palette.text)
                                }
                            }
                            .lineLimit(1)
                            .uiTarget("folder-name-\(id)")
                        }
                        Spacer(minLength: scaled(8))
                        if f.unread > 0 {
                            // As in the menu `;`: a pill beside a key on
                            // the right, a bare number when the key is first.
                            if KeyMenu.detailAsBadge(keysRight: Look.menuKeysRight, muted: false) {
                                UnreadBadge(count: "\(f.unread)", onAccent: onSelection)
                                    .fixedSize()
                                    .uiTarget("folder-badge-\(id)")
                            } else {
                                Text("\(f.unread)")
                                    .foregroundStyle(onSelection ? Palette.selectionText : Palette.unread)
                                    .fixedSize()
                            }
                        }
                        if Look.menuKeysRight {
                            Text(controller.gotoKeyLabel(f))
                                .foregroundStyle(onSelection ? Palette.selectionText.opacity(0.8) : Palette.muted)
                                .fixedSize()
                                .uiTarget("folder-key-\(id)")
                                // More room after a count, as in the menu `;`.
                                .padding(.leading, f.unread > 0 ? scaled(KeyMenu.keyGapAfterBadge) : 0)
                        }
                    }
                    // The text inside the highlight, away from its rounded
                    // edges (`Look.sidebarTextInset`).
                    .padding(.horizontal, Look.sidebarTextInset)
                    .frame(height: Look.rowHeight)
                    .rowFill(controller.isCurrent(f) ? Palette.cursor : nil)
                    // The whole row is clickable, not only its text.
                    .contentShape(Rectangle())
                    .onTapGesture { controller.open(f) }
                    // In English whatever `[folder_names]` says, so that a
                    // scenario does not depend on the names of a file; a
                    // virtual folder by its id (`folder-all_mail`), as a
                    // target of a scenario has no space.
                    .uiTarget("folder-\(id)")
                    // The same blocks as the ; menu.
                    .padding(.top, i > 0 && folders[i - 1].group != f.group ? scaled(10) : 0)
                }
                ColumnGroups(controller: controller)
            }
        }
        .scrollIndicators(Look.scrollIndicators)
        // Its own background (`colors.sidebar`): the background of the
        // window in geek.
        .background(Palette.sidebar)
        .uiTarget("folder-column")
    }
}

/// The contact groups, under the folders (`ui.md`, "Groupes dans la colonne
/// des dossiers"). A click on a group narrows the current list to the mails
/// of its members (the Group… attribute, chip in the status bar), a second
/// click removes it; ⌘-click excludes it. Several groups combine by "or".
/// With more groups than room, the most relevant ones are shown
/// (`GroupRanking`) and a last row "N more…" opens the Group… panel, which
/// lists them all. No groups: no block at all, not even its title.
private struct ColumnGroups: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        let (rows, hidden) = controller.columnGroups
        if !rows.isEmpty {
            Text(L("Groups"))
                .lineLimit(1)
                .foregroundStyle(Palette.muted)
                .padding(.top, scaled(14)).padding(.bottom, scaled(2)).padding(.horizontal, Look.sidebarTextInset)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
                .onTapGesture { controller.openGroupPanel() }
                .uiTarget("groups-title")
            ForEach(rows) { g in
                let choice = model.attributes.groupChoice(g.id)
                // Highlighted on a fill of the accent (regular): white.
                let on = controller.isHighlighted(g)
                HStack(spacing: 6) {
                    // Where a folder has its letter: "•" when the group
                    // filters the list, "−" when it is excluded, as in the
                    // Group… panel.
                    Text(choice == true ? "•" : choice == false ? "−" : "@")
                        .foregroundStyle(Look.ink(choice == nil ? Palette.muted : Palette.accentText, selected: on))
                    Text(g.name)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .foregroundStyle(Look.ink(choice == nil ? Palette.text : Palette.accentText, selected: on))
                        .strikethrough(choice == false)
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, Look.sidebarTextInset)
                .frame(height: Look.rowHeight)
                // The same grey row as the current folder above.
                .rowFill(controller.isHighlighted(g) ? Palette.cursor : nil)
                .contentShape(Rectangle())
                .onClick { controller.clickGroup(g, $0) }
                .uiTarget("group-\(g.name)")
                .accessibilityElement(children: .combine)
                .accessibilityLabel(choice == true ? L("group %@, filtering the list", g.name)
                                    : choice == false ? L("group %@, excluded from the list", g.name)
                                    : L("group %@", g.name))
                .accessibilityAddTraits(.isButton)
            }
            if hidden > 0 {
                Text(L("%lld more…", hidden))
                    .lineLimit(1)
                    .foregroundStyle(Palette.muted)
                    .padding(.horizontal, Look.sidebarTextInset)
                    .frame(maxWidth: .infinity, minHeight: scaled(20), alignment: .leading)
                    .contentShape(Rectangle())
                    .onTapGesture { controller.openGroupPanel() }
                    .uiTarget("groups-more")
            }
        }
    }
}

/// The mail list. (`/` used to show its own results view; it now filters
/// this same list, `ui.md`.)
private struct ThreadColumn: View {
    let controller: InterfaceController

    var body: some View {
        // Its own background (`colors.list`): the window's in geek.
        ThreadRows(controller: controller).background(Palette.list)
    }
}

private struct ThreadRows: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        let cursor = model.selectedThreadId
        let marked = model.marked
        // In "Everything", the folder of each row (nil elsewhere).
        let folderLabels = model.everythingFolderLabels
        // Read once per redraw, like the labels, not row by row.
        let showsKind = model.listShowsSenderKind
        let stacked = controller.listLayout == .stacked
        let rowHeight = ListLayout.rowHeight(controller.listLayout)
        let isUnified = model.isUnifiedList
        let accountColors = model.folderAccountColors
        let accountNames = model.folderAccountNames
        let colorMode = Look.accountColorMode
        let colorStyle = Look.accountColorStyle
        let showAccountName = Look.showAccountName && isUnified
        let folderIcons = Look.folderIcons
        // The column widths depend on the list width only, never on a row's
        // content: every row gets the same layout and the columns line up.
        GeometryReader { geo in
            let layout = RowLayout(width: geo.size.width)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        // Swift note: `enumerated()` pairs each thread with
                        // its place, for the alternate rows of a theme
                        // (`layout.zebra`); the id stays the thread's.
                        ForEach(Array(model.threads.enumerated()), id: \.element.id) { index, t in
                            // One line in columns, or three (`ListLayout`, `v` `l`).
                            let rowColor = AccountColorDisplay.resolvedColor(hex: accountColors[t.folderId], mode: colorMode, isUnified: isUnified)
                            let rowAccount = showAccountName ? accountNames[t.folderId] : nil
                            Group {
                                if stacked {
                                    StackedThreadRow(
                                        thread: t, cursor: t.id == cursor, marked: marked.contains(t.id), layout: layout,
                                        index: index,
                                        folder: folderLabels.map { $0[t.folderId] ?? .init(folder: "", account: nil) },
                                        showsKind: showsKind, suggestion: model.aiSuggestions[t.id], names: model.folderNames,
                                        accountName: rowAccount, accountColor: rowColor, accountColorStyle: colorStyle,
                                        folderIcons: folderIcons)
                                } else {
                                    ThreadRow(
                                        thread: t, cursor: t.id == cursor, marked: marked.contains(t.id), layout: layout, index: index,
                                        folder: folderLabels.map { $0[t.folderId] ?? .init(folder: "", account: nil) },
                                        showsKind: showsKind, suggestion: model.aiSuggestions[t.id], names: model.folderNames,
                                        accountName: rowAccount, accountColor: rowColor, accountColorStyle: colorStyle,
                                        folderIcons: folderIcons)
                                }
                            }
                                .contentShape(Rectangle())
                                // Click, ⌘-click, ⇧-click (`clickThread`).
                                .onClick { controller.clickThread(t.id, $0) }
                                .uiTarget("thread-\(t.id)")
                                .id(t.id)
                                .task { await model.loadMoreIfNeeded(after: t) }
                        }
                    }
                }
                .scrollIndicators(Look.scrollIndicators)
                // How many rows fit, for ctrl-d / ctrl-u (half a page). Read
                // again when the window or the text size changes.
                .onChange(of: geo.size.height, initial: true) { _, h in
                    controller.listVisibleRows = InterfaceController.visibleRows(height: h, rowHeight: rowHeight)
                }
                // Three lines per mail fit fewer rows (`v` `l`).
                .onChange(of: rowHeight) { _, r in
                    controller.listVisibleRows = InterfaceController.visibleRows(height: geo.size.height, rowHeight: r)
                }
                // For the UI scripts: whether the rows have room for the
                // account (`row_folder_with_account`).
                .onChange(of: geo.size.width, initial: true) { _, w in
                    if UIScript.isActive { UIScript.rowFolderWithAccount = RowLayout(width: w).showsAccount }
                }
                // Keep the cursor visible, without animation: `scrollTo`
                // with no anchor scrolls only as much as needed.
                .onChange(of: model.selectedThreadId) { _, id in
                    if let id { proxy.scrollTo(id) }
                }
                // After a rebuild (new text size, new layout), bring the
                // cursor back into view.
                .onAppear { if let id = model.selectedThreadId { proxy.scrollTo(id) } }
                .overlay {
                    if model.threads.isEmpty {
                        // During the launch, what is happening (the core
                        // starting, the list loading) rather than "No
                        // mail", which an empty list would otherwise say
                        // of a full mailbox. Then, while a first
                        // synchronization fills the folders, how far it is
                        // (`AppModel.emptyListText`).
                        if let starting = model.startupPhase.message {
                            Text(starting).foregroundStyle(Palette.muted)
                        } else if let waiting = model.emptyListText {
                            VStack(spacing: 6) {
                                HStack(spacing: 8) {
                                    ProgressView().controlSize(.small)
                                    Text(waiting.title)
                                }
                                if let detail = waiting.detail { Text(detail) }
                            }
                            .foregroundStyle(Palette.muted)
                            .multilineTextAlignment(.center)
                            .padding(24)
                        } else {
                            Text(L("No mail")).foregroundStyle(Palette.muted)
                        }
                    }
                }
            }
        }
    }
}

/// Fixed column widths of the list rows, computed from the list width.
///
/// In a font of fixed pitch (geek), in whole characters: every column of
/// every row lines up. In a proportional font (clean, regular), the date
/// and the count are measured on the texts they can hold, so that they are
/// as narrow as they can be without cutting one (`TextMeasure`,
/// `themes.md`, section 7).
@MainActor
struct RowLayout: Equatable {
    /// Font size of the rows, written for the default text size.
    static let fontSize: CGFloat = 12
    /// Width of "0": the unit of the gaps and of the columns counted in
    /// characters.
    let char: CGFloat
    /// Date: 8 characters ("14/09/21", "16 sept."), or, in a proportional
    /// font, the widest date the list can show.
    let date: CGFloat
    /// Sender: about a quarter of the list, between 8 and 24 characters.
    let sender: CGFloat
    /// Message count: 3 digits, right-aligned.
    let count: CGFloat
    /// The unread dot: one character, or the width of "●" in a
    /// proportional font, where it is wider than a digit.
    let dot: CGFloat

    /// Width of the list, to know what room the subject has.
    let width: CGFloat

    /// Account column in unified views outside Everything: 8 characters.
    var account: CGFloat { 8 * char }

    /// Folder column of "Everything": 10 characters, the longest folder
    /// names ("Newsletter", "Quarantine"); 18 with the account. Shrinks when
    /// `icons` replaces the folder name with its SF Symbol.
    func folder(withAccount: Bool, icons: Bool = false) -> CGFloat {
        if icons { return withAccount ? icon + char + account : icon }
        return (withAccount ? 18 : 10) * char
    }

    /// Paperclip and flag: one icon each, a character and a half.
    var icon: CGFloat { (char * 1.5).rounded(.up) }

    /// Room after the last column (the flag), in points: 6, plus the inset
    /// of the row's fill (`layout.row_inset`, `rowFill`), so that the flag
    /// of the selected row stays inside its rounded fill (8 pt in clean and
    /// regular, none in geek) instead of running over its right edge.
    static var trailingPadding: CGFloat { trailingPadding(Look.theme) }

    static func trailingPadding(_ theme: ThemeView) -> CGFloat {
        6 + scaled(CGFloat(theme.layout.rowInset))
    }

    /// Width left to the subject (and tags) in a row with a folder column
    /// of `folderWidth`: the list minus the fixed columns (mark bar, unread
    /// dot, date, sender, paperclip, folder, count, flag), the 8 gaps
    /// between the 9 columns and the trailing padding.
    func subjectWidth(folderWidth: CGFloat) -> CGFloat {
        width - 2 - dot - date - sender - icon - folderWidth - count - icon - 8 * char - Self.trailingPadding
    }

    /// The account fits after the folder ("Inbox · perso") only if the
    /// subject keeps 30 characters: in a narrow list the subject matters
    /// more, and the reader shows the account anyway.
    var showsAccount: Bool { subjectWidth(folderWidth: folder(withAccount: true)) >= 30 * char }

    /// The AI's suggested target is cut short ("→ Newsl…") when the subject
    /// would keep fewer than 40 characters beside its full name: in two
    /// columns, the subject says more than the target, which the status
    /// bar names in full.
    var narrowSuggestion: Bool { subjectWidth(folderWidth: 12 * char) < 40 * char }

    /// `scale`: the text size factor (`TextSize.scale`); `measure`: the
    /// font of the rows, by default the interface font of the theme.
    init(width: CGFloat, scale: CGFloat? = nil, measure: TextMeasure? = nil) {
        let m = measure ?? TextMeasure.interface(Self.fontSize * (scale ?? TextSize.shared.scale))
        self.width = width
        char = m.char
        if m.fixedPitch {
            date = 8 * char
        } else {
            date = RowLayout.dateWidth(m)
        }
        let chars = (width / char * 0.26).rounded(.down)
        sender = min(24, max(8, chars)) * char
        count = m.width("999")
        dot = m.fixedPitch ? char : m.width(RowLayout.unreadDot)
    }

    /// The mark of an unread conversation.
    static let unreadDot = "●"

    /// The widest date of the list (`Format.geekListDate`): a time today,
    /// a day and month this year, a short date before, on the sample dates
    /// that give the longest texts (`Format.samples`), in the app's locale.
    static func dateWidth(_ m: TextMeasure, dates f: Format.Dates = Format.dates) -> CGFloat {
        let samples = Format.samples(calendar: f.geekDayMonth.calendar, timeZone: f.geekDayMonth.timeZone)
        let texts = samples.flatMap { [f.geekTime.string(from: $0), f.geekDayMonth.string(from: $0), f.geekShort.string(from: $0)] }
        return texts.map { m.width($0) }.max() ?? 8 * m.char
    }
}

/// The sender column of a list row (`ui.md`, "Liste").
enum SenderColumn {
    /// The arrow shown before the correspondent when the user wrote the
    /// latest mail. A symbol, the same in every language.
    static let mark = "→"

    /// What the column says: "Alice", or "→ Alice" when the user spoke
    /// last.
    static func plain(_ thread: ThreadSummary) -> String {
        thread.lastIsMine ? "\(mark) \(thread.correspondentName)" : thread.correspondentName
    }

    /// The same, the arrow muted: it marks the row, the name is what one
    /// reads.
    ///
    /// Swift note: an `AttributedString` carries styles on ranges of its
    /// text; a `Text` built from it draws each range in its own style.
    static func text(_ thread: ThreadSummary) -> AttributedString {
        let name = AttributedString(thread.correspondentName)
        guard thread.lastIsMine else { return name }
        var arrow = AttributedString("\(mark) ")
        arrow.foregroundColor = Palette.muted
        return arrow + name
    }

    /// What VoiceOver reads: the name, then that the user wrote last, then
    /// (`showsKind`, in Quarantine) whether a person or a robot wrote.
    static func spoken(_ thread: ThreadSummary, showsKind: Bool = false) -> String {
        let name = thread.lastIsMine ? L("%@, you wrote last", thread.correspondentName) : thread.correspondentName
        guard showsKind else { return name }
        return switch thread.correspondentKind {
        case "person": L("%@, written by a person", name)
        case "robot": L("%@, written by a robot", name)
        default: name
        }
    }

    /// The SF Symbol drawn before the name in Quarantine (`ui.md`,
    /// "Quarantine"): a silhouette for a person, a gear for a robot.
    /// `nil` without a verdict (no readable sender, or the catch-up has not
    /// read the mail yet): the core's filter ranks such mails with the
    /// robots, but a gear would claim something nobody computed, so the
    /// place stays blank. Symbols, not words: the same in every language
    /// and one character and a half wide (SF Symbols has no robot).
    static func kindSymbol(_ thread: ThreadSummary) -> String? {
        switch thread.correspondentKind {
        case "person": "person.fill"
        case "robot": "gearshape.fill"
        default: nil
        }
    }
}

/// One list row: mark bar, unread dot, date, sender, paperclip, subject and
/// tags, (in "Everything") folder, count, flag. Every column but the
/// subject has a fixed width.
///
/// The paperclip says the conversation has attachments, without a number,
/// and sits before the subject: next to the message count at the end of
/// the row, "📎 3" would read as three attachments (`ui.md`, "Liste").
private struct ThreadRow: View {
    let thread: ThreadSummary
    let cursor: Bool
    let marked: Bool
    let layout: RowLayout
    /// Its place in the list, for the alternate rows (`layout.zebra`).
    var index = 0
    /// Folder of the row, shown in "Everything" only (`nil` elsewhere).
    var folder: AppModel.FolderLabel? = nil
    /// The icon person / robot before the name (Quarantine only,
    /// `AppModel.listShowsSenderKind`).
    var showsKind = false
    /// The target the AI suggests for the conversation (`a` `s`).
    var suggestion: AISuggestion? = nil
    /// The names of the folders, for the suggestion (`FolderNames`).
    var names: FolderNames = .english
    /// Account name shown on unified rows when `layout.show_account_name` is on.
    var accountName: String? = nil
    /// Resolved account color for this row when `layout.account_colors` applies.
    var accountColor: Color? = nil
    /// How `accountColor` is drawn (`bar`, `background`, `text`).
    var accountColorStyle: AccountColorStyle = .bar
    /// Replace the folder name in Everything with its SF Symbol icon.
    var folderIcons: Bool = false

    var body: some View {
        // The row under the cursor on a fill of the accent (regular): every
        // text and icon in the selection's text color (`Look.ink`).
        let on = cursor
        let rowTextColor = (accountColorStyle == .text ? accountColor : nil) ?? Palette.text
        HStack(spacing: layout.char) {
            HStack(spacing: marked && accountColorStyle == .bar && accountColor != nil ? 1 : 0) {
                (marked ? Palette.markedBar : Color.clear).frame(width: 2)
                if accountColorStyle == .bar, let accountColor {
                    RoundedRectangle(cornerRadius: Look.theme.layout.rowRadius > 0 ? 1.5 : 0, style: .continuous)
                        .fill(accountColor)
                        .frame(width: 3)
                        .padding(.vertical, scaled(2))
                }
            }
            Text(thread.unreadCount > 0 ? RowLayout.unreadDot : " ").foregroundStyle(Look.ink(Palette.unread, selected: on)).frame(width: layout.dot)
            Text(Format.geekListDate(thread.dateLastReceived)).foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                .frame(width: layout.date, alignment: .leading)
            // The person the conversation is with, not the user who
            // answered last; "→" says the user spoke last and the
            // conversation waits on them (`ui.md`, "Liste"). One `Text`,
            // so a long name is cut after the arrow, never the arrow.
            //
            // In Quarantine an icon comes first, inside the column: the
            // columns after it stay where they are, and the name gives up
            // the room. A row without verdict keeps the blank place, so
            // every name starts at the same x.
            HStack(spacing: layout.char / 2) {
                if showsKind {
                    Group {
                        if let symbol = SenderColumn.kindSymbol(thread) {
                            Image(systemName: symbol)
                                .font(.system(size: scaled(10), weight: .medium))
                                // The person in the accent colour: among
                                // the robots of Quarantine, the mail that
                                // most likely deserves the Inbox stands out.
                                .foregroundStyle(Look.ink(thread.correspondentKind == "person" ? Palette.accentText : Palette.muted, selected: on))
                        } else {
                            Color.clear
                        }
                    }
                    .frame(width: layout.icon)
                    // Read once, with the name (`spoken`), not as an image.
                    .accessibilityHidden(true)
                }
                Text(SenderColumn.text(thread))
                    .fontWeight(ListLayout.senderIsBold(.columns, unread: thread.unreadCount > 0) ? .bold : .regular)
                    .foregroundStyle(Look.ink(rowTextColor, selected: on))
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .frame(width: layout.sender, alignment: .leading)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(SenderColumn.spoken(thread, showsKind: showsKind))
            Group {
                if thread.hasAttachments {
                    Image(systemName: "paperclip")
                        .font(.system(size: scaled(11), weight: .medium))
                        .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                        .accessibilityLabel(L("with attachments"))
                } else {
                    Color.clear
                }
            }
            .frame(width: layout.icon)
            // The subject takes the remaining width; tags follow it and are
            // cut first.
            HStack(spacing: layout.char) {
                ThreadSubjectText(thread: thread, on: on, textColor: rowTextColor).layoutPriority(1)
                // The alias the latest mail used ("via billing", `ui.md`,
                // "Alias"), muted like the other details of the row: cut
                // with the tags, before the subject. The whole address in
                // its tooltip and for VoiceOver.
                if let alias = thread.alias {
                    Text(AliasLabel.list(alias))
                        .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                        .lineLimit(1)
                        .help(alias)
                        .accessibilityLabel(AliasLabel.full(alias))
                }
                ForEach(thread.tags, id: \.self) { Text("#\($0)").foregroundStyle(Look.ink(Palette.accentText, selected: on)) }
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // Muted, fixed width. The account follows only when the
            // subject keeps enough room (`RowLayout.showsAccount`) and
            // `layout.show_account_name` is on; the reader always shows it.
            if let folder {
                let withAccount = accountName != nil && layout.showsAccount
                if folderIcons {
                    HStack(spacing: layout.char) {
                        Image(systemName: FolderIcon.symbol(forRole: folder.role))
                            .font(.system(size: scaled(11), weight: .medium))
                            .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                            .frame(width: layout.icon)
                            .help(folder.folder)
                            .accessibilityLabel(folder.folder)
                        if withAccount, let accountName {
                            Text(accountName)
                                .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                .frame(width: layout.account, alignment: .leading)
                                .uiTarget("row-account-\(thread.id)")
                        }
                    }
                    .frame(width: layout.folder(withAccount: withAccount, icons: true), alignment: .leading)
                } else {
                    let label = withAccount ? (accountName.map { "\(folder.folder) · \($0)" } ?? folder.folder) : folder.folder
                    Text(label).foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                        .frame(width: layout.folder(withAccount: withAccount), alignment: .leading)
                }
            } else if let accountName, layout.showsAccount {
                Text(accountName)
                    .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                    .frame(width: layout.account, alignment: .leading)
                    .uiTarget("row-account-\(thread.id)")
            }
            // The AI's suggestion, before the count: the target's name in
            // the accent colour, after an arrow, as the move it proposes.
            if let s = suggestion {
                Text(AI.suggestionTag(names.name(s.target), narrow: layout.narrowSuggestion))
                    .foregroundStyle(Look.ink(Palette.accentText, selected: on))
                    .fixedSize()
                    .accessibilityLabel(L("AI suggests %@", names.name(s.target)))
            }
            Text(thread.messageCount > 1 ? "\(thread.messageCount)" : "").foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                .frame(width: layout.count, alignment: .trailing)
            // The flag: an icon in its own colour, apart from the unread
            // dot's, at the end of the row.
            Group {
                if thread.isFlagged {
                    Image(systemName: "flag.fill")
                        .font(.system(size: scaled(11), weight: .semibold))
                        .foregroundStyle(Look.ink(Palette.flag, selected: on))
                        .accessibilityLabel(L("flagged"))
                        .uiTarget("flag-\(thread.id)")
                } else {
                    Color.clear
                }
            }
            .frame(width: layout.icon)
        }
        .font(.interface(RowLayout.fontSize, weight: .regular))
        .lineLimit(1)
        // Inside the fill of the selected row (`RowLayout.trailingPadding`).
        .padding(.trailing, RowLayout.trailingPadding)
        .frame(height: Look.rowHeight)
        .rowFill(cursor ? Palette.cursor : marked ? Palette.marked : (accountColorStyle == .background ? accountColor : nil), index: index)
    }
}

// MARK: - Reader


/// The title line of the reader: the subject, then the controls of the
/// mail (unsubscribe, blocked pixels, text | html | images, folder).
///
/// On one line when the whole subject fits beside the controls, otherwise
/// on two: the subject alone, then the controls aligned on the right. The
/// choice is measured, not guessed: the font size (⌘+ ⌘−), the length of
/// the subject, the controls this mail has and the width of the reader all
/// count, and it is made again whenever one of them changes.
///
/// Swift note: `ViewThatFits` lays out its children in order and shows the
/// first whose ideal width fits in the space offered. The ideal width of a
/// one-line `Text` is that of its whole text, so the first child fits only
/// when the subject is not cut.
struct ReaderTitleBar<Controls: View>: View {
    let subject: String
    /// The private title of the conversation (`ui.md`, "Titre privé d'une
    /// conversation"), small and muted above the subject, which stays the
    /// mail's: the reader shows what was written. Nil without one, and
    /// always in a reply. `titleText` may swap the two (`Titles`).
    var privateTitle: String? = nil
    /// Which title takes the big line when there is a private title
    /// (`reader.title_text`): `subject`, the mail's, or `private_title`.
    var titleText = "subject"
    /// The thread's tags and the groups of the person it is with, after
    /// the subject (`ui.md`, "Tags et groupes dans l'en-tête"); none while
    /// a reply is written.
    var tags: [String] = []
    var groups: [String] = []
    /// The subject on its line and the controls always on the next one,
    /// whatever the room (the reply: its commands are many, and a subject
    /// being typed should not make them jump from one line to two).
    var alwaysTwoLines = false
    /// Shown, muted, in place of an empty subject on two lines.
    var placeholder: String? = nil
    /// The widest column of the reader (`Look.readerMaxWidth`), nil: the
    /// whole width. The title is centered in the same column as the text
    /// under it: the subject starts where the text starts, the controls
    /// end where it ends.
    var maxWidth: CGFloat? = nil
    /// Room the reader's scroll bar takes on the right of the text
    /// (`InterfaceController.readerScrollerWidth`): the title is centered
    /// in what is left, as the text is.
    var scrollerWidth: CGFloat = 0
    /// Back to the list (`InterfaceController.offersBackToList`): a chevron
    /// before the subject, where macOS and iOS put "back". Nil: no button,
    /// as in two or three columns and in a reply.
    var back: (() -> Void)? = nil
    /// How the buttons show away from the pointer
    /// (`reader.title_button_visibility`: `always`, `dimmed`,
    /// `on_hover`): the reader's; a reply's are always shown, its commands
    /// being looked for while writing.
    var buttonVisibility = "always"
    /// The controls carry their own spring (`->` in
    /// `reader.title_actions`): the line then has no spring of its own
    /// before them, or the two would share the room left and the controls
    /// before the theme's spring would stop halfway instead of following
    /// the subject.
    var controlsHaveSpring = false
    @ViewBuilder let controls: () -> Controls

    /// The pointer is over the title (`buttonVisibility`).
    @State private var hovered = false

    /// What the two lines of the title say: the big one and the small one
    /// above it, nil without a private title.
    ///
    /// A pure function, so that the tests check the swap without drawing.
    struct Titles: Equatable {
        /// On the big line, at the theme's title size.
        let main: String
        /// On the small muted line above it.
        let above: String?
        /// The big line is the private title: the pencil goes before it,
        /// as in the list rows, so that it is not taken for the mail's
        /// subject; the small line is then the subject, without a pencil.
        let mainIsPrivate: Bool

        /// `private_title` swaps the two only when there is a private
        /// title: without one the subject keeps the big line, whatever the
        /// theme says.
        static func of(subject: String, privateTitle: String?, titleText: String) -> Titles {
            guard let privateTitle else { return Titles(main: subject, above: nil, mainIsPrivate: false) }
            return titleText == "private_title"
                ? Titles(main: privateTitle, above: subject, mainIsPrivate: true)
                : Titles(main: subject, above: privateTitle, mainIsPrivate: false)
        }
    }

    private var titles: Titles { Titles.of(subject: subject, privateTitle: privateTitle, titleText: titleText) }

    var body: some View {
        let presence = TitleButtonPresence.of(visibility: buttonVisibility, hovered: hovered)
        VStack(alignment: .leading, spacing: 0) {
            privateTitleLine
            titleLines
        }
        // The framed buttons inside read it (`FramedButton`): what the
        // line says (the folder, the pixels) stays.
        .environment(\.titleButtonPresence, presence)
        .onChange(of: presence, initial: true) { _, now in
            if UIScript.isActive { UIScript.titleButtons = now.rawValue }
        }
        // What the big line says (`reader_main_title`): the scripts check
        // the swap of `reader.title_text` in the view that draws it.
        .onChange(of: titles, initial: true) { _, now in
            if UIScript.isActive { UIScript.readerMainTitle = now.main }
        }
        // Room above and below in clean, whose title has no line to set it
        // apart (`layout.reader_title_padding`, `Look.readerTitleInsets`);
        // on the sides, the margin of the reader's column alone.
        .padding(Look.readerTitleInsets)
        // The column of the text (`Look.readerColumnSide`): at most
        // `maxWidth` plus its margins, centered in the reader. Swift note:
        // the first `.frame(maxWidth:)` caps the width, the second gives
        // the reader's whole width back, where the capped view is
        // centered; together, a margin of
        // `max(12, (width - maxWidth) / 2)`, the text reader's.
        .frame(maxWidth: maxWidth.map { $0 + 2 * Look.readerSideMargin } ?? .infinity)
        .frame(maxWidth: .infinity)
        // A classic scroll bar narrows the text's side of the reader: the
        // title leaves the same room, outside its column.
        .padding(.trailing, scrollerWidth)
        // The whole width of the reader's title: the pointer reaches the
        // buttons from anywhere in it, margins included.
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .uiTarget("reader-title")
    }

    /// The small line above the big one: the private title after the
    /// pencil of the list rows, or, swapped by `reader.title_text`, the
    /// mail's subject alone (the pencil then marks the big line). Cut at
    /// the end when long.
    @ViewBuilder
    private var privateTitleLine: some View {
        let titles = titles
        if let above = titles.above {
            HStack(spacing: scaled(4)) {
                if !titles.mainIsPrivate {
                    Image(systemName: "pencil")
                        .font(.system(size: scaled(10), weight: .semibold))
                        .accessibilityLabel(L("private title"))
                }
                Text(above).lineLimit(1).truncationMode(.tail)
                    .textSelection(.enabled)
                    .help(titles.mainIsPrivate ? L("Subject of the mail: %@", above) : above)
            }
            .font(.interface(11))
            .foregroundStyle(Palette.muted)
            .padding(.top, scaled(4))
            .uiTarget("reader-private-title")
        }
    }

    /// The subject and the controls, as the room allows.
    private var titleLines: some View {
        Group {
            if alwaysTwoLines {
                twoLines
            } else if titles.main.isEmpty && tags.isEmpty && groups.isEmpty {
                // Nothing to show before the controls (a new mail, its
                // subject not typed yet): the controls alone, on one line.
                // Two lines would open on an empty one.
                HStack(spacing: scaled(8)) {
                    backButton
                    if !controlsHaveSpring { Spacer(minLength: 0) }
                    controls()
                }
                .frame(minHeight: scaled(26))
                .onAppear { Self.report(lines: 1) }
            } else {
                subjectAndControls
            }
        }
    }

    /// The subject and the controls, on one line or on two.
    private var subjectAndControls: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: scaled(8)) {
                backButton
                subjectText
                labels
                if !controlsHaveSpring { Spacer(minLength: scaled(16)) }
                // In a stack of their own, so that the UI scripts find
                // their right edge (`reader_alignment`).
                HStack(spacing: scaled(8)) { controls() }
                    .uiTarget("reader-title-controls")
            }
            // At least 26 pt; more when the theme's subject is taller
            // (`fonts.title_scale`), rather than clip it.
            .frame(minHeight: scaled(26))
            .onAppear { Self.report(lines: 1) }
            twoLines
        }
    }

    /// The subject alone, then the controls aligned on the right.
    private var twoLines: some View {
        // The gap between the two lines grows with the room around the
        // title (`Look.readerTitleLineGap`): none in geek, 6 pt in clean.
        VStack(alignment: .leading, spacing: Look.readerTitleLineGap) {
            // At least 24 pt: a subject bigger than geek's (clean's is
            // 1.7 times as big) takes its own height, or it would run
            // into the line of the controls.
            HStack(spacing: scaled(8)) {
                backButton
                subjectText
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(minHeight: scaled(24))
            // On two lines, the labels open the line of the controls:
            // the subject keeps the whole width.
            HStack(spacing: scaled(8)) {
                labels
                if !controlsHaveSpring { Spacer(minLength: 0) }
                controls()
            }
            // 22 pt for medium buttons, more for large ones
            // (`reader.title_button_size`), which would be clipped.
            .frame(height: scaled(22) * max(1, Look.titleButtonScale))
            .uiTarget("reader-title-controls")
            .padding(.bottom, scaled(2))
        }
        .onAppear { Self.report(lines: 2) }
    }

    // Selectable like the body (the text reader is an NSTextView): the
    // subject is often what one copies to search for it or quote it.
    // Swift note: `.textSelection(.enabled)` lets the user drag over a
    // SwiftUI `Text` and copy it with ⌘C; ⌘ shortcuts are left to AppKit
    // by `InterfaceController.handle`. On two lines, a subject longer than the
    // whole reader is cut at the end; the tooltip shows it whole.
    private var subjectText: some View {
        // Its size follows the theme (`fonts.title_scale`: 1 in geek).
        let size = 13 * Look.titleScale
        let titles = titles
        let main = titles.main
        let shown = main.isEmpty ? (placeholder ?? "") : main
        // Swift note: an `HStack` with a spacing of 0 around a single
        // `Text` lays out as the `Text` alone, so the subject without a
        // pencil keeps its place and its ideal width (`ViewThatFits`).
        return HStack(spacing: scaled(5)) {
            if titles.mainIsPrivate {
                // The pencil of the list rows, grown with the title, muted:
                // this is the user's title, not the mail's.
                Image(systemName: "pencil")
                    .font(.system(size: size * 0.8, weight: .semibold))
                    .foregroundStyle(Palette.muted)
                    .accessibilityLabel(L("private title"))
            }
            Text(shown).font(.interface(size, weight: .bold)).lineLimit(1)
                .foregroundStyle(main.isEmpty ? Palette.muted : Palette.text)
                .textSelection(.enabled)
                .help(main)
        }
        .uiTarget("reader-subject")
    }

    /// The chevron back to the list, framed as the other buttons of the
    /// title line, its height theirs (title_button_heights). Its tooltip
    /// gives Escape, the key that does the same.
    @ViewBuilder
    private var backButton: some View {
        if let back {
            FramedButton(help: L("Back to the list (%@)", KeyChord.display("esc")), accessibility: L("back to the list"), action: back) {
                Image(systemName: "chevron.left").frame(height: FramedControl.size(15)).foregroundStyle(Palette.muted)
            }
            // Always shown: it is the way back, not an action on the mail.
            .environment(\.titleButtonPresence, .shown)
            .uiTarget("reader-back")
            .onAppear { if UIScript.isActive { UIScript.readerBack = true } }
            .onDisappear { if UIScript.isActive { UIScript.readerBack = false } }
        }
    }

    /// `#tag` as in the list rows, `@group` as in the folder column: the
    /// same marks say the same things everywhere. Never cut: a label is
    /// short, and the layout goes to two lines rather than hide one.
    ///
    /// Swift note: `@ViewBuilder` lets a property return different views
    /// from an `if`; an empty `HStack` would still take a spacing slot.
    @ViewBuilder
    private var labels: some View {
        if !tags.isEmpty || !groups.isEmpty {
            HStack(spacing: scaled(6)) {
                ForEach(tags, id: \.self) { Text("#\($0)") }
                ForEach(groups, id: \.self) { Text("@\($0)") }
            }
            .font(.interface(12))
            .foregroundStyle(Palette.accentText)
            .lineLimit(1)
            .fixedSize()
            .accessibilityElement(children: .combine)
            .help(LabelChoices.headerHelp(tags: tags, groups: groups))
        }
    }

    /// In UI script mode, which layout is shown (`title_lines`).
    private static func report(lines: Int) {
        if UIScript.isActive { UIScript.titleLines = lines }
    }
}

/// The open thread, as text (iA Writer Mono V) or as sanitized HTML,
/// following the choice remembered for the sender.
struct ReaderColumn: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        // On the Files screen (`v2`, `v3`), the reader shows the message
        // that carries the file of the current row, unfolded, not marked
        // read (`fichiers.md`, section 8).
        let preview: (ThreadView, ThreadDisplay.State)? = controller.screen == .files
            ? model.previewThread.map { ($0, controller.filesReaderState) } : nil
        if model.composer != nil {
            // The reply being written takes the reader's place
            // (`reponse.md`, section 6); Escape brings the mail back.
            ComposerView(controller: controller)
        } else if let thread = preview?.0 ?? (model.openThread.flatMap { $0.id == model.selectedThreadId ? $0 : nil }) {
            let state = preview?.1 ?? controller.readerState
            // The address book's icons are part of the blocks: the text is
            // rebuilt when the cards arrive (`TextReader.refresh`).
            let blocks = ThreadDisplay.blocks(thread, state, book: model.senderBook, keys: model.keymap.senderIconKeys,
                                              avatars: Look.avatars)
            // The controls of the title line, in the order the theme lists
            // them (`reader.title_actions`).
            let actions = ReaderTitleAction.shown(configured: ThemeStore.active.reader.titleActions, titleContext(state, thread: preview == nil ? thread : nil))
            VStack(spacing: 0) {
                // The subject, then the controls of the mail; on two lines
                // when the subject would not fit whole beside them
                // (`ReaderTitleBar`).
                ReaderTitleBar(subject: thread.subject, privateTitle: thread.customSubject,
                               titleText: Look.readerTitleText,
                               tags: thread.labels.tags, groups: thread.labels.groups,
                               maxWidth: Look.readerMaxWidth, scrollerWidth: controller.readerScrollerWidth,
                               back: controller.offersBackToList ? { controller.backToList() } : nil,
                               buttonVisibility: Look.titleButtonVisibility,
                               controlsHaveSpring: actions.contains(.spring)) {
                    titleControls(actions, state)
                }
                .onAppear { UIScript.readerTitleActions = actions.map(\.rawValue) }
                .onChange(of: actions) { _, new in UIScript.readerTitleActions = new.map(\.rawValue) }
                // The same exchange in another account, earlier or later
                // (`RelatedThreads`): one line each, under the title. Not on
                // the Files screen, whose reader shows one mail for its file.
                if preview == nil, let related = thread.related, !related.isEmpty {
                    RelatedThreadsBar(related: related, scrollerWidth: controller.readerScrollerWidth) { r in
                        controller.openRelated(r)
                    }
                }
                Look.readerTitleLine.frame(height: 1)
                Group {
                    if model.bodyFormat != "text" {
                        let page = threadHTML(thread, state)
                        HTMLReader(html: page.html, allowedImages: page.images, inlineImages: page.inline,
                                   previews: page.previews, darkMode: page.darkMode,
                                   zoom: TextSize.shared.scale, controller: controller)
                    } else {
                        TextReader(blocks: blocks, threadId: thread.id, controller: controller)
                    }
                }
                // Record the reader's frame for `click reader:draft` in Drafts
                // without overlaying the reader (so Continue / Discard stay clickable).
                .background {
                    if controller.readerEditsDraft {
                        Color.clear.uiTarget("reader-draft")
                    }
                }
            }
        } else if let failure = model.threadFailure, failure.id == model.selectedThreadId {
            // The core could not read this conversation: said here, with
            // the core's error (selectable, to be copied into a bug
            // report), rather than "No mail".
            VStack(spacing: 8) {
                Text(L("This conversation could not be opened")).foregroundStyle(Palette.error)
                Text(failure.message).foregroundStyle(Palette.muted).textSelection(.enabled)
                    .multilineTextAlignment(.center)
            }
            .padding(24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        } else {
            Text(L("No mail")).foregroundStyle(Palette.muted).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    /// What the mail shown offers to the title line
    /// (`ReaderTitleAction.Context`).
    /// `thread`: the conversation shown, nil on the Files screen, whose
    /// preview is not the reader's conversation (no `T` there).
    private func titleContext(_ state: ThreadDisplay.State, thread: ThreadView?) -> ReaderTitleAction.Context {
        let offer = model.unsubscribeOffer
        return ReaderTitleAction.Context(
            folderLabel: model.selectedThreadFolderLabel,
            // `T` acts on the reader's conversation, not on the Files
            // screen's preview.
            showAll: thread != nil && state.showAll,
            showAllOffered: thread.map { ThreadDisplay.offersShowAll($0, state) } ?? false,
            trackingPixels: model.trackingPixels,
            unsubscribedAt: offer?.senderUnsubscribedAt,
            unsubscribeOffered: offer != nil && offer?.senderUnsubscribedAt == nil,
            flagged: model.threads.first(where: { $0.id == model.openThread?.id })?.isFlagged,
            hasHtml: model.latestReceived?.bodyHtml != nil,
            imagesOffered: model.imagesOffered,
            quarantine: model.currentRole == "quarantine",
            moveTargets: controller.screen == .files ? [] : controller.titleMoveTargets)
    }

    /// The controls of the title line, in the order the theme lists them
    /// (`reader.title_actions`, `ui.md`, "Boutons de l'en-tête"): first what
    /// the line says, then what can be done. A control without an object for
    /// the mail shown is left out (`ReaderTitleAction.shown`).
    ///
    /// The controls are aligned on the right: with the information first,
    /// the buttons stay at the same place from one mail to the next,
    /// whatever the length of a folder's name or the number of pixels.
    @ViewBuilder
    private func titleControls(_ actions: [ReaderTitleAction], _ state: ThreadDisplay.State) -> some View {
        // By place, not by name: a gap may come back.
        ForEach(Array(actions.enumerated()), id: \.offset) { _, action in
            switch action {
            case .gap:
                // A wide gap, two groups (`|`, as in the bar): with the
                // spacing on each side, 24 pt between the groups.
                Color.clear.frame(width: scaled(8), height: 1)
            case .spring:
                // The room left (`->`, as in the bar): what comes before
                // follows the subject, what comes after ends the line. At
                // least the room the line keeps between the subject and
                // the controls without it.
                Spacer(minLength: scaled(16))
            case .moveInbox, .moveTodo, .moveWaiting, .moveArchive, .moveNewsletter,
                 .movePaperwork, .moveQuarantine, .moveDeleted, .moveJunk, .moveBanned:
                if let role = action.moveRole, let move = KeyAction(rawValue: "move." + role) {
                    // The folder's icon, as in the folder column and the
                    // Quarantine bar; the name the user gave the folder
                    // and the key in the tooltip.
                    let name = model.folderNames.name(role)
                    // The keys of the move: `m t` from the menu, a single
                    // key in Quarantine; no parentheses when none runs it.
                    titleIconButton(symbol: FolderIcon.symbol(forRole: role),
                                    help: controller.moveHelp(role),
                                    accessibility: L("move to %@", name),
                                    target: "reader-move-\(role)") { controller.perform(move) }
                }
            case .folderName:
                // In "Everything", the folder of the mail (and its account
                // in "all"): the list mixes every folder.
                if let label = model.selectedThreadFolderLabel {
                    Text(label).foregroundStyle(Palette.muted).lineLimit(1)
                        .uiTarget("reader-folder")
                }
            case .showAll:
                // `T` as a toggle (`ui.md`, "Boutons de l'en-tête"): filled
                // while the whole conversation is shown. On, it stays in
                // full even away from the title (dimmed or on hover): it is
                // then the only sign that the reader is not simplified.
                let key = controller.keyLabel(.readerToggleAll)
                FramedButton(help: state.showAll ? L("Back to the simplified conversation (%@)", key)
                                                 : L("Show the whole conversation (%@)", key),
                             accessibility: L("show the whole conversation"),
                             selected: state.showAll, action: { controller.perform(.readerToggleAll) }) {
                    Image(systemName: "rectangle.expand.vertical").frame(height: FramedControl.size(15))
                        .foregroundStyle(state.showAll ? Palette.accentText : Palette.muted)
                }
                // Swift note: `transformEnvironment` changes a value the
                // view inherits rather than setting it outright: here,
                // only while on. This closure runs in the reader's body,
                // outside the title bar, so `@Environment` here would not
                // see the presence the bar sets.
                .transformEnvironment(\.titleButtonPresence) { if state.showAll { $0 = .shown } }
                .uiTarget("reader-show-all")
            case .pixels:
                // Tracking pixels the core removed (`ui.md`, "Images
                // distantes"): shown in every display, they are never
                // loaded. An eye struck out and the number, shorter than a
                // sentence on a line that holds the subject; the tooltip and
                // VoiceOver say what it is.
                HStack(spacing: scaled(3)) {
                    Image(systemName: "eye.slash")
                    Text("\(model.trackingPixels)")
                }
                .foregroundStyle(Palette.muted)
                .help(L("Tracking pixels removed from this conversation: they are never loaded"))
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(L("pixels blocked: %lld", model.trackingPixels))
                .uiTarget("reader-pixels")
            case .unsubscribed:
                // Unsubscribe done (`ui.md`, "Désabonnement"): what it says
                // ("unsubscribed on …") is information, with the rest of it.
                if let offer = model.unsubscribeOffer, let at = offer.senderUnsubscribedAt {
                    Text(UnsubscribeDisplay.done(at)).foregroundStyle(Palette.muted)
                        .uiTarget("reader-unsubscribed")
                }
            case .replyAll:
                titleIconButton(symbol: "arrowshape.turn.up.left.2",
                                help: L("Reply to all (%@)", controller.keyLabel(.composeReplyAll)),
                                accessibility: L("reply to all"),
                                target: "reader-reply-all") { controller.startReply() }
            case .replySender:
                titleIconButton(symbol: "arrowshape.turn.up.left",
                                help: L("Reply to the sender only (%@)", controller.keyLabel(.composeReplySender)),
                                accessibility: L("reply to the sender only"),
                                target: "reader-reply-sender") { controller.startReply(kind: .replySender) }
            case .forward:
                titleIconButton(symbol: "arrowshape.turn.up.right",
                                help: L("Forward (%@)", controller.keyLabel(.composeForward)),
                                accessibility: L("forward"),
                                target: "reader-forward") { controller.startReply(kind: .forward) }
            case .unsubscribe:
                // Unsubscribe (`ui.md`, "Désabonnement"): a framed button as
                // the commands of a reply (`FramedButton`): its key in the
                // accent color, then its word.
                if let offer = model.unsubscribeOffer, offer.senderUnsubscribedAt == nil {
                    let key = controller.keyLabel(.mailUnsubscribe)
                    let label = UnsubscribeDisplay.label(offer, key: key)
                    FramedButton(help: label.help, accessibility: label.text, action: { model.unsubscribe() }) {
                        HStack(spacing: scaled(3)) {
                            // No key on the button: it stays in the tooltip.
                            Text(label.text).foregroundStyle(Palette.muted)
                            // A link found in the text, not the sender's header:
                            // the browser opens.
                            if let symbol = label.symbol { Image(systemName: symbol).foregroundStyle(Palette.muted) }
                        }
                    }
                    .uiTarget("reader-unsubscribe")
                }
            case .flag:
                // The flag of the mail shown, on or off (`ui.md`, "Boutons de
                // l'en-tête"): filled and orange while flagged; a click flags
                // or unflags this mail alone, whatever rows are marked.
                if let thread = model.threads.first(where: { $0.id == model.openThread?.id }) {
                    let key = controller.keyLabel(.mailToggleFlag)
                    let flagged = thread.isFlagged
                    FramedButton(help: flagged ? L("Remove the flag of this mail (%@)", key) : L("Flag this mail (%@)", key),
                                 accessibility: L("flag"),
                                 selected: flagged, action: { model.toggleFlag(of: thread.id) }) {
                        // The symbol alone, in the height of a line of text:
                        // no key and no word on the button, they are in the
                        // tooltip; the filled flag says it is on, as a toggle
                        // of macOS does.
                        Image(systemName: flagged ? "flag.fill" : "flag")
                            .frame(height: FramedControl.size(15))
                            .foregroundStyle(Look.ink(flagged ? Palette.flag : Palette.muted, selected: flagged))
                    }
                    .uiTarget("reader-flag")
                }
            case .textOrHtml:
                if model.latestReceived?.bodyHtml != nil || model.imagesOffered {
                    // The text | html | images switch (`ui.md`); also `vh`,
                    // `vi` and `i`. Each word is clicked on its own; "html"
                    // only when the mail has HTML, "images" only when the
                    // thread has remote images or files to preview (a text
                    // mail with a PDF: `text | images`). One frame, as a
                    // segmented control (`FramedSegments`), the height of
                    // the buttons.
                    FramedSegments(segments: formatSegments, current: model.bodyFormat) { controller.chooseBodyFormat($0) }
                }
            }
        }
    }

    /// An action of the title line drawn as its symbol alone: the key is in
    /// the tooltip, not on the button (`reader.title_actions`).
    private func titleIconButton(symbol: String, help: String, accessibility: String,
                                 target: String, action: @escaping () -> Void) -> some View {
        FramedButton(help: help, accessibility: accessibility, action: action) {
            // The symbol in the height of a line of text, so the button is
            // as high as the others of the line (title_button_heights):
            // 15 pt of content for a 12 pt text, plus the padding.
            Image(systemName: symbol).frame(height: FramedControl.size(15)).foregroundStyle(Palette.muted)
        }
        .uiTarget(target)
    }

    /// The words of the text | html | images switch, with their tooltips;
    /// "html" only when the mail has HTML, "images" only when the thread
    /// has remote images or attachments to preview.
    ///
    /// Swift note: a `@ViewBuilder` body only lists views; a value built
    /// step by step (`append`) is computed in a plain property like this one.
    private var formatSegments: [FramedSegments.Segment] {
        let vh = controller.keyLabel(.viewToggleHtml)
        var segments = [FramedSegments.Segment(id: "text", label: "text", help: L("Show the mail as text (%@)", vh))]
        if model.latestReceived?.bodyHtml != nil {
            segments.append(FramedSegments.Segment(id: "html", label: "html",
                                                   help: L("Show the mail as the sender laid it out (%@)", vh)))
        }
        if model.imagesOffered {
            segments.append(FramedSegments.Segment(
                id: "images", label: L("images"),
                help: L("Show the remote images and a preview of the attached images, PDFs, Word and PowerPoint files (%@)",
                        controller.keyLabel(.viewToggleRemoteImages))))
        }
        return segments
    }

    /// The thread as one HTML document. Each message is a `<details>`
    /// element (it folds without JavaScript), open when unfolded; its body
    /// is the sanitized HTML, or the visible segments of its text. Quoted
    /// history and signatures marked by the sender's mail app are hidden
    /// unless `T` shows everything.
    ///
    /// In the images mode, the remote images of a message load only when
    /// `RemoteImages.loads` says so (unfolded, sender's choice and
    /// authentication, or asked for this conversation); the others keep a
    /// source the web view ignores. Returns the page, the original URLs it
    /// may load, for the scheme handler (`RemoteImageLoader.allowed`), and
    /// the attachments its embedded images show (`InlineImageLoader`), and
    /// the attachments it previews (`AttachmentPreviews`, the images mode).
    ///
    /// The sender's layout is kept (table widths, padding, alignment,
    /// fonts named in `<font face>`: `ingest.rs`, `LAYOUT_ATTRIBUTES`), but
    /// not its colours: every mail is shown in the theme's colours.
    private func threadHTML(_ thread: ThreadView, _ state: ThreadDisplay.State)
        -> (html: String, images: Set<String>, inline: Set<Int>, previews: Set<Int>, darkMode: Bool) {
        func esc(_ s: String) -> String {
            s.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;")
                .replacingOccurrences(of: ">", with: "&gt;")
        }
        // The reader's styles inside each message's frame: with the rules
        // that hide the quotes (the markers of the core,
        // `MailFrame.quoteHiding`), and without, for a message whose "···"
        // line was clicked, or all of them (`T`).
        let hidingStyle = MailFrame.baseStyle(hiding: MailFrame.quoteHiding)
        let fullStyle = MailFrame.baseStyle(hiding: "")
        // Mails made for a white page, in the dark theme: Dark Reader adapts
        // their colours (`DarkMode`), or, without it, a white sheet.
        let darkMode = DarkMode.available && DarkMode.needed(thread.messages.compactMap(\.bodyHtml))
        let sheet = !DarkMode.available
        // Every length of the page is written for a 12 pt text: the web
        // view's zoom grows the whole page with the text size (⌘+ ⌘−),
        // the sizes a mail writes in `pt` or `px` as the rest
        // (`HTMLReader`, `pageZoom`). Before (November 2026), the app
        // grew its own sizes alone, and a mail's `12pt` stayed 16 px next
        // to a text of 21.
        var html = """
        <html><head><meta charset="utf-8">
        <meta http-equiv="Content-Security-Policy" content="\(ContentPolicy.header)">
        <style>
        \(Fonts.cssFontFaces)
        :root { color-scheme: light dark; }
        \(MailBackground.pageStyle(light: Palette.hex(\.background, dark: false), dark: Palette.hex(\.background, dark: true),
                                   when: .of(Look.transparentBackground)))
        /* The theme font is the page's default; a font the sender named
           wins in its own text. Each HTML message is in its own frame, with
           its own styles (`MailFrame`). */
        body { font-family: \(Fonts.css(ThemeStore.active.fonts.reading)); }
        summary { font-family: \(Fonts.css(ThemeStore.active.fonts.interface)); }
        /* The text of the mails (`colors.reading_text`), which a mail
           without a color of its own inherits; the names of the files are
           the interface's. */
        body { color: \(Palette.hex(\.readingText, dark: false)); }
        .att { color: \(Palette.hex(\.text, dark: false)); }
        @media (prefers-color-scheme: dark) {
            body { color: \(Palette.hex(\.readingText, dark: true)); }
            .att { color: \(Palette.hex(\.text, dark: true)); }
        }
        /* The column of the reader, as in the text reader and under the
           title: 12 px on the sides, at most `layout.reader_max_width`,
           centered (`Look.readerColumnCSS`). */
        \(Look.readerColumnCSS(maxWidth: Look.readerMaxWidth, vertical: 16, zoom: TextSize.shared.scale))
        body { font-size: \(String(format: "%.2f", 14 * ThemeStore.active.fonts.readingScale))px; }
        summary { font-size: 12px; color: #888; cursor: pointer; list-style: none; margin: 4px 0; }
        summary::-webkit-details-marker { display: none; }
        details[open] summary { margin-bottom: 12px; }
        summary a.addr { text-decoration: none; color: inherit; }
        /* The recipients, under the sender's line, as in the text reader. */
        summary .rcpt { display: block; margin-top: 2px; }
        summary a.alert { color: #E06C75; }
        @media (prefers-color-scheme: light) { summary a.alert { color: #C0392B; } }
        /* A draft (`DraftMarks`): its badge in the alert colour before the
           header, its actions as small buttons under it. */
        summary .draft { color: \(Palette.hex(\.error, dark: false)); font-weight: 600; margin-right: 6px; }
        .draft-actions { font-family: \(Fonts.css(ThemeStore.active.fonts.interface)); font-size: 12px; margin: -4px 0 12px; }
        .draft-actions a { display: inline-block; margin-right: 6px; padding: 2px 8px; border-radius: 5px;
                           border: 1px solid #8886; text-decoration: none; font-weight: 500;
                           color: \(Palette.hex(\.accentText, dark: false)); }
        .draft-actions .origin { margin-left: 6px; }
        @media (prefers-color-scheme: dark) {
            summary .draft { color: \(Palette.hex(\.error, dark: true)); }
            .draft-actions a { color: \(Palette.hex(\.accentText, dark: true)); }
        }
        /* A single mail: a click on its line does nothing, except on the
           address. */
        details.single summary { pointer-events: none; cursor: default; }
        details.single summary a { pointer-events: auto; cursor: pointer; }
        .q { color: #888; border-left: 2px solid #8886; padding-left: 8px; }
        .m { color: #888; font-size: 12px; }
        pre { font: \(String(format: "%.2f", 14 * ThemeStore.active.fonts.readingScale))px \(Fonts.css(ThemeStore.active.fonts.reading)); white-space: pre-wrap; margin: 0 0 8px; }
        hr { border: 0; border-top: 1px solid #8884; margin: 16px 0; }
        /* Attachment tiles: 3 to 5 per row, as in the text reader. */
        .att { display: grid; gap: 6px; margin: 12px 0;
               grid-template-columns: repeat(auto-fill, minmax(clamp(18%, 24ch, 31%), 1fr)); }
        .att a { display: block; border: 1px solid #8884; padding: 8px; text-decoration: none; color: inherit;
                 font-size: 12px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
        .att a img { width: 13px; height: 13px; vertical-align: -2px; margin-right: 6px; }
        .att a span { display: block; color: #888; font-size: 11px; }
        /* A row each (layout.attachments = rows, clean and regular): the
           icon of macOS, the whole name, which wraps rather than is cut,
           then the size. */
        .att.rows { display: block; }
        .att.rows a { display: flex; align-items: flex-start; gap: 6px; border: 0; padding: 3px 0;
                      white-space: normal; overflow: visible; font-size: 12px; }
        .att.rows a img { width: 16px; height: 16px; margin: 0; flex: none; vertical-align: 0; }
        .att.rows a b { font-weight: normal; overflow-wrap: anywhere; }
        .att.rows a span { display: inline; margin-left: 6px; white-space: nowrap; }
        /* Previews of the attached images and PDFs (images mode). */
        \(AttachmentPreviews.css)
        /* The frame of each message and the initials of its sender
           (`layout.message_cards`, `layout.avatars`). */
        \(MessageCard.css(lightText: Palette.hex(\.text, dark: false), darkText: Palette.hex(\.text, dark: true)))
        summary img { width: 11px; height: 11px; vertical-align: -1px; }
        /* The icons of the sender keep their own proportions. */
        summary .book img { width: auto; }
        /* No scroll bar in the geek theme (ui.md). */
        html { scrollbar-width: none; }
        ::-webkit-scrollbar { display: none; }
        </style></head><body>
        """
        let display = model.display
        let mode = display.format
        let policy = model.imagePolicy
        let once = model.remoteImagesOnce == thread.id
        // A conversation: each message folds, and shows an arrow.
        let conversation = thread.messages.count > 1
        var images = Set<String>()
        var inline = Set<Int>()
        var previews = Set<Int>()
        for (i, m) in thread.messages.enumerated() {
            // Frames set the messages apart by themselves.
            if i > 0 && !Look.messageCards { html += "<hr>" }
            let unfolded = !conversation || state.showAll || (state.folding[m.id] ?? m.expanded)
            let who = esc(m.fromName ?? m.fromAddr ?? "")
            let date = esc(Format.geekMessageDate(m.dateReceived))
            // One line, as in the text reader (`ThreadDisplay.blocks`): the
            // arrow in a conversation only; folded, the sender's domain
            // last and a snippet; unfolded, the address in full, a link
            // (click: copied; ⌘-click: the list filtered on it), in the
            // alert colour when it deserves a second look.
            let arrow = conversation ? (unfolded ? "▾ " : "▸ ") : ""
            let domain = m.fromName != nil ? m.fromAddr.flatMap(ThreadDisplay.domain).map { " · @" + esc($0) } ?? "" : ""
            var address = ""
            if m.fromName != nil, let addr = m.fromAddr, !addr.isEmpty {
                let alert = ThreadDisplay.senderAlert(m) ? " alert" : ""
                address = " · <a class=\"addr\(alert)\" href=\"nm://sender/\(m.id)\">\(esc(addr))</a>"
            }
            // The icons at the end of the line, as in the text reader
            // (`SenderIcon`): links that do what their keys do, but the
            // person / robot, which only says.
            if unfolded {
                let icons = SenderIcon.icons(m, book: model.senderBook[m.id], keys: model.keymap.senderIconKeys)
                for (i, icon) in icons.enumerated() {
                    let img = "<img src=\"\(Self.iconDataURI(icon))\" alt=\"\(esc(icon.label))\">"
                    address += i == 0 ? " &nbsp;" : " "
                    address += icon.link.map { "<a class=\"book\" href=\"\($0)\" title=\"\(esc(icon.label))\">\(img)</a>" }
                        ?? "<span class=\"book\" title=\"\(esc(icon.label))\">\(img)</span>"
                }
            }
            var summary = unfolded ? "\(arrow)\(who) · \(date)\(address)"
                : "\(arrow)\(who) · \(date)\(domain) — \(esc(ThreadDisplay.snippet(m)))"
            // Unfolded, the recipients on a second line when worth showing,
            // the same rule as the text reader (`ThreadDisplay.recipients`).
            if unfolded, let recipients = ThreadDisplay.recipients(m, state) {
                summary += "<span class=\"rcpt\">\(esc(recipients))</span>"
            }
            if !unfolded && !m.attachments.isEmpty {
                summary += " &nbsp;<img src=\"\(Self.symbolDataURI("paperclip"))\">\(m.attachments.count)"
            }
            // A draft: its badge first, as in the text reader (`DraftMarks`).
            if DraftMarks.isDraft(m) {
                summary = "<span class=\"draft\">\(esc(DraftMarks.badge))</span>" + summary
            }
            if Look.avatars {
                // Hidden from VoiceOver, which reads the name right after.
                let initials = esc(SenderInitials.of(name: m.fromName, address: m.fromAddr))
                summary = "<span class=\"avatar\" aria-hidden=\"true\">\(initials)</span>" + summary
            }
            // A single mail: its line does not fold it (`single`).
            let classes = (conversation ? [] : ["single"]) + (Look.messageCards ? ["card"] : [])
            html += "<details id=\"nm-message-\(m.id)\"\(unfolded ? " open" : "") class=\"\(classes.joined(separator: " "))\">"
                + "<summary\(Look.avatars ? " class=\"initials\"" : "")>\(summary)</summary>"
            // The mail it answers is not in NiceMailer, as in the text
            // reader (`MessageView.parentMissing`).
            if m.parentMissing == true {
                html += "<div class=\"m\">\(esc(L("in reply to a mail that is not in NiceMailer")))</div>"
            }
            // The actions of a draft, right under its header.
            let actions = DraftMarks.actions(m)
            if !actions.isEmpty {
                html += "<div class=\"draft-actions\">"
                    + actions.map { action, label in
                        let tip = controller.draftTip(action, byAgent: m.draftByAgent == true)
                        return "<a href=\"\(DraftMarks.link(action, messageId: m.id))\" title=\"\(esc(tip))\">\(esc(label))</a>"
                    }.joined()
                    // Who wrote it, on the line of the buttons, as in the
                    // text reader.
                    + (ThreadDisplay.origin(m).map { "<span class=\"m origin\">\(esc($0))</span>" } ?? "")
                    + "</div>"
            }
            if let body = m.bodyHtml {
                let loading = RemoteImages.loads(m, mode: mode, unfolded: unfolded, once: once, policy: policy)
                if loading { images.formUnion(RemoteImages.sources(in: body)) }
                inline.formUnion(InlineImages.ids(in: body))
                html += MailFrame.wrap(RemoteImages.body(body, loading: loading),
                                       base: ThreadDisplay.showsWholeHTML(m.id, state) ? fullStyle : hidingStyle, sheet: sheet)
            } else {
                // Nothing written, nothing quoted: said so, as in the text
                // reader (`MessageView.noText`, decided by the core).
                if m.noText && !state.showAll {
                    html += "<div class=\"m\">\(esc(L("no text")))</div>"
                }
                for (j, seg) in m.segments.enumerated() {
                    if !seg.hidden || state.showAll || state.revealed.contains("\(m.id):\(j)") {
                        let cls = seg.kind == "text" || seg.kind == "forward" ? "" : " class=\"q\""
                        html += "<pre\(cls)>\(esc(seg.text))</pre>"
                    } else {
                        html += "<div class=\"m\">\(esc(ThreadDisplay.label(seg)))</div>"
                    }
                }
            }
            // The images mode, or the theme's local images in html
            // (`reader.images`): a preview of the attached images and of the
            // first page of the PDFs, above the tiles (`ui.md`, "Pièces
            // jointes"), for an unfolded message whose previews apply.
            if AttachmentPreviews.shows(m, mode: mode, unfolded: unfolded, once: once, policy: policy, inHTML: display.previews) {
                let files = AttachmentPreviews.files(m)
                previews.formUnion(files.shown.map(\.id))
                html += AttachmentPreviews.html(files.shown, more: files.more, esc: esc)
            }
            if !m.attachments.isEmpty {
                // The tiles link to nm://attachment/<id>, caught by the
                // web view's navigation delegate (`HTMLReader`).
                // Tiles in geek, a row each with the icon of macOS in clean
                // and regular (`layout.attachments`).
                let rows = Look.attachmentRows
                html += rows ? "<div class=\"att rows\">" : "<div class=\"att\">"
                for a in m.attachments {
                    let name = esc(AttachmentDisplay.name(a))
                    let size = esc(AttachmentDisplay.size(a.size))
                    if rows {
                        let icon = Self.fileIconDataURI(AttachmentDisplay.contentType(mimeType: a.mimeType, filename: a.filename))
                        html += "<a href=\"nm://attachment/\(a.id)\"><img src=\"\(icon)\"><b>\(name)<span>\(size)</span></b></a>"
                    } else {
                        let icon = Self.symbolDataURI(AttachmentDisplay.symbol(mimeType: a.mimeType, filename: a.filename))
                        html += "<a href=\"nm://attachment/\(a.id)\" title=\"\(name)\"><img src=\"\(icon)\">\(name)"
                            + "<span>\(size)</span></a>"
                    }
                }
                html += "</div>"
            }
            html += "</details>"
        }
        return (html + "</body></html>", images, inline, previews, darkMode)
    }


    /// The icon of macOS for a type of file as a PNG `data:` URL for the
    /// HTML reader, drawn at 32 px for a sharp 16 pt on a Retina screen.
    /// Rendered once per type.
    private static var fileIconURIs: [String: String] = [:]
    private static func fileIconDataURI(_ type: UTType) -> String {
        if let uri = fileIconURIs[type.identifier] { return uri }
        let icon = AttachmentDisplay.fileIcon(type)
        let rect = NSRect(x: 0, y: 0, width: 32, height: 32)
        guard let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 32, pixelsHigh: 32, bitsPerSample: 8,
                                         samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                         colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return "" }
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        icon.draw(in: rect)
        NSGraphicsContext.restoreGraphicsState()
        guard let png = rep.representation(using: .png, properties: [:]) else { return "" }
        let uri = "data:image/png;base64," + png.base64EncodedString()
        fileIconURIs[type.identifier] = uri
        return uri
    }

    /// An SF Symbol as a PNG `data:` URL for the HTML reader (a web page
    /// cannot draw SF Symbols), gray like the page's muted text. Rendered
    /// once per symbol.
    private static var symbolURIs: [String: String] = [:]
    /// An icon of the sender's line as a PNG, cached by its symbol and
    /// whether it is struck out (the tooltip is the `title` of its tag).
    private static func iconDataURI(_ icon: SenderIcon) -> String {
        guard icon.struck else { return symbolDataURI(icon.symbol) }
        let key = icon.symbol + "/struck"
        if let uri = symbolURIs[key] { return uri }
        guard let image = icon.image(size: 32, color: NSColor(white: 0.53, alpha: 1)),
              let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
              let png = rep.representation(using: .png, properties: [:]) else { return "" }
        let uri = "data:image/png;base64," + png.base64EncodedString()
        symbolURIs[key] = uri
        return uri
    }

    private static func symbolDataURI(_ name: String) -> String {
        if let uri = symbolURIs[name] { return uri }
        let config = NSImage.SymbolConfiguration(pointSize: 32, weight: .regular)
            .applying(NSImage.SymbolConfiguration(paletteColors: [NSColor(white: 0.53, alpha: 1)]))
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config),
              let tiff = image.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff),
              let png = rep.representation(using: .png, properties: [:]) else { return "" }
        let uri = "data:image/png;base64," + png.base64EncodedString()
        symbolURIs[name] = uri
        return uri
    }
}

/// Text view of `TextReader`: in Drafts (`editsDraft`), a click outside a
/// link reopens the draft (`onDraftClick`), while Continue / Review / Discard
/// and fold links keep working normally. Overriding `mouseDown` works both for
/// real pointer clicks and for `UIScript.click`'s direct `mouseDown` dispatch.
private final class ReaderTextView: NSTextView {
    var editsDraft = false
    var onDraftClick: (() -> Void)?

    override func mouseDown(with event: NSEvent) {
        if editsDraft, !clickHitsLink(event) {
            onDraftClick?()
            return
        }
        super.mouseDown(with: event)
    }

    /// A reader at the very top stays there when its text is laid out: as it
    /// grows, AppKit scrolls to show the line of the selection, the first
    /// one, at the top of the pane, and the margin above it goes out of
    /// sight. Further down, AppKit's own rule stands: it keeps the lines in
    /// view when the width changes.
    override func setFrameSize(_ newSize: NSSize) {
        let clip = enclosingScrollView?.contentView
        let atTop = clip.map { $0.bounds.origin.y <= 0 } ?? false
        super.setFrameSize(newSize)
        if atTop, let clip, clip.bounds.origin.y > 0 {
            clip.scroll(to: .zero)
            enclosingScrollView?.reflectScrolledClipView(clip)
        }
    }

    private func clickHitsLink(_ event: NSEvent) -> Bool {
        guard let lm = layoutManager, let tc = textContainer, let storage = textStorage, storage.length > 0 else {
            return false
        }
        let point = convert(event.locationInWindow, from: nil)
        let origin = textContainerOrigin
        let local = NSPoint(x: point.x - origin.x, y: point.y - origin.y)
        let glyph = lm.glyphIndex(for: local, in: tc)
        guard glyph < lm.numberOfGlyphs else { return false }
        let rect = lm.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: tc)
        guard rect.contains(local) else { return false }
        let char = lm.characterIndexForGlyph(at: glyph)
        guard char < storage.length else { return false }
        return storage.attribute(.link, at: char, effectiveRange: nil) != nil
    }
}

/// Text reader: an AppKit text view, fast with long mails and selectable,
/// without scroll bars. It draws the blocks of `ThreadDisplay`: headers and
/// "···" lines are links (`nm:` scheme) handled by the controller. The
/// controller keeps the scroll view to scroll it from the keyboard (space,
/// shift-space, ctrl-f, ctrl-b, S).
///
/// Swift note: `NSViewRepresentable` wraps an AppKit view for SwiftUI;
/// `makeNSView` builds it once, `updateNSView` refreshes it when the data
/// changes.
private struct TextReader: NSViewRepresentable {
    let blocks: [ThreadDisplay.Block]
    let threadId: Int
    let controller: InterfaceController

    func makeNSView(context: Context) -> NSScrollView {
        let storage = NSTextStorage()
        // Draws the border of the draft's buttons too (`DraftButtons`).
        let lm = ButtonLayoutManager()
        let tc = NSTextContainer(size: NSSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        tc.widthTracksTextView = true
        lm.addTextContainer(tc)
        storage.addLayoutManager(lm)
        let text = ReaderTextView(frame: .zero, textContainer: tc)
        text.isEditable = false
        text.isSelectable = true
        // A text view never grows past `maxSize`, which starts as the size of
        // its frame, here zero (`NSTextView.scrollableTextView()` raises it,
        // a view built by hand must): without this the view stays as tall as
        // the pane and a long mail does not scroll.
        text.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = false
        text.autoresizingMask = [.width]
        text.drawsBackground = false
        text.textContainerInset = NSSize(width: Look.readerSideMargin, height: 12)
        // No extra room inside the container (AppKit's default is 5 pt
        // on each side): the text starts at the inset, where the
        // subject of the title starts (`Look.readerColumnSide`).
        text.textContainer?.lineFragmentPadding = 0
        text.delegate = context.coordinator
        // Links keep the colors given below: no blue, no underline.
        text.linkTextAttributes = [.cursor: NSCursor.pointingHand]
        let coordinator = context.coordinator
        text.onDraftClick = { [weak coordinator] in coordinator?.controller?.clickDraftReader() }

        let scroll = NSScrollView()
        scroll.documentView = text
        // The theme's scroll bars (`layout.scrollers`): none in geek.
        Look.applyScrollers(to: scroll)
        scroll.hasHorizontalScroller = false
        scroll.drawsBackground = false
        // The tiles depend on the width (columns, names): lay the text out
        // again when the reader is resized (window, columns, list width).
        scroll.contentView.postsFrameChangedNotifications = true
        context.coordinator.observe(scroll.contentView)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        controller.readerScroll = scroll
        context.coordinator.controller = controller
        // Swift note: the closure keeps a copy of this view (a struct) and a
        // weak reference to the scroll view, to rebuild on resize.
        context.coordinator.rebuild = { [weak scroll] in
            if let scroll { refresh(scroll, context.coordinator) }
        }
        if let text = scroll.documentView as? ReaderTextView {
            text.editsDraft = controller.readerEditsDraft
            text.toolTip = controller.readerEditsDraft ? L("Click to edit the draft (%@)", controller.keyLabel(.mailOpen)) : nil
        }
        refresh(scroll, context.coordinator)
    }

    /// Rebuilds the text if the blocks, the text size or the layout of the
    /// tiles changed.
    private func refresh(_ scroll: NSScrollView, _ coordinator: Coordinator) {
        guard let text = scroll.documentView as? NSTextView else { return }
        // Attachment tiles per row, from the reader's width (3 to 5).
        // A typical character of the interface font: the name of a file is
        // not known in advance (the width of one, in a font of fixed pitch).
        let charWidth = Double(TextMeasure.interface(12 * TextSize.shared.scale).average)
        // The text keeps a margin of 12 pt, or, when the theme bounds its
        // width (`layout.reader_max_width`), is centered in that width: the
        // rule of the title above it and of the HTML page.
        let side = Look.readerColumnSide(width: scroll.contentSize.width, maxWidth: Look.readerMaxWidth)
        // The room a classic scroll bar takes (the content is narrower than
        // the view), for the title line above (`ReaderTitleBar`). Set
        // after this update: SwiftUI forbids changing observed state while
        // it updates a view.
        let scroller = max(0, scroll.frame.width - scroll.contentSize.width)
        if controller.readerScrollerWidth != scroller {
            DispatchQueue.main.async { [controller] in controller.readerScrollerWidth = scroller }
        }
        if text.textContainerInset.width != side { text.textContainerInset = NSSize(width: side, height: 12) }
        // The frame of a message takes its room from what it holds.
        let frame = Look.messageCards ? 2 * scaled(MessageCard.sidePadding) : 0
        let width = Double(scroll.contentSize.width - 2 * side - frame)
        let columns = AttachmentDisplay.columns(width: width, charWidth: charWidth)
        // Characters of a name in a tile: its share of the width, minus the
        // icon and the padding.
        let nameChars = max(8, Int(width / Double(columns) / charWidth) - 6)
        // Rebuild only when the content changes, so a redraw does not reset
        // the scroll position; a new thread starts at the top.
        let key = "\(blocks.hashValue)-\(TextSize.shared.size)-\(columns)-\(nameChars)-\(Look.attachmentRows)-\(Look.messageCards)"
            // The keys named by the tooltips of the draft's buttons.
            + "-\(controller.keyLabel(.mailOpen))-\(controller.discardKeys)"
        if coordinator.key == key { return }
        let sameThread = coordinator.threadId == threadId
        coordinator.key = key
        coordinator.threadId = threadId
        let (string, kinds) = attributed(blocks, columns: columns, nameChars: nameChars)
        text.textStorage?.setAttributedString(string)
        // To the very top, not `scrollToBeginningOfDocument`: that one shows
        // the first line and may leave the margin above it out of sight, as
        // the layout that follows may (`ReaderTextView.setFrameSize`).
        if !sameThread {
            scroll.contentView.scroll(to: .zero)
            scroll.reflectScrolledClipView(scroll.contentView)
        }
        measure(text, kinds: kinds)
        // UI scripts: the positions of the reader's links are measured
        // again just before a click, the reader may have moved since (the
        // status bar moved above it), the text not.
        if UIScript.isActive {
            UIScript.remeasureReader = { [weak text] in
                if let text { measure(text, kinds: kinds) }
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var key = ""
        var threadId = -1
        weak var controller: InterfaceController?
        /// Rebuilds the text for the current width (set by `updateNSView`).
        var rebuild: (() -> Void)?
        private var observer: NSObjectProtocol?

        func observe(_ view: NSView) {
            observer = NotificationCenter.default.addObserver(
                forName: NSView.frameDidChangeNotification, object: view, queue: .main
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.rebuild?() }
            }
        }

        deinit {
            if let observer { NotificationCenter.default.removeObserver(observer) }
        }

        /// The address of a link is AppKit's tooltip when the text gives
        /// none: not for the links of the app (`DraftMarks.shownTooltip`).
        func textView(_ textView: NSTextView, willDisplayToolTip tooltip: String, forCharacterAt characterIndex: Int) -> String? {
            DraftMarks.shownTooltip(tooltip)
        }

        /// Header and "···" links go to the controller; other links (URLs
        /// in the mail) open normally.
        func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
            guard let url = link as? URL ?? (link as? String).flatMap(URL.init(string:)) else { return false }
            return MainActor.assumeIsolated {
                if controller?.readerLink(url) == true { return true }
                // A link of the mail: opened as the HTML reader opens one
                // (`AppModel.openLink`), a `mailto:` in a new mail here,
                // not handed by the text view to the system, which would
                // open Mail.
                guard let model = controller?.model else { return false }
                model.openLink(url)
                return true
            }
        }
    }

    /// Kind of each block, with its character range, for `S` and tests.
    enum Region { case quote, text }

    private func attributed(_ blocks: [ThreadDisplay.Block], columns: Int, nameChars: Int)
        -> (NSAttributedString, [(Region, NSRange)])
    {
        let out = NSMutableAttributedString()
        var regions: [(Region, NSRange)] = []
        let paragraph = NSMutableParagraphStyle()
        // The body in the reading font of the theme, with its line spacing
        // (`fonts.reading`, `reading_line_spacing`); the lines around it
        // (headers, folded mails) in the interface font.
        paragraph.lineSpacing = Fonts.mailLineSpacing
        let muted = NSColor(Palette.muted)
        let body: [NSAttributedString.Key: Any] = [.font: Fonts.mailBody(14), .foregroundColor: NSColor(Palette.readingText), .paragraphStyle: paragraph]
        let dim: [NSAttributedString.Key: Any] = [.font: Fonts.mailBody(14), .foregroundColor: muted, .paragraphStyle: paragraph]
        let small: [NSAttributedString.Key: Any] = [.font: Fonts.scaled(12), .foregroundColor: muted]
        func add(_ s: String, _ attrs: [NSAttributedString.Key: Any], link: String? = nil, region: Region? = nil) {
            var a = attrs
            if let link, let url = URL(string: link) { a[.link] = url }
            let start = out.length
            out.append(NSAttributedString(string: s, attributes: a))
            if let region { regions.append((region, NSRange(location: start, length: out.length - start))) }
        }
        // The frames (`layout.message_cards`): the text since `messageStart`
        // is one message, put in its frame when the next one begins.
        let cards = Look.messageCards
        var messageStart = 0
        func endMessage() {
            guard cards else { return }
            MessageCard.trimEnd(out, from: messageStart)
            // The last region may have ended with the line breaks removed.
            if let last = regions.indices.last {
                regions[last].1 = NSIntersectionRange(regions[last].1, NSRange(location: 0, length: out.length))
            }
            MessageCard.enclose(out, from: messageStart, color: NSColor(Palette.separator))
        }
        // The header's lines start after the initials, wrapped ones too.
        let beside = NSMutableParagraphStyle()
        beside.headIndent = scaled(SenderInitials.indent)
        beside.tabStops = [NSTextTab(textAlignment: .left, location: scaled(SenderInitials.indent))]
        let under = beside.mutableCopy() as! NSMutableParagraphStyle
        under.firstLineHeadIndent = scaled(SenderInitials.indent)
        // Where the header with initials started, until its line is ended.
        var initialsStart: Int?
        for b in blocks {
            switch b {
            case .separator:
                endMessage()
                if cards {
                    // The gap between two frames: an empty line of its height.
                    let gap = NSMutableParagraphStyle()
                    gap.minimumLineHeight = scaled(MessageCard.gap)
                    gap.maximumLineHeight = scaled(MessageCard.gap)
                    add("\n", [.font: Fonts.scaled(6), .paragraphStyle: gap])
                } else {
                    add("\n", small)
                }
                messageStart = out.length
            case .initials(let id, let text, let foldable):
                let start = out.length
                initialsStart = start
                out.append(SenderInitials.attachment(text))
                // A tab to the place the lines below start at.
                add("\t", small)
                if foldable, let url = URL(string: "nm://fold/\(id)") {
                    out.addAttribute(.link, value: url, range: NSRange(location: start, length: out.length - start))
                }
            case .draftBadge(let id, let foldable):
                // "Draft" in the alert colour, before the header on its
                // line: a reply not sent yet no longer looks like a mail
                // the user sent (`DraftMarks`).
                let badgeAttrs: [NSAttributedString.Key: Any] = [
                    .font: Fonts.scaled(12, weight: .semibold), .foregroundColor: NSColor(Palette.error),
                ]
                add(DraftMarks.badge, badgeAttrs, link: foldable ? "nm://fold/\(id)" : nil)
                add("  ", small)
            case .draftActions(let id, let actions, let labels, let origin):
                // The actions of the draft, one line of buttons under its
                // header, with who wrote it at the end (`DraftButtons`,
                // `InterfaceController.readerLink`).
                let buttons = zip(actions, labels).map { action, label in
                    // Only a draft of an agent has an origin.
                    (label: label, link: DraftMarks.link(action, messageId: id),
                     tip: controller.draftTip(action, byAgent: origin != nil))
                }
                out.append(DraftButtons.line(buttons, origin: origin, color: NSColor(Palette.accentText), muted: muted))
                add("\n\n", small)
            case .header(let id, let folded, let title, let detail, let files, let address, let alert, let foldable, let icons):
                let titleAttrs: [NSAttributedString.Key: Any] = [
                    .font: Fonts.scaled(12, weight: folded ? .regular : .semibold),
                    .foregroundColor: folded ? muted : NSColor(Palette.text),
                ]
                // In a conversation, a click on the header folds or unfolds
                // the message; a single mail has nothing to fold.
                let fold = foldable ? "nm://fold/\(id)" : nil
                add(title, titleAttrs, link: fold, region: .text)
                if let address {
                    // "· alice@atelier.fr": the address in full, a link
                    // (click: copied; ⌘-click: the list filtered on it), in
                    // the alert colour when it deserves a second look.
                    let addressAttrs: [NSAttributedString.Key: Any] = [
                        .font: Fonts.scaled(12), .foregroundColor: alert ? NSColor(Palette.error) : muted,
                    ]
                    add(" · ", small)
                    add(address, addressAttrs, link: "nm://sender/\(id)")
                }
                // At the end of the line: the address book, the sender's
                // mails, the address copied, a person or a robot
                // (`SenderIcon`); a click on one does what its key does.
                for (i, icon) in icons.enumerated() {
                    add(i == 0 ? "  " : " ", small)
                    out.append(Self.icon(icon, size: scaled(11), color: muted))
                }
                if folded && files > 0 {
                    // A paperclip and the number of files of the folded mail.
                    add("  ", small)
                    out.append(Self.symbol("paperclip", size: scaled(11), color: muted, link: "nm://fold/\(id)"))
                    add("\(files)", small, link: fold)
                }
                if folded, let detail, !detail.isEmpty { add("  " + detail, small, link: fold) }
                add("\n", small)
                let initials = initialsStart
                initialsStart = nil
                if let initials {
                    out.addAttribute(.paragraphStyle, value: beside, range: NSRange(location: initials, length: out.length - initials))
                }
                if !folded, let detail {
                    let start = out.length
                    add(detail + "\n", small)
                    if initials != nil {
                        out.addAttribute(.paragraphStyle, value: under, range: NSRange(location: start, length: out.length - start))
                    }
                }
                if !folded { add("\n", small) }
            case .segment(_, _, let kind, let text, let depth):
                switch kind {
                case "text", "forward":
                    add(text + "\n\n", body, region: .text)
                default:
                    // Quotes (and revealed hidden parts) dimmed, with one bar
                    // per quote level, as in Apple Mail.
                    let bars = String(repeating: "│ ", count: max(1, depth))
                    let lines = text.split(separator: "\n", omittingEmptySubsequences: false).map { bars + $0 }
                    add(lines.joined(separator: "\n") + "\n\n", dim, region: .quote)
                }
            case .hidden(let id, let index, let label):
                // The link covers the label only, not the line breaks: a
                // click in the empty space after the line does nothing.
                add(label, small, link: "nm://reveal/\(id)/\(index)", region: .quote)
                add("\n\n", small)
            case .note(_, let text):
                add(text + "\n\n", small)
            case .attachments(_, let files):
                // Tiles in geek, a row each in clean and regular
                // (`layout.attachments`).
                out.append(Look.attachmentRows ? AttachmentDisplay.rowsText(files)
                           : Self.tiles(files, columns: columns, nameChars: nameChars))
                add("\n", small)
            }
        }
        endMessage()
        return (out, regions)
    }

    /// An SF Symbol as a character of the text, in `color`, aligned on the
    /// text around it.
    /// `label`: the tooltip, and what VoiceOver reads.
    /// An icon of the sender's line (`SenderIcon`), as `symbol` draws one:
    /// a link when it has one, its tooltip always.
    static func icon(_ icon: SenderIcon, size: CGFloat, color: NSColor) -> NSAttributedString {
        guard let image = icon.image(size: size, color: color, background: NSColor(Palette.background)) else {
            return NSAttributedString()
        }
        let attachment = NSTextAttachment()
        attachment.image = image
        attachment.bounds = CGRect(x: 0, y: -size * 0.2, width: image.size.width, height: image.size.height)
        let s = NSMutableAttributedString(attachment: attachment)
        let all = NSRange(location: 0, length: s.length)
        if let link = icon.link, let url = URL(string: link) { s.addAttribute(.link, value: url, range: all) }
        s.addAttribute(.toolTip, value: icon.label, range: all)
        return s
    }

    static func symbol(_ name: String, size: CGFloat, color: NSColor, link: String? = nil, label: String? = nil)
        -> NSAttributedString {
        let config = NSImage.SymbolConfiguration(pointSize: size, weight: .regular)
            .applying(NSImage.SymbolConfiguration(paletteColors: [color]))
        guard let image = NSImage(systemSymbolName: name, accessibilityDescription: label)?.withSymbolConfiguration(config)
        else { return NSAttributedString() }
        let attachment = NSTextAttachment()
        attachment.image = image
        attachment.bounds = CGRect(x: 0, y: -size * 0.2, width: image.size.width, height: image.size.height)
        let s = NSMutableAttributedString(attachment: attachment)
        if let link, let url = URL(string: link) {
            s.addAttribute(.link, value: url, range: NSRange(location: 0, length: s.length))
        }
        if let label { s.addAttribute(.toolTip, value: label, range: NSRange(location: 0, length: s.length)) }
        return s
    }

    /// The attachments of a message as a grid of tiles (`ui.md`, "Pièces
    /// jointes"): a text table of `columns` cells per row, each cell with
    /// the type's icon, the name (cut in the middle) and the size. The
    /// whole cell is a link to `nm://attachment/<id>`, handled by the
    /// controller: a click saves the file, ⌘-click saves and opens it.
    ///
    /// AppKit note: `NSTextTable` lays out paragraphs as table cells; each
    /// paragraph says which cell it belongs to through its paragraph style
    /// (`textBlocks`).
    static func tiles(_ files: [AttachmentView], columns: Int, nameChars: Int) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let table = NSTextTable()
        table.numberOfColumns = columns
        table.layoutAlgorithm = .fixedLayoutAlgorithm
        table.hidesEmptyCells = true
        let muted = NSColor(Palette.muted)
        for (i, a) in files.enumerated() {
            let cell = NSTextTableBlock(table: table, startingRow: i / columns, rowSpan: 1,
                                        startingColumn: i % columns, columnSpan: 1)
            cell.setValue(100 / CGFloat(columns), type: .percentageValueType, for: .width)
            cell.setWidth(1, type: .absoluteValueType, for: .border)
            cell.setBorderColor(NSColor(Palette.separator))
            cell.setWidth(scaled(8), type: .absoluteValueType, for: .padding)
            cell.setWidth(scaled(3), type: .absoluteValueType, for: .margin)
            let style = NSMutableParagraphStyle()
            style.textBlocks = [cell]
            style.lineBreakMode = .byClipping
            let url = URL(string: "nm://attachment/\(a.id)")!
            let name = AttachmentDisplay.middleTruncated(AttachmentDisplay.name(a), max: nameChars)
            let start = out.length
            out.append(symbol(AttachmentDisplay.symbol(mimeType: a.mimeType, filename: a.filename),
                              size: scaled(13), color: muted))
            out.append(NSAttributedString(string: "  " + name + "\n", attributes: [
                .font: Fonts.scaled(12), .foregroundColor: NSColor(Palette.text),
            ]))
            out.append(NSAttributedString(string: AttachmentDisplay.size(a.size) + "\n", attributes: [
                .font: Fonts.scaled(11), .foregroundColor: muted,
            ]))
            let range = NSRange(location: start, length: out.length - start)
            out.addAttributes([.paragraphStyle: style, .link: url], range: range)
        }
        return out
    }

    /// After layout: positions of the blocks for `S`, and, in UI script
    /// mode, the frames of the links and the displayed text.
    private func measure(_ text: NSTextView, kinds: [(Region, NSRange)]) {
        guard let lm = text.layoutManager, let tc = text.textContainer else { return }
        lm.ensureLayout(for: tc)
        let origin = text.textContainerOrigin
        func rect(_ r: NSRange) -> NSRect {
            let g = lm.glyphRange(forCharacterRange: r, actualCharacterRange: nil)
            return lm.boundingRect(forGlyphRange: g, in: tc).offsetBy(dx: origin.x, dy: origin.y)
        }
        var quotes: [(Double, Double)] = []
        var texts: [Double] = []
        for (region, range) in kinds where range.length > 0 {
            let r = rect(range)
            switch region {
            case .quote: quotes.append((Double(r.minY), Double(r.maxY)))
            case .text: texts.append(Double(r.minY))
            }
        }
        controller.readerSkip = (quotes, texts)
        // The top of each message's header (its first fold link), for
        // ctrl-k / ctrl-j, which scroll there once the reader is laid out.
        var headers: [Int: Double] = [:]
        if let storage = text.textStorage {
            storage.enumerateAttribute(.link, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
                guard let url = value as? URL, url.scheme == "nm", url.host == "fold",
                      let id = Int(url.lastPathComponent), headers[id] == nil else { return }
                headers[id] = Double(rect(range).minY)
            }
        }
        controller.readerHeaders = headers
        if let message = controller.pendingMessageScroll, headers[message] != nil {
            controller.pendingMessageScroll = nil
            controller.scrollToMessage(message)
        }
        guard UIScript.isActive, let storage = text.textStorage else { return }
        UIScript.readerText = storage.string
        var n = 0, files = 0, senders = 0
        var icons: [String: Int] = [:]
        storage.enumerateAttribute(.link, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard let url = value as? URL, url.scheme == "nm" else { return }
            if let host = url.host, ["book", "mails", "copy"].contains(host) {
                // An icon of the sender's line of an unfolded message
                // (`SenderIcon`): `reader-book-0`, `reader-mails-0`…
                let i = icons[host, default: 0]
                UIScript.frames["reader-\(host)-\(i)"] = text.convert(rect(range), to: nil)
                icons[host] = i + 1
                return
            }
            if url.host == "draft", let (action, _) = DraftMarks.parse(url) {
                // An action of a draft (`DraftMarks`): `reader-draft-resume-0`…
                let i = icons["draft-\(action.rawValue)", default: 0]
                UIScript.frames["reader-draft-\(action.rawValue)-\(i)"] = text.convert(rect(range), to: nil)
                icons["draft-\(action.rawValue)"] = i + 1
                return
            }
            if url.host == "sender" {
                // The sender's address of an unfolded message.
                UIScript.frames["reader-sender-\(senders)"] = text.convert(rect(range), to: nil)
                senders += 1
                return
            }
            if url.host == "attachment" {
                // The first line of the tile, or the row (icon and name),
                // without its line break: the glyph of a line break spans
                // to the edge of the text, and the middle of the frame
                // would fall past the name, where nothing is a link.
                let string = storage.string as NSString
                var line = NSIntersectionRange(string.lineRange(for: NSRange(location: range.location, length: 0)), range)
                while line.length > 0, string.character(at: NSMaxRange(line) - 1) == 10 { line.length -= 1 }
                UIScript.frames["attachment-\(files)"] = text.convert(rect(line), to: nil)
                files += 1
                return
            }
            UIScript.frames["reader-link-\(n)"] = text.convert(rect(range), to: nil)
            n += 1
        }
        UIScript.readerLinks = n
        // The frames: each message is one block, whatever its paragraphs.
        // Counted only when laid out, its first line moved in by the
        // padding: the attribute alone proves nothing.
        var cards: [ObjectIdentifier] = []
        storage.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: storage.length)) { value, range, _ in
            guard rect(NSRange(location: range.location, length: 1)).minX - origin.x >= scaled(MessageCard.sidePadding) - 1
            else { return }
            for block in (value as? NSParagraphStyle)?.textBlocks ?? [] where block is MessageCardBlock {
                if cards.last != ObjectIdentifier(block) { cards.append(ObjectIdentifier(block)) }
            }
        }
        UIScript.readerCards = cards.count
        UIScript.readerAttachments = files
    }
}

/// HTML reader: a web view without JavaScript; links open in the browser.
/// Remote images come only through the app's `nm-remote:` scheme
/// (`RemoteImages.swift`), and only those of `allowedImages`.
private struct HTMLReader: NSViewRepresentable {
    let html: String
    /// Original URLs of the remote images the page may load.
    let allowedImages: Set<String>
    /// Attachment ids of the embedded images the page shows (`nm-cid:`).
    let inlineImages: Set<Int>
    /// Attachment ids of the previews the page shows (`nm-preview:`).
    let previews: Set<Int>
    /// Whether the page runs Dark Reader (`DarkMode`).
    let darkMode: Bool
    /// The zoom of the page: the text size (`TextSize.scale`, 1 at 12 pt).
    /// The page is written for a 12 pt text, and the zoom grows all of it,
    /// the sizes the mail writes included; ⌘+ ⌘− change it without
    /// loading the page again.
    let zoom: CGFloat
    /// Keeps the web view, to scroll it from the keyboard (Space, ctrl-f…).
    let controller: InterfaceController

    func makeNSView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        // No text smaller than the theme's minimum
        // (`reader.html_min_font_size`, `Look.htmlMinFontSize`). WebKit
        // compares it with the size once zoomed: times the zoom, it grows
        // with the text size as the rest of the page. A new theme or text
        // size rebuilds the window, and this web view with it. WebKit
        // keeps whole points (it would cut 14.7 to 14): rounded.
        if let minimum = Look.htmlMinFontSize { config.preferences.minimumFontSize = (minimum * zoom).rounded() }
        // The HTML is already sanitized by the core (no script); turning
        // JavaScript off is a second barrier.
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        // A scheme handler can only be set before the web view is created.
        config.setURLSchemeHandler(context.coordinator.images, forURLScheme: RemoteImages.scheme)
        config.setURLSchemeHandler(context.coordinator.inline, forURLScheme: InlineImages.scheme)
        config.setURLSchemeHandler(context.coordinator.previews, forURLScheme: AttachmentPreviews.scheme)
        // Nothing in the page's own storage outlives the page.
        config.websiteDataStore = .nonPersistent()
        // In Drafts, a click outside a link or `<summary>` reopens the draft
        // while keeping Continue / Review / Discard links clickable.
        config.userContentController.add(context.coordinator, contentWorld: .defaultClient, name: "nmDraftClick")
        let view = WKWebView(frame: .zero, configuration: config)
        view.pageZoom = zoom
        view.navigationDelegate = context.coordinator
        view.setValue(false, forKey: "drawsBackground")
        controller.readerWeb = view
        return view
    }

    static func dismantleNSView(_ view: WKWebView, coordinator: Coordinator) {
        view.configuration.userContentController.removeScriptMessageHandler(forName: "nmDraftClick", contentWorld: .defaultClient)
    }

    func updateNSView(_ view: WKWebView, context: Context) {
        let c = context.coordinator
        view.toolTip = controller.readerEditsDraft ? L("Click to edit the draft (%@)", controller.keyLabel(.mailOpen)) : nil
        // ⌘+ ⌘−: the same page, zoomed.
        if view.pageZoom != zoom { view.pageZoom = zoom }
        guard c.html != html || c.images.allowed != allowedImages || c.inline.allowed != inlineImages
            || c.previews.allowed != previews else { return }
        // Scripts of the app apply from the next load on: set before it.
        // `MailFrame.fitUserScript()` always runs in its own content world so
        // wide HTML mails expand into unused pane width and shrink-to-fit when
        // narrower than the pane (`docs/thread-display.md`).
        let scripts = view.configuration.userContentController
        scripts.removeAllUserScripts()
        scripts.addUserScript(MailFrame.fitUserScript())
        // The white or pale sheets of the mails let the theme show.
        scripts.addUserScript(MailBackground.userScript())
        scripts.addUserScript(WKUserScript(
            source: """
            document.addEventListener('click', e => {
                if (e.target && e.target.closest && e.target.closest('a, summary')) return;
                window.webkit.messageHandlers.nmDraftClick.postMessage(null);
            });
            """,
            injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: .defaultClient
        ))
        if darkMode, let script = DarkMode.userScript() { scripts.addUserScript(script) }
        if UIScript.isActive { UIScript.remeasureHTML = nil }
        c.html = html
        c.images.allowed = allowedImages
        c.inline.allowed = inlineImages
        c.previews.allowed = previews
        // The page is loaded once the block list is in place (compiled
        // once, then immediate). A newer page asked meanwhile wins.
        Task { @MainActor in
            if let list = await RemoteBlocker.list(), !c.blocking {
                view.configuration.userContentController.add(list)
                c.blocking = true
            }
            guard c.html == html else { return }
            if UIScript.isActive { UIScript.remoteImagesAllowed = allowedImages.count }
            view.loadHTMLString(html, baseURL: nil)
        }
    }

    func makeCoordinator() -> Coordinator {
        let c = Coordinator()
        c.controller = controller
        // Swift note: `[weak model]` keeps the closure from holding the
        // model alive; it lives as long as the web view.
        let model = controller.model
        c.inline.load = { [weak model] id in await model?.inlineImage(id) }
        c.previews.load = { [weak model] id in await model?.attachmentPreview(id) }
        return c
    }

    final class Coordinator: NSObject, WKNavigationDelegate, WKScriptMessageHandler {
        var html = ""
        weak var controller: InterfaceController?

        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            MainActor.assumeIsolated { controller?.clickDraftReader() }
        }
        /// The handler of `nm-remote:` sources; kept by the coordinator,
        /// which lives as long as the web view.
        let images = MainActor.assumeIsolated { RemoteImageLoader() }
        /// The handler of `nm-cid:` sources (embedded images).
        let inline = MainActor.assumeIsolated { InlineImageLoader() }
        /// The handler of `nm-preview:` sources (previews of attachments).
        let previews = MainActor.assumeIsolated {
            InlineImageLoader(attachmentId: AttachmentPreviews.attachmentId, served: { UIScript.previewsShown += 1 })
        }
        /// Whether the block list was added to the web view.
        var blocking = false

        /// In UI script mode, reports what the page shows, since a snapshot
        /// of the window cannot see a web view (it draws in another
        /// process): its text, whether the bundled font loaded, the font
        /// family applied to the body, the embedded images drawn, the font
        /// of the first `<font face>`, the width of the first table with a
        /// width, and whether the Content Security Policy is in the page.
        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            // ctrl-k / ctrl-j: the message to show, once the page is there.
            MainActor.assumeIsolated {
                if let message = controller?.pendingMessageScroll {
                    controller?.pendingMessageScroll = nil
                    controller?.scrollToMessage(message)
                }
            }
            // The room a classic scroll bar takes from the page, for the
            // title line above (`InterfaceController.readerScrollerWidth`).
            // In CSS pixels, which the zoom makes points.
            let zoom = webView.pageZoom
            webView.evaluateJavaScript("window.innerWidth - document.documentElement.clientWidth") { [weak self] result, _ in
                let width = CGFloat((result as? Double) ?? 0) * zoom
                MainActor.assumeIsolated {
                    if let c = self?.controller, c.readerScrollerWidth != width { c.readerScrollerWidth = width }
                }
            }
            guard UIScript.isActive else { return }
            Self.measureHTML(webView)
            UIScript.remeasureHTML = { [weak webView] in
                if let webView { Self.measureHTML(webView) }
            }
        }

        /// Queries the loaded HTML page in UI script mode (`UIScript.html`);
        /// also called via `UIScript.remeasureHTML` while a scenario waits for
        /// what changes without a load: a window resize, the appearance.
        @MainActor
        private static func measureHTML(_ webView: WKWebView) {
            // Dark Reader, in its own world: whether it is on, and the
            // requests it asked for (refused).
            webView.evaluateJavaScript(
                "typeof DarkReader === 'undefined' ? 'absent' : (DarkReader.isEnabled() ? 'on' : 'off') + ' ' + window.__nmDarkFetches",
                in: nil, in: DarkMode.world
            ) { result in
                let value = (try? result.get()) as? String ?? "absent"
                MainActor.assumeIsolated {
                    let parts = value.split(separator: " ")
                    UIScript.darkReader = parts.first.map(String.init) ?? "absent"
                    UIScript.darkReaderFetches = parts.count > 1 ? String(parts[1]) : ""
                }
            }
            // The messages are in shadow roots (`MailFrame`): each query
            // looks in the page and in every frame.
            let js = """
            (() => {
            const frames = [...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot).filter(r => r);
            const all = s => [document, ...frames].flatMap(r => [...r.querySelectorAll(s)]);
            const first = s => all(s)[0];
            const bodies = frames.map(r => r.querySelector('.nm-body')).filter(b => b);
            return JSON.stringify({
                text: [document.body.innerText, ...bodies.map(b => b.innerText)].join('\\n').slice(0, 2000),
                font: document.fonts.check('14px "NM Mono"'),
                family: getComputedStyle(document.body).fontFamily,
                inline: all('img[src^="nm-cid:"]').filter(i => i.complete && i.naturalWidth > 0).length,
                // The previews of attachments drawn, and the width in
                // pixels of each image the app made (images mode).
                previews: all('img[src^="nm-preview:"]').filter(i => i.complete && i.naturalWidth > 0).length,
                previewSizes: all('img[src^="nm-preview:"]').map(i => i.naturalWidth + 'x' + i.naturalHeight).join(','),
                previewMore: all('.pv .m').map(e => e.innerText).join(','),
                authorFont: (f => f ? getComputedStyle(f).fontFamily : '')(first('font[face]')),
                tableWidth: (t => t ? t.offsetWidth : '')(first('table[width]')),
                csp: !!document.querySelector('meta[http-equiv="Content-Security-Policy"]'),
                frames: frames.length,
                // The frames of the messages and the initials drawn; how
                // far a mail goes past the right edge of its card (0: inside).
                cards: document.querySelectorAll('details.card').length,
                initials: [...document.querySelectorAll('summary .avatar')].map(e => e.textContent).join(','),
                cardOverflow: Math.max(0, ...frames.map(r => r.host).filter(h => h.closest('details.card[open]')).map(h =>
                    Math.ceil(h.getBoundingClientRect().right - h.closest('details').getBoundingClientRect().right))),
                // The "···" lines drawn for the quotes the conversation
                // does not hold (`MailFrame.quoteHiding`), in points of the
                // web view once zoomed, for `click html-gap:0`.
                gaps: all('a[data-nm-gap]').map(e => e.getBoundingClientRect()).filter(r => r.height > 0)
                    .map(r => [r.left, r.top, r.width, r.height].join(',')).join(';'),
                // The column of the page: from the left edge of the view to
                // the text, and from the text to the right edge, scroll bar
                // left out (reader_alignment).
                column: (() => {
                    const b = document.body, r = b.getBoundingClientRect(), cs = getComputedStyle(b);
                    const left = r.left + parseFloat(cs.paddingLeft);
                    const right = document.documentElement.clientWidth - (r.right - parseFloat(cs.paddingRight));
                    return left + "," + right;
                })(),
                paper: document.querySelectorAll('.nm-msg.paper').length,
                styledWidth: (e => e ? e.offsetWidth : '')(first('.probe-width')),
                // Sizes of text, in CSS pixels before the zoom: the page's
                // own, a mail's 12pt, a mail's 8px under the theme's
                // minimum (reader.html_min_font_size).
                bodyFont: getComputedStyle(document.body).fontSize,
                // The color a mail without one of its own gets.
                bodyColor: getComputedStyle(document.body).color,
                ptFont: (e => e ? getComputedStyle(e).fontSize : '')(first('.probe-pt')),
                smallFont: (e => e ? getComputedStyle(e).fontSize : '')(first('.probe-small')),
                // The height of one line of each, as laid out: what the
                // minimum changes, whatever the style says.
                ptLine: (e => e ? e.getBoundingClientRect().height : '')(first('.probe-pt')),
                smallLine: (e => e ? e.getBoundingClientRect().height : '')(first('.probe-small')),
                styledBackground: (e => e ? getComputedStyle(e).backgroundColor : '')(first('.probe-background')),
                styledColor: (e => e ? getComputedStyle(e).color : '')(first('.probe-background')),
                nestedBackground: (e => e ? getComputedStyle(e).backgroundColor : '')(first('.probe-nested')),
                labelBackground: (e => e ? getComputedStyle(e).backgroundColor : '')(first('.probe-label')),
                keptBackground: (e => e ? getComputedStyle(e).backgroundColor : '')(first('.probe-kept')),
                // A mail's last line inside its frame (which clips what
                // overflows it), and a page taller than the window: the
                // whole mail can be scrolled to (`MailFrame.bodyStyle`).
                endInFrame: (e => e ? frames.find(r => r.contains(e)).host.getBoundingClientRect().bottom
                    >= e.getBoundingClientRect().bottom : '')(first('.probe-end')),
                pageTaller: document.documentElement.scrollHeight > window.innerHeight,
                // Frame fitting (`MailFrame.fitUserScript`): drawn width of the
                // first open frame, scale applied to its body, whether any
                // horizontal overflow remains, and whether `.probe-right` fits
                // inside its frame without clipping.
                frameWidth: frames[0] ? Math.round(frames[0].host.getBoundingClientRect().width) : '',
                // How far the text of a letter starts from the left edge of
                // the column, the subject's: 0 when lined up.
                letterOffset: (e => {
                    if (!e) return '';
                    const b = document.body;
                    return Math.round(e.getBoundingClientRect().left - b.getBoundingClientRect().left
                        - parseFloat(getComputedStyle(b).paddingLeft));
                })(first('.probe-letter')),
                frameScale: (() => {
                    const b = bodies[0];
                    if (!b) return '';
                    const m = getComputedStyle(b).transform.match(/^matrix\\(([^,]+)/);
                    return m ? Number(m[1]).toFixed(2) : '1.00';
                })(),
                overflowX: (document.documentElement.scrollWidth > document.documentElement.clientWidth + 1
                    || frames.some(r => r.host.scrollWidth > r.host.clientWidth + 1 && !r.host.classList.contains('nm-scaled'))) ? 1 : 0,
                rightInFrame: (e => e ? (frames.find(r => r.contains(e)).host.getBoundingClientRect().right + 1
                    >= e.getBoundingClientRect().right ? 1 : 0) : '')(first('.probe-right')),
            });
            })()
            """
            webView.evaluateJavaScript(js) { result, _ in
                guard let json = result as? String, let data = json.data(using: .utf8),
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                MainActor.assumeIsolated {
                    UIScript.html = obj.mapValues { "\($0)" }
                    UIScript.recordHTMLGaps(in: webView)
                }
            }
        }
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
            // The app's own links (`nm:`): an attachment tile (saved, and
            // opened too with ⌘), a preview (saved and opened), the sender's
            // address (copied, or the list filtered on it), the address
            // book's icon. All go to the controller, as the text reader's
            // do; none ever reaches `openLink`, which would hand the system
            // a URL no app opens: the click would do nothing.
            if let url = action.request.url, url.scheme == "nm" {
                let command = action.modifierFlags.contains(.command)
                MainActor.assumeIsolated { _ = controller?.readerLink(url, command: command) }
                decisionHandler(.cancel)
                return
            }
            // Only the document itself loads here; a clicked link opens in
            // the default browser, a `tel:` link calls (`AppModel.openLink`,
            // which may confirm the call too).
            if action.navigationType == .linkActivated, let url = action.request.url {
                MainActor.assumeIsolated {
                    if let model = controller?.model { model.openLink(url) } else { NSWorkspace.shared.open(url) }
                }
                decisionHandler(.cancel)
            } else {
                decisionHandler(.allow)
            }
        }
    }
}

// MARK: - Menus and pickers

/// Helix-style key menu, in the bottom-right corner: one line per key.
/// The name of a virtual folder (Work, All Mail, Everything) in the menu
/// `;` and the folder column (`ui.md`, "Dossiers virtuels"): a stack icon
/// before it and the accent colour, so that it reads as a gathering of
/// folders, not as one more folder. Neither an italic (the monospace font
/// of the geek theme has none) nor a block of its own: each ends the block
/// of the folders it gathers.
/// The unread count of a folder as a small pill tinted with the unread
/// color, as the counts of Mail's sidebar: in the menu `;` and the folder
/// column when the keys are on the right (`KeyMenu.detailAsBadge`), where a
/// bare number would be read with the key beside it ("18 i").
struct UnreadBadge: View {
    let count: String
    /// On a row highlighted in the accent (regular): the pill takes the
    /// text color of the selection, or it would vanish in the blue.
    var onAccent = false

    var body: some View {
        let ink = onAccent ? Palette.selectionText : Palette.unread
        Text(count)
            .font(.interface(11, weight: .semibold))
            .monospacedDigit()
            .foregroundStyle(ink)
            .padding(.horizontal, scaled(6))
            .padding(.vertical, scaled(1))
            .background(Capsule().fill(ink.opacity(0.18)))
    }
}

struct VirtualFolderLabel: View {
    let name: String
    /// Its color: the accent, or the text color of the selection on a row
    /// highlighted in the accent (`KeyMenu.onAccent`).
    var color: Color = Palette.accentText

    var body: some View {
        HStack(spacing: 4) {
            Image(systemName: "square.stack").imageScale(.small)
            Text(name)
        }
        .foregroundStyle(color)
    }
}

/// The panel of a choice (`InterfaceController.activeChoice`): its title and
/// one row per answer, each with its key. Drawn in the bottom-right
/// corner, or by the screen itself where the choice belongs.
struct ChoicePanel: View {
    let controller: InterfaceController
    let choice: InterfaceController.Choice

    var body: some View {
        KeyMenu(title: controller.choiceTitle(choice),
                entries: controller.choiceEntries(choice).map { .init(key: $0.key, label: $0.label, gapBefore: $0.gapBefore, detail: $0.detail) },
                highlighted: controller.choiceIndex,
                onSelect: { controller.chooseChoiceEntry($0) },
                onHover: { controller.hoverChoice($0, inside: $1) })
    }
}

struct KeyMenu: View {
    let title: String
    let entries: [Row]
    /// Row highlighted with the arrows, if any.
    var highlighted: Int? = nil

    /// One line: the key, the label, grayed out or not, a gap above (start
    /// of a block), and a detail aligned on the right (unread count).
    struct Row {
        let key: String
        let label: String
        var muted = false
        var gapBefore = false
        var detail: String? = nil
        /// An information ("T: and open") rather than a count to notice.
        var detailMuted = false
        /// A virtual folder of the menu `;` (`VirtualFolderMark`).
        var virtual = false
    }
    /// Called with the row clicked; `nil` for a menu that only informs
    /// (the help).
    let onSelect: ((Int) -> Void)?
    /// Called when the pointer enters (`true`) or leaves (`false`) a row:
    /// the menu highlights the row under it, as the arrows do. `nil` for a
    /// menu that only informs.
    var onHover: ((Int, Bool) -> Void)? = nil

    /// The height the panel may take, in points: the caller sets it to the
    /// window's content height (`menusAndPickers`). In a window too short
    /// for every row, the rows scroll inside the panel, capped at
    /// `available`, instead of the panel growing past the window, which
    /// pushed the status bar out of sight. `.infinity` (the panel of a
    /// question, `ChoicePanel`): no limit.
    var available: CGFloat = .infinity

    /// The panel's vertical padding, inside its chrome.
    private var verticalPadding: CGFloat { 10 + Look.popupExtra / 2 }

    /// Whether a row's detail is drawn as a badge: a count (not an
    /// information, `detailMuted`) next to a key on the right
    /// (`layout.menu_keys = "right"`: clean, regular). With the key first
    /// (geek), the count is alone at the right end and reads as it is.
    static func detailAsBadge(keysRight: Bool, muted: Bool) -> Bool { keysRight && !muted }

    /// Whether row `index` is drawn on a fill of the accent: highlighted
    /// with the arrows, in a theme whose selection has a text color of its
    /// own (`Look.strongSelection`: white on the accent in regular). Its
    /// texts then take that color; elsewhere (geek, clean) the highlight
    /// is pale and they keep theirs.
    static func onAccent(_ index: Int, highlighted: Int?, strongSelection: Bool) -> Bool {
        strongSelection && index == highlighted
    }

    /// Room added before the key of a row that has a detail, beyond the
    /// spacing of the row (10 pt), at a 12 pt text.
    static let keyGapAfterBadge: CGFloat = 8

    var body: some View {
        // The rows as they are when they fit, in a scroll view capped at
        // `available` when the window is too short for every row: the menu
        // then scrolls inside the window instead of growing past it, which
        // pushed the status bar out of sight; the arrows bring the
        // highlighted row into view.
        // Swift note: `ViewThatFits` shows the first of its views that fits
        // in the height offered (capped below); a `ScrollView` is flexible,
        // it would take all the height offered and leave the rows at its
        // top. `ScrollViewReader`'s proxy scrolls to a row's `id`;
        // `.fixedSize(horizontal: true, vertical: false)` keeps the panel
        // as wide as its widest row, not as wide as the window.
        ScrollViewReader { proxy in
            ViewThatFits(in: .vertical) {
                rows
                ScrollView {
                    rows
                        .onChange(of: highlighted) { _, h in if let h { proxy.scrollTo(h) } }
                }
                .scrollIndicators(Look.scrollIndicators)
            }
            .fixedSize(horizontal: true, vertical: false)
            .frame(maxHeight: max(available - 2 * verticalPadding, 120 * TextSize.shared.scale))
        }
        .padding(.vertical, verticalPadding)
        .padding(.horizontal, Look.roundedPanels ? 6 : 10)
        .popupChrome()
        // Hug the rows vertically, as the plain VStack did: the scroll view
        // and its reader are flexible, they would fill the height offered
        // and leave the rows at the top of a panel as tall as the window.
        .fixedSize(horizontal: true, vertical: true)
        .uiTarget("menu-panel")
    }

    /// A copy of the menu whose panel is capped at `height` points
    /// (`available`).
    func capped(at height: CGFloat) -> KeyMenu {
        var copy = self
        copy.available = height
        return copy
    }

    /// The rows of the menu: the title, then one line per entry.
    @ViewBuilder private var rows: some View {
        // Width of the key column: the longest key, measured in the
        // interface font (in characters, in a font of fixed pitch).
        let measure = TextMeasure.interface(12 * TextSize.shared.scale)
        let keyWidth = (entries.map { measure.width($0.key) }.max() ?? measure.char) + 4
        VStack(alignment: .leading, spacing: 2) {
            // The title: in geek, a line in the accent; in a theme of
            // rounded panels, the heading of a section of a macOS menu,
            // small, grey, in capitals, over a line that sets it apart
            // from the rows (`Look.roundedPanels`).
            if Look.roundedPanels {
                Text(title.uppercased(with: uiLocale))
                    .font(.interface(10, weight: .semibold))
                    .tracking(0.6)
                    .foregroundStyle(Palette.muted)
                    .padding(.horizontal, Look.menuRowTextInset)
                    .padding(.top, 2)
                Palette.separator.frame(height: 1)
                    .padding(.horizontal, Look.menuRowTextInset)
                    .padding(.top, 4)
                    .padding(.bottom, 4)
            } else {
                Text(title).foregroundStyle(Palette.accentText).padding(.bottom, 2)
            }
            ForEach(Array(entries.enumerated()), id: \.offset) { i, e in
                // The row highlighted in a fill of the accent (regular): its
                // label, key and count take the text color of the selection,
                // white, or they would be lost in the blue.
                let accent = Self.onAccent(i, highlighted: highlighted, strongSelection: Look.strongSelection)
                HStack(spacing: 10) {
                    // The key first, as in Helix, or last, as in a macOS
                    // menu (`layout.menu_keys`).
                    if !Look.menuKeysRight {
                        Text(e.key).foregroundStyle(accent ? Palette.selectionText : Palette.accentText)
                            .frame(width: keyWidth, alignment: .leading)
                    }
                    if e.virtual {
                        VirtualFolderLabel(name: e.label, color: accent ? Palette.selectionText : Palette.accentText)
                    } else if accent {
                        // A row not available yet stays fainter than the others.
                        Text(e.label).foregroundStyle(Palette.selectionText.opacity(e.muted ? 0.7 : 1))
                    } else {
                        Text(e.label).foregroundStyle(e.muted ? Palette.muted : Palette.text)
                    }
                    // Pushes the detail to the right end; at least a gap
                    // of two characters after the longest label.
                    Spacer(minLength: scaled(16))
                    if let detail = e.detail {
                        if Self.detailAsBadge(keysRight: Look.menuKeysRight, muted: e.detailMuted) {
                            // Beside a key on the right, a bare count read
                            // with it ("18 i"): a small pill tinted with the
                            // unread color, as the counts of Mail's sidebar,
                            // tells it apart from the key at a glance.
                            UnreadBadge(count: detail, onAccent: accent)
                                .uiTarget("menu-detail-\(i)")
                        } else if accent {
                            Text(detail).foregroundStyle(Palette.selectionText.opacity(e.detailMuted ? 0.8 : 1))
                        } else {
                            Text(detail).foregroundStyle(e.detailMuted ? Palette.muted : Palette.unread)
                        }
                    }
                    if Look.menuKeysRight {
                        // More room before the key than between the other
                        // parts of the row: the count and the key are two
                        // things, not one.
                        // Grey as a shortcut of a macOS menu; on the accent,
                        // the selection's text color, a little fainter.
                        Text(e.key).foregroundStyle(accent ? Palette.selectionText.opacity(0.8) : Palette.muted)
                            .frame(width: keyWidth, alignment: .trailing)
                            .uiTarget("menu-key-\(i)")
                            .padding(.leading, e.detail == nil ? 0 : scaled(Self.keyGapAfterBadge))
                    }
                }
                // Every row takes the menu's width (that of its widest
                // row), so the details line up on the right edge.
                .frame(maxWidth: .infinity)
                // The theme's height of a row (`layout.menu_row_height`);
                // that of its text in geek.
                .frame(height: Look.menuRowHeight.map(scaled))
                // The text inside the highlighted row, with room before
                // the label and after the key; the highlight across the
                // panel (`Look.menuRowTextInset`).
                .padding(.horizontal, Look.menuRowTextInset)
                .rowFill(i == highlighted ? Palette.cursor : nil, inset: 0)
                .contentShape(Rectangle())
                // The row under the pointer highlighted, as with the
                // arrows: one sees which row a click will choose.
                .onHover { inside in onHover?(i, inside) }
                .onTapGesture { onSelect?(i) }
                .uiTarget("menu-\(i)")
                // The id `scrollTo` uses to bring the row into view when the
                // menu scrolls (`body`).
                .id(i)
                // A blank line between blocks (folders to deal with, filed,
                // sent, thrown away; screens).
                .padding(.top, e.gapBefore ? scaled(10) : 0)
            }
        }
        // As wide as its longest row, not as the window: the rows' spacers
        // (which make the whole row clickable) would stretch it otherwise.
        .fixedSize(horizontal: true, vertical: false)
    }
}

/// The list of keys (`?`, `ui.md`): the groups of `Help.groups` side by
/// side in up to three columns, centered, so that every key is seen at
/// once, without scrolling. The window's width decides the number of
/// columns (`Help.columnCount`); `Help.columns` balances them.
private struct HelpPanel: View {
    let groups: [HelpGroup]

    /// Inner margin of the panel, and margin around it in the window.
    private var padding: CGFloat { scaled(14) + Look.popupExtra }
    private var margin: CGFloat { scaled(12) }

    var body: some View {
        let measure = TextMeasure.interface(12 * TextSize.shared.scale)
        GeometryReader { geometry in
            let count = Help.columnCount(groups, available: geometry.size.width - 2 * margin,
                                         measure: measure, padding: padding)
            let columns = Help.columns(groups, count: count)
            VStack(alignment: .leading, spacing: scaled(10)) {
                Text(L("Keys")).foregroundStyle(Palette.accentText)
                // Swift note: `ViewThatFits` shows the first of its views
                // that fits in the space offered. The columns alone almost
                // always fit; in a very short window they scroll instead of
                // being cut.
                ViewThatFits(in: .vertical) {
                    columnsView(columns, measure: measure)
                    ScrollView { columnsView(columns, measure: measure) }
                }
            }
            .fixedSize(horizontal: true, vertical: false)
            .padding(padding)
            .popupChrome()
            .padding(margin)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onAppear { if UIScript.isActive { UIScript.helpColumns = columns.map { $0.map(\.title) } } }
            .onChange(of: count) { _, _ in
                if UIScript.isActive { UIScript.helpColumns = columns.map { $0.map(\.title) } }
            }
        }
    }

    private func columnsView(_ columns: [[HelpGroup]], measure: TextMeasure) -> some View {
        let charWidth = measure.char
        return HStack(alignment: .top, spacing: CGFloat(Help.columnGap) * charWidth) {
            ForEach(Array(columns.enumerated()), id: \.offset) { _, column in
                // One key width for the whole column: the labels of its
                // groups line up, as in a single table.
                let keyWidth = Help.keyWidth(column, measure) + 4
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(column.enumerated()), id: \.offset) { g, group in
                        Text(group.title)
                            .bold()
                            .foregroundStyle(Palette.text)
                            .padding(.bottom, 2)
                            // A blank line between two groups.
                            .padding(.top, g == 0 ? 0 : scaled(10))
                        ForEach(Array(group.entries.enumerated()), id: \.offset) { _, e in
                            HStack(spacing: CGFloat(Help.keyGap) * charWidth) {
                                Text(e.key).foregroundStyle(Palette.accentText)
                                    .frame(width: keyWidth, alignment: .leading)
                                Text(e.label).foregroundStyle(e.notYet ? Palette.muted : Palette.text)
                                    .lineLimit(1)
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Helix-style picker: the typed text on top, the filtered rows below.
struct PickerPopup: View {
    let controller: InterfaceController
    let kind: InterfaceController.PickerKind
    /// Width of the panel (`width(_:available:scale:)`).
    let width: CGFloat
    /// The height of the window's content: a panel never goes past it.
    var available: CGFloat = .infinity

    /// Width of a picker panel, in points, for a window content `available`
    /// points wide at the text size `scale`:
    ///
    /// - the links panel (`l`) as wide as the window allows, with a margin
    ///   on each side, up to 1,100 points at the default size: link texts
    ///   and addresses are long, and cut in the middle when they do not fit;
    /// - an attribute with a value, or the search, 680 points (`ui.md`);
    /// - any other picker 520 points;
    ///
    /// never wider than the window.
    static func width(_ kind: InterfaceController.PickerKind, available: CGFloat, scale: CGFloat) -> CGFloat {
        let wanted: CGFloat
        switch kind {
        case .links: wanted = max(min(available - 2 * 40 * scale, 1100 * scale), 520 * scale)
        // The AI palette as wide as the search: its result takes its place,
        // and a text rewritten reads better on long lines.
        case .attributeValue, .search, .ai: wanted = 680 * scale
        // The unified command palette (`⌘K`): room for section labels,
        // cross-level search breadcrumbs and right-aligned shortcuts.
        case .commands: wanted = 620 * scale
        // Color palette picker (`v` `p`): extra width for 6 color swatches + status detail.
        case .palettes: wanted = 560 * scale
        default: wanted = 520 * scale
        }
        return min(wanted, available)
    }

    /// The panel's height, fixed so that it does not jump while typing
    /// filters the rows: taller for the panels that show details. Shared
    /// with the AI result, which takes the palette's place.
    ///
    /// The attribute selector (`f`) is as tall as all its rows: its rows
    /// are few and fixed, and one that had to be scrolled to was missed
    /// (Mail date… and "clear" were below the edge until November 2026).
    static func height(_ kind: InterfaceController.PickerKind, scale: CGFloat, filesScreen: Bool = false) -> CGFloat {
        switch kind {
        case .attributes:
            // On the Files screen, the selector has two more rows (Type…,
            // Petites images) and one more gap (`fichiers.md`, section 2).
            (headerHeight + 1 + CGFloat(InterfaceController.attributeRowCount + (filesScreen ? InterfaceController.filesAttributeRowCount : 0)) * rowHeight
                + CGFloat(InterfaceController.attributeGapCount + (filesScreen ? InterfaceController.filesAttributeGapCount : 0)) * gapHeight + 4) * scale
        case .attributeValue, .search, .links: 440 * scale
        case .commands: 460 * scale
        case .palettes: 420 * scale
        default: 320 * scale
        }
    }

    /// Height of the input line, at the default text size: 24 in geek, a
    /// roomier field in a theme of rounded panels (`Look.roundedPanels`),
    /// as the search field of a web page.
    static var headerHeight: CGFloat { Look.roundedPanels ? 42 : 24 }
    /// Text size of the input line: bigger in a theme of rounded panels.
    static var headerTextSize: CGFloat { Look.roundedPanels ? 15 : 12 }
    /// Text size of the rows under it: bigger too, a step under the line.
    static var rowTextSize: CGFloat { Look.roundedPanels ? 14 : 12 }
    /// Text size of a section title in the command palette (`⌘K`).
    static var sectionTextSize: CGFloat { Look.roundedPanels ? 10.5 : 10 }
    /// Text size of a right-aligned shortcut reminder in the command palette.
    static var shortcutTextSize: CGFloat { Look.roundedPanels ? 11 : 10 }
    /// 20, or the theme's (`layout.menu_row_height`).
    static var rowHeight: CGFloat { Look.menuRowHeight ?? 20 }
    /// The line between two groups of rows (`Entry.gapBefore`: the pairs
    /// of the attribute selector), with its space above and below.
    static let gapHeight: CGFloat = 7
    /// Approximate vertical height of a section header in the command palette.
    static let sectionHeight: CGFloat = 24

    /// `height`, kept inside a window `available` points tall, with a
    /// margin above and below: in a short window, the rows scroll.
    static func height(_ kind: InterfaceController.PickerKind, scale: CGFloat, available: CGFloat, filesScreen: Bool = false) -> CGFloat {
        min(height(kind, scale: scale, filesScreen: filesScreen), max(available - 2 * 16 * scale, 120 * scale))
    }

    var body: some View {
        let entries = controller.pickerEntries(kind)
        let current = controller.pickerIndex
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 6) {
                Text(title).foregroundStyle(Palette.accentText)
                // The caret is drawn where the cursor is, and a selected
                // text (the current words of Subject…, Text…) is
                // highlighted instead: `CaretText` does both.
                CaretText(line: controller.pickerLine)
                // What can be typed, until something is (`pickerHint`).
                if controller.pickerQuery.isEmpty, let hint = controller.pickerHint(kind) {
                    Text(hint).foregroundStyle(Palette.muted).lineLimit(1).truncationMode(.tail)
                }
                Spacer()
                Text("\(entries.count)").foregroundStyle(Palette.muted)
            }
            .font(.interface(Self.headerTextSize))
            .padding(.horizontal, 8 + Look.popupExtra + (Look.roundedPanels ? 4 : 0))
            .frame(height: scaled(Self.headerHeight))
            .uiTarget("picker-header")
            Palette.separator.frame(height: 1)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(Array(entries.enumerated()), id: \.offset) { i, e in
                            // Section heading in the unified command palette (`⌘K`):
                            // a subtle divider between blocks (except the first) and a
                            // discreet uppercase title so every group stands out at a glance.
                            if let section = e.section {
                                if i > 0 {
                                    Palette.separator.opacity(0.45).frame(height: 1)
                                        .padding(.horizontal, 8 + Look.popupExtra)
                                        .padding(.top, scaled(6))
                                }
                                Text(section)
                                    .font(.interface(Self.sectionTextSize, weight: .semibold))
                                    .foregroundStyle(Palette.muted)
                                    .textCase(.uppercase)
                                    .tracking(0.4)
                                    .lineLimit(1)
                                    .padding(.horizontal, 8 + Look.popupExtra)
                                    .padding(.top, i == 0 ? scaled(6) : scaled(5))
                                    .padding(.bottom, scaled(2))
                            } else if e.gapBefore {
                                // A thin line, discreet, between two groups of
                                // rows: the pairs of the attribute selector.
                                Palette.separator.opacity(0.6).frame(height: 1)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, scaled((Self.gapHeight - 1) / 2))
                            }
                            // The row of the cursor on a fill of the accent
                            // (regular): its texts white (`Look.ink`).
                            let on = i == current
                            HStack(spacing: 8) {
                                if kind != .commands {
                                    Text(e.key).foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                        .frame(width: scaled(22), alignment: .leading)
                                }
                                if let icon = e.icon {
                                    Image(systemName: icon).foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                        .frame(width: scaled(16))
                                }
                                if let hex = e.colorHex, let ns = NSColor(hex: hex) {
                                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                                        .fill(Color(nsColor: ns))
                                        .overlay(RoundedRectangle(cornerRadius: 2, style: .continuous).strokeBorder(on && Look.strongSelection ? Color.white.opacity(0.45) : Palette.separator, lineWidth: 0.5))
                                        .frame(width: 4, height: scaled(14))
                                }
                                if halves {
                                    // Links: what the mail calls the link on the
                                    // left, where it goes on the right, each in
                                    // half of the row, so that a long text never
                                    // pushes the address out of sight. Two frames
                                    // equally flexible get the same width.
                                    Text(e.label).lineLimit(1).truncationMode(.middle)
                                        .foregroundStyle(Look.ink(Palette.text, selected: on))
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                    Text(e.detail ?? "").lineLimit(1).truncationMode(.middle)
                                        .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                } else {
                                    Text(e.label).lineLimit(1).truncationMode(.middle)
                                        .foregroundStyle(e.disabled
                                            ? Look.ink(Palette.muted, selected: on, faint: true)
                                            : Look.ink(Palette.text, selected: on))
                                    Spacer(minLength: 8)
                                    if let swatches = e.swatches, !swatches.isEmpty {
                                        let appearance = NSApplication.shared.effectiveAppearance
                                        HStack(spacing: 2) {
                                            ForEach(Array(swatches.enumerated()), id: \.offset) { _, spec in
                                                RoundedRectangle(cornerRadius: 2, style: .continuous)
                                                    .fill(Color(nsColor: ThemeColor.resolveSpec(spec, for: appearance)))
                                                    .overlay(
                                                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                                                            .strokeBorder(on && Look.strongSelection ? Color.white.opacity(0.4) : Palette.separator.opacity(0.75), lineWidth: 0.5)
                                                    )
                                                    .frame(width: scaled(11), height: scaled(11))
                                            }
                                        }
                                    }
                                    // At the right end of the row: an unread count
                                    // stands out, an information stays muted.
                                    if let detail = e.detail {
                                        Text(detail).lineLimit(1)
                                            .foregroundStyle(e.detailStyle == .count
                                                ? Look.ink(Palette.unread, selected: on)
                                                : Look.ink(Palette.muted, selected: on, faint: true))
                                    }
                                    if kind == .commands {
                                        if let shortcut = e.shortcut, !shortcut.isEmpty {
                                            Text(shortcut)
                                                .font(.interface(Self.shortcutTextSize))
                                                .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                                .lineLimit(1)
                                                .padding(.horizontal, scaled(5))
                                                .padding(.vertical, scaled(1))
                                                .background(
                                                    RoundedRectangle(cornerRadius: Look.roundedPanels ? 4 : 0)
                                                        .fill(on ? Color.white.opacity(Look.strongSelection ? 0.16 : 0.08) : Palette.text.opacity(0.06))
                                                )
                                                .overlay(
                                                    RoundedRectangle(cornerRadius: Look.roundedPanels ? 4 : 0)
                                                        .stroke(on ? Color.white.opacity(Look.strongSelection ? 0.28 : 0.12) : Palette.separator.opacity(0.7), lineWidth: 1)
                                                )
                                        }
                                        // Fixed trailing slot so shortcuts align on one vertical
                                        // edge whether or not a row opens a sub-level.
                                        Group {
                                            if e.hasSubmenu {
                                                Image(systemName: "chevron.right")
                                                    .font(.system(size: scaled(9), weight: .semibold))
                                                    .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                                            } else {
                                                Color.clear
                                            }
                                        }
                                        .frame(width: scaled(10), alignment: .trailing)
                                    }
                                }
                            }
                            .font(.interface(Self.rowTextSize))
                            .padding(.horizontal, 8 + Look.popupExtra)
                            .frame(height: scaled(Self.rowHeight))
                            .rowFill(i == current ? Palette.cursor : nil, inset: Look.popupExtra / 2)
                            .contentShape(Rectangle())
                            .onTapGesture { controller.clickPicker(kind, i) }
                            .uiTarget("picker-\(i)")
                            .id(i)
                        }
                    }
                }
                .scrollIndicators(Look.scrollIndicators)
                .onAppear { proxy.scrollTo(controller.pickerIndex) }
                .onChange(of: controller.pickerIndex) { _, i in proxy.scrollTo(i) }
            }
            .overlay {
                if entries.isEmpty { Text(emptyText).foregroundStyle(Palette.muted) }
            }
        }
        // An attribute with a value gets a bigger panel at once (`ui.md`),
        // and so do the links of a mail.
        .frame(width: width, height: panelHeight)
        .onAppear {
            if UIScript.isActive {
                UIScript.pickerWidth = width
                UIScript.pickerVisibleRows = visibleRows
            }
        }
        .onChange(of: panelHeight) { _, _ in if UIScript.isActive { UIScript.pickerVisibleRows = visibleRows } }
        .onChange(of: width) { _, w in if UIScript.isActive { UIScript.pickerWidth = w } }
        .popupChrome()
    }

    private var panelHeight: CGFloat {
        Self.height(kind, scale: TextSize.shared.scale, available: available, filesScreen: controller.screen == .files)
    }

    /// Rows that fit below the input line without scrolling (UI scripts).
    private var visibleRows: Int {
        let rows = controller.pickerEntries(kind)
        let gaps = CGFloat(rows.filter { $0.gapBefore && $0.section == nil }.count) * scaled(Self.gapHeight)
        let sections = CGFloat(rows.filter { $0.section != nil }.count) * scaled(Self.sectionHeight)
        return Int((panelHeight - scaled(Self.headerHeight) - 1 - gaps - sections) / scaled(Self.rowHeight))
    }

    /// Rows in two halves, text and address (the links of `l`).
    private var halves: Bool { kind == .links }

    private var title: String {
        switch kind {
        case .accounts: L("Account")
        // A verb, as the other blocks of the bar ("Attributes" before).
        case .attributes: L("Filter")
        case .attributeValue(let field): field.title
        // The widest search: words anywhere, addresses included.
        case .search: L("Search everywhere")
        case .links: L("Links")
        case .tag: L("Tag")
        case .group: L("Group")
        // The languages of "Translate…": the prompt's name.
        case .ai: controller.aiVariantsOf?.label ?? L("AI")
        case .rename(.tag, _, _): L("Rename the tag")
        case .rename(.group, _, _): L("Rename the group")
        // Other Macs share the settings of its account: they see the
        // title too (`ui.md`, "Titre privé d'une conversation").
        case .retitle(let id, _, _):
            controller.retitleSeenElsewhere(id) ? L("Private title, seen by the others who share this mailbox") : L("Private title")
        case .themes: L("Theme")
        case .palettes: L("Color Palette")
        case .commands: CommandPalette.title(for: controller.commandPaletteLevel)
        }
    }

    private var emptyText: String {
        switch kind {
        case .links: L("No link or attachment in this mail")
        case .tag, .group: L("Type a name")
        case .accounts: L("No account")
        case .attributes: L("No attribute")
        case .ai: L("No AI prompt matches")
        case .themes: L("No theme")
        case .palettes: L("No palette")
        case .commands: L("No command matches")
        case .rename: controller.pickerQuery.trimmingCharacters(in: .whitespaces).isEmpty ? L("Type a name") : ""
        // Nothing to do: the text typed is the title in effect.
        case .retitle: L("Type a title")
        // The value panels: the input line shows the hint while nothing is
        // typed; text that gives no row (a date that is none) shows it
        // here instead.
        case .attributeValue, .search: controller.pickerQuery.isEmpty ? "" : controller.pickerHint(kind) ?? ""
        }
    }
}

// MARK: - Screens

/// Generic full-window list with a title line.
private struct ScreenList<Row: View>: View {
    let title: String
    let hint: String
    let count: Int
    let index: Int
    /// Called with the row's position when it is clicked.
    let onClick: (Int) -> Void
    /// Called with the row's position when it comes into view: the wheel
    /// reaches the end of what is loaded without moving the cursor.
    var onRowAppear: (Int) -> Void = { _ in }
    /// Called with the height of the list: `ctrl-d` moves by half of what
    /// fits in it.
    var onHeight: (CGFloat) -> Void = { _ in }
    @ViewBuilder let row: (Int) -> Row

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(title).font(.interface(13, weight: .bold))
                Text(hint).foregroundStyle(Palette.muted)
                Spacer()
            }
            .padding(.horizontal, 10)
            .frame(height: scaled(26))
            Palette.separator.frame(height: 1)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(0..<count, id: \.self) { i in
                            row(i)
                                .padding(.horizontal, 10)
                                .frame(height: Look.rowHeight)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .rowFill(i == index ? Palette.cursor : nil, index: i)
                                .contentShape(Rectangle())
                                .onTapGesture { onClick(i) }
                                .uiTarget("screen-\(i)")
                                .id(i)
                                .onAppear { onRowAppear(i) }
                        }
                    }
                }
                .scrollIndicators(Look.scrollIndicators)
                .onChange(of: index) { _, i in proxy.scrollTo(i) }
                .onGeometryChange(for: CGFloat.self, of: { $0.size.height }, action: onHeight)
            }
        }
    }
}

private struct ContactsScreen: View {
    let controller: InterfaceController

    var body: some View {
        ScreenList(
            title: L("Contacts"),
            hint: L("%@ filter · %@: decision · %@: domain decision · %@: human or robot · %@: their mails · esc: back",
                    controller.screenKey(.contactsFilter), controller.screenKey(.contactsDecideAddress),
                    controller.screenKey(.contactsDecideDomain), controller.screenKey(.contactsSenderKind),
                    controller.screenKey(.screenOpen)),
            count: controller.contacts.count, index: controller.screenIndex,
            onClick: { controller.clickScreenRow($0) },
            onRowAppear: { controller.screenRowAppeared($0) },
            onHeight: { controller.screenHeightChanged($0) }
        ) { i in
            let c = controller.contacts[i]
            // The row of the cursor on a fill of the accent (regular): its
            // texts white (`Look.ink`).
            let on = i == controller.screenIndex
            HStack(spacing: 8) {
                Text(c.addr).foregroundStyle(Look.ink(Palette.text, selected: on)).frame(width: scaled(300), alignment: .leading)
                Text(c.name ?? "").foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                    .frame(width: scaled(200), alignment: .leading)
                // The address's decision, or the domain's (marked "@"),
                // which applies when the address has none.
                if let own = c.screeningTarget {
                    Text(controller.model.folderNames.name(own)).foregroundStyle(Look.ink(Palette.text, selected: on))
                        .frame(width: scaled(110), alignment: .leading)
                } else {
                    Text(c.domainTarget.map { "@" + controller.model.folderNames.name($0) } ?? "")
                        .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                        .frame(width: scaled(110), alignment: .leading)
                }
                // Human or robot; a choice of the user is marked "*".
                Text(c.originLabel).foregroundStyle(c.forced ? Look.ink(Palette.text, selected: on)
                                                             : Look.ink(Palette.muted, selected: on, faint: true))
                    .frame(width: scaled(80), alignment: .leading)
                Text("\(c.messageCount)").foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                    .frame(width: scaled(60), alignment: .trailing)
                Text(c.groups.map { "@" + $0 }.joined(separator: " ")).foregroundStyle(Look.ink(Palette.accentText, selected: on))
            }
            .lineLimit(1)
        }
    }
}

private struct HistoryScreen: View {
    let controller: InterfaceController

    var body: some View {
        // Read once: the rows are worked out from the groups and their lines.
        let rows = controller.historyRows
        let open = controller.screenKey(.screenOpen), read = controller.screenKey(.historyToggleRead)
        let who = controller.screenKey(.historyFilterSource)
        ScreenList(
            title: L("History"),
            hint: controller.historyIncludesRead
                ? L("%@: open or unfold · %@: hide read mails · %@: who did it · esc: back", open, read, who)
                : L("%@: open or unfold · %@: show read mails · %@: who did it · esc: back", open, read, who),
            count: rows.count, index: controller.screenIndex,
            onClick: { controller.clickScreenRow($0) },
            onRowAppear: { controller.screenRowAppeared($0) },
            onHeight: { controller.screenHeightChanged($0) }
        ) { i in
            HistoryRow(row: rows[i], names: controller.model.folderNames, selected: i == controller.screenIndex)
        }
    }
}

/// When, who, about what, the verb and what qualifies it. The subject takes
/// the room left: it is what tells two rows apart.
private struct HistoryRow: View {
    let row: HistoryDisplay.Row
    /// The names of the folders a move went to (`FolderNames`).
    let names: FolderNames
    /// The row of the cursor: on a fill of the accent (regular), its texts
    /// white (`Look.ink`).
    var selected = false

    var body: some View {
        let g = row.group
        let action = HistoryDisplay.action(g, names: names)
        let text = Look.ink(Palette.text, selected: selected)
        let muted = Look.ink(Palette.muted, selected: selected, faint: true)
        HStack(spacing: 8) {
            Text(Format.historyDate(g.date)).foregroundStyle(muted).frame(width: scaled(112), alignment: .leading)
            Text(HistoryDisplay.who(g)).foregroundStyle(Look.ink(Palette.accentText, selected: selected))
                .frame(width: scaled(84), alignment: .leading)
            HStack(spacing: scaled(5)) {
                if g.count > 1 {
                    Text(verbatim: row.isUnfolded ? "▾" : "▸").foregroundStyle(muted)
                }
                Text(HistoryDisplay.title(g)).foregroundStyle(text).truncationMode(.tail)
                if g.count > 1 {
                    Text(verbatim: "+\(g.count - 1)").foregroundStyle(muted).fixedSize()
                }
            }
            .padding(.leading, row.isDetail ? scaled(16) : 0)
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(action.verb).foregroundStyle(text).frame(width: scaled(104), alignment: .leading)
            Text(action.detail).foregroundStyle(muted).frame(width: scaled(190), alignment: .leading)
        }
        .lineLimit(1)
    }
}

/// Tags or groups: a name and a count per row.
private struct NamesScreen: View {
    let controller: InterfaceController
    let title: String
    let rows: [(String, String)]

    var body: some View {
        ScreenList(
            title: title,
            hint: L("%@: their mails · %@: rename · %@: delete · esc: back", controller.screenKey(.screenOpen),
                    controller.screenKey(.labelRename), controller.screenKey(.labelDelete)), count: rows.count, index: controller.screenIndex,
            onClick: { controller.clickScreenRow($0) },
            onHeight: { controller.screenHeightChanged($0) }
        ) { i in
            // The row of the cursor on a fill of the accent: white.
            let on = i == controller.screenIndex
            HStack(spacing: 8) {
                Text(rows[i].0).foregroundStyle(Look.ink(Palette.text, selected: on)).frame(width: scaled(260), alignment: .leading)
                Text(rows[i].1).foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
            }
        }
    }
}
