import SwiftUI

/// The tabs of the Preferences, one per subject (`ui.md`, "Préférences").
enum PreferencesTab: Hashable {
    case accounts
    /// The AI NiceMailer calls, and the outside agents that call NiceMailer.
    case ai
    case folders
    case appearance
    case shortcuts
}

/// The Preferences window (the app menu's "Settings…", ⌘,): the accounts
/// (`docs/accounts.md`, "In the app"), the AI (`docs/ai.md`, "Settings")
/// with the AI agents (`docs/mcp.md`, "In the app"), the folders
/// (`docs/configuration.md`, "Folder names"), the themes (`themes.md`,
/// section 12) and the keys (`docs/keymap.md`, "Settings > Shortcuts").
///
/// Its controls are the Mac's standard ones in either theme: a window of
/// settings is not a place for the geek theme's keys.
///
/// SwiftUI note: a `Settings` scene (`NiceMailerApp`) gives the menu item
/// and its shortcut for free; the view only says what the window holds. A
/// `TabView` there shows its tabs as the toolbar of a settings window.
struct PreferencesView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        // Swift note: `@Bindable` gives bindings (`$m.preferencesTab`) to
        // the properties of an `@Observable` object read from the
        // environment.
        @Bindable var m = model
        Group {
            if let core = model.accountsCore {
                TabView(selection: $m.preferencesTab) {
                    // The window's title follows the tab shown.
                    AccountsPane(client: core)
                        .preferencesPane()
                        .navigationTitle(L("Accounts"))
                        .tabItem { Label(L("Accounts"), systemImage: "person.crop.circle") }
                        .tag(PreferencesTab.accounts)
                    // The icon of the AI block of the status bar.
                    AIPane(client: core)
                        .preferencesPane()
                        .navigationTitle(L("AI"))
                        .tabItem { Label(L("AI"), systemImage: "sparkles") }
                        .tag(PreferencesTab.ai)
                    // The icon of the folder block of the status bar.
                    FoldersPane(client: core)
                        .preferencesPane()
                        .navigationTitle(L("Folders"))
                        .tabItem { Label(L("Folders"), systemImage: "folder") }
                        .tag(PreferencesTab.folders)
                    // The themes and their editor (`themes.md`, section
                    // 12), wider than the other tabs.
                    AppearancePane(client: core) { [model] in model.theme.apply($0) }
                        .preferencesPane(.appearance)
                        .navigationTitle(L("Appearance"))
                        .tabItem { Label(L("Appearance"), systemImage: "paintpalette") }
                        .tag(PreferencesTab.appearance)
                    ShortcutsPane(client: core)
                        .preferencesPane()
                        .navigationTitle(L("Shortcuts"))
                        .tabItem { Label(L("Shortcuts"), systemImage: "keyboard") }
                        .tag(PreferencesTab.shortcuts)
                }
                // A new connection (the core restarted) makes new panes:
                // the old ones would keep calling a closed socket. The
                // identity is the whole `TabView`'s: given to each pane, the
                // same identity made the two tabs one for SwiftUI, which
                // showed the first one's title and icon on both.
                .id(ObjectIdentifier(core))
            } else {
                Text(L("Connecting to the core…"))
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .preferencesPane(model.preferencesTab)
        // SwiftUI makes the window of a `Settings` scene without a handle
        // to resize it, whatever its content allows: the window is given
        // one here, at the width of the tab shown.
        .background(PreferencesWindow(tab: model.preferencesTab))
    }
}

extension View {
    /// The size of a tab of the Preferences: a fixed width, the height the
    /// user's, from `PreferencesWindow.minHeight` up, for the long list of
    /// the Folders tab and the form of the AI tab. On each tab, not around
    /// the `TabView`: the window of a `Settings` scene takes the size of the
    /// tab shown, from its own content. Swift note: a `maxHeight` of
    /// `.infinity` lets the window grow (`windowResizability(.contentSize)`
    /// in `NiceMailerApp`).
    func preferencesPane(_ tab: PreferencesTab = .accounts) -> some View {
        frame(width: PreferencesWindow.width(for: tab))
            .frame(minHeight: PreferencesWindow.minHeight(for: tab), idealHeight: PreferencesWindow.minHeight(for: tab),
                   maxHeight: .infinity)
    }
}

/// Makes the Preferences window resizable in height: AppKit's
/// `.resizable` style, with its width fixed and its height from
/// `minHeight` up. Drawn nothing; it only reaches the window it is in (an
/// `NSViewRepresentable`, as `MainWindowReader`).
struct PreferencesWindow: NSViewRepresentable {
    static let width: CGFloat = 720
    static let minHeight: CGFloat = 540
    /// The tab shown: the Appearance tab is wider and taller, for its three
    /// columns (`themes.md`, section 12.2).
    var tab: PreferencesTab = .accounts

    static func width(for tab: PreferencesTab) -> CGFloat { tab == .appearance ? 1080 : width }
    static func minHeight(for tab: PreferencesTab) -> CGFloat { tab == .appearance ? 640 : minHeight }

    func makeNSView(context: Context) -> ResizerView { ResizerView() }
    func updateNSView(_ view: ResizerView, context: Context) {
        view.tab = tab
        view.apply()
    }

    final class ResizerView: NSView {
        private var observers: [NSObjectProtocol] = []
        var tab: PreferencesTab = .accounts

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            if let window {
                // Again after SwiftUI sized the window: changing tab, or
                // the window coming back, may set its bounds anew.
                for name in [NSWindow.didResizeNotification, NSWindow.didBecomeKeyNotification, NSWindow.didUpdateNotification] {
                    observers.append(NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                        MainActor.assumeIsolated { self?.apply(now: true) }
                    })
                }
            }
            apply()
        }

        deinit {
            observers.forEach(NotificationCenter.default.removeObserver)
        }

        /// Later too: SwiftUI sets the window's style after the view
        /// joined it, and would take the handle away again.
        func apply(now: Bool = false) {
            Self.makeResizable(window, tab: tab)
            if now { return }
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                Self.makeResizable(self.window, tab: self.tab)
            }
        }

        static func makeResizable(_ window: NSWindow?, tab: PreferencesTab) {
            guard let window else { return }
            let width = PreferencesWindow.width(for: tab)
            let min = NSSize(width: width, height: PreferencesWindow.minHeight(for: tab))
            let max = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
            // Only what differs: setting the style or the bounds would
            // send the notifications above again.
            guard !window.styleMask.contains(.resizable) || window.contentMinSize != min || window.contentMaxSize != max else { return }
            window.styleMask.insert(.resizable)
            window.contentMinSize = min
            window.contentMaxSize = max
        }
    }
}

/// What the right side of the accounts pane shows.
enum AccountsSelection: Hashable {
    case add
    case account(Int)
}

/// The accounts, in display order, on the left; the new account's form or
/// the selected account on the right.
struct AccountsPane: View {
    @Environment(AppModel.self) private var model
    /// Swift note: `@State` keeps these objects alive across redraws; they
    /// are made once, from the client the pane was created with.
    /// `@Bindable` is not needed for `$list.selection`: `@State` of an
    /// `@Observable` object gives bindings to its properties too.
    @State private var list: AccountsList
    @State private var setup: AccountSetup
    /// The organizing of the account selected, once asked for; dropped
    /// when another account is selected.
    @State private var activation: AccountActivation?
    /// The synchronization status sheet opened for an account, if any;
    /// cleared when closed or when another account is selected.
    @State private var syncStatus: AccountSyncStatusModel?
    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
        _list = State(initialValue: AccountsList(client: client))
        _setup = State(initialValue: AccountSetup(client: client))
    }

    var body: some View {
        VStack(spacing: 0) {
            if let problem = model.configProblem {
                ConfigErrorBanner(problem: problem)
                Divider()
            }
            HStack(spacing: 0) {
                sidebar
                    .frame(width: 230)
                Divider()
                detail
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task {
            // Swift note: `[weak s]` keeps the closure from owning the
            // object that owns it (a cycle neither would ever leave).
            let (l, s) = (list, setup)
            s.onAdded = { [weak l, weak s] in
                guard let l, let s else { return }
                await l.load()
                s.proposeDisplayName(l.items)
            }
            await list.load()
            setup.proposeDisplayName(list.items)
            // Opened from the alert of the top bar: on its account.
            selectRequestedAccount()
            // No account yet: the form is what the user came for.
            if list.selection == nil { list.selection = list.items.first.map { .account($0.id) } ?? .add }
            UIScript.preferencesOpened(list: list, setup: setup)
        }
        // The alert clicked while the Preferences are already open.
        .onChange(of: model.preferencesAccountRequest) { selectRequestedAccount() }
        // The core announced a change (another client added an account,
        // a server refused its password): read the list again.
        .onChange(of: model.accountsRevision) {
            Task {
                await list.load()
                setup.proposeDisplayName(list.items)
            }
        }
        .onChange(of: list.selection) { _, new in
            if case .account(let id) = new, let selected = list.items.first(where: { $0.id == id }) {
                if selected.key != activation?.key { activation = nil }
                if selected.key != syncStatus?.key { closeSyncStatus() }
                return
            }
            activation = nil
            closeSyncStatus()
        }
        .onChange(of: list.items) { _, items in
            if let m = syncStatus, let updated = items.first(where: { $0.key == m.key }) {
                m.sync(from: updated)
            }
        }
        // A sheet of the window; in UI script mode the same view over the
        // tab, in the window the script clicks in (a sheet is a window of
        // its own, out of its reach).
        .sheet(item: UIScript.isActive ? .constant(nil) : $syncStatus) { m in
            AccountSyncStatusSheet(model: m) { closeSyncStatus() }
        }
        .overlay {
            if UIScript.isActive, let m = syncStatus {
                ZStack {
                    Color.black.opacity(0.2)
                    AccountSyncStatusSheet(model: m) { closeSyncStatus() }
                        .background(RoundedRectangle(cornerRadius: 10).fill(.background))
                }
            }
        }
    }

    /// Selects the account the top bar asked for (`preferencesAccountRequest`)
    /// and forgets the request. Before the list is read it waits: the
    /// `.task` calls this again once it is.
    private func selectRequestedAccount() {
        guard list.loaded, let key = model.preferencesAccountRequest else { return }
        model.preferencesAccountRequest = nil
        if let a = list.items.first(where: { $0.key == key }) {
            list.selection = .account(a.id)
            // Clear the new-author alert even if this account was already selected
            // (in which case `AccountDetail.onAppear` does not run again).
            model.syncAuthorsSeen(accountId: a.id)
        }
    }

    /// "Organize…" on an account only looked at: what it would do, read
    /// from the server.
    private func organize(_ a: AccountInfo) {
        let act = AccountActivation(client: client, key: a.key, email: a.email ?? a.key)
        act.onDone = { [weak list] in await list?.load() }
        activation = act
        UIScript.preferencesActivationOpened(act)
        Task { await act.prepare() }
    }

    /// Opens the synchronization status sheet for an active IMAP account
    /// (`sync_status`), showing its connection state and server folders.
    private func showSyncStatus(_ a: AccountInfo) {
        let m = AccountSyncStatusModel(client: client, account: a)
        syncStatus = m
        UIScript.preferencesSyncStatusShown(m)
        Task { await m.refresh() }
    }

    private func closeSyncStatus() {
        syncStatus = nil
        UIScript.preferencesSyncStatusShown(nil)
    }

    private var sidebar: some View {
        VStack(spacing: 0) {
            // Swift note: `List(selection:)` binds the highlighted row to
            // `selection`; each row's `.tag` says which value it stands for.
            List(selection: $list.selection) {
                Section(L("Accounts")) {
                    ForEach(list.items) { a in
                        AccountRow(account: a)
                            .tag(AccountsSelection.account(a.id))
                            .uiTarget("prefs-account-\(a.key)")
                    }
                    // A drag reorders; the buttons below do the same.
                    .onMove { offsets, destination in
                        Task { await list.move(fromOffsets: offsets, toOffset: destination) }
                    }
                }
            }
            .listStyle(.sidebar)
            Divider()
            HStack(spacing: 2) {
                Button {
                    list.selection = .add
                } label: {
                    Image(systemName: "plus").frame(width: 22, height: 18)
                }
                .help(L("Add an account"))
                .uiTarget("prefs-plus")
                Spacer()
                Button {
                    move(-1)
                } label: {
                    Image(systemName: "chevron.up").frame(width: 22, height: 18)
                }
                .help(L("Move the account up"))
                .disabled(!canMove(-1))
                .uiTarget("prefs-up")
                Button {
                    move(1)
                } label: {
                    Image(systemName: "chevron.down").frame(width: 22, height: 18)
                }
                .help(L("Move the account down"))
                .disabled(!canMove(1))
                .uiTarget("prefs-down")
            }
            .buttonStyle(.borderless)
            .padding(6)
            if let e = list.error {
                Text(e).font(.caption).foregroundStyle(.red).padding([.horizontal, .bottom], 6)
            }
        }
    }

    @ViewBuilder private var detail: some View {
        switch list.selection {
        case .account(let id):
            if let a = list.items.first(where: { $0.id == id }) {
                AccountDetail(account: a, activation: activation?.key == a.key ? activation : nil, organize: { organize(a) },
                              showSyncStatus: { showSyncStatus(a) },
                              client: client, reload: { [weak list] in await list?.load() })
                    // A new view for each account: its password field
                    // starts empty, never with what was typed for another.
                    .id(a.id)
            } else {
                AddAccountForm(setup: setup)
            }
        case .add, nil:
            AddAccountForm(setup: setup)
        }
    }

    private func canMove(_ step: Int) -> Bool {
        list.selectedId.map { list.canMove($0, by: step) } ?? false
    }

    private func move(_ step: Int) {
        guard let id = list.selectedId else { return }
        Task { await list.move(id, by: step) }
    }
}

/// Shown at the top of the Accounts pane when the core refused `config.toml`
/// or `accounts.toml` (`configuration.md`, section 4): explains why accounts
/// from `accounts.toml` are not loaded or editable until the file is fixed.
private struct ConfigErrorBanner: View {
    let problem: KeymapProblem

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .foregroundStyle(.red)
                .padding(.top, 1)
            VStack(alignment: .leading, spacing: 2) {
                Text(L("Configuration refused: accounts from accounts.toml cannot be loaded or edited."))
                    .font(.callout.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(problem.text)
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        // Paint the window background underneath the red tint so the banner
        // stays opaque and high-contrast in both Dark Mode and Light Mode.
        .background {
            Color(nsColor: .windowBackgroundColor)
                .overlay(Color.red.opacity(0.14))
        }
        .uiTarget("prefs-config-error")
    }
}

/// One account of the list: optional vertical color bar when configured,
/// status indicator (active, error or inactive), address and key or state.
private struct AccountRow: View {
    let account: AccountInfo

    var body: some View {
        HStack(spacing: 8) {
            if let hex = account.color, let ns = NSColor(hex: hex) {
                RoundedRectangle(cornerRadius: 2, style: .continuous)
                    .fill(Color(nsColor: ns))
                    .overlay(RoundedRectangle(cornerRadius: 2, style: .continuous).strokeBorder(.secondary.opacity(0.25), lineWidth: 0.5))
                    .frame(width: 4, height: 24)
                    .uiTarget("prefs-account-color-\(account.key)")
            }
            AccountStatusDot(account: account)
            VStack(alignment: .leading, spacing: 1) {
                Text(account.email ?? account.key)
                    .foregroundStyle(account.enabled ? .primary : .secondary)
                    .lineLimit(1)
                Text(AccountRow.subtitle(account))
                    .font(.caption)
                    .foregroundStyle(account.shownError != nil ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                    .lineLimit(1)
            }
        }
        .padding(.vertical, 2)
    }

    static func subtitle(_ a: AccountInfo) -> String {
        state(a) ?? a.key
    }

    /// What is special about the account, if anything.
    static func state(_ a: AccountInfo) -> String? {
        if a.kind == "archive" { return L("Archive (mbox import)") }
        if !a.enabled { return a.isInConfig ? L("Inactive") : L("Disabled: no longer in accounts.toml") }
        if a.error != nil { return L("Cannot connect") }
        if a.isReadOnly { return L("Only looked at") }
        return nil
    }
}

/// Visual status indicator in the accounts list: filled green when active,
/// filled red when active with a connection error, hollow grey when inactive.
private struct AccountStatusDot: View {
    let account: AccountInfo

    var body: some View {
        Group {
            if !account.enabled {
                Circle()
                    .strokeBorder(Color.secondary.opacity(0.6), lineWidth: 1.5)
            } else if account.shownError != nil {
                Circle()
                    .fill(Color.red)
            } else {
                Circle()
                    .fill(Color.green)
            }
        }
        .frame(width: 8, height: 8)
        .accessibilityLabel(label)
        .help(label)
        .uiTarget("prefs-account-status-\(account.key)")
    }

    private var label: String {
        if !account.enabled { return L("Inactive") }
        if account.shownError != nil { return L("Cannot connect") }
        return L("Active")
    }
}

/// Native macOS radio button (`NSButton(radioButtonWithTitle:)`), giving real
/// Aqua/Dark Mode radio chrome and an exact `.uiTarget` per option.
private struct RadioButton: NSViewRepresentable {
    let title: String
    let selected: Bool
    let action: () -> Void

    func makeNSView(context: Context) -> NSButton {
        let button = NSButton(radioButtonWithTitle: title, target: context.coordinator, action: #selector(Coordinator.clicked))
        button.state = selected ? .on : .off
        return button
    }

    func updateNSView(_ button: NSButton, context: Context) {
        context.coordinator.action = action
        if button.title != title { button.title = title }
        let target: NSControl.StateValue = selected ? .on : .off
        if button.state != target { button.state = target }
    }

    func makeCoordinator() -> Coordinator { Coordinator(action: action) }

    final class Coordinator: NSObject {
        var action: () -> Void
        init(action: @escaping () -> Void) { self.action = action }
        @objc func clicked() { action() }
    }
}

/// An account of the list, selected: organized into six blocks:
/// 1. Address (read-only) and any connection error;
/// 2. Editable account settings in `accounts.toml` (From name, key, active/inactive),
///    then the addresses it sends from and their signatures;
/// 3. Password (collapsed behind "Change password") or Microsoft sign-in;
/// 4. Correspondents (or "Only looked at" / Organize plan for read-only accounts);
/// 5. The settings shared with the other Macs;
/// 6. Synchronization status (`sync_status`, server folders per workflow role).
private struct AccountDetail: View {
    @Environment(AppModel.self) private var model
    let account: AccountInfo
    /// The organizing asked for, if any.
    let activation: AccountActivation?
    let organize: () -> Void
    let showSyncStatus: () -> Void
    /// Editable name, key and active state in `accounts.toml`.
    @State private var settingsEdit: AccountSettingsEdit
    /// A new password for the account, made once for this view.
    @State private var passwordEdit: AccountPassword
    /// A new sign-in for an OAuth2 account, made once for this view.
    @State private var oauthEdit: AccountOAuth
    /// Accepts Sent correspondents on demand after setup / activation.
    @State private var correspondentsEdit: AccountCorrespondents
    /// The settings shared with the other Macs (`AccountSharing`).
    @State private var sharing: AccountSharing
    /// The addresses of the account and their signatures.
    @State private var addresses: AccountAddressesEdit

    init(account: AccountInfo, activation: AccountActivation?, organize: @escaping () -> Void,
         showSyncStatus: @escaping () -> Void,
         client: any CoreCalling, reload: @escaping () async -> Void) {
        self.account = account
        self.activation = activation
        self.organize = organize
        self.showSyncStatus = showSyncStatus
        let settings = AccountSettingsEdit(client: client, account: account)
        settings.onSaved = reload
        _settingsEdit = State(initialValue: settings)
        let edit = AccountPassword(client: client, key: account.key, email: account.email ?? account.key)
        edit.onSaved = reload
        _passwordEdit = State(initialValue: edit)
        let oauth = AccountOAuth(client: client, key: account.key)
        oauth.onDone = reload
        _oauthEdit = State(initialValue: oauth)
        let corr = AccountCorrespondents(client: client, key: account.key)
        corr.onDone = reload
        _correspondentsEdit = State(initialValue: corr)
        let share = AccountSharing(client: client, account: account)
        share.onSaved = reload
        _sharing = State(initialValue: share)
        let addresses = AccountAddressesEdit(client: client, account: account)
        addresses.onSaved = reload
        _addresses = State(initialValue: addresses)
    }

    /// An account whose addresses can be edited: an IMAP account of
    /// `accounts.toml`, active or not (an archive has one address, and no
    /// server to send from).
    private static func editsAddresses(_ a: AccountInfo) -> Bool {
        a.kind == "imap" && a.isInConfig
    }

    /// An account that can share its settings: one of `accounts.toml`,
    /// active, that changes things on its server (`config_sync_read_only`:
    /// one only looked at never shares).
    private static func canShare(_ a: AccountInfo) -> Bool {
        a.kind == "imap" && a.isInConfig && a.enabled && !a.isReadOnly
    }

    /// An account that has an active IMAP worker (`sync_status`): active IMAP
    /// accounts declared in `accounts.toml`, including read-only ones.
    private static func isSynchronized(_ a: AccountInfo) -> Bool {
        a.kind == "imap" && a.isInConfig && a.enabled
    }

    /// An archive has no server, and an account no longer in accounts.toml
    /// has nothing to connect to: no password to give. An OAuth2 account has
    /// none either: it signs in again in the browser.
    private var takesPassword: Bool { account.signIn == .password }

    /// An active (non-read-only, enabled) account offers the one-time
    /// Correspondents button only when Sent correspondents have not been
    /// accepted yet. Right after the user clicks it, the section stays
    /// visible without the button to display the green confirmation message
    /// until the user leaves the account's page.
    private var canAcceptCorrespondents: Bool {
        !account.isReadOnly && account.enabled && !account.isCorrespondentsAccepted
    }

    private var showCorrespondentsSection: Bool {
        canAcceptCorrespondents || (!account.isReadOnly && account.enabled && correspondentsEdit.done != nil)
    }

    var body: some View {
        VStack(spacing: 0) {
            Form {
                // Block 1: read-only address (and any connection error).
                Section {
                    LabeledContent(L("Address"), value: account.email ?? "—")
                    if let e = account.shownError {
                        Text(e).foregroundStyle(.red).textSelection(.enabled)
                    }
                }
                // Block 2: editable display name, key in accounts.toml, and state.
                AccountSettingsSection(account: account, edit: settingsEdit)
                // Block 2 bis: the addresses it sends from, and their signatures.
                if Self.editsAddresses(account) {
                    AccountAddressesSection(edit: addresses)
                }
                // Block 3: password (behind "Change password") or Microsoft sign-in.
                switch account.signIn {
                case .password: PasswordSection(edit: passwordEdit)
                case .microsoft: MicrosoftSignInSection(edit: oauthEdit)
                case .none: EmptyView()
                }
                // Block 4: correspondents (or Organize plan for read-only accounts).
                if let act = activation, act.plan != nil {
                    ActivationSections(activation: act)
                } else if account.isReadOnly && account.enabled {
                    Section {
                        Text(L("NiceMailer shows the mail of this account and changes nothing on its server: no folder is created, no mail is moved, marked read or sent. New mail is screened on paper only."))
                            .fixedSize(horizontal: false, vertical: true)
                        Text(L("Organizing it creates the folders NiceMailer needs, can archive old mail, and screens new mail for real. The mail there now is not screened, and is not downloaded again."))
                            .font(.callout).foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    } header: {
                        Text(L("Only looked at"))
                    }
                } else if showCorrespondentsSection {
                    CorrespondentsSection(edit: correspondentsEdit, showButton: canAcceptCorrespondents)
                }
                // Block 5: the settings shared with the other Macs.
                if Self.canShare(account) && activation == nil {
                    SharingSection(edit: sharing)
                }
                // Block 6: synchronization status and server folders per role.
                if Self.isSynchronized(account) && activation == nil {
                    AccountSyncStatusSection(action: showSyncStatus)
                }
            }
            .formStyle(.grouped)
            if account.isReadOnly || activation?.done != nil {
                Divider()
                footer
            }
        }
        .onAppear {
            if account.isInConfig { UIScript.preferencesSettingsShown(settingsEdit) }
            if Self.editsAddresses(account) { UIScript.preferencesAddressesShown(addresses) }
            if takesPassword { UIScript.preferencesPasswordShown(passwordEdit) }
            if showCorrespondentsSection { UIScript.preferencesCorrespondentsShown(correspondentsEdit) }
            if Self.canShare(account) { UIScript.preferencesSharingShown(sharing) }
        }
        // Read when the page appears, when the core announces a change
        // (`accountsRevision`, which `ConfigSyncChanged` raises), and when the
        // account's key, sharing flag or eligibility changes (e.g. turned on
        // from the CLI or activated while this page is already open).
        .task(id: "\(model.accountsRevision)|\(account.key)|\(account.isConfigSync)|\(Self.canShare(account))") {
            if Self.canShare(account) { await sharing.load() }
        }
        // The other Macs of the account are on its page: the alert of the
        // status bar about them has done its work, both when opened and when
        // a new author arrives while this page is already shown.
        .onAppear { model.syncAuthorsSeen(accountId: account.id) }
        .onChange(of: model.syncAuthorAlerts) { model.syncAuthorsSeen(accountId: account.id) }
        .onChange(of: account) { _, updated in
            settingsEdit.sync(from: updated)
            addresses.sync(from: updated)
            if Self.editsAddresses(updated) { UIScript.preferencesAddressesShown(addresses) }
            passwordEdit.key = updated.key
            oauthEdit.key = updated.key
            correspondentsEdit.key = updated.key
            sharing.sync(from: updated)
            if Self.canShare(updated) { UIScript.preferencesSharingShown(sharing) }
            if updated.isInConfig { UIScript.preferencesSettingsShown(settingsEdit) }
            if updated.signIn == .password { UIScript.preferencesPasswordShown(passwordEdit) }
            if !updated.isReadOnly && updated.enabled && (!updated.isCorrespondentsAccepted || correspondentsEdit.done != nil) {
                UIScript.preferencesCorrespondentsShown(correspondentsEdit)
            }
        }
    }

    private var footer: some View {
        HStack(alignment: .center, spacing: 10) {
            Group {
                if let busy = activation?.busy {
                    ProgressView().controlSize(.small)
                    Text(busy).foregroundStyle(.secondary)
                } else if let e = activation?.error {
                    Text(e).foregroundStyle(.red)
                } else if let done = activation?.done {
                    Text(done).foregroundStyle(.green)
                }
            }
            .font(.callout)
            .lineLimit(3)
            .textSelection(.enabled)
            Spacer()
            if let act = activation, act.plan != nil {
                Button(L("Cancel")) { act.cancel() }
                    .disabled(act.busy != nil)
                    .uiTarget("prefs-activate-cancel")
                Button(L("Organize")) { Task { await act.activate() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(act.busy != nil)
                    .uiTarget("prefs-activate")
            } else if account.isReadOnly && account.enabled {
                Button(L("Organize…")) { organize() }
                    .disabled(activation?.busy != nil)
                    .uiTarget("prefs-organize")
            }
        }
        .padding(12)
    }
}

/// A new browser sign-in for an OAuth2 account (`AccountOAuth`), in place
/// of the password section: always offered, since signing in again is what
/// mends any of its errors (a refused refresh token, a Keychain item it
/// cannot read).
private struct MicrosoftSignInSection: View {
    @Bindable var edit: AccountOAuth

    var body: some View {
        Section {
            if let done = edit.done {
                Text(done).foregroundStyle(.green)
            } else if let busy = edit.busy {
                HStack(spacing: 10) {
                    Text(busy).foregroundStyle(.secondary)
                    Button(L("Cancel")) { Task { await edit.cancel() } }
                        .uiTarget("prefs-reconnect-cancel")
                }
            } else {
                Button(L("Sign in again")) { Task { await edit.signIn() } }
                    .uiTarget("prefs-reconnect")
            }
            if let err = edit.error {
                Text(err).font(.callout).foregroundStyle(.red).textSelection(.enabled)
            }
        } header: {
            Text(L("Microsoft sign-in"))
        } footer: {
            Text(L("NiceMailer keeps no password for this account: it signs in with Microsoft in your browser. Sign in again after changing the password of the Microsoft account, or when NiceMailer cannot connect."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Block 2: account settings stored in `accounts.toml` (From name, key, and
/// active/inactive radio button). Archives and accounts deleted from
/// `accounts.toml` are shown read-only.
private struct AccountSettingsSection: View {
    let account: AccountInfo
    @Bindable var edit: AccountSettingsEdit

    var body: some View {
        Section {
            if account.isInConfig {
                TextField(L("Name shown in “From”"), text: $edit.displayName)
                    .onSubmit { Task { await edit.save() } }
                    .uiTarget("prefs-edit-name")
                TextField(L("Account name in the accounts list"), text: $edit.key)
                    .onSubmit { Task { await edit.save() } }
                    .uiTarget("prefs-edit-key")
                LabeledContent(L("State")) {
                    HStack(spacing: 16) {
                        RadioButton(title: L("Active"), selected: edit.isActive) { edit.isActive = true }
                            .fixedSize()
                            .uiTarget("prefs-state-active")
                        RadioButton(title: L("Inactive"), selected: !edit.isActive) { edit.isActive = false }
                            .fixedSize()
                            .uiTarget("prefs-state-inactive")
                    }
                }
                AccountColorField(color: $edit.color)
                HStack(spacing: 10) {
                    Button(L("Save")) { Task { await edit.save() } }
                        .disabled(!edit.hasChanges || edit.busy != nil)
                        .uiTarget("prefs-save-account")
                    if let busy = edit.busy {
                        ProgressView().controlSize(.small)
                        Text(busy).font(.callout).foregroundStyle(.secondary)
                    } else if let e = edit.error {
                        Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
                    } else if let saved = edit.saved {
                        Text(saved).font(.callout).foregroundStyle(.green)
                    }
                    Spacer()
                }
            } else {
                LabeledContent(L("Name shown in “From”"), value: account.displayName ?? "—")
                LabeledContent(L("Account name in the accounts list"), value: account.key)
                LabeledContent(L("State"), value: AccountRow.state(account) ?? L("Active"))
                if let hex = account.color, let ns = NSColor(hex: hex) {
                    LabeledContent(L("Color")) {
                        HStack(spacing: 6) {
                            AccountColorSwatch(color: Color(nsColor: ns))
                            Text(hex).font(.caption.monospaced()).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        } footer: {
            if account.isInConfig {
                Text(L("Saved in accounts.toml. Setting an account inactive comments out its IMAP and SMTP sections and stops synchronization; its mail stays readable."))
                    .font(.caption).foregroundStyle(.secondary)
                    .multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }
}

/// Swatch preview for an account color, drawing a subtle checkerboard behind
/// translucent colors so opacity is legible at a glance.
private struct AccountColorSwatch: View {
    let color: Color?

    var body: some View {
        ZStack {
            // Subtle light/dark neutral base so alpha transparency shows clearly.
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    Color.white.opacity(0.85)
                    Color.gray.opacity(0.35)
                }
                VStack(spacing: 0) {
                    Color.gray.opacity(0.35)
                    Color.white.opacity(0.85)
                }
            }
            if let color {
                color
            } else {
                Color(nsColor: .controlBackgroundColor)
                // Diagonal slash when no color is assigned.
                Rectangle()
                    .fill(Color.red.opacity(0.6))
                    .frame(width: 24, height: 1.5)
                    .rotationEffect(.degrees(-45))
            }
        }
        .frame(width: 20, height: 20)
        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 4, style: .continuous).strokeBorder(.secondary.opacity(0.45)))
    }
}

/// Color picker row in Block 2 of Settings > Accounts: preset swatches,
/// opacity slider, `#RRGGBB` / `#RRGGBBAA` hex field, macOS `NSColorPanel`
/// with alpha, and a clear button. Opens inline in UI script mode so scripts
/// can interact with it without bringing an AppKit panel on screen.
private struct AccountColorField: View {
    @Binding var color: String
    @State private var open = false
    @State private var hexDraft = ""

    private var currentNSColor: NSColor? {
        guard !color.isEmpty else { return nil }
        return NSColor(hex: ThemeHex.normalized(color) ?? color)
    }

    private var opacity: Double {
        color.isEmpty ? 1 : AccountColorDisplay.opacity(of: ThemeHex.normalized(color) ?? color)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            LabeledContent(L("Color")) {
                HStack(spacing: 8) {
                    Button {
                        hexDraft = color
                        open.toggle()
                    } label: {
                        HStack(spacing: 6) {
                            AccountColorSwatch(color: currentNSColor.map { Color(nsColor: $0) })
                            Text(color.isEmpty ? L("None") : color)
                                .font(color.isEmpty ? .body : .body.monospaced())
                                .foregroundStyle(color.isEmpty ? .secondary : .primary)
                        }
                    }
                    .buttonStyle(.plain)
                    .uiTarget("prefs-edit-color")
                    .popover(isPresented: Binding(get: { open && !UIScript.isActive }, set: { open = $0 })) {
                        popoverBody
                    }
                    if !color.isEmpty {
                        Button(L("Clear")) {
                            color = ""
                            hexDraft = ""
                        }
                        .buttonStyle(.borderless)
                        .foregroundStyle(.secondary)
                        .uiTarget("prefs-edit-color-clear")
                    }
                }
            }
            if open && UIScript.isActive {
                popoverBody
                    .background(RoundedRectangle(cornerRadius: 8).fill(.background))
                    .overlay(RoundedRectangle(cornerRadius: 8).stroke(.separator))
            }
        }
    }

    private var popoverBody: some View {
        VStack(alignment: .leading, spacing: 10) {
            LazyVGrid(columns: Array(repeating: GridItem(.fixed(22), spacing: 6), count: 10), alignment: .leading, spacing: 6) {
                ForEach(Array(AccountColorDisplay.presets.enumerated()), id: \.offset) { index, hex in
                    Button {
                        // Keep the current opacity when switching presets.
                        let next = AccountColorDisplay.settingOpacity(opacity, on: hex) ?? hex
                        color = next
                        hexDraft = next
                    } label: {
                        RoundedRectangle(cornerRadius: 4)
                            .fill(Color(nsColor: NSColor(hex: hex) ?? .black))
                            .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.secondary.opacity(0.4)))
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(.plain)
                    .help(hex)
                    .uiTarget("prefs-color-pick-\(index)")
                }
            }
            // Opacity slider so transparency can be adjusted directly without
            // needing the system color panel.
            HStack(spacing: 8) {
                Text(L("Opacity")).font(.caption).foregroundStyle(.secondary)
                Slider(
                    value: Binding(
                        get: { opacity },
                        set: { newOpacity in
                            let base = color.isEmpty ? AccountColorDisplay.presets[0] : (ThemeHex.normalized(color) ?? color)
                            if let updated = AccountColorDisplay.settingOpacity(newOpacity, on: base) {
                                color = updated
                                hexDraft = updated
                            }
                        }
                    ),
                    in: 0.1...1.0
                )
                .uiTarget("prefs-edit-color-opacity")
                Text(verbatim: "\(Int((opacity * 100).rounded()))%")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(width: 34, alignment: .trailing)
            }
            HStack(spacing: 8) {
                TextField(L("#RRGGBB or #RRGGBBAA"), text: $hexDraft)
                    .textFieldStyle(.roundedBorder)
                    .font(.body.monospaced())
                    .frame(width: 130)
                    .onSubmit {
                        let trimmed = hexDraft.trimmingCharacters(in: .whitespaces)
                        if trimmed.isEmpty {
                            color = ""
                        } else if let normalized = ThemeHex.normalized(trimmed) {
                            color = normalized
                            hexDraft = normalized
                        }
                    }
                    .onChange(of: hexDraft) { _, raw in
                        let trimmed = raw.trimmingCharacters(in: .whitespaces)
                        if let normalized = ThemeHex.normalized(trimmed) {
                            color = normalized
                        }
                    }
                    .uiTarget("prefs-edit-color-hex")
                Spacer()
                Button(L("Other Colors…")) { openPanel() }
                    .uiTarget("prefs-edit-color-panel")
            }
        }
        .padding(12)
        .frame(width: 300)
        .onAppear { hexDraft = color }
    }

    private func openPanel() {
        guard !UIScript.isActive else { return }
        let panel = NSColorPanel.shared
        panel.showsAlpha = true
        panel.color = currentNSColor ?? NSColor(hex: AccountColorDisplay.presets[0]) ?? .systemBlue
        ColorPanelTarget.shared.onChange = { c in
            let hex = ThemeHex.of(c)
            color = hex
            hexDraft = hex
        }
        panel.setTarget(ColorPanelTarget.shared)
        panel.setAction(#selector(ColorPanelTarget.changed(_:)))
        panel.orderFront(nil)
        open = false
    }
}

/// Block 3: password for an existing IMAP account (`AccountPassword`).
/// Collapsed to a single "Change password" button until clicked, then reveals
/// the password input field and Save button.
private struct PasswordSection: View {
    @Bindable var edit: AccountPassword

    var body: some View {
        Section {
            if edit.editing {
                HStack {
                    // A grouped form lays out a field with a label as a row of
                    // its own: the label on the left, the field on the right in
                    // the room left. Inside this `HStack`, beside the button,
                    // that room was none: the field was drawn zero points wide
                    // and could not be clicked. The label is hidden (VoiceOver
                    // still reads it) and the field takes the width, with the
                    // same words as its placeholder (`prompt`).
                    SecureField(L("New password"), text: $edit.password, prompt: Text(L("New password")))
                        .labelsHidden()
                        .frame(maxWidth: .infinity)
                        .onSubmit { Task { await edit.save() } }
                        .uiTarget("prefs-new-password")
                    Button(L("Save")) { Task { await edit.save() } }
                        .disabled(edit.password.isEmpty || edit.busy != nil)
                        .uiTarget("prefs-save-password")
                }
                if let busy = edit.busy {
                    Text(busy).font(.callout).foregroundStyle(.secondary)
                } else if let e = edit.error {
                    Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
                }
                if let p = edit.appPassword { AppPasswordHint(provider: p) }
            } else {
                Button(L("Change password")) { edit.startEditing() }
                    .uiTarget("prefs-change-password")
                if let saved = edit.saved {
                    Text(saved).font(.callout).foregroundStyle(.green)
                }
            }
        } header: {
            Text(L("Password"))
        } footer: {
            // A footer of a grouped form aligns a text of several lines on
            // the trailing edge: brought back to the leading one.
            Text(L("Kept in the macOS Keychain. Give the new one here after changing the password of the mailbox, or after creating a new app password."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Accepts the people the user has written to in Sent (`AccountCorrespondents`),
/// offered on an active account's page so the option can be run later if
/// unchecked during setup or activation.
private struct CorrespondentsSection: View {
    @Bindable var edit: AccountCorrespondents
    /// False once `account.correspondents_accepted` is true: keeps the green
    /// summary visible right after clicking without offering the button again.
    let showButton: Bool

    var body: some View {
        Section {
            if showButton {
                Button(L("Accept people I have written to")) { Task { await edit.run() } }
                    .disabled(edit.busy != nil)
                    .uiTarget("prefs-accept-correspondents")
            }
            if let busy = edit.busy {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text(busy).foregroundStyle(.secondary)
                }
                .font(.callout)
            } else if let e = edit.error {
                Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
            } else if let done = edit.done {
                Text(done).font(.callout).foregroundStyle(.green)
            }
        } header: {
            Text(L("Correspondents"))
        } footer: {
            Text(L("The people you have written to in Sent arrive straight in the Inbox. Existing decisions are not changed."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Block 5: the settings shared with the other Macs (`AccountSharing`,
/// `docs/config-sync.md`): turned on or off with the name this Mac goes by,
/// where the sharing stands, and the other Macs, each one refused or
/// accepted again, its changes undone after a confirmation.
private struct SharingSection: View {
    @Bindable var edit: AccountSharing

    var body: some View {
        Section {
            Toggle(L("Share the settings of this mailbox with other Macs"), isOn: $edit.isOn)
                .uiTarget("prefs-share")
            if edit.isOn {
                TextField(L("Name the other Macs see"), text: $edit.author)
                    .onSubmit { Task { await edit.save() } }
                    .uiTarget("prefs-share-author")
            }
            if edit.hasChanges || edit.busy != nil || edit.error != nil || edit.saved != nil {
                HStack(spacing: 10) {
                    Button(L("Save")) { Task { await edit.save() } }
                        .disabled(!edit.hasChanges || edit.busy != nil)
                        .uiTarget("prefs-share-save")
                    if let busy = edit.busy {
                        ProgressView().controlSize(.small)
                        Text(busy).font(.callout).foregroundStyle(.secondary)
                    } else if let e = edit.error {
                        Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
                    } else if let saved = edit.saved {
                        Text(saved).font(.callout).foregroundStyle(.green)
                    }
                    Spacer()
                }
            }
            if let s = edit.status {
                Text(ConfigSyncDisplay.state(s))
                    .font(.callout)
                    .foregroundStyle(s.problem == nil ? Color.secondary : Color.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
                    .uiTarget("prefs-share-state")
                ForEach(s.authors) { a in authorRow(a) }
                if let name = edit.confirmingRevert {
                    // Asked here rather than in a dialog: the changes are
                    // undone on every Mac, which deserves a sentence.
                    Text(L("Undo the changes of %@ that nobody changed since? What they replaced comes back, on every Mac.", name))
                        .font(.callout)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack(spacing: 10) {
                        Spacer()
                        Button(L("Cancel")) { edit.confirmingRevert = nil }
                            .uiTarget("prefs-revert-cancel")
                        Button(L("Undo its changes")) { Task { await edit.confirmRevert() } }
                            .uiTarget("prefs-revert-confirm")
                    }
                }
            }
        } header: {
            Text(L("Shared with other Macs"))
        } footer: {
            Text(L("The decisions on senders, the folders of the workflow, the tags, the groups and the private titles of conversations are the same on every Mac that shares the mailbox, through a folder of the mailbox itself."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    /// Another Mac: its name, whether its changes are refused, and what can
    /// be done about it.
    private func authorRow(_ a: SyncAuthorView) -> some View {
        HStack(spacing: 10) {
            Text(a.name)
            if a.isRefused {
                Text(L("refused")).font(.callout).foregroundStyle(.secondary)
            }
            Spacer()
            Button(a.isRefused ? L("Accept") : L("Refuse")) { Task { await edit.setRefused(a.name, !a.isRefused) } }
                .disabled(edit.busy != nil)
                .help(a.isRefused ? L("Its changes apply again") : L("Its next changes are ignored on this Mac"))
                .uiTarget("prefs-author-refuse-\(a.name)")
            Button(L("Undo its changes…")) { edit.askRevert(a.name) }
                .disabled(edit.busy != nil)
                .uiTarget("prefs-author-revert-\(a.name)")
        }
    }
}

/// Under a password field: the provider asks for an app password, with a
/// link to the guide of the website (`AppPasswordProvider`).
struct AppPasswordHint: View {
    let provider: AppPasswordProvider

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(provider.hint)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
            // SwiftUI note: `Link` opens its URL in the default browser.
            Link(L("How to create one"), destination: provider.guide())
                .uiTarget("prefs-app-password-guide")
        }
        .font(.callout)
        .uiTarget("prefs-app-password")
    }
}

/// The plan of an account being organized, and its import screen.
private struct ActivationSections: View {
    @Bindable var activation: AccountActivation

    var body: some View {
        if let r = activation.report {
            ServerPlanSection(plan: planBinding, lookOnlyOffered: false)
            if activation.importShown {
                ImportSection(choices: planBinding.importChoices, report: r)
            }
            FolderRolesSection(plan: planBinding)
        }
    }

    /// Written only while the plan is shown (see `AddAccountForm.optional`).
    private var planBinding: Binding<ServerPlan> {
        Binding(get: { activation.plan ?? ServerPlan() }, set: { if activation.plan != nil { activation.plan = $0 } })
    }
}

/// The new account: three fields, then those the attempt shows are needed.
struct AddAccountForm: View {
    /// Swift note: `@Bindable` turns the properties of an `@Observable`
    /// object into bindings (`$setup.email`), for the fields to edit them.
    @Bindable var setup: AccountSetup
    /// Swift note: `@FocusState` is the field that has the keyboard; set
    /// from the flow, it moves the cursor to the field asked for.
    @FocusState private var focus: AccountSetup.Field?

    var body: some View {
        VStack(spacing: 0) {
            // Swift note: `ScrollViewReader` gives a `proxy` that scrolls
            // the form to a view by its `.id`.
            ScrollViewReader { proxy in
                Form {
                    Section {
                        TextField(L("Email address"), text: $setup.email, prompt: Text(verbatim: "name@example.com"))
                            .textContentType(.username)
                            .focused($focus, equals: .email)
                            .uiTarget("prefs-email")
                        // An OAuth2 account (the discovery said so): the
                        // password field is replaced by the sign-in button,
                        // the sign-in happens in the browser
                        // (`specifications/oauth2.md`, section 9).
                        if setup.discovery?.isOAuth2 == true {
                            oauthSignIn
                        } else {
                            SecureField(L("Password"), text: $setup.password)
                                .focused($focus, equals: .password)
                                .uiTarget("prefs-password")
                        }
                        TextField(L("Name shown in “From”"), text: $setup.displayName, prompt: Text(L("Your name")))
                            .focused($focus, equals: .displayName)
                            .uiTarget("prefs-name")
                    } header: {
                        Text(L("Add an account"))
                    } footer: {
                        VStack(alignment: .leading, spacing: 8) {
                            // Before the password is tried: the likely
                            // cause of a refusal, said in advance.
                            if let p = setup.appPassword { AppPasswordHint(provider: p) }
                            Text(L("NiceMailer finds the servers from the address. It asks for more only if it needs to."))
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    if setup.imapServer != nil { imapSection.id(AccountSetup.Section.imap) }
                    if setup.smtpPassword != nil { smtpPasswordSection.id(AccountSetup.Section.smtpPassword) }
                    if setup.smtpServer != nil { smtpServerSection.id(AccountSetup.Section.smtp) }
                    if setup.plan != nil {
                        ServerPlanSection(plan: planBinding, lookOnlyOffered: true).id(AccountSetup.Section.server)
                    }
                    if setup.plan != nil, let storage = setup.storage {
                        LocalStorageSection(storage: storage)
                    }
                    // Right under "On the server": whether the account
                    // shares its settings is part of what it will do there.
                    if setup.plan?.lookOnly == false { sharingSection }
                    if setup.importShown, let t = setup.test {
                        ImportSection(choices: planBinding.importChoices, report: t).id(AccountSetup.Section.importScreen)
                    }
                    if setup.plan?.lookOnly == false { FolderRolesSection(plan: planBinding) }
                }
                .formStyle(.grouped)
                .onSubmit { Task { await setup.submit() } }
                // A section asked for appears at the bottom of the form, maybe
                // out of sight: its top brought into view. (A field that
                // takes the focus is scrolled to by AppKit; the plan has
                // none.) The plan and the import screen come together: the
                // first one's top, the import screen just under it.
                .onChange(of: setup.sectionsShown) { old, new in
                    guard let added = new.first(where: { !old.contains($0) }) else { return }
                    proxy.scrollTo(added, anchor: .top)
                }
            }
            Divider()
            footer
        }
        .onAppear { if focus == nil { focus = .email } }
        .onChange(of: setup.errorField) { _, f in if let f { focus = f } }
        // Tab out of the address: the servers looked for at once, the
        // password field replaced by the sign-in button for an OAuth2
        // account (`AccountSetup.discoverEarly`).
        .onChange(of: focus) { old, new in if old == .email && new != .email { setup.discoverEarly() } }
    }

    // MARK: Sections asked for

    /// Instead of the password field, for an OAuth2 account: the button
    /// that starts the browser flow, then while it runs the waiting
    /// message with Cancel and Reopen.
    private var oauthSignIn: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(L("The sign-in happens in your browser: NiceMailer never sees your password."))
                .font(.callout).foregroundStyle(.secondary)
            if setup.oauthSignedIn {
                Text(L("Signed in with Microsoft."))
                    .font(.callout).foregroundStyle(.green)
            } else if setup.oauthFlow != nil {
                Text(L("Waiting for sign-in in your browser…"))
                    .font(.callout).foregroundStyle(.secondary)
                HStack(spacing: 10) {
                    Button(L("Cancel")) { Task { await setup.cancelSignIn() } }
                        .uiTarget("prefs-signin-cancel")
                    Button(L("Reopen the page")) { setup.reopenSignIn() }
                        .uiTarget("prefs-signin-reopen")
                }
            } else {
                Button(L("Sign in with Microsoft")) { Task { await setup.signIn() } }
                    .uiTarget("prefs-signin-microsoft")
            }
        }
    }

    private var imapSection: some View {
        Section {
            if let why = setup.imapReason { reason(why) }
            ServerFieldsView(fields: optional(\.imapServer), host: .imapHost, port: .imapPort, focus: $focus, target: "imap")
        } header: {
            Text(L("Incoming mail (IMAP)"))
        }
    }

    private var smtpPasswordSection: some View {
        Section {
            if let why = setup.smtpPasswordReason { reason(why) }
            // Written only while shown: a field that loses the focus as its
            // section goes away writes its text back, which would bring
            // the section back.
            SecureField(L("SMTP password"), text: Binding(get: { setup.smtpPassword ?? "" }, set: { if setup.smtpPassword != nil { setup.smtpPassword = $0 } }))
                .focused($focus, equals: .smtpPassword)
                .disabled(setup.sendLater)
                .uiTarget("prefs-smtp-password")
            // No password at hand (an app password to create first): the
            // account can be added now and its SMTP password saved later.
            // Offered once: here, unless the SMTP server is asked too.
            if setup.smtpServer == nil { sendLaterToggle }
        } header: {
            Text(L("Outgoing mail (SMTP)"))
        }
    }

    private var smtpServerSection: some View {
        Section {
            if let why = setup.smtpReason { reason(why) }
            ServerFieldsView(fields: optional(\.smtpServer), host: .smtpHost, port: .smtpPort, focus: $focus, target: "smtp")
                .disabled(setup.sendLater)
            sendLaterToggle
        } header: {
            Text(L("Outgoing mail (SMTP)"))
        }
    }

    /// Sharing the settings with the other Macs (`docs/config-sync.md`):
    /// a choice for a mailbox no Mac shares yet; for one that is shared,
    /// on and not changeable, with who shares it. The folders the other
    /// Macs chose come first in the plan below already.
    private var sharingSection: some View {
        Section {
            Toggle(L("Share the settings of this mailbox with other Macs"), isOn: $setup.shareSettings)
                .disabled(setup.sharingLocked)
                .uiTarget("prefs-setup-share")
            if let shared = setup.test?.shared {
                Text(shared.authors.isEmpty
                     ? L("This mailbox shares its settings already: the account will use them.")
                     : L("This mailbox shares its settings already, with %@: the account will use them, and the folders they chose are proposed below.", shared.authors.joined(separator: ", ")))
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-setup-shared")
                if shared.newerFormat {
                    Text(ConfigSyncDisplay.problem("format_newer"))
                        .font(.callout).foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            if setup.sharing {
                TextField(L("Name the other Macs see"), text: $setup.syncAuthor)
                    .focused($focus, equals: .syncAuthor)
                    .uiTarget("prefs-setup-share-author")
            }
        } header: {
            Text(L("Shared with other Macs"))
        } footer: {
            Text(L("The decisions on senders, the folders of the workflow, the tags, the groups and the private titles of conversations are the same on every Mac that shares the mailbox, through a folder of the mailbox itself."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private var sendLaterToggle: some View {
        Toggle(L("Add the account without sending for now"), isOn: $setup.sendLater)
            .uiTarget("prefs-send-later")
    }

    /// The plan, written only while shown (see `optional`).
    private var planBinding: Binding<ServerPlan> {
        Binding(get: { setup.plan ?? ServerPlan() }, set: { if setup.plan != nil { setup.plan = $0 } })
    }

    // MARK: Footer

    private var footer: some View {
        HStack(alignment: .center, spacing: 10) {
            Group {
                if let busy = setup.busy {
                    ProgressView().controlSize(.small)
                    Text(busy).foregroundStyle(.secondary)
                } else if let e = setup.error {
                    Text(e).foregroundStyle(.red)
                } else if let done = setup.added {
                    Text(done).foregroundStyle(.green)
                }
            }
            .font(.callout)
            .lineLimit(3)
            .textSelection(.enabled)
            Spacer()
            Button(L("Add Account")) { Task { await setup.submit() } }
                .keyboardShortcut(.defaultAction)
                .disabled(setup.busy != nil)
                .uiTarget("prefs-add")
        }
        .padding(12)
    }

    private func reason(_ text: String) -> some View {
        Text(text).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }

    /// A binding to a server shown (never `nil` while its section is).
    /// It writes only while the section is shown: a field that loses the
    /// focus as its section goes away (the account added, the form emptied)
    /// writes its text back, which would bring the section back.
    /// Swift note: `ReferenceWritableKeyPath` names a property of a class
    /// that can be written, here `\.imapServer` or `\.smtpServer`.
    private func optional(_ path: ReferenceWritableKeyPath<AccountSetup, ServerFields?>) -> Binding<ServerFields> {
        Binding(get: { setup[keyPath: path] ?? ServerFields(host: "", port: 993, security: "tls") },
                set: { if setup[keyPath: path] != nil { setup[keyPath: path] = $0 } })
    }

    /// A day of the core (`YYYY-MM-DD`) in the user's words, in the
    /// interface's locale (`uiLocale`): the app's language, the Mac's order.
    static func day(_ iso: String) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyy-MM-dd"
        guard let d = f.date(from: iso) else { return iso }
        let out = DateFormatter()
        out.locale = uiLocale
        out.timeZone = TimeZone(identifier: "UTC")
        out.dateStyle = .long
        out.timeStyle = .none
        return out.string(from: d)
    }
}

/// "On the server" (`dossiers.md`, "A la création du compte IMAP dans
/// niceMailer"): what the account will change there, in a sentence; for a
/// new account, the choice to change nothing for now. The folder of each
/// role is below the import screen (`FolderRolesSection`): the summary and
/// the import choices fit on the screen together.
struct ServerPlanSection: View {
    @Binding var plan: ServerPlan
    /// Offered when adding an account; organizing one has made that choice.
    let lookOnlyOffered: Bool

    var body: some View {
        Section {
            if lookOnlyOffered {
                Toggle(L("Only look for now: change nothing on the server"), isOn: $plan.lookOnly)
                    .uiTarget("prefs-look-only")
            }
            if plan.lookOnly {
                Text(L("NiceMailer shows your mail and changes nothing on the server: no folder is created, no mail is moved, marked read or sent. New mail is screened on paper only. Organize the account from its page when you are ready."))
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                let created = plan.created
                Text(created.isEmpty
                     ? L("NiceMailer sorts your mail into the folders below. They all exist already: none is created.")
                     : L("NiceMailer sorts your mail into the folders below. %@ will be created on the server: %@.", created.count.formatted(), created.joined(separator: ", ")))
                    .fixedSize(horizontal: false, vertical: true)
                    .uiTarget("prefs-plan-summary")
            }
        } header: {
            Text(L("On the server"))
        }
    }
}

/// "On this Mac": what the account will store locally (message counts,
/// server volume from `STATUS=SIZE` or `GETQUOTAROOT`, compressed estimate
/// and free space on this Mac), shown systematically alongside "On the
/// server" so the user knows the disk footprint before downloading starts.
struct LocalStorageSection: View {
    let storage: MailboxStorage
    @State private var foldersExpanded = false

    var body: some View {
        Section {
            if let total = storage.totalMessages {
                LabeledContent(L("Mails in the mailbox")) {
                    Text(total.formatted(.number.locale(uiLocale)))
                        .monospacedDigit()
                }
            }
            if let volume = storage.serverVolume {
                switch volume {
                case .byFolder(let bytes):
                    LabeledContent(L("Volume on the server")) {
                        Text(Format.bytes(bytes)).monospacedDigit()
                    }
                case .quota(let used, let limit, let shared):
                    LabeledContent(shared ? L("Used space (Google account)") : L("Used space on the server")) {
                        Text(limit.map { "\(Format.bytes(used)) / \(Format.bytes($0))" } ?? Format.bytes(used))
                            .monospacedDigit()
                    }
                }
                if let estimated = storage.estimatedMacBytes {
                    LabeledContent(L("Estimated on this Mac (compressed)")) {
                        Text("~\(Format.bytes(estimated))").monospacedDigit()
                    }
                }
            }
            if let available = storage.availableDiskBytes {
                LabeledContent {
                    HStack(spacing: 4) {
                        if storage.diskSpaceTight {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(.orange)
                        }
                        Text(Format.bytes(available))
                            .monospacedDigit()
                            .foregroundStyle(storage.diskSpaceTight ? Color.orange : Color.secondary)
                    }
                } label: {
                    Text(L("Available space on this Mac"))
                }
                if storage.diskSpaceTight {
                    Text(L("Free space on this Mac may not be enough to download the whole mailbox. Consider freeing up space before adding this account."))
                        .font(.callout)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                        .uiTarget("prefs-storage-warning")
                }
            }
            if !storage.folders.isEmpty {
                // Full-row button instead of SwiftUI's grouped `DisclosureGroup`,
                // whose hit target on macOS is only the small leading chevron.
                Button {
                    foldersExpanded.toggle()
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: foldersExpanded ? "chevron.down" : "chevron.right")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.secondary)
                            .frame(width: 10)
                        Text(L("Breakdown by folder (%lld folders)", storage.folders.count))
                        Spacer()
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .uiTarget("prefs-storage-folders")
                if foldersExpanded {
                    ForEach(storage.folders) { folder in
                        HStack(spacing: 8) {
                            Text(folder.name)
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Spacer(minLength: 8)
                            if let count = folder.messages {
                                Text(L("%lld mails", count))
                                    .foregroundStyle(.secondary)
                                    .monospacedDigit()
                            }
                            if let size = folder.sizeBytes {
                                Text(Format.bytes(size))
                                    .foregroundStyle(.secondary)
                                    .monospacedDigit()
                                    .frame(minWidth: 68, alignment: .trailing)
                            }
                        }
                        .font(.callout)
                        .padding(.leading, 16)
                    }
                }
            }
        } header: {
            Text(L("On this Mac"))
        } footer: {
            Text(footerText)
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .uiTarget("prefs-storage")
    }

    private var footerText: String {
        switch storage.serverVolume {
        case nil:
            return L("This server does not report total volume before downloading. NiceMailer compresses mails on disk (~40% smaller) and stores each mail only once. Downloading runs in the background without blocking the app.")
        case .quota(_, _, true):
            return L("Google's quota can include Drive and Photos, so space used by mail on this Mac is usually smaller. NiceMailer compresses mails on disk and stores each mail only once.")
        case .byFolder, .quota(_, _, false):
            return L("Mails are compressed on disk and stored only once even if they appear in several folders. Downloading runs in the background without blocking the app.")
        }
    }
}

/// The folder of each workflow role, found on the server or to create,
/// each one changeable.
struct FolderRolesSection: View {
    @Binding var plan: ServerPlan

    var body: some View {
        Section {
            // Swift note: `$plan.roles` is a binding to the array; `ForEach`
            // over it gives a binding to each element, so that the picker
            // writes the folder into the plan.
            ForEach($plan.roles) { $choice in
                Picker(Role.name(choice.role), selection: $choice.path) {
                    ForEach(plan.options(choice), id: \.self) { path in
                        Text(plan.isNew(path) ? L("New folder “%@”", path) : path).tag(path)
                    }
                }
                .uiTarget("prefs-role-\(choice.role)")
            }
        } header: {
            Text(L("Folders"))
        } footer: {
            Text(L("A folder chosen here keeps its mail; a new folder is created empty."))
                .font(.caption).foregroundStyle(.secondary)
        }
    }
}

/// The import screen (`import-initial.md`, section 3), with the exact
/// counts of the core for the default dates.
struct ImportSection: View {
    @Binding var choices: ImportChoices
    let report: AccountTestReport

    var body: some View {
        let t = report
        Section {
            Text(L("Your Inbox holds %lld mails, %lld of them unread.", t.inboxMessages, t.inboxUnseen))
            Toggle(L("Archive the read mails received before %@", AddAccountForm.day(t.readBefore)), isOn: $choices.archiveRead)
                .uiTarget("prefs-archive-read")
            Toggle(L("Archive the unread mails received before %@", AddAccountForm.day(t.unreadBefore)), isOn: $choices.archiveUnread)
                .uiTarget("prefs-archive-unread")
            let archived = choices.archived(t)
            Text(L("Flagged mails stay in the Inbox.")).font(.caption).foregroundStyle(.secondary)
            Text(L("→ %lld mails will be archived, %lld will stay in the Inbox.", archived, max(0, t.inboxMessages - archived)))
                .bold()
            Toggle(L("The people you have written to (%lld) arrive straight in the Inbox.", t.correspondents), isOn: $choices.acceptCorrespondents)
                .uiTarget("prefs-correspondents")
            Text(L("Other senders go through the Quarantine with their next mail.")).font(.caption).foregroundStyle(.secondary)
        } header: {
            Text(L("Mail already in the mailbox"))
        }
    }
}

/// Host, port, security and user name of a server.
private struct ServerFieldsView: View {
    @Binding var fields: ServerFields
    let host: AccountSetup.Field
    let port: AccountSetup.Field
    var focus: FocusState<AccountSetup.Field?>.Binding
    /// `imap` or `smtp`, for the UI scripts.
    let target: String

    var body: some View {
        TextField(L("Server"), text: $fields.host, prompt: Text(verbatim: "\(target).example.com"))
            .focused(focus, equals: host)
            .uiTarget("prefs-\(target)-host")
        TextField(L("Port"), text: $fields.port)
            .focused(focus, equals: port)
            .uiTarget("prefs-\(target)-port")
        Picker(L("Security"), selection: $fields.security) {
            Text(verbatim: "SSL/TLS").tag("tls")
            Text(verbatim: "STARTTLS").tag("starttls")
        }
        TextField(L("User name"), text: $fields.username, prompt: Text(L("The address")))
            .uiTarget("prefs-\(target)-user")
    }
}
