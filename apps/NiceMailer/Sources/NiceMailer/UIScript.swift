import AppKit
import WebKit
import SwiftUI

/// Scripted UI testing of the geek theme (see `UITests/README.md`).
///
/// When `NICEMAILER_UI_SCRIPT` names a script file, the app plays it: it
/// sends simulated keys and mouse clicks to its own window and checks the
/// resulting state, then quits with status 0 (all checks passed) or 1.
///
/// The app then stays out of the user's way:
/// - it never becomes the active app (no Dock icon, no keyboard focus), so
///   the user's typing keeps going to their own app;
/// - its window is transparent and moved off screen;
/// - it uses preferences of its own, empty at the start (`AppDefaults`);
/// - exports go to the `ui.export_directory` of the scenario's own
///   `config.toml` (scripts/ui_test.py), never to ~/Downloads.
///
/// Events are delivered with `NSApp.sendEvent` / `NSWindow.sendEvent`: they
/// go through the same path as real ones (the key monitor, SwiftUI's
/// gestures), which is what the script is meant to check.
@MainActor
enum UIScript {
    /// The script file, if UI script mode is on: a debug build only
    /// (`DevEnvironment`), never a release.
    /// Swift note: `nonisolated` lets any thread read these constants;
    /// the rest of the type is tied to the main thread (`@MainActor`).
    nonisolated static let path: String? = DevEnvironment.value("NICEMAILER_UI_SCRIPT")
    nonisolated static var isActive: Bool { path != nil }
    /// Where results and snapshots go.
    nonisolated static let outDir: URL = URL(fileURLWithPath: DevEnvironment.value("NICEMAILER_UI_OUT")
        ?? NSTemporaryDirectory() + "nicemailer-ui")

    /// Frames of the clickable rows, in window coordinates (bottom-left
    /// origin), recorded by `.uiTarget(_:)` while the script runs.
    static var frames: [String: CGRect] = [:]
    /// The view that last recorded each target of the Preferences
    /// (`UITargetRecorder`): only that one takes it away as it disappears.
    static var frameOwners: [String: UUID] = [:]
    /// The fit the status bar or toolbar is drawn in (`BarFit` / `ToolbarFit`):
    /// `full`, `tight` or `icons`.
    static var statusFit = ""
    /// The Regular toolbar element currently hovered by the pointer (`folder`,
    /// `account`, `attributes`, `v`, `m`, `s`, `ai`, `help`, `target-<role>`,
    /// `chip-<id>`), or empty when none is hovered.
    static var hoveredToolbar = ""
    /// Baseline `toolbar_nav_x` recorded on first check in Regular, so a UI
    /// script can verify Account, Filter and Show never shift across folders,
    /// filter chips or status messages without hardcoding font pixel widths.
    static var baselineToolbarNavX: (revision: Int, value: String)? = nil
    /// What the HTML reader shows (text, font loaded, font family), set
    /// when a page finishes loading.
    static var html: [String: String] = [:]
    /// Text shown by the text reader, and its number of `nm:` links.
    static var readerText = ""
    static var readerLinks = 0
    /// Frames of messages in the text reader (`layout.message_cards`).
    static var readerCards = 0
    /// Attachment tiles drawn by the text reader.
    static var readerAttachments = 0
    /// Remote images the current HTML page may load (`HTMLReader`).
    static var remoteImagesAllowed = 0
    /// Remote images handed to the web view since launch
    /// (`RemoteImageLoader`).
    static var remoteImagesShown = 0
    /// Embedded images (`cid:`) served to the HTML reader.
    static var inlineImagesShown = 0
    /// Previews of attachments the reader's page was given (`nm-preview:`).
    static var previewsShown = 0
    /// Dark Reader in the HTML page (`DarkMode`): `on`, `off` (light
    /// theme), `absent` (not needed); and the requests it asked for.
    static var darkReader = ""
    static var darkReaderFetches = ""
    /// Requests that reached the "network" since launch: in UI script mode
    /// a local stand-in that answers every request with a small PNG
    /// (`UIScriptImageProtocol`); nothing leaves the machine.
    static var remoteRequests = 0
    /// Name of the last attachment the app would have opened: in UI script
    /// mode nothing is opened, so as not to launch Preview or Word on the
    /// user's screen.
    static var openedFile = ""
    /// The app `mailto:` links open, as the scenario's stand-in for macOS
    /// says (`DefaultMailApp`): the Mac's own setting is never read nor
    /// changed. `defaultmail refuse` makes the next request refused, as by
    /// the user in macOS's dialog.
    static var defaultMailApp = "com.apple.mail"
    static var refusesDefaultMailApp = false
    /// The `tel:` URLs whose call the app would have confirmed
    /// (`CallConfirmation`): in UI script mode no notification is touched
    /// and no call is placed.
    static var confirmedCalls: [String] = []
    /// The notifications the app would have posted for AI agents' requests
    /// to send (`SendConfirmation`), by subject: none reaches the user's
    /// Notification Center in a scenario.
    static var notifications: [String] = []
    /// What the open panel of ⇧⌘A answers (`files`).
    static var chosenFiles: [URL] = []
    /// The maintenance the core of the scenario plays (`maintenance`), what
    /// the app's probe answers; and the status before it, given back by
    /// `maintenance off` without reconnecting.
    static var scriptedMaintenance: CoreMaintenance?
    /// The error `get_thread` answers in the scenario (`fail get_thread
    /// <message>`), nil once `fail off`: a conversation the core cannot
    /// read, as a bug of the core once made one (`AppModel.threadFailure`).
    static var failingThread: String?
    static var statusBeforeMaintenance: AppModel.Status?
    /// The restarts of the core the app asked for in the scenario
    /// (`refuse`): counted, never made.
    static var coreRestarts = 0
    /// Lines of the reader's title line, 1 or 2 (`ReaderTitleBar`).
    static var titleLines = 0
    /// The controls of the reader's title line, in the order shown
    /// (`reader.title_actions` filtered by what the mail offers).
    static var readerTitleActions: [String]?
    /// The web views made for the reader, and the pages they showed whole:
    /// the reader follows the cursor in one view (`web_views`, `web_pages`).
    static var webViews = 0, webPages = 0
    /// The button back to the list is on screen (`reader_back`).
    static var readerBack = false
    /// How the buttons of the reader's title line are drawn: `shown`,
    /// `dimmed` or `hidden` (`title_buttons`,
    /// `reader.title_button_visibility`).
    static var titleButtons = "shown"
    /// The choices of the theme editor drawn as a pop-up menu, their
    /// segments too wide for the row (`ChoiceControl`,
    /// `prefs_theme_menu_choices`).
    static var themeMenuChoices: Set<String> = []
    /// The sections of the theme editor unfolded, whose rows are made
    /// (`ThemeSectionView`, `prefs_theme_unfolded`).
    static var themeUnfolded: Set<String> = []
    /// What the big line of the reader's title says: the subject, or the
    /// private title when `reader.title_text` is `private_title`
    /// (`reader_main_title`).
    static var readerMainTitle = ""
    /// The commands of the reply show their keys alone, the line being too
    /// narrow for their words (`compose_commands_compact`).
    static var composeCommandsCompact = false
    /// Whether the rows of the list have room for the account after the
    /// folder in "Everything" (`RowLayout.showsAccount`), at the width the
    /// list was last given.
    static var rowFolderWithAccount = false
    /// The list last drawn in the window (mails, files, contacts…), for `rows_shown` and the
    /// check of each `snap` (`Runner.listProblem`).
    static weak var rowTable: RowTableView?
    /// During `bench`: the list does not note where its rows are, work that
    /// only the scripts need and that would count in the time of a key.
    static var measuring = false
    /// Titles of the help's groups, column by column (`HelpPanel`).
    static var helpColumns: [[String]] = []
    /// Width of the open picker panel, in points (`PickerPopup.width`).
    static var pickerWidth: CGFloat = 0
    /// Rows of the open picker that fit without scrolling (`PickerPopup`).
    static var pickerVisibleRows = 0
    /// Times ⌃⌘F asked for full screen (never applied in UI script mode).
    static var fullScreenToggles = 0
    /// The mailbox folders "Change Mailbox…" switched to, in order
    /// (`mailbox`): the switch itself is never made in UI script mode, which
    /// must not change the user's mailbox nor restart a core.
    static var mailboxesSwitched: [String] = []
    /// Measures again where the text reader's links and tiles are, in the
    /// window (`TextReader`): before a click on one of them.
    static var remeasureReader: (() -> Void)?
    /// Re-queries the HTML reader's layout (`HTMLReader.Coordinator`): used
    /// after a live window resize or zoom to check frame fitting without
    /// reloading the page.
    static var remeasureHTML: (() -> Void)?

    private static var started = false
    /// The test window and its model, kept alive while the script runs.
    private static var window: NSWindow?
    private static var model: AppModel?

    /// Creates the window of UI script mode: the geek interface in a plain
    /// AppKit window that is never made key nor brought to the front, out of
    /// sight.
    static func openWindow() {
        // The SwiftUI WindowGroup still opens an (empty) window: close it.
        for w in NSApp.windows { w.close() }
        ScriptWindow.followScriptPointer()
        let model = AppModel()
        model.startUnified = true
        let host = NSHostingView(rootView: RootView().environment(model))
        // Borderless: the content fills the window (no title bar to offset
        // coordinates), and macOS lets it sit entirely off screen.
        let w = ScriptWindow(contentRect: NSRect(x: -30_000, y: -30_000, width: 1400, height: 900),
                             styleMask: [.borderless], backing: .buffered, defer: false)
        w.contentView = host
        w.isReleasedWhenClosed = false
        w.alphaValue = 0
        w.orderFrontRegardless()
        self.window = w
        self.model = model
        Task { await model.connect() }
    }

    /// Starts the script once the geek window exists.
    static func start(model: AppModel, controller: InterfaceController) {
        guard let path, !started else { return }
        started = true
        // Opening a file would launch an app on the user's screen: only
        // record its name. Same for Help > NiceMailer Help (`OnlineHelp`).
        model.openFile = { openedFile = $0.isFileURL ? $0.lastPathComponent : $0.absoluteString }
        OnlineHelp.open = { openedFile = $0.absoluteString }
        // Confirming a call would drive the user's notifications and call
        // through their iPhone: the URL is opened (recorded, above) and the
        // confirmation only recorded.
        model.confirmCall = { url, open in
            open()
            confirmedCalls.append(url.absoluteString)
            return .confirmed
        }
        // Making NiceMailer the default mail app would change the Mac's
        // setting: a stand-in answers instead (`defaultmail`).
        DefaultMailApp.available = { true }
        DefaultMailApp.ownIdentifier = { "eu.nicemailer.NiceMailer" }
        DefaultMailApp.current = { UIScript.defaultMailApp }
        DefaultMailApp.set = {
            if UIScript.refusesDefaultMailApp { throw CocoaError(.userCancelled) }
            UIScript.defaultMailApp = "eu.nicemailer.NiceMailer"
        }
        // ⇧⌘A would show the open panel: the scenario names the files
        // (`files`), taken from `UITests/fixtures/files`.
        model.chooseFiles = { UIScript.chosenFiles }
        // ⌘V reads a private pasteboard filled by `clipboard`: the user's
        // clipboard is never read nor overwritten.
        controller.pasteboard = UIScript.privatePasteboard
        // Full screen would take the user's screen: only counted.
        controller.toggleFullScreen = { fullScreenToggles += 1 }
        // Switching the mailbox would write the user's choice file and
        // restart a core: only recorded, by folder name.
        model.switchMailboxOverride = { url in mailboxesSwitched.append(url.lastPathComponent) }
        Task { @MainActor in
            let runner = Runner(model: model, controller: controller)
            let failures = await runner.run(path: path)
            exit(failures == 0 ? 0 : 1)
        }
    }

    static var testWindow: NSWindow? { window }


    // MARK: Preferences

    /// The Preferences window, while a scenario has it open (`preferences`):
    /// a second off-screen window, like the first. Keys, clicks, `snap` and
    /// `resize` go to it while it is open.
    static private(set) var preferencesWindow: NSWindow?
    /// The objects of its accounts pane, once it appeared
    /// (`preferencesOpened`), for `Runner.state()`.
    static private(set) weak var preferencesList: AccountsList?
    static private(set) weak var preferencesSetup: AccountSetup?
    /// The stand-in that answers the creation methods (`UIScriptSetupCore`).
    static private(set) var setupCore: UIScriptSetupCore?

    /// Called by `AccountsPane` when it appears (does nothing outside UI
    /// script mode).
    static func preferencesOpened(list: AccountsList, setup: AccountSetup) {
        guard isActive else { return }
        setup.availableDiskBytes = { 142_300_000_000 }
        preferencesList = list
        preferencesSetup = setup
    }

    /// The model of the AI tab, once it appeared.
    static private(set) weak var preferencesAI: AISettings?

    /// Called by `AIPane` when it appears.
    static func preferencesAIOpened(_ s: AISettings) {
        guard isActive else { return }
        preferencesAI = s
    }

    /// The pasteboard of a scenario: its own, never the user's (the state
    /// `pasteboard` reads it). The main window and the Settings share it.
    static var privatePasteboard: NSPasteboard {
        NSPasteboard(name: NSPasteboard.Name("NiceMailer-UIScript-\(ProcessInfo.processInfo.processIdentifier)"))
    }

    /// The model of the agents in the AI tab, once it appeared.
    static private(set) weak var preferencesAgents: AgentsSettings?

    /// Called by `AIPane` when it appears.
    static func preferencesAgentsOpened(_ s: AgentsSettings) {
        guard isActive else { return }
        preferencesAgents = s
    }

    /// The model of the Folders tab, once it appeared.
    static private(set) weak var preferencesFolders: FoldersSettings?

    /// Called by `FoldersPane` when it appears.
    static func preferencesFoldersOpened(_ s: FoldersSettings) {
        guard isActive else { return }
        preferencesFolders = s
    }

    /// The model of the Appearance tab, once it appeared.
    static private(set) weak var preferencesAppearance: ThemeEditor?

    /// Called by `AppearancePane` when it appears.
    static func preferencesAppearanceOpened(_ e: ThemeEditor) {
        guard isActive else { return }
        preferencesAppearance = e
    }

    /// The model of the Shortcuts tab, once it appeared.
    static private(set) weak var preferencesShortcuts: ShortcutsModel?

    /// Called by `ShortcutsPane` once it has read the keymap.
    static func preferencesShortcutsOpened(_ s: ShortcutsModel) {
        guard isActive else { return }
        preferencesShortcuts = s
    }

    /// The name of a tab in `prefs_tab`.
    static func tabName(_ tab: PreferencesTab) -> String {
        switch tab {
        case .accounts: "accounts"
        case .ai: "ai"
        case .folders: "folders"
        case .appearance: "appearance"
        case .shortcuts: "shortcuts"
        }
    }

    /// The organizing of an account only looked at, once asked for.
    static private(set) weak var preferencesActivation: AccountActivation?

    /// Called by `AccountsPane` on "Organize…".
    static func preferencesActivationOpened(_ a: AccountActivation) {
        guard isActive else { return }
        preferencesActivation = a
    }

    /// The account settings editor of the selected account, while shown.
    static private(set) weak var preferencesSettings: AccountSettingsEdit?

    /// Called by the page of an editable account (`accounts.toml`).
    static func preferencesSettingsShown(_ s: AccountSettingsEdit) {
        guard isActive else { return }
        preferencesSettings = s
    }

    /// The addresses of the account selected, while its page shows them.
    static private(set) weak var preferencesAddresses: AccountAddressesEdit?

    /// Called by the page of an account whose addresses can be edited.
    static func preferencesAddressesShown(_ a: AccountAddressesEdit) {
        guard isActive else { return }
        preferencesAddresses = a
    }

    /// The shared settings of the account selected, while its page shows
    /// them.
    static private(set) weak var preferencesSharing: AccountSharing?

    /// Called by the page of an account that can share its settings.
    static func preferencesSharingShown(_ s: AccountSharing) {
        guard isActive else { return }
        preferencesSharing = s
    }

    /// The new password of the account selected, while its page is shown.
    static private(set) weak var preferencesPassword: AccountPassword?

    /// Called by the page of an account that takes a password.
    static func preferencesPasswordShown(_ p: AccountPassword) {
        guard isActive else { return }
        preferencesPassword = p
    }

    /// The correspondents helper of the active account selected, while shown.
    static private(set) weak var preferencesCorrespondents: AccountCorrespondents?

    /// Called by the page of an active account that offers accepting Sent
    /// correspondents.
    static func preferencesCorrespondentsShown(_ c: AccountCorrespondents) {
        guard isActive else { return }
        preferencesCorrespondents = c
    }

    /// The synchronization status sheet currently open in Preferences, if any.
    static private(set) weak var preferencesSyncStatus: AccountSyncStatusModel?

    /// Called when the synchronization status sheet opens or closes.
    static func preferencesSyncStatusShown(_ s: AccountSyncStatusModel?) {
        guard isActive else { return }
        preferencesSyncStatus = s
    }

    /// Opens the Preferences as the app menu's "Settings…" would, on the
    /// script's model, with the creation methods answered by
    /// `UIScriptSetupCore`: no mail server, no DNS, nothing written.
    static func openPreferences() {
        guard preferencesWindow == nil, let model, let core = model.core else { return }
        let fake = UIScriptSetupCore(real: core)
        setupCore = fake
        model.accountsCoreOverride = fake
        let host = NSHostingView(rootView: PreferencesView().environment(model))
        // Taller than a tab's least height (`PreferencesWindow.minHeight`):
        // the tabs' bar above it, as in the window of the `Settings` scene.
        let w = ScriptWindow(contentRect: NSRect(x: -30_000, y: -32_000, width: PreferencesWindow.width(for: model.preferencesTab),
                                                 height: PreferencesWindow.minHeight(for: model.preferencesTab) + 60),
                             styleMask: [.borderless], backing: .buffered, defer: false)
        w.contentView = host
        w.isReleasedWhenClosed = false
        w.alphaValue = 0
        w.orderFrontRegardless()
        preferencesWindow = w
    }

    static func closePreferences() {
        preferencesWindow?.close()
        preferencesWindow = nil
        frames = frames.filter { !$0.key.hasPrefix("prefs-") }
    }

    /// Records the frame of a clickable row (see `View.uiTarget`). The
    /// rows of the Preferences (`prefs-…`) are in their own window.
    ///
    /// `revision`: the theme the view was drawn in. A view of the previous
    /// theme, still laid out while the window is rebuilt in the new one,
    /// would record a place where nothing is any more: it is ignored.
    ///
    /// `barType`: the command of the window the view belongs to (the status
    /// bar or the toolbar, `window.bar_type`); a view of the other one, on
    /// its way out, is ignored too.
    static func record(_ id: String, _ globalFrame: CGRect, revision: Int? = nil, barType: String? = nil) {
        if let revision, revision != ThemeStore.shared.revision { return }
        if let barType, barType != ThemeStore.shared.current.window.barType { return }
        let w = id.hasPrefix("prefs-") ? preferencesWindow
            : id.hasPrefix("confirm-") ? SendConfirmationWindows.shared.first : window
        guard let content = w?.contentView else { return }
        // SwiftUI's global space has its origin at the top-left of the
        // window content; AppKit events use the bottom-left corner.
        frames[id] = CGRect(
            x: globalFrame.minX, y: content.bounds.height - globalFrame.maxY,
            width: globalFrame.width, height: globalFrame.height)
    }
}

extension UIScript {
    /// The frames of the "···" lines of the HTML reader (`html-gap:0`…),
    /// from what the page measured: CSS pixels from its top-left corner,
    /// which the zoom makes points.
    @MainActor
    static func recordHTMLGaps(in web: WKWebView) {
        for key in frames.keys where key.hasPrefix("html-gap-") { frames[key] = nil }
        for (i, gap) in (html["gaps"] ?? "").split(separator: ";").enumerated() {
            let n = gap.split(separator: ",").compactMap { Double($0) }.map { CGFloat($0) * web.pageZoom }
            guard n.count == 4 else { continue }
            let y = web.isFlipped ? n[1] : web.bounds.height - n[1] - n[3]
            frames["html-gap-\(i)"] = web.convert(CGRect(x: n[0], y: y, width: n[2], height: n[3]), to: nil)
        }
    }

    /// The reader's title line, as laid out: from its left edge to the
    /// subject, and from the controls to its right edge, in points.
    /// The title line takes the reader's whole width (`ReaderTitleBar`).
    @MainActor
    static func readerTitleColumn() -> (left: CGFloat, right: CGFloat)? {
        guard let bar = frames["reader-title"], let subject = frames["reader-subject"],
              let controls = frames["reader-title-controls"] else { return nil }
        return (subject.minX - bar.minX, bar.maxX - controls.maxX)
    }

    /// The column of the mail's text, as laid out, from the edges of the
    /// reader's title line (the reader's width): the text view's inset in
    /// text, the page's body in HTML (measured by WebKit, `column` of
    /// `UIScript.html`).
    @MainActor
    static func readerColumn(_ controller: InterfaceController) -> (left: CGFloat, right: CGFloat)? {
        guard let bar = frames["reader-title"] else { return nil }
        if controller.model.bodyFormat == "text" {
            guard let scroll = controller.readerScroll, scroll.window != nil,
                  let text = scroll.documentView as? NSTextView else { return nil }
            // Window coordinates, as the frames of the UI targets (same x).
            let frame = scroll.convert(scroll.bounds, to: nil)
            let inset = text.textContainerInset.width + (text.textContainer?.lineFragmentPadding ?? 0)
            let left = frame.minX + inset
            let right = frame.minX + scroll.contentSize.width - inset
            return (left - bar.minX, bar.maxX - right)
        }
        guard let web = controller.readerWeb, web.window != nil, let column = html["column"] else { return nil }
        let parts = column.split(separator: ",").compactMap { Double($0) }
        guard parts.count == 2 else { return nil }
        let frame = web.convert(web.bounds, to: nil)
        // CSS pixels, which the page's zoom makes points.
        let left = frame.minX + parts[0] * web.pageZoom
        let right = frame.maxX - parts[1] * web.pageZoom
        return (left - bar.minX, bar.maxX - right)
    }
}

extension UIScript {
    /// The pop-up menus a scenario can choose in (`select`), by target:
    /// the titles of their items, and what choosing one does.
    @MainActor static var pickers: [String: (titles: [String], choose: (Int) -> Void)] = [:]
}

extension View {
    /// Declares a pop-up menu to the UI script under `id`, with the titles
    /// of its items and what choosing one does: the script's `select`
    /// chooses without opening the menu. Does nothing outside UI script
    /// mode.
    @ViewBuilder func uiPicker(_ id: String, titles: [String], choose: @escaping (Int) -> Void) -> some View {
        if UIScript.isActive {
            uiTarget(id)
                .onAppear { UIScript.pickers[id] = (titles, choose) }
                .onChange(of: titles) { _, new in UIScript.pickers[id] = (new, choose) }
                .onDisappear { UIScript.pickers[id] = nil }
        } else {
            self
        }
    }

    /// Makes the view clickable by the UI script under `id`. Does nothing
    /// outside UI script mode, so normal use pays no cost.
    @ViewBuilder func uiTarget(_ id: String, barType: String? = nil) -> some View {
        if UIScript.isActive {
            modifier(UITargetRecorder(id: id, barType: barType))
        } else {
            self
        }
    }
}

extension EnvironmentValues {
    /// Whether `uiTarget` records where its view is: not in the preview of
    /// Settings > Appearance (`ThemePreviewRenderer`), which draws the
    /// main window's views elsewhere, at another size. Their frames would
    /// replace those of the real window, and a script would click there.
    ///
    /// Swift note: `@Entry` declares a value of the environment with its
    /// default; a view sets it for everything under it with
    /// `.environment(\.recordsUITargets, false)`.
    @Entry var recordsUITargets = true
}

/// What `uiTarget` adds in UI script mode: the frame of its view, recorded
/// as it appears and moves.
private struct UITargetRecorder: ViewModifier {
    let id: String
    let barType: String?
    @Environment(\.recordsUITargets) private var records
    /// This view, among those that record the same target: when one view
    /// replaces another (a color turned from one form to another), the
    /// new one appears before the old one goes, which must not take the
    /// new one's frame away with it.
    @State private var token = UUID()

    func body(content: Content) -> some View {
        if records {
            let revision = ThemeStore.shared.revision
            content.background(GeometryReader { geo in
                Color.clear
                    .onAppear {
                        UIScript.frameOwners[id] = token
                        UIScript.record(id, geo.frame(in: .global), revision: revision, barType: barType)
                    }
                    .onChange(of: geo.frame(in: .global)) { _, f in UIScript.record(id, f, revision: revision, barType: barType) }
                    // A section of the Preferences that goes away takes
                    // its targets with it: a frame left behind would be
                    // found under the field now at its place (`prefs_focus`).
                    // The main window keeps its frames as before (a list's
                    // rows leave and come back as it scrolls).
                    .onDisappear {
                        guard id.hasPrefix("prefs-"), UIScript.frameOwners[id] == token else { return }
                        UIScript.frames[id] = nil
                        UIScript.frameOwners[id] = nil
                    }
            })
        } else {
            content
        }
    }
}

/// Plays a script. One command per line; `#` starts a comment.
///
/// | Command | Effect |
/// | --- | --- |
/// | `key K` | one key: a character, or `esc` `ret` `del` `up` `down` `space` `shift-space` `shift-up` `shift-down` `cmd-ret` `shift-cmd-ret`, or `ctrl-X` / `cmd-X` |
/// | `type TEXT` | each character of TEXT as a key |
/// | `agents ACTION` | `repair`: what each launch does to Claude Desktop's entry |
/// | `url URL` | a URL given by macOS, as a link clicked in another app (`mailto:…`, a deep link) |
/// | `defaultmail [refuse]` | the menu item "Make NiceMailer the Default Mail App…", accepted or refused |
/// | `clipboard TEXT` | puts TEXT (`\n` for a line break) on the pasteboard ⌘V reads |
/// | `click TARGET [cmd] [shift]` | a mouse click on a row |
/// | `dblclick TARGET` | two clicks |
/// | `resize WxH` | window size |
/// | `snap NAME` | PNG of the window in the output directory |
/// | `wait MS` | pause |
/// | `expect FIELD OP VALUE` | check the state (`=`, `!=`, `~` contains, `!~` does not contain, `>`, `<`), waiting up to 5 s |
///
/// Targets: `thread:N` (N-th row of the list), `picker:N`,
/// `screen:N`, `folder:NAME` (folder of the current view), `attachment:N` (N-th attachment tile of the text reader), `reader-link:N` (N-th header or
/// "···" line of the reader), `reader-book:N` (N-th address book icon of the
/// text reader), `preview:N` (N-th preview of the images mode, in the HTML
/// reader).
@MainActor
private final class Runner {
    let model: AppModel
    let controller: InterfaceController
    var failures = 0
    var log: [String] = []

    init(model: AppModel, controller: InterfaceController) {
        self.model = model
        self.controller = controller
    }

    /// Where keys, clicks and snapshots go: the Preferences while they are
    /// open, else the main window.
    var window: NSWindow? { forcedWindow ?? UIScript.preferencesWindow ?? UIScript.testWindow }
    /// The window of the click being played, when it is not the current
    /// one: a confirmation of an agent's sending (`confirm:send`).
    var forcedWindow: NSWindow?
    /// The AI agent a scenario plays (`agentsend`): a client `mcp` of the
    /// scenario's core, as `nicemailer-mcp` is one, and its last request.
    var agent: CoreClient?
    var agentRequest: Int?
    var agentOutcome = ""

    func run(path: String) async -> Int {
        try? FileManager.default.createDirectory(at: UIScript.outDir, withIntermediateDirectories: true)
        // Wait for the first list to load.
        _ = await waitUntil(seconds: 10) { self.model.threads.count > 0 }
        let lines = (try? String(contentsOfFile: path, encoding: .utf8))?.components(separatedBy: .newlines) ?? []
        for (n, raw) in lines.enumerated() {
            let line = raw.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first
                .map { $0.trimmingCharacters(in: .whitespaces) } ?? ""
            if line.isEmpty { continue }
            // Checks in a row change nothing between them: no wait. Any
            // other command finds the app at rest, whatever came before it.
            let isCheck = line.hasPrefix("expect ")
            if !isCheck { hovered = nil }
            let began = Date()
            let command = line.prefix { $0 != " " }
            if !(isCheck && lastCommand == "expect") { await settle() }
            lastCommand = String(command)
            await execute(line, lineNumber: n + 1)
            slowest.append((Date().timeIntervalSince(began), "\(n + 1): \(line)"))
        }
        // Where the time goes, for whoever makes a scenario faster.
        for (seconds, line) in slowest.sorted(by: { $0.0 > $1.0 }).prefix(8) where seconds > 0.3 {
            log.append(String(format: "slow %.1f s, ", seconds) + line)
        }
        log.append(failures == 0 ? "OK" : "FAILED: \(failures)")
        try? log.joined(separator: "\n").write(to: UIScript.outDir.appendingPathComponent("result.txt"),
                                               atomically: true, encoding: .utf8)
        FileHandle.standardError.write((log.joined(separator: "\n") + "\n").data(using: .utf8)!)
        return failures
    }

    /// How long each command took, with the wait before it.
    private var slowest: [(Double, String)] = []
    /// The command played last (`key`, `expect`…).
    private var lastCommand = ""

    /// Lets the app finish what the last command started: the answers of
    /// the core, then what SwiftUI draws from them.
    ///
    /// Twice in a row, a few milliseconds apart, no request must be waiting
    /// for the core: an answer often leads to another request (a list, then
    /// the conversation under the cursor). The pause also gives the main
    /// run loop its turn, where SwiftUI applies the changes. At most
    /// 200 ms: a request may last on purpose (the AI, a synchronization),
    /// and the `expect` that follows waits for its end.
    ///
    /// Two things happen where nothing here can see them end, and get a
    /// fixed 60 ms: the editor of a reply handles its keys in another
    /// process (WebKit), and SwiftUI recognizes a click after a delay.
    private func settle() async {
        let pointer = ["click", "dblclick", "hover", "drag", "contextmenu"].contains(lastCommand)
        if pointer || model.composer != nil { try? await Task.sleep(for: .milliseconds(48)) }
        let deadline = Date().addingTimeInterval(0.2)
        var quiet = 0
        while quiet < 2, Date() < deadline {
            try? await Task.sleep(for: .milliseconds(6))
            quiet = ((model.core as? CoreClient)?.pendingCount ?? 0) == 0 ? quiet + 1 : 0
        }
        // The frames a click aims at (`uiTarget`) are recorded by layout.
        window?.contentView?.layoutSubtreeIfNeeded()
    }

    func execute(_ line: String, lineNumber: Int) async {
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        let command = parts[0]
        let arg = parts.count > 1 ? parts[1] : ""
        switch command {
        case "key":
            key(arg)
        case "type":
            for c in arg { key(String(c)) }
        case "openurl":
            // A deep link, as macOS would give it to the app. `clipboard`
            // opens the first `nicemailer://` URL of the private pasteboard
            // (a link copied with `l`).
            var text = arg
            if arg == "clipboard" {
                let copied = controller.pasteboard.string(forType: .string) ?? ""
                text = copied.range(of: #"nicemailer://[^\s)]+"#, options: .regularExpression).map { String(copied[$0]) } ?? copied
            }
            if let url = URL(string: text) { model.openDeepLink(url) }
        case "appearance":
            // Light or dark, for this app only: scenarios and snapshots do
            // not depend on the Mac's setting (`dark`, `light`, `system`).
            NSApp.appearance = arg == "dark" ? NSAppearance(named: .darkAqua)
                : arg == "light" ? NSAppearance(named: .aqua) : nil
        case "addressbook":
            // What macOS would answer for Contacts: `denied`, `unavailable`
            // (a bare executable), `authorized`, `undetermined`. The book
            // is always the scenario's own (`FixtureAddressBook.sample`).
            let access: [String: AddressBookAccess] = [
                "denied": .denied, "unavailable": .unavailable, "authorized": .authorized, "undetermined": .notDetermined,
            ]
            if let book = model.addressBook as? FixtureAddressBook, let value = access[arg] { book.setAccess(value) }
        case "maintenance":
            // `maintenance migration 9 10 9`, `maintenance update`,
            // `maintenance newer_schema 14 13`, `maintenance
            // migration_failed 9 13`: the core of the scenario plays a core
            // in maintenance, as its probe would answer it
            // (`AppModel.waitOutMaintenance`), begun 75 s ago. Changed while
            // the app waits, the next probe shows it. `maintenance off`:
            // the core serves again; the status before it comes back.
            if arg == "off" {
                UIScript.scriptedMaintenance = nil
                try? await Task.sleep(for: .milliseconds(300))
                if let before = UIScript.statusBeforeMaintenance { model.showStatusForScript(before) }
                UIScript.statusBeforeMaintenance = nil
            } else {
                let words = arg.split(separator: " ").map(String.init)
                let n = words.dropFirst().compactMap { Int($0) }
                let m = CoreMaintenance(reason: CoreMaintenance.Reason(rawValue: words.first ?? "") ?? .update,
                                        from: n.first, to: n.dropFirst().first, at: n.dropFirst(2).first,
                                        since: Int(Date().timeIntervalSince1970) - 75,
                                        message: "disque plein")
                let waiting = UIScript.scriptedMaintenance?.isTransient == true
                UIScript.scriptedMaintenance = m
                if UIScript.statusBeforeMaintenance == nil { UIScript.statusBeforeMaintenance = model.status }
                if !waiting {
                    Task { _ = await model.waitOutMaintenance(m, every: .milliseconds(100)) { UIScript.scriptedMaintenance } }
                }
                try? await Task.sleep(for: .milliseconds(300))
            }
        case "refuse":
            // `refuse replaced`, `refuse other`: the next connection finds
            // a core whose signature is refused (`CoreSignature`): ours,
            // still running the program of a version replaced by hand, or
            // another program. The app restarts the first once (counted in
            // `core_restarts`, never made), and shows the error otherwise.
            // `refuse off`: the status before it comes back.
            if arg == "off" {
                if let before = UIScript.statusBeforeMaintenance { model.showStatusForScript(before) }
                UIScript.statusBeforeMaintenance = nil
            } else if arg == "replaced" || arg == "other" {
                if UIScript.statusBeforeMaintenance == nil { UIScript.statusBeforeMaintenance = model.status }
                let refusal = CoreSignature.Refusal(why: "scripted", programReplaced: arg == "replaced",
                                                    program: arg == "other" ? "/Applications/Other.app/Contents/MacOS/other" : nil)
                await model.handleRefusedCore(socket: CoreClient.defaultSocketPath, refusal: refusal, agent: .enabled) {
                    UIScript.coreRestarts += 1
                }
            } else {
                fail(lineNumber, line, "refuse: replaced, other, or off")
                return
            }
        case "fail":
            // `fail get_thread <message>`: the next loads of a conversation
            // fail with this error, until `fail off`. Only `get_thread`:
            // the core of a scenario reads every conversation it has.
            let words = arg.split(separator: " ", maxSplits: 1).map(String.init)
            switch words.first {
            case "off": UIScript.failingThread = nil
            case "get_thread": UIScript.failingThread = words.dropFirst().first ?? "internal error"
            default:
                fail(lineNumber, line, "fail: get_thread <message>, or off")
                return
            }
        case "event":
            // `event SyncProgress {"account_id": 1, …}`: a transient event
            // as the core sends it, handled as the stream would. The core
            // of a scenario has no IMAP server, so it never sends the
            // progress of a synchronization itself.
            let words = arg.split(separator: " ", maxSplits: 1).map(String.init)
            guard let method = words.first,
                  let object = try? JSONSerialization.jsonObject(with: Data((words.dropFirst().first ?? "{}").utf8)) as? [String: Any]
            else {
                fail(lineNumber, line, "event: a method, then its params as a JSON object")
                return
            }
            // Numbered as the core numbers them: the progress of a
            // synchronization and of an AI run has no number (transient,
            // `crates/nm-daemon/src/events.rs`); any other event comes next
            // in order, else the model would take it for a progress and
            // ignore it (an `AccountError`).
            let transient: Set<String> = ["SyncProgress", "AiDelta", "AiProgress"]
            let position = model.nextEventPosition()
            let ev = CoreClient.Event(method: method, epoch: position.epoch,
                                      seq: transient.contains(method) ? nil : position.seq,
                                      params: object.compactMapValues(JSONValue.init))
            // To the waiters of `waitEvent` too (an `OAuthFinished` ends a
            // sign-in in the Preferences), then handled as the stream would.
            (model.core as? CoreClient)?.notifyWaiters(ev)
            // Kept for the Preferences' `list_accounts`, as the real core
            // keeps its workers' errors.
            UIScriptAccountErrors.shared.event(method, object)
            model.handle(ev)
        case "cli":
            // The real CLI of the scenario (`NICEMAILER_CLI`) on the
            // scenario's core, while the app runs: what another client
            // does meanwhile, such as an account added. A word starting
            // with `fixtures/` names a file of `UITests/fixtures`. Waits
            // for the CLI to end; its failure fails the line.
            guard let cli = DevEnvironment.value("NICEMAILER_CLI") else {
                fail(lineNumber, line, "no NICEMAILER_CLI")
                return
            }
            let fixtures = URL(fileURLWithPath: UIScript.path ?? "").deletingLastPathComponent().appendingPathComponent("fixtures")
            let args = arg.split(separator: " ").map { w in
                w.hasPrefix("fixtures/") ? fixtures.appendingPathComponent(String(w.dropFirst("fixtures/".count))).path : String(w)
            }
            // Swift note: `Process` runs another program; waited for on a
            // queue of its own, through a continuation, so that the main
            // actor keeps drawing the app meanwhile.
            let status: Int32 = await withCheckedContinuation { cont in
                DispatchQueue.global().async {
                    let p = Process()
                    p.executableURL = URL(fileURLWithPath: cli)
                    p.arguments = args
                    p.standardOutput = FileHandle.nullDevice
                    do {
                        try p.run()
                        p.waitUntilExit()
                        cont.resume(returning: p.terminationStatus)
                    } catch {
                        cont.resume(returning: -1)
                    }
                }
            }
            if status != 0 { fail(lineNumber, line, "the CLI ended with \(status)") }
        case "mailbox":
            // "Change Mailbox…" with this folder, as the panel would give
            // it: a path relative to the scenario's data directory
            // (`scripts/ui_test.py` makes `mailboxes/old`, `early`…).
            let base = DataDirectory.environment.map { URL(fileURLWithPath: $0) } ?? FileManager.default.temporaryDirectory
            await model.changeMailbox(to: base.appendingPathComponent(arg))
        case "files", "clipfiles":
            // Files of `UITests/fixtures/files`, by name, comma-separated:
            // what the open panel answers next (`files`), or file URLs on
            // the private pasteboard, as the Finder's ⌘C puts them.
            let dir = URL(fileURLWithPath: UIScript.path ?? "").deletingLastPathComponent().appendingPathComponent("fixtures/files")
            let urls = arg.split(separator: ",").map { dir.appendingPathComponent(String($0).trimmingCharacters(in: .whitespaces)) }
            if command == "files" {
                UIScript.chosenFiles = urls
            } else {
                controller.pasteboard.clearContents()
                controller.pasteboard.writeObjects(urls as [NSURL])
            }
        case "agents":
            // `agents repair`: what each launch does to the entry of Claude
            // Desktop (`AgentSetup`). Its configuration is a file of the
            // scenario's data directory, never the user's.
            switch arg {
            case "repair": await model.repairClaudeDesktop()
            default: fail(lineNumber, line, "unknown agents action")
            }
        case "agentdraft", "agentsend":
            // `agentdraft N`, `agentdraft search:WORD`: an AI agent writes a
            // reply to the latest mail of that conversation and leaves it in
            // Drafts, as `create_draft` of `nicemailer-mcp` does.
            // `agentsend N [FILE]`, `agentsend search:WORD [FILE]`: an AI
            // agent writes a reply to the latest mail of the N-th
            // conversation of the list, or of the first one a search finds
            // (with FILE of `UITests/fixtures/files` attached), and asks to
            // send it, as `nicemailer-mcp` would: a client `mcp` of the
            // scenario's core (a debug build takes the source from `hello`).
            let words = arg.split(separator: " ", maxSplits: 1).map(String.init)
            let which = words.first ?? ""
            var thread: Int?
            if which.hasPrefix("search:") {
                let r: SearchResult? = try? await model.core?.call("search", ["query": String(which.dropFirst(7)), "limit": 1])
                thread = r?.items.first?.threadId
            } else if let n = Int(which), model.threads.indices.contains(n) {
                thread = model.threads[n].id
            }
            guard let thread else {
                fail(lineNumber, line, "no such conversation")
                return
            }
            do {
                if command == "agentdraft" {
                    try await playAgentDraft(thread: thread)
                } else {
                    agentRequest = try await playAgentSending(thread: thread, file: words.count > 1 ? words[1] : nil)
                }
            } catch {
                fail(lineNumber, line, "the agent failed: \(error.localizedDescription)")
            }
        case "agentstatus":
            // What the agent's `send_status` answers for its last request.
            guard let agent, let agentRequest else {
                fail(lineNumber, line, "no request of an agent")
                return
            }
            let r: SendRequestOutcome? = try? await agent.call("get_send_request", ["request_id": agentRequest])
            agentOutcome = r?.outcome ?? "error"
        case "url":
            // `url mailto:…`: a URL given by macOS (`onOpenURL`), as a link
            // clicked in another app when NiceMailer is the default mail
            // app; a deep link too.
            guard let url = URL(string: arg) else {
                fail(lineNumber, line, "not a URL")
                return
            }
            model.openURL(url)
        case "defaultmail":
            // The item "Make NiceMailer the Default Mail App…" of the app's
            // menu; `defaultmail refuse`: the user says no in macOS's
            // dialog (`DefaultMailApp`, stood in for).
            UIScript.refusesDefaultMailApp = arg == "refuse"
            await model.makeDefaultMailApp()
        case "preferences":
            // `preferences` opens them, `preferences close` closes them,
            // `preferences ai` opens them on the AI tab (or goes to it).
            if arg == "close" {
                UIScript.closePreferences()
            } else if arg == "folders" {
                model.preferencesTab = .folders
                UIScript.openPreferences()
                if !(await waitUntil(seconds: 5, { UIScript.preferencesFolders?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load the folders")
                }
            } else if arg == "appearance" {
                // `preferences appearance`: the Appearance tab, on the theme
                // in effect, as "Edit Themes…" of `v` `t` opens it.
                model.appearanceRequest = model.theme.current.name
                model.preferencesTab = .appearance
                UIScript.openPreferences()
                if !(await waitUntil(seconds: 5, { UIScript.preferencesAppearance?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load the themes")
                }
            } else if arg == "shortcuts" {
                model.preferencesTab = .shortcuts
                UIScript.openPreferences()
                if !(await waitUntil(seconds: 5, { UIScript.preferencesShortcuts?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load the shortcuts")
                }
            } else if arg == "ai" {
                model.preferencesTab = .ai
                UIScript.openPreferences()
                if !(await waitUntil(seconds: 5, { UIScript.preferencesAI?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load the AI settings")
                }
                // The agents of the same tab, whose state comes from a
                // helper process.
                if !(await waitUntil(seconds: 10, { UIScript.preferencesAgents?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load the agents of the AI tab")
                }
            } else {
                model.preferencesTab = .accounts
                UIScript.openPreferences()
                if !(await waitUntil(seconds: 5, { UIScript.preferencesList?.loaded == true })) {
                    fail(lineNumber, line, "the Preferences did not load their accounts")
                }
            }
        case "themeeditor":
            // The items of the menus + and ⋯ of the Appearance tab, as a
            // click on them would run them (an `NSMenu` runs a modal loop
            // of its own, which would stop the script): `themeeditor new
            // clean`, `duplicate`, `rename`, `delete` open their sheet;
            // `export` and `export flatten` keep the text the core gives
            // (`prefs_theme_export`) instead of a save panel; `import
            // NAME` imports `fixtures/NAME`, as a file chosen or dropped.
            guard let editor = UIScript.preferencesAppearance else {
                fail(lineNumber, line, "the Appearance tab is not open")
                return
            }
            let words = arg.split(separator: " ", maxSplits: 1).map(String.init)
            switch (words.first ?? "", words.count > 1 ? words[1] : "") {
            case ("new", let parent): editor.sheet = .create(parent: parent)
            case ("duplicate", _): editor.sheet = .duplicate
            case ("rename", _): editor.sheet = .rename
            case ("delete", _): editor.sheet = .delete
            case ("export", let how): editor.lastExport = await editor.export(flatten: how == "flatten")?.text
            case ("import", let name):
                let url = URL(fileURLWithPath: UIScript.path ?? "").deletingLastPathComponent().appendingPathComponent("fixtures/" + name)
                guard let text = try? String(contentsOf: url, encoding: .utf8) else {
                    fail(lineNumber, line, "no such fixture")
                    return
                }
                await editor.importFile(text: text, fileName: url.lastPathComponent)
            default: fail(lineNumber, line, "unknown theme editor action")
            }
        case "clipboard":
            controller.pasteboard.clearContents()
            controller.pasteboard.setString(arg.replacingOccurrences(of: "\\n", with: "\n"), forType: .string)
        case "contextmenu":
            // `contextmenu files:N <entry>`: chooses an entry of the context
            // menu of a Files row (`filesMenuItems`: save, save-open,
            // preview, open-mail), as a right click then a click on the
            // entry would. The real menu is not opened: an `NSMenu` runs a
            // modal loop of its own, which would stop the script, and would
            // come to the front.
            let words = arg.split(separator: " ").map(String.init)
            let target = words.first?.split(separator: ":").map(String.init) ?? []
            guard words.count == 2, target.count == 2, target[0] == "files", let i = Int(target[1]),
                  controller.files.indices.contains(i),
                  let item = controller.filesMenuItems(controller.files[i]).first(where: { $0.id == words[1] }) else {
                fail(lineNumber, line, "no such row or entry")
                return
            }
            item.action()
        case "menuitem":
            // `menuitem <title>`: invokes an item of `NSApp.mainMenu` by its
            // exact title (e.g. `menuitem NiceMailer Help`), without opening
            // the menu visually. Waits for SwiftUI to build the menu bar.
            var fired = false
            _ = await waitUntil(seconds: 5) {
                fired = Self.performMenuItem(titled: arg, in: NSApp.mainMenu)
                return fired
            }
            if !fired { fail(lineNumber, line, "menu item not found: \(arg)") }
        case "hover":
            guard let point = await locate(arg) else {
                fail(lineNumber, line, "target not found")
                return
            }
            (window as? ScriptWindow)?.pointer = point
            hover(at: point)
            hovered = point
        case "click", "dblclick":
            let words = arg.split(separator: " ").map(String.init)
            var mods: NSEvent.ModifierFlags = []
            if words.contains("cmd") { mods.insert(.command) }
            if words.contains("shift") { mods.insert(.shift) }
            guard let target = words.first, var point = await locate(target) else {
                fail(lineNumber, line, "target not found")
                return
            }
            // `right`: near the right edge rather than in the middle, where
            // a row of a settings form has its control (a checkbox).
            // Vertically, at the height of the label's first line: macOS
            // aligns the switch of a toggle with it, so a label wrapped on
            // two lines (a narrower window) puts the switch above the
            // row's middle, where a click in the middle would miss it. The
            // frames are in AppKit's window coordinates (`record`), whose
            // origin is the bottom-left corner: the top of the row is
            // `maxY`. A one-line row is clicked in its middle, as before.
            if words.contains("right"), let f = frame(target) {
                point.x = f.maxX - 10
                point.y = f.maxY - min(f.height / 2, 11)
            }
            // A button of the confirmation of an agent's sending: in its
            // own window.
            forcedWindow = target.hasPrefix("confirm:") ? SendConfirmationWindows.shared.first : nil
            defer { forcedWindow = nil }
            click(at: point, modifiers: mods, count: 1)
            if command == "dblclick" {
                try? await Task.sleep(for: .milliseconds(50))
                click(at: point, modifiers: mods, count: 2)
            }
        case "select":
            // `select TARGET TEXT`: in the pop-up menu of the target (a
            // `Picker` marked `uiPicker`), the first item whose title holds
            // TEXT, chosen through the same code as a click in the menu. The
            // menu itself is not opened: an `NSMenu` runs a modal loop of its
            // own, which would stop the script, and SwiftUI fills its items
            // only then.
            let words = arg.split(separator: " ", maxSplits: 1).map(String.init)
            let parts = words.first?.split(separator: ":", maxSplits: 1).map(String.init) ?? []
            guard words.count == 2, parts.count == 2, let picker = UIScript.pickers["\(parts[0])-\(parts[1])"] else {
                fail(lineNumber, line, "no pop-up menu of that name")
                return
            }
            guard let i = picker.titles.firstIndex(where: { $0.localizedCaseInsensitiveCompare(words[1]) == .orderedSame })
                ?? picker.titles.firstIndex(where: { $0.localizedCaseInsensitiveContains(words[1]) }) else {
                fail(lineNumber, line, "no item holds \(words[1]): \(picker.titles.joined(separator: " | "))")
                return
            }
            picker.choose(i)
        case "drag":
            // `drag TARGET DX`: press on the target, move DX points
            // sideways (negative: to the left), release.
            let words = arg.split(separator: " ").map(String.init)
            guard words.count == 2, let dx = Double(words[1]), let point = await locate(words[0]) else {
                fail(lineNumber, line, "target not found")
                return
            }
            await drag(from: point, dx: dx)
        case "resize":
            let wh = arg.split(separator: "x").compactMap { Double($0) }
            if wh.count == 2, let w = window {
                var f = w.frame
                f.size = NSSize(width: wh[0], height: wh[1])
                w.setFrame(f, display: true)
            }
        case "snap":
            // A mail and its images are laid out over a few turns after the
            // core has answered: no request says when they are there.
            try? await Task.sleep(for: .milliseconds(80))
            snap(arg)
            if let problem = listProblem() { fail(lineNumber, line, problem) }
        case "snapconfirm":
            // The window of the oldest request to send of an agent.
            forcedWindow = SendConfirmationWindows.shared.first
            snap(arg)
            forcedWindow = nil
        case "snapeditor":
            // The editor's page, which a snapshot of the window cannot see
            // (WebKit draws it in another process): WebKit's own snapshot.
            await snapEditor(arg)
        case "wait":
            try? await Task.sleep(for: .milliseconds(Int(arg) ?? 100))
        case "loadrows":
            // Pages until at least N conversations are loaded.
            let want = Int(arg) ?? 60
            _ = await waitUntil(seconds: 30) {
                if self.model.threads.count < want, let last = self.model.threads.last { Task { await self.model.loadMoreIfNeeded(after: last) } }
                return self.model.threads.count >= want
            }
            if model.threads.count < want { fail(lineNumber, line, "only \(model.threads.count) loaded") }
        case "bench":
            // `bench j 60`: the key, 60 times.
            let parts = arg.split(separator: " ").map(String.init)
            await bench(parts.first ?? "j", times: parts.count > 1 ? Int(parts[1]) ?? 60 : 60)
        case "expect":
            await expect(arg, line: line, lineNumber: lineNumber)
        default:
            fail(lineNumber, line, "unknown command")
        }
    }

    // MARK: Speed

    /// Presses a key `times` times, as fast as macOS repeats one, and writes
    /// two times of the main thread in `result.txt` (`make ui-bench`):
    /// - `key`: from the key to the window laid out, drawn and handed to the
    ///   window server, what the user waits for;
    /// - `after`: the longest the app is then busy without a pause, while the
    ///   conversation opens. A key pressed meanwhile waits as much;
    /// - `reader`: the share of the keys whose mail was read before the next
    ///   key, the wait for the last one, and, for mails shown as HTML, the
    ///   pages shown while the key was held;
    /// and the work of the key in millions of instructions and of processor
    /// cycles, with the share done on the fast cores. Compare versions by
    /// the instructions, which do not depend on the core: macOS
    /// runs an app in the background, as this one is, on the slow cores as
    /// soon as it has little to do, and the same work then takes twice as
    /// long.
    func bench(_ name: String, times: Int) async {
        var keys: [Double] = [], after: [Double] = [], cycles: [Double] = [], work: [Double] = [], fast = 0.0, followed = 0
        // Swift note: the observer's block is called by the main run loop,
        // so on the main thread; the class holds what it changes.
        final class Turns { var began = CACurrentMediaTime(); var longest = 0.0 }
        let turns = Turns()
        let observer = CFRunLoopObserverCreateWithHandler(
            nil, CFRunLoopActivity.afterWaiting.rawValue | CFRunLoopActivity.beforeWaiting.rawValue, true, 0
        ) { _, activity in
            let now = CACurrentMediaTime()
            if activity == .afterWaiting { turns.began = now } else { turns.longest = max(turns.longest, now - turns.began) }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        UIScript.measuring = true
        defer {
            CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes)
            UIScript.measuring = false
        }
        /// What the process has used, in millions: cycles, those on the fast
        /// cores, instructions.
        func used() -> (all: Double, fast: Double, instructions: Double) {
            var usage = rusage_info_v6()
            _ = withUnsafeMutablePointer(to: &usage) {
                $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0) }
            }
            return (Double(usage.ri_cycles) / 1e6, Double(usage.ri_pcycles) / 1e6, Double(usage.ri_instructions) / 1e6)
        }
        let pagesBefore = UIScript.webPages
        for _ in 0..<times {
            let before = used()
            let start = CACurrentMediaTime()
            key(name)
            window?.contentView?.layoutSubtreeIfNeeded()
            window?.displayIfNeeded()
            CATransaction.flush()
            let end = CACurrentMediaTime()
            let now = used()
            keys.append((end - start) * 1000)
            cycles.append(now.all - before.all)
            work.append(now.instructions - before.instructions)
            fast += now.fast - before.fast
            // The turn of the key itself does not count as what follows.
            turns.began = end
            turns.longest = 0
            try? await Task.sleep(for: .milliseconds(33))
            after.append(turns.longest * 1000)
            if model.openThread?.id == model.selectedThreadId { followed += 1 }
        }
        let pages = UIScript.webPages - pagesBefore
        // The mail the cursor stopped on: how long until the reader has it.
        let stopped = CACurrentMediaTime()
        while model.openThread?.id != model.selectedThreadId, CACurrentMediaTime() - stopped < 5 { try? await Task.sleep(for: .milliseconds(1)) }
        let settled = String(format: "%.0f", (CACurrentMediaTime() - stopped) * 1000)
        func line(_ what: String, _ times: [Double]) -> String {
            let sorted = times.sorted()
            func at(_ part: Double) -> String { String(format: "%.1f", sorted[min(sorted.count - 1, Int(Double(sorted.count) * part))]) }
            // 8.3 ms: a frame at 120 Hz.
            let within = 100 * sorted.filter { $0 <= 8.33 }.count / max(1, sorted.count)
            return "\(what) p50=\(at(0.5)) p95=\(at(0.95)) max=\(at(1)) within8.3=\(within)%"
        }
        let used = String(format: "Minstr=%.1f Mcycles=%.1f fast=%.0f%%", work.sorted()[work.count / 2], cycles.sorted()[cycles.count / 2], 100 * fast / max(1, cycles.reduce(0, +)))
        log.append("bench \(name) \(used) rows=\(model.threads.count) reader=\(model.readerVisible) n=\(times) | \(line("key", keys)) | \(line("after", after)) | reader followed=\(100 * followed / max(1, times))% settled=\(settled) htmlpages=\(pages)")
    }

    // MARK: Events

    func key(_ name: String) {
        guard let w = window else { return }
        var chars = name
        var code: UInt16 = 0
        var mods: NSEvent.ModifierFlags = []
        switch name {
        case "esc": chars = "\u{1b}"; code = KeyCode.escape
        case "ret": chars = "\r"; code = KeyCode.returnKey
        case "del": chars = "\u{7f}"; code = KeyCode.delete
        case "up": chars = "\u{F700}"; code = KeyCode.up
        case "down": chars = "\u{F701}"; code = KeyCode.down
        case "space": chars = " "
        case "shift-space": chars = " "; mods = .shift
        case "shift-up": chars = "\u{F700}"; code = KeyCode.up; mods = .shift
        case "shift-down": chars = "\u{F701}"; code = KeyCode.down; mods = .shift
        case "cmd-ret": chars = "\r"; code = KeyCode.returnKey; mods = .command
        case "shift-cmd-ret": chars = "\r"; code = KeyCode.returnKey; mods = [.command, .shift]
        case "tab": chars = "\t"; code = KeyCode.tab
        case "shift-tab": chars = "\u{19}"; code = KeyCode.tab; mods = .shift
        case "alt-cmd-b": chars = "b"; code = 11; mods = [.command, .option]
        case "alt-cmd-f": chars = "f"; code = 3; mods = [.command, .option]
        case "alt-cmd-r": chars = "r"; code = 15; mods = [.command, .option]
        case "shift-cmd-a": chars = "A"; code = 0; mods = [.command, .shift]
        // Editing keys of a typed line (`LineEdit`).
        case "left": chars = "\u{F702}"; code = KeyCode.left; mods = .function
        case "right": chars = "\u{F703}"; code = KeyCode.right; mods = .function
        case "alt-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .option]
        case "alt-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .option]
        case "cmd-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .command]
        case "cmd-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .command]
        case "home": chars = "\u{F729}"; code = KeyCode.home; mods = .function
        case "end": chars = "\u{F72B}"; code = KeyCode.end; mods = .function
        case "fdel": chars = "\u{F728}"; code = KeyCode.forwardDelete; mods = .function
        case "alt-del": chars = "\u{7f}"; code = KeyCode.delete; mods = .option
        case "cmd-del": chars = "\u{7f}"; code = KeyCode.delete; mods = .command
        // The reply's commands of the editor (`edition.md`, section 7).
        case "cmd-esc": chars = "\u{1b}"; code = KeyCode.escape; mods = .command
        case "shift-cmd-t": chars = "T"; code = 17; mods = [.command, .shift]
        // Redo (⇧⌘Z), in the Appearance tab of the Preferences.
        case "shift-cmd-z": chars = "z"; code = 6; mods = [.command, .shift]
        case "shift-alt-cmd-v": chars = "v"; code = 9; mods = [.command, .shift, .option]
        case "shift-ret": chars = "\r"; code = KeyCode.returnKey; mods = .shift
        // `#` starts a comment in a script line.
        case "hash": chars = "#"
        // Selecting in the text of a reply: Shift with the moves.
        case "shift-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift]
        case "shift-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .shift]
        case "shift-alt-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift, .option]
        case "shift-alt-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .shift, .option]
        case "shift-cmd-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift, .command]
        case "shift-cmd-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .shift, .command]
        case "shift-cmd-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .shift, .command]
        case "shift-alt-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .shift, .option]
        case "shift-alt-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .shift, .option]
        case "shift-cmd-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .shift, .command]
        case "cmd-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .command]
        case "cmd-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .command]
        // Full screen: AppKit gives ⌃F as the control character 0x06.
        case "ctrl-cmd-f": chars = "\u{6}"; code = 3; mods = [.control, .command]
        default:
            if name.hasPrefix("ctrl-") {
                mods = .control
                chars = String(name.dropFirst(5))
                // `ctrl-C`: Shift is held, as on the keyboard (AppKit keeps
                // the capital in the characters without modifiers).
                if chars.count == 1, chars.uppercased() == chars, chars.lowercased() != chars { mods.insert(.shift) }
            } else if name.hasPrefix("cmd-") {
                mods = .command
                chars = String(name.dropFirst(4))
            }
        }
        guard let e = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: w.windowNumber, context: nil, characters: chars, charactersIgnoringModifiers: chars,
            isARepeat: false, keyCode: code)
        else { return }
        // The reply's text has the keys: what the app does not take goes to
        // the editor's web view. Delivered to it directly, as the clicks
        // are (`click`): the app is never active, and AppKit would give a
        // key nowhere in a window that is not the key window.
        // The Preferences: the window gives the key to its first responder,
        // the field being edited; Return, to the default button.
        if w === UIScript.preferencesWindow {
            // The monitor of the app sees every key first, as with a real
            // keyboard: it must leave this one to the Preferences.
            guard controller.route(e, mainWindow: UIScript.testWindow) != nil else { return }
            if !(w.firstResponder?.performKeyEquivalent(with: e) ?? false), !w.performKeyEquivalent(with: e) {
                w.sendEvent(e)
            }
            return
        }
        if let c = model.composer, c.focus == .body, controller.screen == .mail, controller.overlay == .none {
            if !controller.handle(e) {
                let web = controller.editorView
                if web.window?.firstResponder !== web { web.window?.makeFirstResponder(web) }
                if !(mods.contains(.command) && web.performKeyEquivalent(with: e)) {
                    web.keyDown(with: e)
                    if let up = NSEvent.keyEvent(with: .keyUp, location: .zero, modifierFlags: mods, timestamp: e.timestamp,
                                                 windowNumber: w.windowNumber, context: nil, characters: chars,
                                                 charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code) {
                        web.keyUp(with: up)
                    }
                }
            }
            return
        }
        NSApp.sendEvent(e)
    }

    /// Sends a mouse down and up to the view under `point`.
    ///
    /// The events go straight to that view rather than through the window:
    /// the app is never active, and a window of an inactive app uses a
    /// plain click only to activate itself. Calling the view's `mouseDown` /
    /// `mouseUp` is what the window would do for an active app, so SwiftUI's
    /// gestures (and their modifier filters) see a normal click.
    func click(at point: CGPoint, modifiers: NSEvent.ModifierFlags, count: Int) {
        guard let w = window, let content = w.contentView else { return }
        var target = content.hitTest(point) ?? content
        // A multi-line field (SwiftUI's `TextEditor`, a signature in the
        // Preferences) is a text view in a scroll view: below its text, the
        // point is in the scroll view, around the text view, not in it. The
        // click goes to the text view, which puts the cursor at the end, as
        // a click there does.
        if let scroll = sequence(first: target, next: { $0.superview }).lazy.compactMap({ $0 as? NSScrollView }).first,
           !(target is NSTextView), let text = scroll.documentView as? NSTextView,
           target === scroll || target === scroll.contentView {
            target = text
        }
        // The window makes a text view first responder before giving it
        // the click (`NSWindow.sendEvent`); sent to the view directly, the
        // click alone would leave the keys going elsewhere. A text field
        // needs nothing: its click starts editing itself.
        if let text = target as? NSTextView, text.isEditable, w.firstResponder !== text {
            w.makeFirstResponder(text)
        }
        // The controls of the Preferences follow the click the same way: a
        // text field starts editing, a button waits to be released, a
        // table selects its row, each in a loop; from the view hit or any
        // view around it.
        // The mail list is a table that follows no loop (`RowTableView`).
        let around = Array(sequence(first: target, next: { $0.superview }))
        let tracks = around.contains { $0 is NSTextView || $0 is NSControl || $0 is NSTableView }
            && !around.contains { $0 is RowTableView }
        if tracks {
            // A text view follows a click in a tracking loop that waits for
            // the mouse up: queue it first, then send the mouse down.
            guard let down = NSEvent.mouseEvent(
                with: .leftMouseDown, location: point, modifierFlags: modifiers,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil,
                eventNumber: 0, clickCount: count, pressure: 1),
                let up = NSEvent.mouseEvent(
                    with: .leftMouseUp, location: point, modifierFlags: modifiers,
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber, context: nil,
                    eventNumber: 0, clickCount: count, pressure: 0)
            else { return }
            NSApp.postEvent(up, atStart: false)
            target.mouseDown(with: down)
            return
        }
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            guard let e = NSEvent.mouseEvent(
                with: type, location: point, modifierFlags: modifiers, timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: count, pressure: 1)
            else { continue }
            if type == .leftMouseDown { target.mouseDown(with: e) } else { target.mouseUp(with: e) }
        }
    }

    /// A press at `point`, moves of `dx` points in ten steps, and the
    /// release, sent to the view under the press as AppKit would: SwiftUI's
    /// `DragGesture` follows the `mouseDragged` events of the view that got
    /// the `mouseDown`. The real pointer never moves.
    func drag(from point: CGPoint, dx: Double) async {
        guard let w = window, let content = w.contentView else { return }
        let target = content.hitTest(point) ?? content
        func event(_ type: NSEvent.EventType, _ p: CGPoint) -> NSEvent? {
            NSEvent.mouseEvent(with: type, location: p, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                               windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)
        }
        // A control of AppKit (the slider of a setting) follows the mouse in
        // a loop of its own, started by the mouse down, which reads the
        // next events from the queue: they are queued first, as for a
        // click (`click(at:)`).
        if sequence(first: target, next: { $0.superview }).contains(where: { $0 is NSControl }) {
            var p = point
            for _ in 0..<10 {
                p.x += dx / 10
                if let e = event(.leftMouseDragged, p) { NSApp.postEvent(e, atStart: false) }
            }
            if let e = event(.leftMouseUp, p) { NSApp.postEvent(e, atStart: false) }
            // Through the window, as the window server's events come: the
            // slider of macOS 26 follows them with gesture recognizers,
            // which a mouse down sent to the view itself never reaches.
            if let e = event(.leftMouseDown, point) { w.sendEvent(e) }
            return
        }
        if let e = event(.leftMouseDown, point) { target.mouseDown(with: e) }
        var p = point
        for _ in 0..<10 {
            p.x += dx / 10
            if let e = event(.leftMouseDragged, p) { target.mouseDragged(with: e) }
            try? await Task.sleep(for: .milliseconds(16))
        }
        if let e = event(.leftMouseUp, p) { target.mouseUp(with: e) }
    }

    /// Moves the pointer over `point`, never the real pointer, which stays
    /// the user's. SwiftUI's `onHover` follows tracking areas, which the
    /// window server feeds from the real pointer only: each tracking area
    /// of the window's views is told, as the window server would, whether
    /// the point is now inside it (entered) or no longer (exited), then
    /// sees the move.
    ///
    /// `resting`: the pointer has not moved since; only the areas made
    /// under it meanwhile are told that it is inside.
    func hover(at point: CGPoint, resting: Bool = false) {
        guard let w = window, let content = w.contentView else { return }
        func views(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(views) }
        for view in views(content) {
            let local = view.convert(point, from: nil)
            for area in view.trackingAreas {
                let rect = area.options.contains(.inVisibleRect) ? view.visibleRect : area.rect
                let inside = rect.contains(local)
                let was = hoverInside[ObjectIdentifier(area)] != nil
                guard let owner = area.owner as? NSResponder else { continue }
                func event(_ type: NSEvent.EventType) -> NSEvent? {
                    NSEvent.enterExitEvent(with: type, location: point, modifierFlags: [],
                                           timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                           context: nil, eventNumber: 0,
                                           trackingNumber: unsafeBitCast(area, to: Int.self), userData: nil)
                }
                if inside && !was, let e = event(.mouseEntered) {
                    hoverInside[ObjectIdentifier(area)] = area
                    owner.mouseEntered(with: e)
                } else if !inside && was, let e = event(.mouseExited) {
                    hoverInside[ObjectIdentifier(area)] = nil
                    owner.mouseExited(with: e)
                }
                if inside, !resting, area.options.contains(.mouseMoved),
                   let e = NSEvent.mouseEvent(with: .mouseMoved, location: point, modifierFlags: [],
                                              timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: w.windowNumber,
                                              context: nil, eventNumber: 0, clickCount: 0, pressure: 0) {
                    owner.mouseMoved(with: e)
                }
            }
        }
    }
    /// The tracking areas the scripted pointer is inside (`hover`).
    /// Kept with the areas themselves: the identity of an area is its
    /// address, which a new area may take once the old one is gone.
    private var hoverInside: [ObjectIdentifier: NSTrackingArea] = [:]
    /// Where `hover` left the pointer, until the next command that is not
    /// an `expect`. A menu makes its tracking areas a moment after its rows
    /// have their place: the window server would tell them of a pointer
    /// already there, and so does `expect` while it waits.
    private var hovered: CGPoint?

    /// Center of the N-th preview of the images mode (`preview:N`), in
    /// window coordinates. The previews are drawn by the HTML reader, a web
    /// view, where SwiftUI's frames do not reach: the page gives the
    /// element's box, in CSS pixels from the view's top left corner, which
    /// the page's zoom turns into points. The preview is scrolled into view
    /// first. Waits for it to be laid out, as `locate` waits for a row.
    func previewPoint(_ index: Int) async -> CGPoint? {
        let js = """
        (() => {
          const a = document.querySelectorAll('.pv a')[\(index)];
          if (!a) return '';
          // Below the window (a page is 85% of its height): brought into
          // view first, as a user would scroll to it.
          a.scrollIntoView({block: 'start'});
          const r = a.getBoundingClientRect();
          return (r.left + r.width / 2) + ',' + (r.top + Math.min(r.height / 2, 40));
        })()
        """
        for _ in 0..<30 {
            if let web = controller.readerWeb, web.window != nil,
               let text = try? await web.evaluateJavaScript(js) as? String {
                let xy = text.split(separator: ",").compactMap { Double($0) }
                if xy.count == 2 {
                    // Swift note: `convert(_:to: nil)` gives window
                    // coordinates; a web view is flipped (y grows down),
                    // as the page's own coordinates.
                    return web.convert(NSPoint(x: xy[0] * web.pageZoom, y: xy[1] * web.pageZoom), to: nil)
                }
            }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return nil
    }

    /// Finds the first menu item titled `title` in `menu` (updating lazy
    /// SwiftUI submenus on the way) and invokes its action.
    private static func performMenuItem(titled title: String, in menu: NSMenu?) -> Bool {
        guard let menu else { return false }
        menu.update()
        for (i, item) in menu.items.enumerated() {
            if item.title == title, item.submenu == nil {
                menu.performActionForItem(at: i)
                return true
            }
            if performMenuItem(titled: title, in: item.submenu) { return true }
        }
        return false
    }

    /// Frame of a target already located (`locate`), by the same id.
    func frame(_ target: String) -> CGRect? {
        let parts = target.split(separator: ":", maxSplits: 1).map(String.init)
        guard parts.count == 2 else { return nil }
        return UIScript.frames["\(parts[0])-\(parts[1])"]
    }

    /// Center of a target row, waiting for it to be laid out.
    func locate(_ target: String) async -> CGPoint? {
        let parts = target.split(separator: ":", maxSplits: 1).map(String.init)
        guard parts.count == 2 else { return nil }
        if ["attachment", "reader-link", "reader-sender", "reader-book", "reader-mails", "reader-copy",
            "reader-draft-resume", "reader-draft-discard"].contains(parts[0]) {
            UIScript.remeasureReader?()
        }
        if parts[0] == "preview", let i = Int(parts[1]) { return await previewPoint(i) }
        let id: String
        switch parts[0] {
        case "thread":
            guard let i = Int(parts[1]), model.threads.indices.contains(i) else { return nil }
            id = "thread-\(model.threads[i].id)"
        case "files":
            // A row of the Files screen, by its index: `files:0` is the
            // first row, whose frame is `files-<attachment id>`.
            guard let i = Int(parts[1]), controller.files.indices.contains(i) else { return nil }
            id = "files-\(controller.files[i].attachmentId)"
        case "files-save", "files-mail":
            // The icons at the end of a hovered or current Files row, by
            // the row's index: frames of their own (`FilesRowIcon`).
            guard let i = Int(parts[1]), controller.files.indices.contains(i) else { return nil }
            id = "\(parts[0])-\(controller.files[i].attachmentId)"
        case "folder":
            // A folder of the current view, by name.
            id = "folder-\(parts[1])"
        case "confirm":
            // `confirm:send`, `confirm:refuse`: a button of the window of
            // the oldest request to send of an agent.
            guard let first = model.sendConfirmations.map(\.id).min() else { return nil }
            id = "confirm-\(parts[1])-\(first)"
        default:
            id = "\(parts[0])-\(parts[1])"
        }
        // A row of a long form of the Preferences far below is not made
        // until it comes into view (SwiftUI lays a form out lazily): the
        // form is scrolled down, a page at a time, until it is.
        if id.hasPrefix("prefs-"), UIScript.frames[id] == nil, !(await waitUntil(seconds: 0.5, { UIScript.frames[id] != nil })) {
            await scrollPreferencesUntil(id)
        }
        guard await waitUntil(seconds: 3, { UIScript.frames[id] != nil }), var f = UIScript.frames[id] else { return nil }
        if id.hasPrefix("prefs-"), await revealPreferencesTarget(id) { f = UIScript.frames[id] ?? f }
        return CGPoint(x: f.midX, y: f.midY)
    }

    /// Scrolls the form of the Preferences down a page at a time, from its
    /// top, until the row `id` is made, or the end is reached.
    func scrollPreferencesUntil(_ id: String) async {
        guard let content = UIScript.preferencesWindow?.contentView else { return }
        func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
        // The tallest scroll view: the form's (a text field holds one too).
        guard let scroll = all(content).compactMap({ $0 as? NSScrollView }).filter({ $0.documentView != nil })
            .max(by: { ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0) }),
            let doc = scroll.documentView else { return }
        let clip = scroll.contentView
        let page = clip.bounds.height * 0.8
        // Swift note: `stride(from:to:by:)` counts by steps, here pages.
        for y in stride(from: 0, to: doc.frame.height + page, by: page) {
            let top = doc.isFlipped ? y : max(0, doc.frame.height - clip.bounds.height - y)
            clip.scroll(to: NSPoint(x: 0, y: top))
            scroll.reflectScrolledClipView(clip)
            if await waitUntil(seconds: 0.4, { UIScript.frames[id] != nil }) { return }
        }
    }

    /// A target of the Preferences laid out out of view (a long form, the
    /// AI tab): scrolled into view as a user would, before it is clicked.
    /// SwiftUI lays a form out in an `NSScrollView`; the target's frame is
    /// in window coordinates, which `scrollToVisible` takes once converted
    /// to the document's. Returns whether it scrolled.
    func revealPreferencesTarget(_ id: String) async -> Bool {
        guard let w = UIScript.preferencesWindow, let content = w.contentView, let f = UIScript.frames[id] else { return false }
        let center = CGPoint(x: f.midX, y: f.midY)
        // Every view of the window, depth first: a nested function may call
        // itself, as here on each subview.
        func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
        let scrolls = all(content).compactMap { $0 as? NSScrollView }.filter { $0.documentView != nil }
        // The scroll view the target is in: its column, whatever its height.
        guard let scroll = scrolls.first(where: { s in
            let r = s.convert(s.bounds, to: nil)
            return center.x >= r.minX && center.x <= r.maxX
        }) else { return false }
        let visible = scroll.convert(scroll.bounds, to: nil).insetBy(dx: 0, dy: 24)
        if visible.contains(center) { return false }
        guard let doc = scroll.documentView else { return false }
        let before = scroll.contentView.bounds.origin
        doc.scrollToVisible(doc.convert(f, from: nil).insetBy(dx: 0, dy: -60))
        // A row near an end of the form, or a row that does not scroll with
        // it (a search field above): nothing moved, nothing to wait for.
        guard scroll.contentView.bounds.origin != before else { return false }
        // The new frame comes with the next layout (`uiTarget`'s onChange).
        _ = await waitUntil(seconds: 1) { UIScript.frames[id] != f }
        return true
    }

    func snapEditor(_ name: String) async {
        guard let web = controller.editorView as? WKWebView else { return }
        let image: NSImage? = await withCheckedContinuation { c in
            web.takeSnapshot(with: nil) { image, _ in c.resume(returning: image) }
        }
        guard let tiff = image?.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) else { return }
        try? rep.representation(using: .png, properties: [:])?
            .write(to: UIScript.outDir.appendingPathComponent("\(name).png"))
    }

    /// What is wrong with the mail list on screen, nil when nothing is:
    /// every row in view must be visible and show the conversation the model
    /// has there. Checked at each `snap`, because a list of invisible rows
    /// still answers the keys and the clicks: a scenario that only reads the
    /// state passes with an empty window.
    func listProblem() -> String? {
        guard let table = UIScript.rowTable, table.window != nil, table.window === window, !table.isHiddenOrHasHiddenAncestor else { return nil }
        let visible = table.rows(in: table.visibleRect)
        guard table.visibleRect.height > 0, visible.length > 0 else { return nil }
        let expected = (visible.lowerBound..<visible.upperBound).compactMap(rowName)
        let shown = table.shownRows
        return shown == expected ? nil : "the list shows \(shown.count) of the \(expected.count) rows in view"
    }

    /// The name of the row the model has at a place of the screen's list.
    private func rowName(_ index: Int) -> String? {
        switch controller.screen {
        case .mail: model.threads.indices.contains(index) ? "thread-\(model.threads[index].id)" : nil
        case .files: controller.files.indices.contains(index) ? "files-\(controller.files[index].attachmentId)" : nil
        default: "screen-\(index)"
        }
    }

    func snap(_ name: String) {
        guard let v = window?.contentView, let rep = v.bitmapImageRepForCachingDisplay(in: v.bounds) else { return }
        v.cacheDisplay(in: v.bounds, to: rep)
        try? rep.representation(using: .png, properties: [:])?
            .write(to: UIScript.outDir.appendingPathComponent("\(name).png"))
    }

    // MARK: Checks

    /// The client `mcp` of the scenario's agent, connected once.
    func agentClient() async throws -> CoreClient {
        if let agent { return agent }
        let c = try CoreClient()
        let _: HelloResult = try await c.call("hello", ["protocol_version": CoreClient.protocolVersion, "client": "mcp"])
        agent = c
        return c
    }

    /// `agentdraft`: a reply of the agent to the latest mail of `thread`,
    /// closed at once as `nicemailer-mcp` closes it, so that its copy goes
    /// to Drafts and into the conversation.
    func playAgentDraft(thread: Int) async throws {
        let c = try await agentClient()
        let t: ThreadView = try await c.call("get_thread", ["thread_id": thread])
        guard let last = t.messages.last else { throw CocoaError(.featureUnsupported) }
        let d: CreateDraftResult = try await c.call("create_draft", ["reply_to": last.id, "quote_header": "On a day, someone wrote:"])
        let body = "Bonjour,\n\nMerci, c'est noté pour jeudi.\n\n" + d.draft.body
        let _: UpdateDraftResult = try await c.call("update_draft", ["id": d.draft.id, "revision": d.draft.revision, "body": body])
        let _: CommandResult = try await c.call("close_draft", ["id": d.draft.id])
    }

    /// An agent's sending, as `nicemailer-mcp` makes it (`docs/mcp.md`,
    /// "Sending"): its reply written, a file staged in `incoming.noindex`
    /// and attached with its origin, then `send_draft`. Returns the id of
    /// the request.
    func playAgentSending(thread: Int, file: String?) async throws -> Int {
        let c = try await agentClient()
        let t: ThreadView = try await c.call("get_thread", ["thread_id": thread])
        guard let last = t.messages.last else { throw CocoaError(.featureUnsupported) }
        let d: CreateDraftResult = try await c.call("create_draft", ["reply_to": last.id, "quote_header": "On a day, someone wrote:"])
        let body = "Bonjour,\n\nVoici le devis demandé.\n\n" + d.draft.body
        let u: UpdateDraftResult = try await c.call("update_draft", ["id": d.draft.id, "revision": d.draft.revision, "body": body])
        var revision = u.revision
        if let file {
            let source = URL(fileURLWithPath: UIScript.path ?? "").deletingLastPathComponent()
                .appendingPathComponent("fixtures/files").appendingPathComponent(file)
            let incoming = DataDirectory.current.appendingPathComponent("incoming.noindex")
            try FileManager.default.createDirectory(at: incoming, withIntermediateDirectories: true)
            let staged = "agent-\(UUID().uuidString)"
            try FileManager.default.copyItem(at: source, to: incoming.appendingPathComponent(staged))
            let a: AddDraftAttachmentResult = try await c.call("add_draft_attachment", [
                "id": d.draft.id, "revision": revision, "staged": staged, "filename": file, "origin": source.path,
            ])
            revision = a.revision
        }
        let r: AgentSendResult = try await c.call("send_draft", ["id": d.draft.id, "revision": revision, "body": body])
        return r.requestId
    }

    func expect(_ arg: String, line: String, lineNumber: Int) async {
        let parts = arg.split(separator: " ", maxSplits: 2).map(String.init)
        guard parts.count >= 2 else { fail(lineNumber, line, "bad expect"); return }
        let (field, op) = (parts[0], parts[1])
        let wanted = parts.count == 3 ? parts[2] : ""
        let liveHTML = ["html_frame_width", "html_frame_scale", "html_overflow_x", "html_right_in_frame",
                        "html_card_overflow", "html_body_color",
                        // A page follows the appearance without being loaded
                        // again, a moment after the switch.
                        "dark_reader", "html_styled_background", "html_styled_color",
                        "html_kept_background"].contains(field)
        let ok = await waitUntil(seconds: 5) {
            if liveHTML { UIScript.remeasureHTML?() }
            if let point = self.hovered { self.hover(at: point, resting: true) }
            return Self.compare(self.state()[field] ?? "<unknown field>", op, wanted)
        }
        if ok {
            log.append("ok   \(lineNumber): \(line)")
        } else {
            fail(lineNumber, line, "got \"\(state()[field] ?? "<unknown field>")\"")
        }
    }

    static func compare(_ got: String, _ op: String, _ wanted: String) -> Bool {
        switch op {
        case "=": return got == wanted
        case "!=": return got != wanted
        case "~": return got.contains(wanted)
        case "!~": return !got.contains(wanted)
        case ">": return (Double(got) ?? .nan) > (Double(wanted) ?? .nan)
        case "<": return (Double(got) ?? .nan) < (Double(wanted) ?? .nan)
        default: return false
        }
    }

    func fail(_ lineNumber: Int, _ line: String, _ why: String) {
        failures += 1
        log.append("FAIL \(lineNumber): \(line) — \(why)")
        snap("fail-line-\(lineNumber)")
    }

    func waitUntil(seconds: Double, _ condition: @escaping @MainActor () -> Bool) async -> Bool {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            if condition() { return true }
            try? await Task.sleep(for: .milliseconds(10))
        }
        return condition()
    }

    /// The observable state, as text, for `expect`.
    func state() -> [String: String] {
        let m = model, c = controller
        let index = m.threads.firstIndex { $0.id == m.selectedThreadId }
        let markedIdx = m.threads.indices.filter { m.marked.contains(m.threads[$0].id) }
        let sel = index.map { m.threads[$0] }
        var exports = "0"
        if let dir = m.exportDirectory {
            exports = "\((try? FileManager.default.contentsOfDirectory(atPath: dir))?.count ?? 0)"
        }
        let pickerRows: [String] = {
            if case .picker(let k) = c.overlay { return c.pickerEntries(k).map(\.label) }
            return []
        }()
        let main: [String: String] = [
            "screen": "\(c.screen)",
            // The rows of the Tags or Groups screen, by name: `Urgent, Calme`.
            "screen_rows": c.screen == .tags ? c.screenTags.map(\.name).joined(separator: ", ")
                : c.screen == .groups ? c.groups.map(\.name).joined(separator: ", ") : "",
            "overlay": "\(c.overlay)",
            // `Move,Read | Select,Act on mails | …`: the help's columns.
            "help_columns": c.overlay == .help
                ? UIScript.helpColumns.map { $0.joined(separator: ",") }.joined(separator: " | ") : "",
            "mode": c.modeLabel,
            // Move targets shown in the status bar in Quarantine, in place
            // of the `m` block: `inbox,newsletter,…`, empty elsewhere.
            "status_targets": c.directTargets.joined(separator: ","),
            // The keys the status bar reminds of (`keymap.toml`):
            // `account=@ folder=; attributes=f v=v m=m s=s ai=a help=?`.
            "status_keys": [
                "account=" + c.keyLabel(.pickerAccounts), "folder=" + c.menuKeyLabel(.goto),
                "attributes=" + c.keyLabel(.pickerAttributes), "v=" + c.menuKeyLabel(.view),
                "m=" + c.menuKeyLabel(.move), "s=" + c.menuKeyLabel(.save),
                "ai=" + c.aiKeyLabel(composing: m.composer != nil), "help=" + c.keyLabel(.helpShow),
            ].joined(separator: " "),
            // The lines of the help, `key label`, ` | ` between (while it
            // is open).
            "help_rows": c.overlay == .help
                ? Help.groups(c.keymap, chain: c.helpChain, severalAccounts: c.hasSeveralAccounts, imagesOffered: m.imagesOffered, order: m.folderOrder).flatMap(\.entries).map { "\($0.key) \($0.label)" }.joined(separator: " | ") : "",
            // Why config.toml / accounts.toml or keymap.toml is refused, empty when applied.
            "config_problem": m.configProblem?.text ?? "",
            "keymap_problem": m.keymapProblem?.text ?? "",
            "theme": m.theme.current.name,
            "theme_chain": m.theme.current.chain.joined(separator: ","),
            "theme_palette_light": m.theme.current.palette?.light ?? "",
            "theme_palette_dark": m.theme.current.palette?.dark ?? "",
            "theme_bg_light": m.theme.current.colors.background.hex(dark: false),
            "theme_bg_dark": m.theme.current.colors.background.hex(dark: true),
            // The row height of the theme the window draws in, as the core
            // last sent it: a change made in Settings > Appearance to the
            // theme in effect shows here.
            "theme_row_height": "\(Int(m.theme.current.layout.rowHeight))",
            "theme_account_colors": m.theme.current.layout.accountColors,
            "theme_account_color_style": m.theme.current.layout.accountColorStyle,
            "theme_show_account_name": "\(m.theme.current.layout.showAccountName)",
            "theme_folder_icons": "\(m.theme.current.layout.folderIcons)",
            "folder_icons_visible": "\(UIScript.frames.keys.contains { $0.hasPrefix("folder-icon-") })",
            "row_accounts_visible": "\(UIScript.frames.keys.contains { $0.hasPrefix("row-account-") })",
            "theme_problem": m.themeProblem?.text ?? "",
            // The blocks of the status bar or the toolbar, from left to
            // right (`window.blocks`), by their names: `account,folder,m`.
            "status_order": UIScript.frames
                // `status-empty` is an empty part of the bar, not a block.
                .filter { $0.key.hasPrefix("status-") && !$0.key.hasPrefix("status-target")
                    && $0.key != "status-sync" && $0.key != "status-empty" }
                .sorted { $0.value.minX < $1.value.minX }
                .map { String($0.key.dropFirst("status-".count)) }
                .joined(separator: ","),
            "title_bar_hidden": m.titleBarHidden ? "true" : "false",
            "title_bar": m.titleBarMode.rawValue,
            // What the status bar says of the synchronization in progress,
            // empty when there is none (`AppModel+Sync.swift`).
            "sync_line": m.syncLine ?? "",
            // What the empty list says: "No mail", the launch, or how far a
            // first synchronization is (`AppModel.emptyListText`), title
            // and detail separated by " | "; empty while the list has rows.
            "list_empty": {
                guard m.threads.isEmpty else { return "" }
                if let starting = m.startupPhase.message { return starting }
                guard let w = m.emptyListText else { return L("No mail") }
                return w.detail.map { w.title + " | " + $0 } ?? w.title
            }(),
            "account_alert": m.accountAlertLine ?? "",
            "sync_author_alert": m.syncAuthorAlertLine ?? "",
            "config_sync_shared": ConfigSyncDisplay.sharedWithOthers(m.configSyncAccounts).sorted().map(String.init).joined(separator: ","),
            // The keys of the folders in the folder column (`;` menu), as
            // `i Inbox, t Todo…`.
            "folder_keys": c.scopeFolders.map { "\(c.gotoKeyLabel($0)) \($0.name)" }.joined(separator: ", "),
            "location": c.locationLabel,
            "flash": m.flash ?? "",
            "error": m.lastError ?? "",
            "thread_count": "\(m.threads.count)",
            "rows_shown": "\(UIScript.rowTable?.shownRows.count ?? 0)",
            "selected": index.map(String.init) ?? "-1",
            "selected_subject": sel?.subject ?? "",
            // The selected row shows a draft mark (`DraftMarks.listMark`),
            // and which icon: `square.and.pencil` (the user's), `sparkles`
            // (an agent's), empty without one.
            "selected_has_draft": "\(sel.flatMap(DraftMarks.listMark) != nil)",
            "selected_draft_icon": sel.flatMap(DraftMarks.listMark)?.icon ?? "",
            // The private title of the selected row (`ctrl-r`, `ui.md`,
            // "Titre privé d'une conversation"), empty without one.
            "selected_title": sel?.customSubject ?? "",
            // The alias label of the selected row, as drawn: "via billing"
            // (`ui.md`, "Alias"), empty without one.
            "selected_alias": sel?.alias.map(AliasLabel.list) ?? "",
            // The sender column of the selected row, as drawn: "→ Alice"
            // when the user wrote the latest mail (`ui.md`, "Liste").
            "selected_sender": sel.map(SenderColumn.plain) ?? "",
            // The date column of the selected row, as drawn, in the
            // interface's locale (`docs/localization.md`).
            "selected_date": sel.map { Format.geekListDate($0.dateLastReceived) } ?? "",
            // The icon before that name, Quarantine only (`ui.md`,
            // "Quarantine"): `person`, `robot`, `none` (no verdict, a blank
            // place), or empty when the list draws no icon.
            "selected_sender_kind": m.listShowsSenderKind ? sel.map { $0.correspondentKind ?? "none" } ?? "" : "",
            "selected_unread": "\(sel?.unreadCount ?? 0)",
            "selected_flagged": "\(sel?.isFlagged ?? false)",
            "selected_tags": sel?.tags.joined(separator: ",") ?? "",
            // The labels of the open thread's header (`ReaderTitleBar`).
            "header_tags": m.openThread?.labels.tags.joined(separator: ",") ?? "",
            "header_groups": m.openThread?.labels.groups.joined(separator: ",") ?? "",
            "marked": markedIdx.map(String.init).joined(separator: ","),
            "marked_count": "\(m.marked.count)",
            // Marked rows still unread, and flagged: grouped actions
            // (`ui.md`, "Actions groupées") change them all at once.
            "marked_unread": "\(m.threads.filter { m.marked.contains($0.id) && $0.unreadCount > 0 }.count)",
            "marked_flagged": "\(m.threads.filter { m.marked.contains($0.id) && $0.isFlagged }.count)",
            "folder": m.currentFolderName,
            "account": m.scopeName,
            // The account block of the status bar and the picker `@` are
            // offered: false with a single account.
            "account_picker": "\(c.hasSeveralAccounts)",
            "search_origin": c.searchOrigin.map { o in
                o.folderId.map { "folder:\($0)" } ?? o.unifiedRole.map { "all:\($0)" } ?? "everything"
            } ?? "",
            "picker_query": c.pickerQuery,
            // Where the cursor of the typed text is, in characters.
            "picker_cursor": "\(c.pickerLine.cursor)",
            // Whether the typed text is selected (typing replaces it).
            "picker_selected": "\(c.pickerLine.selectedAll)",
            "picker_index": "\(c.pickerIndex)",
            "picker_count": "\(pickerRows.count)",
            // The row Return would choose (the picker opens on its first
            // row, and typing brings the best match there).
            "picker_first": pickerRows.first ?? "",
            // Width of the open picker panel, in whole points.
            "picker_width": {
                if case .picker = c.overlay { return "\(Int(UIScript.pickerWidth.rounded()))" }
                return ""
            }(),
            // Rows of the open picker below its bottom edge, to scroll to.
            "picker_hidden_rows": {
                if case .picker = c.overlay { return "\(max(0, pickerRows.count - UIScript.pickerVisibleRows))" }
                return ""
            }(),
            // Every row of the open picker, in order, " | " between them.
            "picker_rows": pickerRows.joined(separator: " | "),
            // Section titles of the open picker (command palette), " | " between them.
            "picker_sections": {
                if case .picker(let k) = c.overlay {
                    return c.pickerEntries(k).compactMap(\.section).joined(separator: " | ")
                }
                return ""
            }(),
            // Title of the command palette breadcrumb ("Actions", "Actions › Save"…).
            "picker_title": {
                if case .picker(.commands) = c.overlay {
                    return CommandPalette.title(for: c.commandPaletteLevel)
                }
                return ""
            }(),
            // Right-aligned shortcut reminder of the first row of the command palette.
            "picker_first_shortcut": {
                if case .picker(let k) = c.overlay { return c.pickerEntries(k).first?.shortcut ?? "" }
                return ""
            }(),
            // Detail of the first row ("dd mm yy" for six digits read two
            // ways, "domain"…).
            "picker_first_detail": {
                if case .picker(let k) = c.overlay { return c.pickerEntries(k).first?.detail ?? "" }
                return ""
            }(),
            // Symbol of the first row ("lock.fill" for a verification code).
            "picker_first_icon": {
                if case .picker(let k) = c.overlay { return c.pickerEntries(k).first?.icon ?? "" }
                return ""
            }(),
            // The hint of the input line, shown while nothing is typed.
            "picker_hint": {
                if case .picker(let k) = c.overlay, c.pickerQuery.isEmpty { return c.pickerHint(k) ?? "" }
                return ""
            }(),
            "screen_index": "\(c.screenIndex)",
            // The Files screen (`fichiers.md`): its rows, cursor, perimeter,
            // filters, sort and marks, for the scenarios.
            "files_count": "\(c.files.count)",
            "files_index": "\(c.filesIndex)",
            "files_row": c.filesCurrent.map { "\($0.filename ?? "")|\($0.kind.rawValue)|\($0.size)" } ?? "",
            "files_scope": c.filesScopeLabel,
            "files_name": c.filesName ?? "",
            "files_kinds": c.filesKinds.map(\.rawValue).joined(separator: ","),
            "files_not_kinds": c.filesNotKinds.map(\.rawValue).joined(separator: ","),
            "files_small": "\(c.filesSmallImages)",
            // Received / Sent on Files (section 2): `received`, `sent`, or
            // empty for both.
            "files_direction": c.filesDirection?.rawValue ?? "",
            // The rows loaded the user sent, and those received.
            "files_sent": "\(c.files.filter(\.isSent).count)",
            "files_received": "\(c.files.filter { !$0.isSent }.count)",
            // The From / To column of each row, as drawn: "→ Helen" for a
            // file the user sent (section 4), ` | ` between rows.
            "files_from_to": c.files.map { r in
                let (arrow, name) = r.displaySender
                return arrow ? "\(SenderColumn.mark) \(name)" : name
            }.joined(separator: " | "),
            "files_hidden_small": "\(c.filesHiddenSmall)",
            "files_sort": c.filesSort.rawValue + (c.filesAscending ? " asc" : " desc"),
            "files_marked": c.files.indices.contains(c.filesIndex) && c.filesMarked.contains(c.files[c.filesIndex].attachmentId) ? "1" : "0",
            "files_marked_count": "\(c.filesMarked.count)",
            "files_chips": c.filesChips.map(\.label).joined(separator: ","),
            // The message the reading column shows on Files (section 8).
            "files_preview": m.previewThread.map { "\($0.id):\($0.subject)" } ?? "",
            "files_preview_message": m.previewMessageId.map(String.init) ?? "",
            // Quick Look on Files (section 7): the attachment shown and its
            // file, once extracted; empty while closed. The panel is not put
            // on screen in the scripts (`QuickLook`, `showsPanel`).
            // The columns drawn on Files, and whether they fit in the list
            // (`FilesLayout`, section 4, « Largeur »).
            "files_columns": {
                let l = FilesLayout(width: c.filesLayoutWidth)
                return FilesColumn.allCases.filter(l.shows).map(\.rawValue).joined(separator: ",")
            }(),
            // Width of the Files list beside the reader, as a fraction of
            // the window (`FilesSplit`, section 8).
            "files_list_fraction": String(format: "%.2f", c.filesListFraction),
            "files_fits": "\(FilesLayout(width: c.filesLayoutWidth).used <= c.filesLayoutWidth + 0.5)",
            "files_quicklook": c.filesQuickLook.map { $0.isOpen ? "open" : "" } ?? "",
            "files_quicklook_file": c.filesQuickLook.flatMap { $0.isOpen ? $0.shownURL?.lastPathComponent : nil } ?? "",
            // Whether the file shown is the current row's (the preview
            // follows the cursor).
            "files_quicklook_on_cursor": "\(c.filesQuickLook?.selection.shown != nil && c.filesQuickLook?.selection.shown == c.filesCurrent?.attachmentId)",
            "contacts_count": "\(c.contacts.count)",
            "contacts_filter": c.contactsFilterChip ?? "",
            // The origin column of the contact under the cursor ("human",
            // "robot *" when forced; `expediteurs.md`, section 9).
            "contact_origin": c.contacts.indices.contains(c.screenIndex) ? c.contacts[c.screenIndex].originLabel : "",
            "history_count": "\(c.historyRows.count)",
            // The row under the cursor of the History screen.
            "history_who": c.historyRows.indices.contains(c.screenIndex) ? HistoryDisplay.who(c.historyRows[c.screenIndex].group.source) : "",
            "history_title": c.historyRows.indices.contains(c.screenIndex) ? HistoryDisplay.title(c.historyRows[c.screenIndex].group) : "",
            "history_verb": c.historyRows.indices.contains(c.screenIndex) ? HistoryDisplay.action(c.historyRows[c.screenIndex].group, names: m.folderNames).verb : "",
            "history_detail": c.historyRows.indices.contains(c.screenIndex) ? HistoryDisplay.action(c.historyRows[c.screenIndex].group, names: m.folderNames).detail : "",
            "history_group": c.historyRows.indices.contains(c.screenIndex) ? "\(c.historyRows[c.screenIndex].group.count)" : "",
            "history_unfolded": "\(c.historyUnfolded.count)",
            "history_read_shown": "\(c.historyIncludesRead)",
            // Whose actions are shown (`HistoryDisplay.SourceFilter`), and
            // the chip of the status bar that says it ("" when none).
            "history_source": c.historySource.rawValue,
            "history_author": c.historyAuthor ?? "",
            // The panel of `ctrl-r` says the title is seen on other Macs.
            "retitle_seen_elsewhere": { if case .picker(.retitle(let id, _, _)) = c.overlay { return "\(c.retitleSeenElsewhere(id))" }; return "" }(),
            "history_source_chip": c.historySourceChip ?? "",
            "history_actions": c.historyRows.map { let a = HistoryDisplay.action($0.group, names: m.folderNames); return a.verb + " " + a.detail }.joined(separator: " | "),
            "tags_count": "\(c.tags.count)",
            "groups_count": "\(c.groups.count)",
            // The groups of the folder column, in order, and how many had
            // no room ("N more…", `GroupRanking.shown`).
            "column_groups": c.columnGroups.rows.map(\.name).joined(separator: ", "),
            "column_groups_hidden": "\(c.columnGroups.hidden)",
            // The groups of the column drawn with the grey row of the
            // current folder (`InterfaceController.isHighlighted`).
            "column_groups_highlighted": c.columnGroups.rows.filter(c.isHighlighted).map(\.name).joined(separator: ", "),
            "columns": "\(c.columns)",
            "reading": "\(c.reading)",
            "reader_back": "\(UIScript.readerBack)",
            "title_buttons": UIScript.titleButtons,
            // The key the AI block of the status bar reminds of: `a`, or
            // `⌘I` while a reply is written.
            "status_ai_key": c.aiKeyLabel(composing: m.composer != nil),
            "sort": m.sort,
            "body_format": m.bodyFormat,
            // Remote images (`RemoteImages.swift`): the switch offers
            // "images", pixels removed by the core, images the page may
            // load, images shown and requests sent since launch.
            "images_offered": "\(m.imagesOffered)",
            "tracking_pixels": "\(m.trackingPixels)",
            "remote_allowed": "\(UIScript.remoteImagesAllowed)",
            "remote_shown": "\(UIScript.remoteImagesShown)",
            "inline_shown": "\(UIScript.inlineImagesShown)",
            "previews_shown": "\(UIScript.previewsShown)",
            "remote_requests": "\(UIScript.remoteRequests)",
            // The content rule list of the HTML reader (`RemoteBlocker`):
            // `on` once compiled, `off` if WebKit refused it.
            "remote_blocker": RemoteBlocker.status,
            // The reader's title line: subject and controls on 1 line, or
            // the subject above them on 2 (`ReaderTitleBar`).
            "title_lines": "\(UIScript.titleLines)",
            "reader_actions": (UIScript.readerTitleActions ?? []).joined(separator: ","),
            // AppKit's delay before a tooltip, in ms (`Tooltips`).
            "tooltip_delay": "\(UserDefaults.standard.integer(forKey: Tooltips.delayKey))",
            // How the attachments of a message show (`layout.attachments`).
            "attachment_layout": Look.attachmentRows ? "rows" : "tiles",
            "compose_commands_compact": model.composer == nil ? "" : "\(UIScript.composeCommandsCompact)",
            // Room between the edge of the reader's title line and its
            // subject, in points, as laid out: `left,top`
            // (`Look.readerTitleInsets`). AppKit's y goes up: the top of a
            // frame is its maxY.
            "title_inset": {
                guard let bar = UIScript.frames["reader-title"],
                      let subject = UIScript.frames["reader-subject"] else { return "" }
                return "\(Int((subject.minX - bar.minX).rounded())),\(Int((bar.maxY - subject.maxY).rounded()))"
            }(),
            // The column of the reader, as laid out, in points from the
            // reader's edges: `left,right`. `reader_title_column`: from the
            // left edge to the subject, and from the controls to the right
            // edge; `reader_column`: the same for the text of the mail, in
            // the text reader or the HTML page; `reader_alignment`: the
            // title's minus the text's, `0,0` when they line up
            // (`Look.readerColumnSide`).
            "reader_title_column": UIScript.readerTitleColumn().map { "\(Int($0.left.rounded())),\(Int($0.right.rounded()))" } ?? "",
            "reader_column": UIScript.readerColumn(controller).map { "\(Int($0.left.rounded())),\(Int($0.right.rounded()))" } ?? "",
            "reader_alignment": {
                guard let t = UIScript.readerTitleColumn(), let b = UIScript.readerColumn(controller) else { return "" }
                // Rounded once, on the difference: SwiftUI and AppKit place
                // the two at a few tenths of a point from each other.
                return "\(Int((t.left - b.left).rounded())),\(Int((t.right - b.right).rounded()))"
            }(),
            // On two lines, the gap between the bottom of the subject and
            // the top of the line of the controls, in points, as laid out
            // (`Look.readerTitleLineGap`); empty on one line.
            "title_line_gap": {
                guard UIScript.titleLines == 2, let subject = UIScript.frames["reader-subject"],
                      let line = UIScript.frames["reader-title-controls"] else { return "" }
                return "\(Int((subject.minY - line.maxY).rounded()))"
            }(),
            // Where the fonts and translations were found (`AppResources`):
            // `Contents/Resources` of NiceMailer.app, or the build folder.
            "resources_bundle": AppResources.bundle.bundlePath,
            // What the private pasteboard holds (a link copied with `l`, a
            // mail copied with `sc`), and its number of lines (`sc` keeps
            // one line per paragraph).
            "pasteboard": controller.pasteboard.string(forType: .string) ?? "",
            // The app has the agents' helper (`NICEMAILER_MCP`), and
            // the command of NiceMailer's entry in the scenario's Claude
            // Desktop configuration, empty when there is none.
            "agents_available": AgentSetup.find() == nil ? "false" : "true",
            "claude_desktop_entry": {
                let file = DataDirectory.current.appendingPathComponent("claude_desktop_config.json")
                guard let data = try? Data(contentsOf: file),
                      let o = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                      let servers = o["mcpServers"] as? [String: Any],
                      let entry = servers["nicemailer"] as? [String: Any] else { return "" }
                return entry["command"] as? String ?? ""
            }(),
            "pasteboard_lines": "\((controller.pasteboard.string(forType: .string) ?? "").split(separator: "\n", omittingEmptySubsequences: false).count)",
            "reader_subject": m.openThread?.subject ?? "",
            "reader_failure": m.threadFailure.map { $0.id == m.selectedThreadId ? $0.message : "" } ?? "",
            // The private title above the reader's subject, empty without one.
            "reader_private_title": m.openThread?.customSubject ?? "",
            "reader_main_title": UIScript.readerMainTitle,
            // The lines of the same exchange in other accounts
            // (`RelatedThreads`), joined by " | "; empty without any.
            "reader_related": (m.openThread?.related ?? []).map { RelatedThreads.line($0) }.joined(separator: " | "),
            // The reader shows the mail under the cursor (not one passed
            // over while moving fast, `AppModel.loadOpenThread`).
            "reader_is_selected": "\(m.openThread != nil && m.openThread?.id == m.selectedThreadId)",
            "unsubscribe": m.unsubscribeOffer.map {
                $0.senderUnsubscribedAt != nil ? "done" : "\($0.source):\($0.method)"
            } ?? "",
            // The line shown once unsubscribed ("unsubscribed 25 Nov").
            "unsubscribe_text": m.unsubscribeOffer?.senderUnsubscribedAt.map { UnsubscribeDisplay.done($0) } ?? "",
            "reader_attachments": "\(UIScript.readerAttachments)",
            "opened_file": UIScript.openedFile,
            "default_mail_app": UIScript.defaultMailApp,
            "confirmed_calls": UIScript.confirmedCalls.joined(separator: ","),
            // The confirmations of agents' sendings: the requests waiting,
            // their windows, the oldest one's strangers and files, the
            // notifications, what the agent was last told.
            "confirmations": "\(m.sendConfirmations.count)",
            "confirmation_windows": "\(SendConfirmationWindows.shared.count)",
            "confirmation_subject": m.sendConfirmations.first.map { SendConfirmationText.title($0) } ?? "",
            "confirmation_strangers": m.sendConfirmations.first?.neverWritten.joined(separator: ",") ?? "",
            "confirmation_to": m.sendConfirmations.first.map { SendConfirmationText.recipients($0).map(\.text).joined(separator: ",") } ?? "",
            "confirmation_files": m.sendConfirmations.first?.draft.attachments
                .map { SendConfirmationText.attachment($0).origin ?? "" }.joined(separator: ",") ?? "",
            "notifications": UIScript.notifications.joined(separator: ","),
            "agent_outcome": agentOutcome,
            "auto_confirm_calls": "\(m.autoConfirmCalls)",
            "unsubscribe_in_banned": "\(m.unsubscribeInBanned)",
            "mailbox_switched": UIScript.mailboxesSwitched.joined(separator: ","),
            "mailbox_question": m.pendingUpgrade.map { "\($0.url.lastPathComponent) \($0.from)->\($0.to)" } ?? "",
            "mailbox_upgrading": m.upgradingMailbox?.lastPathComponent ?? "",
            // The connection: connecting, connected, maintenance: <short>
            // | <message>, failed: <message>.
            "core_status": {
                switch m.status {
                case .connecting: "connecting"
                case .connected: "connected"
                case .maintenance(let text, let short): "maintenance: \(short) | \(text)"
                case .failed(let message): "failed: \(message)"
                }
            }(),
            // The maintenance that left the app without a core: its reason.
            "last_maintenance": m.lastMaintenance?.reason.rawValue ?? "",
            // The restarts of the core asked in the scenario (`refuse`), and
            // whether "Try Again" would restart a core refused because its
            // program was replaced.
            "core_restarts": "\(UIScript.coreRestarts)",
            "refused_replaced_core": "\(m.refusedReplacedCore)",
            // "Check for Updates…" can be used (`Updater`).
            "updates_available": "\(Updater.shared.canCheck)",
            // Menu items that would open another window (`SingleWindow`),
            // comma-separated: empty while the app keeps a single window.
            "window_openers": SingleWindow.windowOpeners(in: NSApp.mainMenu).joined(separator: ","),
            // The first item of the app menu (`AboutPanel`), and the credits
            // its panel shows (line breaks as `\n`) with their links: the
            // panel itself is never opened here, it would come to the front
            // of the user's screen.
            "about_item": NSApp.mainMenu?.items.first?.submenu?.items.first?.title ?? "",
            "about_text": AboutPanel.credits().string.replacingOccurrences(of: "\n", with: "\\n"),
            "about_links": AboutPanel.links(in: AboutPanel.credits()).map(\.absoluteString).joined(separator: ","),
            // Menus of the menu bar, so that an empty `window_openers` is
            // not read before SwiftUI has built them.
            "menu_count": "\(NSApp.mainMenu?.items.count ?? 0)",
            // macOS window tabs allowed (`SingleWindow.disableTabs`).
            "window_tabs": "\(NSWindow.allowsAutomaticWindowTabbing)",
            // The launch (`AppModel.StartupPhase`): connecting,
            // startingCore, loading, ready; and how long it took, in
            // milliseconds, once ready.
            "startup_phase": "\(m.startupPhase)",
            // Refreshes after the core's events: the conversations that
            // changed alone, or the whole list (`AppModel.patchThreads`).
            "list_patches": "\(m.patchCount)",
            "list_reloads": "\(m.wholeReloadCount)",
            "startup_ms": m.startupTimings.map { "\(StartupTimings.milliseconds($0.firstList))" } ?? "",
            "sticky": m.stickyThreadId.map(String.init) ?? "",
            "reader_folder": m.readerFolderLabel ?? "",
            "list_rows": "\(c.listVisibleRows)",
            "reader_offset": "\(Int(c.readerScroll?.contentView.bounds.origin.y ?? 0))",
            "list_filter": m.listFilter.map { "\($0)" } ?? "",
            "export_files": exports,
            "font_size": "\(Int(TextSize.shared.size))",
            // The status bar's own text size (`ui.status_bar_text_size`),
            // and the height of its `?` block as laid out: it grows with
            // that size, not with the window's.
            "status_bar_font_size": "\(Int(TextSize.shared.statusBarSize))",
            // What a relaunched app restores from `AppDefaults.store` once
            // `config_status` gives the same file sizes: `size,statusBar`.
            "saved_text_size": {
                let restored = TextSize(defaults: AppDefaults.store)
                restored.configure(size: TextSize.shared.configured, statusBar: TextSize.shared.configuredStatusBar)
                return "\(Int(restored.size)),\(Int(restored.statusBarSize))"
            }(),
            "status_help_height": "\(Int((UIScript.frames["status-help"]?.height ?? 0).rounded()))",
            // Its width: the reminder of its key (`key_hints`) widens it.
            "status_help_width": "\(Int((UIScript.frames["status-help"]?.width ?? 0).rounded()))",
            // The fit of the status bar or toolbar in the width of the window
            // (`BarFit`: full, tight, icons; `ToolbarFit`: full, icons), and
            // whether the name of the folder is drawn whole, not cut ("Qu…"):
            // its text is at least as wide as the name in the bar's font.
            "status_fit": UIScript.statusFit,
            // How many lines the top bar's message area explicitly stacks
            // (0, 1 or 2): 2 when a long compound message splits on ` · `, or
            // when a primary message stacks above a secondary status (marked
            // count, modified sort) in tall bars (`regular`, `clean`). Sync
            // progress yields to an active feedback message (`sync_shown`).
            "status_message_lines": {
                let msg = StatusMessage.current(model: m, controller: c)?.text
                let syncShown = StatusMessageLayout.showsSync(syncLine: m.syncLine, message: msg)
                let secondary = syncShown || !m.marked.isEmpty || m.sort == "modified"
                return "\(StatusMessageLayout.explicitLines(message: msg, hasSecondary: secondary, twoLines: Look.twoLineMessages))"
            }(),
            // Whether the background sync progress is currently visible in the
            // top bar: `false` while an action feedback message takes its place.
            "sync_shown": {
                let msg = StatusMessage.current(model: m, controller: c)?.text
                return StatusMessageLayout.showsSync(syncLine: m.syncLine, message: msg) ? "true" : "false"
            }(),
            // The element of the Regular toolbar currently under the pointer
            // (`folder`, `account`, `attributes`, `v`, `m`, `s`, `ai`, `help`,
            // `target-<role>`, `chip-<id>`), empty when none is hovered.
            "toolbar_hovered": UIScript.hoveredToolbar,
            // Left edges of Account, Filter and Show in the bar, comma-separated
            // integer points: checks that the navigation controls stay at the
            // same position on the left when chips, folders or messages change.
            "toolbar_nav_x": ["status-account", "status-attributes", "status-v"]
                .compactMap { UIScript.frames[$0].map { "\(Int($0.minX.rounded()))" } }
                .joined(separator: ","),
            // Whether Account, Filter and Show are at the exact same horizontal
            // positions as when first measured in this theme (`true` or diff).
            "toolbar_nav_stable": {
                let current = ["status-account", "status-attributes", "status-v"]
                    .compactMap { UIScript.frames[$0].map { "\(Int($0.minX.rounded()))" } }
                    .joined(separator: ",")
                guard !current.isEmpty else { return "" }
                let rev = ThemeStore.shared.revision
                if let base = UIScript.baselineToolbarNavX, base.revision == rev {
                    return base.value == current ? "true" : "false (\(base.value) vs \(current))"
                }
                UIScript.baselineToolbarNavX = (rev, current)
                return "true"
            }(),
            // The width of the window's content, in points: a bar that
            // cannot shrink holds the window wider than `resize` asks.
            "window_width": "\(Int((window?.contentView?.bounds.width ?? 0).rounded()))",
            "status_folder_whole": {
                guard let drawn = UIScript.frames["bar-folder-text"] else { return "" }
                let font = Look.toolbar
                    ? Fonts.interface(barScaled(15), weight: .bold)
                    : Fonts.interface(barScaled(Look.pillBlocks ? 12 : 11), weight: Look.pillBlocks ? .semibold : .regular)
                let whole = (m.currentFolderName as NSString).size(withAttributes: [.font: font]).width
                return drawn.width >= whole - 1 ? "true" : "false"
            }(),
            "reader_text": UIScript.readerText,
            // The frames and the initials of the messages
            // (`MessageCards.swift`), in the display shown; in HTML, how far
            // a mail goes past its frame (0: inside).
            "reader_cards": m.bodyFormat == "text" ? "\(UIScript.readerCards)" : UIScript.html["cards"] ?? "",
            "reader_initials": m.bodyFormat == "text"
                ? (m.openThread.map {
                    ThreadDisplay.blocks($0, c.readerState, avatars: Look.avatars).compactMap {
                        if case .initials(_, let text, _) = $0 { text } else { nil }
                    }.joined(separator: ",")
                } ?? "")
                : UIScript.html["initials"] ?? "",
            "html_card_overflow": UIScript.html["cardOverflow"] ?? "",
            "reader_links": "\(UIScript.readerLinks)",
            "reader_folded": "\(m.openThread.map { ThreadDisplay.foldedCount(ThreadDisplay.blocks($0, c.readerState)) } ?? 0)",
            "show_all": "\(c.readerState.showAll)",
            // The message the reader is on (ctrl-k / ctrl-j, a deep link),
            // by its place in the conversation from 1; empty when none was
            // chosen.
            "reader_current": m.openThread.flatMap { t in
                c.readerState.current.flatMap { id in t.messages.firstIndex { $0.id == id } }.map { "\($0 + 1)" }
            } ?? "",
            // The address book's icons drawn in the reader, in order: the
            // sender of each unfolded message and whether they are in the
            // book ("bob@example.org known | news@example.net unknown").
            "reader_books": m.openThread.map { thread in
                ThreadDisplay.blocks(thread, c.readerState, book: m.senderBook).compactMap { block -> String? in
                    guard case .header(let id, _, _, _, _, _, _, _, let icons) = block,
                          let book = icons.first(where: { $0.role == .book }) else { return nil }
                    return "\(thread.messages.first { $0.id == id }?.fromAddr ?? "") \(book.struck ? "unknown" : "known")"
                }.joined(separator: " | ")
            } ?? "",
            // Every icon of the sender's line of each unfolded message
            // (`SenderIcon.name`), "bob@example.org book,mails,copy,person | …".
            "reader_sender_icons": m.openThread.map { thread in
                ThreadDisplay.blocks(thread, c.readerState, book: m.senderBook).compactMap { block -> String? in
                    guard case .header(let id, _, _, _, _, _, _, _, let icons) = block, !icons.isEmpty else { return nil }
                    let addr = thread.messages.first { $0.id == id }?.fromAddr ?? ""
                    return "\(addr) " + icons.map(\.name).joined(separator: ",")
                }.joined(separator: " | ")
            } ?? "",
            // The tooltips of those icons of the first unfolded message,
            // " | " between.
            "reader_sender_tips": m.openThread.flatMap { thread in
                ThreadDisplay.blocks(thread, c.readerState, book: m.senderBook, keys: m.keymap.senderIconKeys).lazy.compactMap { block -> String? in
                    guard case .header(_, _, _, _, _, _, _, _, let icons) = block, !icons.isEmpty else { return nil }
                    return icons.map(\.label).joined(separator: " | ")
                }.first
            } ?? "",
            // The tooltips of the buttons of the last draft shown, " | "
            // between, as both readers give them.
            "reader_draft_tips": m.openThread?.messages.last(where: DraftMarks.isDraft).map { d in
                DraftMarks.actions(d).map { c.draftTip($0.action, byAgent: d.draftByAgent == true) }.joined(separator: " | ")
            } ?? "",
            "filters": m.attributes.chips.map(\.label).joined(separator: ", "),
            // Position of the first row of the open menu, in window
            // coordinates (origin bottom-left): where the menu is drawn.
            "menu_index": c.menuIndex.map(String.init) ?? "",
            // The rows of the open menu, "key label", a virtual folder
            // marked "*", blocks separated by " || ".
            "menu_rows": {
                guard case .menu(let p) = c.overlay else { return "" }
                return c.menuEntries(p).map { e in
                    (e.gapBefore ? "|| " : "") + "\(e.key) \(e.label)" + (e.virtual ? "*" : "")
                }.joined(separator: " | ").replacingOccurrences(of: " | ||", with: " ||")
            }(),
            "menu_x": "\(Int(UIScript.frames["menu-0"]?.minX ?? -1))",
            // The open menu drops from its block: the place it was given
            // is the block's (`menuAnchor`), not a block of a theme gone.
            "menu_under_block": {
                guard case .menu(let p) = c.overlay, let x = c.menuBlockX[p],
                      let f = UIScript.frames["status-\(p == .goto ? "folder" : p.uiID)"] else { return "" }
                return abs(x - f.minX) < 1 ? "true" : "false (menu at \(Int(x)), block at \(Int(f.minX)))"
            }(),
            "menu_y": "\(Int(UIScript.frames["menu-0"]?.minY ?? -1))",
            // Whether the open menu's panel is whole inside the window, in
            // both directions: a menu dropping from a block near the right
            // edge must not be cut on the right, and a menu taller than the
            // window scrolls inside (`KeyMenu.available`) instead of going
            // past the bottom edge. Empty when no menu is open.
            "menu_fits": {
                guard case .menu = c.overlay, let b = window?.contentView?.bounds,
                      let panel = UIScript.frames["menu-panel"] else { return "" }
                return panel.minX >= -0.5 && panel.maxX <= b.width + 0.5
                    && panel.minY >= -0.5 && panel.maxY <= b.height + 0.5 ? "true" : "false"
            }(),
            // Whether the status bar (or the toolbar) is whole inside the
            // window while a menu is open: a menu taller than the window
            // used to push it out of sight, up past the top edge. Empty when
            // no menu is open.
            "bar_fits": {
                guard case .menu = c.overlay, let b = window?.contentView?.bounds else { return "" }
                let bars = UIScript.frames.filter { $0.key.hasPrefix("status-") }.values
                guard !bars.isEmpty else { return "" }
                return bars.allSatisfy { $0.minY >= -0.5 && $0.maxY <= b.height + 0.5 } ? "true" : "false"
            }(),
            // The gap between the unread count of the first row of the
            // open menu and its key on the right, as laid out, in points;
            // empty when that row has no count drawn as a badge
            // (`KeyMenu.detailAsBadge`).
            // The row Inbox of the folder column, as laid out, in points:
            // `left,right,gap`: from the column's left edge to the name,
            // from the key to the right edge, from the count to the key
            // (`Look.sidebarTextInset`); right and gap empty with the key
            // first (geek), the whole field empty without three columns.
            "folder_inbox_layout": {
                guard c.columns == 3, let column = UIScript.frames["folder-column"],
                      let name = UIScript.frames["folder-name-Inbox"] else { return "" }
                let left = "\(Int((name.minX - column.minX).rounded()))"
                guard Look.menuKeysRight, let key = UIScript.frames["folder-key-Inbox"] else { return left + ",," }
                let right = "\(Int((column.maxX - key.maxX).rounded()))"
                let gap = UIScript.frames["folder-badge-Inbox"].map { "\(Int((key.minX - $0.maxX).rounded()))" } ?? ""
                return "\(left),\(right),\(gap)"
            }(),
            "menu_badge_gap": {
                // The frames of a menu closed stay recorded: only a first
                // row that has a count now is measured.
                guard case .menu(let p) = c.overlay, c.menuEntries(p).first?.detail != nil,
                      let badge = UIScript.frames["menu-detail-0"],
                      let key = UIScript.frames["menu-key-0"] else { return "" }
                return "\(Int((key.minX - badge.maxX).rounded()))"
            }(),
            // Height of the selected row, as laid out.
            "row_height": "\(Int((UIScript.frames["thread-\(m.selectedThreadId ?? -1)"]?.height ?? 0).rounded()))",
            // Width of the selected row, as laid out: the width the list
            // is given, which a panel opened over it must not change.
            // Room between the flag of the selected row and the right
            // edge of its fill (`layout.row_inset`), in points, as laid
            // out; negative when the flag runs over it; empty when the
            // row has no flag.
            "selected_flag_inside": {
                let id = m.selectedThreadId ?? -1
                // A flag removed leaves its last frame behind.
                guard m.threads.first(where: { $0.id == id })?.isFlagged == true,
                      let row = UIScript.frames["thread-\(id)"], let flag = UIScript.frames["flag-\(id)"] else { return "" }
                let fillRight = row.maxX - scaled(CGFloat(Look.theme.layout.rowInset))
                return "\(Int((fillRight - flag.maxX).rounded()))"
            }(),
            // The controls of the reader's title line shown, from left to
            // right as laid out, comma-separated, in the order the theme
            // lists them (`reader.title_actions`, `ui.md`, "Boutons de
            // l'en-tête"): `folder` (in "Everything"), `pixels`,
            // `unsubscribed`, `reply_all`, `reply_sender`, `forward`,
            // `unsubscribe`, `flag`, `format` (the text | html | images
            // switch).
            "title_controls_order": titleControlsOrder(),
            "title_lead_gap": titleLeadGap(),
            // The tooltips of the move buttons of the title line shown,
            // " | " between.
            "title_move_tips": (UIScript.readerTitleActions ?? []).compactMap { name in
                ReaderTitleAction(rawValue: name)?.moveRole.map(c.moveHelp)
            }.joined(separator: " | "),
            // Heights of the buttons of the title line, as laid out, in
            // points, comma-separated (`FramedButton`, `FramedSegments`):
            // in the reader unsubscribe, the flag and the text | html
            // switch, those shown; in a reply its first command. One
            // design for reading and writing: the same height.
            "title_button_heights": {
                let ids = m.composer == nil
                    ? ["reader-reply-all", "reader-reply-sender", "reader-forward",
                       "reader-unsubscribe", "reader-flag", "format-text"]
                    : ["compose-command-send"]
                return ids.compactMap { UIScript.frames[$0] }.map { "\(Int($0.height.rounded()))" }.joined(separator: ",")
            }(),
            // How the list shows each mail (`ListLayout`, `v` `l`):
            // `columns` or `stacked`.
            "list_layout": controller.listLayout.rawValue,
            // Whether the blocks of the bar remind their key
            // (`InterfaceController.keyHints`, `v` `?`).
            "key_hints": "\(controller.keyHints)",
            // The third line of the selected row in stacked, as drawn
            // (`ListLayout.snippetLine`); empty in columns.
            "selected_snippet": controller.listLayout == .stacked
                ? ListLayout.snippetLine(m.threads.first { $0.id == m.selectedThreadId }?.snippet) : "",
            "row_width": "\(Int((UIScript.frames["thread-\(m.selectedThreadId ?? -1)"]?.width ?? 0).rounded()))",
            "folder_width": c.columns == 3 ? "\(Int((UIScript.frames["folder-column"]?.width ?? 0).rounded()))" : "0",
            "list_fraction": String(format: "%.2f", c.listFraction),
            // The folder column of the selected row in "Everything", as
            // drawn: the folder, and its account when the row has room.
            "row_folder_with_account": "\(UIScript.rowFolderWithAccount)",
            "html_text": UIScript.html["text"] ?? "",
            "html_gaps": "\((UIScript.html["gaps"] ?? "").split(separator: ";").count)",
            "html_font_loaded": UIScript.html["font"] ?? "",
            "html_font_family": UIScript.html["family"] ?? "",
            "html_inline_drawn": UIScript.html["inline"] ?? "",
            // Previews of attachments in the page (images mode): how many
            // are drawn, their sizes in pixels, the line for the others.
            "html_previews_drawn": UIScript.html["previews"] ?? "",
            "html_preview_sizes": UIScript.html["previewSizes"] ?? "",
            "html_preview_more": UIScript.html["previewMore"] ?? "",
            "html_author_font": UIScript.html["authorFont"] ?? "",
            "html_table_width": UIScript.html["tableWidth"] ?? "",
            "html_csp": UIScript.html["csp"] ?? "",
            "html_frames": UIScript.html["frames"] ?? "",
            "dark_reader": UIScript.darkReader,
            "dark_reader_fetches": UIScript.darkReaderFetches,
            "html_paper": UIScript.html["paper"] ?? "",
            "html_styled_width": UIScript.html["styledWidth"] ?? "",
            // Text sizes of the HTML page, in CSS pixels before the zoom
            // (`html_zoom` multiplies them on screen): the page's own, the
            // first element of class `probe-pt` and of `probe-small`.
            "html_body_font": UIScript.html["bodyFont"] ?? "",
            "html_pt_font": UIScript.html["ptFont"] ?? "",
            "html_small_font": UIScript.html["smallFont"] ?? "",
            // The height of their line, as laid out (CSS pixels).
            "html_pt_line": UIScript.html["ptLine"] ?? "",
            "html_small_line": UIScript.html["smallLine"] ?? "",
            "web_views": "\(UIScript.webViews)",
            "web_pages": "\(UIScript.webPages)",
            // The zoom of the HTML page: the text size (1 at 12 pt).
            "html_zoom": controller.readerWeb.map { String(format: "%.2f", Double($0.pageZoom)) } ?? "",
            "html_styled_background": UIScript.html["styledBackground"] ?? "",
            "html_body_color": UIScript.html["bodyColor"] ?? "",
            // The line under the title of the reader (`Look.readerTitleLine`).
            "reader_title_line": "\(Look.readerTitleLine != .clear)",
            "html_styled_color": UIScript.html["styledColor"] ?? "",
            "html_kept_background": UIScript.html["keptBackground"] ?? "",
            "html_nested_background": UIScript.html["nestedBackground"] ?? "",
            "html_label_background": UIScript.html["labelBackground"] ?? "",
            "html_end_in_frame": UIScript.html["endInFrame"] ?? "",
            "html_page_taller": UIScript.html["pageTaller"] ?? "",
            "html_frame_width": UIScript.html["frameWidth"] ?? "",
            "html_frame_scale": UIScript.html["frameScale"] ?? "",
            "html_letter_offset": UIScript.html["letterOffset"] ?? "",
            "html_overflow_x": UIScript.html["overflowX"] ?? "",
            "html_right_in_frame": UIScript.html["rightInFrame"] ?? "",
            "html_offset": "\(c.htmlOffset)",
            // The folder workflow: steps `z` can undo, a suspect move
            // waiting for its confirmation (its sender), the question shown,
            // and the decision of the contact under the cursor (its own, or
            // its domain's after "@").
            "undo_count": "\(m.undoStack.count)",
            "suspect": m.suspectMove?.addr ?? "",
            "choice": c.activeChoice.map { c.choiceTitle($0) } ?? "",
            // The rows of the choice shown, "key label | key label".
            // The row of the open choice highlighted with the arrows (or
            // first when it opens, for the AI menu), empty if none.
            "choice_index": c.choiceIndex.map(String.init) ?? "",
            "choice_rows": c.activeChoice.map { ch in c.choiceEntries(ch).map { "\($0.key) \($0.label)" }.joined(separator: " | ") } ?? "",
            // The AI panel of the reply (`AIPanel`): `none`, `running`,
            // `proposal`, `failed`; its title, the text received, the
            // proposal (a replacement as `[-removed-]{+added+}`, subjects
            // joined by " | "), the failure.
            "ai_state": {
                switch m.aiRun?.phase {
                case nil: "none"
                case .running?: "running"
                case .proposal?: "proposal"
                case .failed?: "failed"
                }
            }(),
            "ai_title": m.aiRun?.title ?? "",
            // Room between the AI panel's frame and its title, in points,
            // as laid out: `left,top` (`AIPanel.inset`); empty without a
            // panel. AppKit's y goes up: the top of a frame is its maxY.
            "ai_panel_inset": {
                guard m.aiRun != nil, let panel = UIScript.frames["ai-panel"],
                      let title = UIScript.frames["ai-panel-title"] else { return "" }
                return "\(Int((title.minX - panel.minX).rounded())),\(Int((panel.maxY - title.maxY).rounded()))"
            }(),
            "ai_text": (m.aiRun?.text ?? "").replacingOccurrences(of: "\n", with: "\\n"),
            "ai_diff": {
                guard case .proposal(.replace(let segments, _))? = m.aiRun?.phase else { return "" }
                return AI.diffText(segments).replacingOccurrences(of: "\n", with: "\\n")
            }(),
            // A proposal only read, or a list of choices, as text
            // (`AI.resultText`, line breaks as `\n`).
            "ai_result": {
                guard case .proposal(let p)? = m.aiRun?.phase else { return "" }
                switch p {
                case .text, .summary, .verdict, .choices, .events, .contact: return AI.resultText(p).replacingOccurrences(of: "\n", with: "\\n")
                default: return ""
                }
            }(),
            // A sorting under way (`a` `s`): "done/total", empty otherwise;
            // the suggestions of the rows shown, and the one of the row
            // under the cursor ("target: reason").
            // Where the AI shows (`InterfaceController.aiPlacement`): `center`,
            // `headers`, `none`.
            "ai_placement": c.aiPlacement,
            "ai_sort": m.aiSort.map { "\($0.done)/\($0.total)" } ?? "",
            "ai_suggestions": "\(m.aiSuggestions.count)",
            // The text of the status bar's message, as shown.
            "status_message": StatusMessage.current(model: m, controller: c)?.text ?? "",
            "selected_suggestion": m.selectedSuggestion.map { "\($0.target): \($0.reason)" } ?? "",
            // The text of a list proposal Return takes, from 1 as the
            // panel numbers them; empty without a list.
            "ai_choice": {
                switch m.aiRun?.phase {
                case .proposal(.subjects)?, .proposal(.choices)?, .proposal(.events)?: "\((m.aiRun?.choice ?? 0) + 1)"
                default: ""
                }
            }(),
            "ai_subjects": {
                guard case .proposal(.subjects(let items))? = m.aiRun?.phase else { return "" }
                return items.joined(separator: " | ")
            }(),
            "ai_error": {
                guard case .failed(let message)? = m.aiRun?.phase else { return "" }
                return message
            }(),
            "contact_addr": c.contacts.indices.contains(c.screenIndex) ? c.contacts[c.screenIndex].addr : "",
            "contact_decision": c.contacts.indices.contains(c.screenIndex)
                ? c.contacts[c.screenIndex].screeningTarget ?? c.contacts[c.screenIndex].domainTarget.map { "@" + $0 } ?? ""
                : "",
            // The reply being written (`reponse.md`): whether one is open,
            // what the core prepared, the text with `|` at the caret (line
            // breaks as `\n`), its lines as drawn, and the mails waiting
            // to leave.
            "composing": "\(m.composer != nil)",
            "compose_from": m.composer?.headers.from.addr ?? "",
            "compose_from_account": m.composer.flatMap { c in m.senders.first { $0.accountId == c.headers.sendAccountId }?.account } ?? "",
            "compose_senders": m.senders.map(\.addr).joined(separator: ","),
            "compose_to": m.composer.map { $0.headers.to.map(\.addr).joined(separator: ",") } ?? "",
            "compose_cc": m.composer.map { $0.headers.cc.map(\.addr).joined(separator: ",") } ?? "",
            "compose_bcc": m.composer.map { $0.headers.bcc.map(\.addr).joined(separator: ",") } ?? "",
            "compose_bcc_shown": "\(m.composer?.showsBcc ?? false)",
            "compose_subject": m.composer?.headers.subject ?? "",
            // The part of the subject selected (⇧⌥←, ⌘A), empty when none.
            "compose_subject_selection": m.composer?.subjectLine.selectedText ?? "",
            "compose_focus": m.composer?.focus.rawValue ?? "",
            "compose_line": m.composer.map { $0.line.beforeCursor + "|" + String($0.line.text.dropFirst($0.line.cursor)) } ?? "",
            // The line is a whole-text selection (an address taken back
            // with ⌫ or a click): typing or ⌫ replaces all of it.
            "compose_line_selected": "\(m.composer?.line.selectedAll ?? false)",
            "compose_suggestions": m.composer.map { $0.suggestions.map(\.addr).joined(separator: ",") } ?? "",
            "compose_attachments": m.composer.map { $0.attachments.map(\.filename).joined(separator: ",") } ?? "",
            "compose_attachment_index": m.composer.map { String($0.attachmentIndex) } ?? "",
            "compose_suggestion_index": m.composer?.suggestionIndex.map(String.init) ?? "",
            "compose_after": m.composer.flatMap { Compose.afterSend($0.draft, chosen: $0.headers.afterSend) } ?? "",
            "compose_from_help": m.composer == nil ? "" : Compose.fromHelp(key: m.keymap.mention(.composeFrom, in: Keymap.composeChain)),
            "compose_filing_help": m.composer.flatMap { Compose.offersFiling($0.draft) ? $0 : nil } == nil ? "" : Compose.filingHelp(key: m.keymap.mention(.composeFiling, in: Keymap.composeChain)),
            "compose_filing_hint": m.composer?.focus == .filing ? Compose.filingFocusHint : "",
            "compose_filing": m.composer.flatMap { Compose.filingValue($0.draft, chosen: $0.headers.afterSend, names: m.folderNames) } ?? "",
            // The text as the editor last reported it, `|` at the cursor in
            // text only (its offsets are UTF-16 units, as `NSString`'s).
            "compose_text": m.composer.map { c in
                let t = c.body as NSString
                guard c.format == .text, let r = m.editorState.textRange, r.start <= t.length else {
                    return c.body.replacingOccurrences(of: "\n", with: "\\n")
                }
                return (t.substring(to: r.start) + "|" + t.substring(from: r.start)).replacingOccurrences(of: "\n", with: "\\n")
            } ?? "",
            "compose_format": m.composer?.format.rawValue ?? "",
            // The mode the next mail starts in (`compose.format`), which a
            // conversion by ⇧⌘T writes.
            "compose_default_format": m.composeFormats.defaultFormat,
            "editor_ready": "\((m.editor as? EditorBridge)?.isReady ?? false)",
            "editor_focused": "\(m.editorState.focused)",
            "editor_modal": "\(m.editorState.modal)",
            "editor_marks": [m.editorState.marks.bold ? "bold" : nil, m.editorState.marks.italic ? "italic" : nil,
                             m.editorState.marks.underline ? "underline" : nil, m.editorState.marks.link ? "link" : nil]
                .compactMap { $0 }.joined(separator: ","),
            "editor_block": m.editorState.block,
            "editor_recent_fonts": MacFonts.recent.joined(separator: ","),
            "compose_saved": m.composer.map { "\(!$0.isDirty)" } ?? "",
            "compose_written": m.composer.map { "\($0.isWritten)" } ?? "",
            // The text selected in the reply (line breaks as `\n`).
            "compose_selection": m.editorState.selection.replacingOccurrences(of: "\n", with: "\\n"),
            "sending_count": "\(m.sending.count)",
            "fullscreen_toggles": "\(UIScript.fullScreenToggles)",
            // The reply's text is the window's focused view: what the
            // accessibility API gives another app (Kerlig) is WebKit's.
            "ax_focused": "\(controller.editorView.window?.firstResponder === controller.editorView)",
            "editor_messages": (m.editor as? EditorBridge).map { $0.received.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: ",") } ?? "",
            "editor_in_window": "\(controller.editorView.window != nil)",
        ]
        return main.merging(preferencesState()) { $1 }.merging(aiPreferencesState()) { $1 }.merging(agentsPreferencesState()) { $1 }
            .merging(preferencesFoldersState()) { $1 }
            .merging(appearanceState()) { $1 }
            .merging(preferencesShortcutsState()) { $1 }
    }

    /// `title_controls_order`: the controls of the title line shown, from
    /// left to right as laid out, comma-separated, in the order the theme
    /// lists them (`reader.title_actions`, `ui.md`, "Boutons de l'en-tête").
    /// Only the controls of the current list (`reader_actions`) are read,
    /// sorted by where they are laid out: a frame left behind by a control
    /// that went away would sort wrong.
    private func titleControlsOrder() -> String {
        guard model.composer == nil else { return "" }
        let laidOut = (UIScript.readerTitleActions ?? []).compactMap { action -> (String, CGFloat)? in
            guard let id = Self.titleControlFrame[action], let f = UIScript.frames[id] else { return nil }
            return (Self.titleControlName[action] ?? action, f.minX)
        }
        return laidOut.sorted { $0.1 < $1.1 }.map { $0.0 }.joined(separator: ",")
    }

    /// `title_lead_gap`: the room between the end of the subject and the
    /// first control of the title line, in points, on one line; empty
    /// without either. Small when the controls before the spring follow the
    /// subject (`->` in `reader.title_actions`), large when they all sit at
    /// the right end.
    private func titleLeadGap() -> String {
        guard model.composer == nil, let subject = UIScript.frames["reader-subject"] else { return "" }
        let lefts = (UIScript.readerTitleActions ?? []).compactMap { action -> CGFloat? in
            guard let id = Self.titleControlFrame[action], let f = UIScript.frames[id] else { return nil }
            return f.minX
        }
        guard let first = lefts.min() else { return "" }
        return String(Int((first - subject.maxX).rounded()))
    }

    /// The frame of each control of the title line, by its name in
    /// `reader.title_actions` (`title_controls_order`).
    private static let titleControlFrame = ["folder_name": "reader-folder", "show_all": "reader-show-all",
        "pixels": "reader-pixels", "unsubscribed": "reader-unsubscribed", "reply_all": "reader-reply-all",
        "reply_sender": "reader-reply-sender", "forward": "reader-forward", "unsubscribe": "reader-unsubscribe",
        "flag": "reader-flag", "text_or_html": "format-text"]
        // A move: `move_todo` is `reader-move-todo`.
        .merging(ReaderTitleAction.allCases.compactMap { a in a.moveRole.map { (a.rawValue, "reader-move-\($0)") } }) { a, _ in a }
    /// Its short name in `title_controls_order`, a move by its own name.
    private static let titleControlName = ["folder_name": "folder", "show_all": "show_all", "pixels": "pixels",
        "unsubscribed": "unsubscribed", "reply_all": "reply_all", "reply_sender": "reply_sender",
        "forward": "forward", "unsubscribe": "unsubscribe", "flag": "flag", "text_or_html": "format"]

    /// The state of the agents in the AI tab (`UITests/README.md`): empty until it
    /// appeared.
    func agentsPreferencesState() -> [String: String] {
        guard let a = UIScript.preferencesAgents, a.loaded else { return [:] }
        let desktop: String = switch a.desktop {
        case .none: ""
        case .absent: "absent"
        case .configured: "configured"
        case .elsewhere(let path): "elsewhere: \(path)"
        case .failed(let reason): "failed: \(reason)"
        }
        return [
            "prefs_tab": UIScript.tabName(model.preferencesTab),
            "agents_desktop": desktop,
            "agents_filing": a.allowFiling.map { $0 ? "true" : "false" } ?? "",
            "agents_message": a.message ?? "",
            "agents_error": a.error ?? "",
        ]
    }

    /// The AI tab's state (`UITests/README.md`): empty until it appeared.
    func aiPreferencesState() -> [String: String] {
        guard let ai = UIScript.preferencesAI, let s = ai.status else { return [:] }
        let p = s.active
        let test: String = switch ai.testResult {
        case .ready(let t): "ready: \(t)"
        case .failed(let t): "failed: \(t)"
        case nil: ""
        }
        return [
            "ai_enabled": "\(s.enabled)",
            "ai_provider": s.provider,
            // Each provider of the menu and its mark: `claude:configured`…
            "ai_provider_choices": s.providers.map { "\($0.id):\($0.configured == true ? "configured" : "not")" }.joined(separator: ","),
            "ai_access": s.access ?? "",
            "ai_route": s.route,
            "ai_models": "\(s.models.fast ?? ""),\(s.models.default ?? ""),\(s.models.high ?? "")",
            "ai_path": p?.path ?? "",
            "ai_url": p?.url ?? "",
            "ai_key": p.map { $0.keySaved ? "saved \($0.keyHint ?? "")" : "none" } ?? "",
            "ai_test_shown": "\(p.map { AISettings.showsTest($0, draftKey: ai.draftKey) } ?? false)",
            "ai_access_rows": p.map { AISettings.accessRows($0).map(\.access).joined(separator: ",") } ?? "",
            "ai_key_calls": (UIScript.setupCore?.aiKeyCalls ?? []).joined(separator: " | "),
            "ai_model_choices": ai.models.map { ($0.defaults ? "defaults: " : "") + $0.models.map(\.id).joined(separator: ",") } ?? "",
            "ai_in_clear": "\(AISettings.inClear(p?.url ?? ""))",
            "ai_ready": "\(s.ready)",
            "ai_reason": AISettings.reasonText(s) ?? "",
            "ai_test": test,
            "ai_privacy": p.map(AISettings.privacy) ?? "",
            "ai_error": ai.error ?? "",
            // The line under the provider, and the sheet "Configure…".
            "ai_summary": AISettings.summary(s, test: ai.testResult).text,
            "ai_configuring": "\(ai.configuring)",
            "ai_prompts_opened": ai.openedPromptsFolder ?? "",
            // The files of that folder, sorted: the examples the core wrote.
            "ai_prompts_files": ai.openedPromptsFolder.map { dir in
                ((try? FileManager.default.contentsOfDirectory(atPath: dir)) ?? []).filter { $0.hasSuffix(".toml") }.sorted().joined(separator: ",")
            } ?? "",
            "prefs_tab": UIScript.tabName(model.preferencesTab),
        ]
    }

    /// The Appearance tab (`UITests/README.md`): empty until it appeared.
    /// `prefs_theme_own`: the keys the selected theme writes with their
    /// values, `key=value` joined by `; `; `prefs_theme_value_<key>` each
    /// value shown, preview included; `prefs_theme_help_<key>` the tooltip
    /// of its label.
    func appearanceState() -> [String: String] {
        guard let e = UIScript.preferencesAppearance else { return [:] }
        var out: [String: String] = [
            "prefs_tab": UIScript.tabName(model.preferencesTab),
            "prefs_themes": (e.builtinEntries + e.userEntries).map(\.name).joined(separator: ","),
            "prefs_theme_names": (e.builtinEntries + e.userEntries).map(\.displayName).joined(separator: ","),
            "prefs_theme_selected": e.selected ?? "",
            "prefs_theme_current": e.current,
            "prefs_theme_parent": e.selectedEntry?.parent ?? "",
            "prefs_theme_editable": "\(e.editable)",
            "prefs_theme_refused": e.selectedEntry?.error?.text ?? "",
            "prefs_theme_error": e.error ?? "",
            "prefs_theme_undo": "\(e.undoStack.count)",
            "prefs_theme_redo": "\(e.redoStack.count)",
            "prefs_theme_search": e.search,
            "prefs_theme_only_modified": "\(e.onlyModified)",
            "prefs_theme_rows": ThemeSection.allCases.flatMap { e.rows($0) }.joined(separator: ","),
            "prefs_theme_menu_choices": UIScript.themeMenuChoices.sorted().joined(separator: ","),
            "prefs_theme_unfolded": ThemeSection.allCases.map(\.rawValue).filter(UIScript.themeUnfolded.contains).joined(separator: ","),
            "prefs_theme_sheet": e.sheet?.id ?? "",
            "prefs_theme_export": e.lastExport ?? "",
            "prefs_theme_children": e.children.map(\.name).joined(separator: ","),
            // The drawings of the preview so far, and the row height of the
            // theme it last drew in: a change shows there before the core
            // writes it (a drag).
            "prefs_theme_preview": "\(e.previewDrawn)",
            "prefs_theme_preview_row_height": e.previewTheme.map { "\(Int($0.layout.rowHeight))" } ?? "",
            "prefs_palettes": e.palettes.map(\.name).joined(separator: ","),
            "prefs_theme_palette_light": e.theme?.palette?.light ?? "",
            "prefs_theme_palette_dark": e.theme?.palette?.dark ?? "",
            "prefs_theme_colors_customized": "\(e.ownCount(.colors))",
        ]
        let keys = e.catalog?.keys ?? []
        out["prefs_theme_own"] = keys.filter { e.isOwn($0.key) }
            .map { "\($0.key)=\(e.value($0.key)?.text(kind: $0.kind) ?? "")" }.joined(separator: "; ")
        // The keys whose value shows a caution under its row.
        out["prefs_theme_cautions"] = keys.filter { ThemeKeyText.caution($0.key, e.value($0.key)?.string) != nil }
            .map(\.key).joined(separator: ",")
        out["prefs_theme_warnings"] = keys.filter { !e.warnings($0.key).isEmpty }.map(\.key).joined(separator: ",")
        for k in keys {
            out["prefs_theme_value_\(k.key)"] = e.value(k.key)?.text(kind: k.kind) ?? ""
            // The tooltip of its label, as the row gives it to `.help`.
            out["prefs_theme_help_\(k.key)"] = e.labelHelp(k.key)
        }
        return out
    }

    /// The Folders tab (`UITests/README.md`): empty while closed. The rows
    /// as `id`, a gap as `|`; the names and keys chosen as `id=value`; the
    /// problems as `id: message`.
    func preferencesFoldersState() -> [String: String] {
        guard let f = UIScript.preferencesFolders else { return [:] }
        let rows = { (rows: [FolderRow]) in rows.map { $0.isSeparator ? "|" : $0.id }.joined(separator: ",") }
        let all = f.folders + f.screens
        let problems = f.problems
        return [
            // Also given by the AI tab, which may not have appeared.
            "prefs_tab": UIScript.tabName(model.preferencesTab),
            "prefs_folders": rows(f.folders),
            "prefs_screens": rows(f.screens),
            "prefs_folder_names": all.filter { !$0.name.isEmpty }.map { "\($0.id)=\($0.name)" }.joined(separator: ","),
            "prefs_folder_keys": all.compactMap { r in r.key.map { "\(r.id)=\($0)" } }.joined(separator: ","),
            "prefs_folder_problems": all.compactMap { r in
                problems[r.id].map { p in "\(r.id): " + [p.conflict, p.name, p.warning].compactMap { $0 }.joined(separator: "; ") }
            }.joined(separator: " | "),
            "prefs_folders_selection": f.selection ?? "",
            "prefs_folders_focus": f.focus.map { f in
                switch f {
                case .name(let id): "name:\(id)"
                case .key(let id): "key:\(id)"
                }
            } ?? "",
            "prefs_folders_saves": "\(f.saves)",
            // The window can be resized (its style, `PreferencesWindow`).
            "prefs_resizable": "\(UIScript.preferencesWindow?.styleMask.contains(.resizable) ?? false)",
            "prefs_folders_error": f.error ?? "",
        ]
    }

    /// The Shortcuts tab (`UITests/README.md`): empty while closed. Each
    /// row as `table action=keys`, its keys separated by spaces, a row of a
    /// menu as `opener+key` (`-` without an opener); the rows shown by id.
    func preferencesShortcutsState() -> [String: String] {
        guard let s = UIScript.preferencesShortcuts else { return [:] }
        func keys(_ r: ShortcutRow) -> String {
            // A key of another table (section 12.6) as `[table]key`.
            r.keys.map { k in
                if k.fromFile { return "[\(k.table)]\(k.key)" }
                guard let openers = r.openers else { return k.key }
                return "\(openers.first ?? "-")+\(k.key)"
            }.joined(separator: " ")
        }
        let capture: String = switch s.capture {
        case .add(let id): "add:\(id)"
        case .replace(let id, let key): "replace:\(id):\(key)"
        case .search: "search"
        case nil: ""
        }
        return [
            "prefs_tab": UIScript.tabName(model.preferencesTab),
            "prefs_shortcuts_keys": s.sections.flatMap(\.rows).map { "\($0.id)=\(keys($0))" }.joined(separator: " | "),
            "prefs_shortcuts_shown": s.shown.flatMap(\.rows).map(\.id).joined(separator: ","),
            "prefs_shortcuts_modified": s.sections.flatMap(\.rows).filter(\.modified).map(\.id).joined(separator: ","),
            "prefs_shortcuts_notice": (s.notices.map(\.text) + [s.undoError].compactMap { $0 }).joined(separator: " | "),
            "prefs_shortcuts_undo": "\(s.undo != nil)",
            "prefs_shortcuts_error": s.rowError.map { "\($0.row): \($0.text)" } ?? "",
            "prefs_shortcuts_readonly": "\(s.readOnly)",
            "prefs_shortcuts_capture": capture,
            "prefs_shortcuts_capture_focused": "\(s.captureFocused)",
            "prefs_shortcuts_key_filter": s.keyFilter ?? "",
            "prefs_shortcuts_saves": "\(s.saves)",
        ]
    }

    /// The Preferences' fields (`UITests/README.md`): empty while closed.
    func preferencesState() -> [String: String] {
        guard let list = UIScript.preferencesList, let s = UIScript.preferencesSetup else { return [:] }
        let names: [AccountSetup.Section: String] = [.imap: "imap", .smtpPassword: "smtp-password", .smtp: "smtp", .server: "server", .importScreen: "import"]
        let act = UIScript.preferencesActivation
        let settings = UIScript.preferencesSettings
        let addresses = UIScript.preferencesAddresses
        let pw = UIScript.preferencesPassword
        let corr = UIScript.preferencesCorrespondents
        let share = UIScript.preferencesSharing
        let syncStatus = UIScript.preferencesSyncStatus
        // A plan as one line: `role=folder` for each role, `+` before a
        // folder to create.
        func roles(_ p: ServerPlan?) -> String {
            (p?.roles ?? []).map { "\($0.role)=\(p!.isNew($0.path) ? "+" : "")\($0.path)" }.joined(separator: ",")
        }
        let sections = s.sectionsShown.compactMap { names[$0] }
        let selection: String = {
            switch list.selection {
            case .add: return "add"
            case .account(let id): return list.items.first { $0.id == id }?.key ?? "\(id)"
            case nil: return ""
            }
        }()
        let focused: String = {
            guard let w = UIScript.preferencesWindow, let r = w.firstResponder as? NSText,
                  let field = r.delegate as? NSView else { return "" }
            return UIScript.frames.first { $0.key.hasPrefix("prefs-") && $0.value.contains(field.convert(field.bounds, to: nil).center) }?.key ?? "?"
        }()
        let accountStates = list.items.map { a in
            let st = !a.enabled ? "inactive" : (a.shownError != nil ? "error" : "active")
            return "\(a.key):\(st)"
        }.joined(separator: ",")
        let selectedAccount: AccountInfo? = {
            if case .account(let id) = list.selection { return list.items.first { $0.id == id } }
            return nil
        }()
        let correspondentsOffered = selectedAccount.map { !$0.isReadOnly && $0.enabled && !$0.isCorrespondentsAccepted } ?? false
        let syncStatusOffered = selectedAccount.map { $0.kind == "imap" && $0.isInConfig && $0.enabled } ?? false
        let accounts: [String: String] = [
            "prefs_accounts": list.items.map(\.key).joined(separator: ","),
            "prefs_account_states": accountStates,
            "prefs_selection": selection,
            "prefs_error": list.error ?? "",
            // The error the selected account's page shows under its address.
            "prefs_account_error": selectedAccount?.shownError ?? "",
            "prefs_focus": focused,
            "setup_email": s.email,
            "setup_name": s.displayName,
            "setup_password_set": "\(!s.password.isEmpty)",
            "setup_sections": sections.joined(separator: ","),
            "setup_imap_host": s.imapServer?.host ?? "",
            "setup_imap_user": s.imapServer?.username ?? "",
            "setup_imap_reason": s.imapReason ?? "",
            "setup_smtp_host": s.smtpServer?.host ?? "",
            "setup_smtp_user": s.smtpServer?.username ?? "",
            "setup_smtp_reason": s.smtpReason ?? "",
            "setup_smtp_password_reason": s.smtpPasswordReason ?? "",
            "setup_error": s.error ?? "",
            "setup_busy": s.busy ?? "",
            "setup_added": s.added ?? "",
            "setup_oauth_flow": s.oauthFlow ?? "",
            "setup_oauth_url": s.oauthUrl ?? "",
            "setup_oauth_signed_in": "\(s.oauthSignedIn)",
            "setup_calls": (UIScript.setupCore?.calls ?? []).joined(separator: " | "),
            "setup_opened": (UIScript.setupCore?.opened ?? []).joined(separator: " | "),
            "setup_look_only": "\(s.plan?.lookOnly == true)",
            "setup_storage_messages": s.storage?.totalMessages.map(String.init) ?? "",
            "setup_storage_source": {
                guard let storage = s.storage else { return "" }
                switch storage.serverVolume {
                case .byFolder: return "folders"
                case .quota(_, _, true): return "google-quota"
                case .quota(_, _, false): return "quota"
                case nil: return "none"
                }
            }(),
            "setup_storage_folders": (s.storage?.folders ?? []).map(\.name).joined(separator: ","),
            "setup_storage_tight": "\(s.storage?.diskSpaceTight == true)",
            "setup_created": s.plan?.created.joined(separator: ",") ?? "",
            "setup_roles": roles(s.plan),
            "activation_plan": "\(act?.plan != nil)",
            "activation_import": "\(act?.importShown == true)",
            "activation_created": act?.plan?.created.joined(separator: ",") ?? "",
            "activation_roles": roles(act?.plan),
            "activation_error": act?.error ?? "",
            "activation_done": act?.done ?? "",
            "setup_app_password": s.appPassword?.rawValue ?? "",
            "setup_app_password_guide": s.appPassword?.guide().absoluteString ?? "",
            "password_account": pw?.key ?? "",
            "password_editing": "\(pw?.editing == true)",
            "password_set": "\(pw?.password.isEmpty == false)",
            "password_app": pw?.appPassword?.rawValue ?? "",
            "password_error": pw?.error ?? "",
            "password_saved": pw?.saved ?? "",
            // The width of the field as laid out: 0 when a grouped form
            // gave it no room, which no click can reach.
            "password_field_width": "\(Int((UIScript.frames["prefs-new-password"]?.width ?? 0).rounded()))",
            "account_edit_name": settings?.displayName ?? "",
            "account_edit_key": settings?.key ?? "",
            "account_edit_active": "\(settings?.isActive == true)",
            "account_edit_color": settings?.color ?? "",
            "prefs_account_colors": list.items.compactMap { a in a.color.map { "\(a.key)=\($0)" } }.joined(separator: ","),
            "account_edit_saved": settings?.saved ?? "",
            "account_edit_error": settings?.error ?? "",
            // The addresses of the page: each identity `address(name)`,
            // its signature's lines joined by `/`.
            "addresses_account": addresses?.key ?? "",
            "addresses_signature": (addresses?.signature ?? "").replacingOccurrences(of: "\n", with: "/"),
            "addresses_identities": (addresses?.rows ?? []).map { "\($0.email)(\($0.name))" }.joined(separator: ","),
            "addresses_signatures": (addresses?.rows ?? []).map { $0.signature.replacingOccurrences(of: "\n", with: "/") }.joined(separator: "|"),
            "addresses_changed": "\(addresses?.hasChanges == true)",
            "addresses_saved": addresses?.saved ?? "",
            "addresses_error": addresses?.error ?? "",
            "correspondents_account": corr?.key ?? "",
            "correspondents_offered": "\(correspondentsOffered)",
            "correspondents_done": corr?.done ?? "",
            "correspondents_error": corr?.error ?? "",
            "setup_share": "\(s.shareSettings)",
            "setup_share_author": s.syncAuthor,
            "setup_share_locked": "\(s.sharingLocked)",
            "setup_shared_authors": s.test?.shared?.authors.joined(separator: ",") ?? "",
            "share_account": share?.key ?? "",
            "share_on": "\(share?.isOn == true)",
            "share_author": share?.author ?? "",
            "share_state": share?.status.map(ConfigSyncDisplay.state) ?? "",
            // The other Macs: `name`, or `name:refused`.
            "share_authors": share?.status?.authors.map { $0.isRefused ? "\($0.name):refused" : $0.name }.joined(separator: ",") ?? "",
            "share_confirming": share?.confirmingRevert ?? "",
            "share_saved": share?.saved ?? "",
            "share_error": share?.error ?? "",
            "sync_status_offered": "\(syncStatusOffered)",
            "sync_status_open": "\(syncStatus != nil)",
            "sync_status_account": syncStatus?.key ?? "",
            "sync_status_state": syncStatus?.status?.state ?? "",
            "sync_status_mode": syncStatus?.status.map(SyncStatusDisplay.modeSummary) ?? "",
            "sync_status_passes": syncStatus?.status.map { "\($0.passes)" } ?? "",
            "sync_status_folders": syncStatus?.status.map {
                SyncStatusDisplay.sortedFolders($0.folders).map { "\($0.role)=\($0.path)" }.joined(separator: ",")
            } ?? "",
            "sync_status_disk": syncStatus?.status?.diskBytes.map(String.init) ?? "",
            "sync_status_folder_disk": syncStatus?.status.map {
                SyncStatusDisplay.sortedFolders($0.folders).map { "\($0.role)=\($0.diskBytes ?? 0)" }.joined(separator: ",")
            } ?? "",
            "sync_status_error": syncStatus?.error ?? "",
        ]
        return accounts
    }
}

private extension CGRect {
    var center: CGPoint { CGPoint(x: midX, y: midY) }
}

/// The window of UI script mode. It says it is the key window, without the
/// app ever being activated: WebKit gives its page the focus, and so the
/// keys, only in the key window, and the editor of a reply's text is a web
/// view (`EditorWebView.swift`). Nothing reaches the user's keyboard: the
/// app stays inactive, the window off screen and transparent.
/// `send_draft`'s answer to an agent: its request.
private struct AgentSendResult: Decodable {
    let requestId: Int
}

final class ScriptWindow: NSWindow {
    override var isKeyWindow: Bool { true }
    override var canBecomeKey: Bool { true }
    /// Where `hover` put the pointer, in the window. SwiftUI reads the
    /// pointer's place from the window again after a layout, to tell the
    /// views made under it: the real pointer, elsewhere, would take the
    /// hover away.
    var pointer: NSPoint?
    override var mouseLocationOutsideOfEventStream: NSPoint { pointer ?? super.mouseLocationOutsideOfEventStream }

    /// Makes SwiftUI follow the pointer of the script (`hover`) whatever
    /// the Mac's own does. It drops every hover while the Mac's pointer is
    /// hidden (`+[NSCursor _isHidden]`), and macOS hides it while the screen
    /// is locked and as soon as the user types: the scenarios that hover
    /// failed at random, depending on what the user was doing.
    ///
    /// Swift note: Objective-C finds a method by name when it is called, so
    /// a program can replace one while it runs. The method is private to
    /// AppKit: if a later macOS drops it, nothing is replaced. Debug builds
    /// only, as the rest of UI script mode.
    static func followScriptPointer() {
        #if DEBUG
        guard let method = class_getClassMethod(NSCursor.self, NSSelectorFromString("_isHidden")) else { return }
        let never: @convention(block) (AnyObject) -> Bool = { _ in false }
        method_setImplementation(method, imp_implementationWithBlock(never))
        #endif
    }
}
