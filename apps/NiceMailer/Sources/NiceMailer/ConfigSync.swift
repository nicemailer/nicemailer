import Foundation

// The settings shared between Macs (`synchronisation-configuration.md`,
// `docs/config-sync.md`), as the app shows them: the state of each account
// that shares its settings, the other Macs that write to it (the "authors"),
// and what the user can do about them.
//
// The work is the core's: it reads and writes the folder `nicemailer-sync`
// of the mailbox. The app only says where things stand and asks.

// MARK: - Mirrors of the contract (`crates/nm-api`)

/// What `config_sync_status` answers (`ConfigSyncStatus`).
struct ConfigSyncStatus: Decodable, Equatable {
    let accounts: [AccountConfigSync]
}

/// The state of an account that shares its settings (`AccountConfigSync`).
struct AccountConfigSync: Decodable, Equatable {
    let accountId: Int
    let key: String
    /// The name the other Macs see for this one's changes.
    let author: String
    /// The folder on the server, once found or created.
    var folder: String? = nil
    /// The folder was read at least once.
    let read: Bool
    /// What stops or limits the sharing (`folder_gone`, `clock_ahead`,
    /// `format_newer`, `stock_too_big`), `nil` when all is well.
    var problem: String? = nil
    /// Changes of this Mac waiting to leave, and since when (Unix time).
    let outbox: Int
    var outboxSince: Int? = nil
    /// Changes received that wait for their conversation, folder or group.
    let pending: Int
    /// The other Macs seen on this account, by name. This Mac's own name is
    /// never among them (`apply_config_sync`).
    let authors: [SyncAuthorView]
}

/// Another Mac that shares the settings of an account (`SyncAuthorView`).
struct SyncAuthorView: Decodable, Equatable, Identifiable {
    let name: String
    /// When this Mac first read one of its changes (Unix time).
    let firstSeen: Int
    /// When the user refused its changes; `nil`: they apply.
    var refused: Int? = nil

    var id: String { name }
    var isRefused: Bool { refused != nil }
}

/// A Mac never seen before writes to the settings of an account
/// (`ConfigSyncNewAuthor`): said in the status bar until the user looks at
/// the account, since its changes already apply (`synchronisation-configuration.md`,
/// section 8).
struct SyncAuthorAlert: Equatable, Sendable {
    let accountId: Int
    /// The key of the account: the Preferences open on it.
    let key: String
    let author: String
}

// MARK: - What the app says

/// The words of the shared settings, as pure functions tested alone
/// (`ConfigSyncTests`).
enum ConfigSyncDisplay {
    /// Most characters of an author name: the core's limit
    /// (`nm_sync::AUTHOR_MAX_CHARS`), checked here first so that the form
    /// says why before asking the core.
    static let authorMaxChars = 64

    /// The name proposed for this Mac: the short name of the macOS user,
    /// as the CLI proposes `$USER` (`docs/config-sync.md`, "Turning it on").
    /// A UI scenario gets a fixed name: the macOS user's would end up in
    /// its state and snapshots, and differ from one Mac to another.
    static func defaultAuthor() -> String { UIScript.isActive ? "mac-de-test" : NSUserName() }

    /// Why `name` cannot be an author name, or `nil` when it can: one line,
    /// 64 characters at most, not empty. Counted in Unicode scalars, as the
    /// core counts Rust's `chars`. Spaces at either end are the form's to
    /// trim, not the user's fault.
    static func authorProblem(_ name: String) -> String? {
        let t = name.trimmingCharacters(in: .whitespaces)
        if t.isEmpty { return L("Enter the name the other Macs will see.") }
        if t.unicodeScalars.contains(where: { $0.properties.generalCategory == .control || CharacterSet.newlines.contains($0) })
            || t.unicodeScalars.count > authorMaxChars {
            return L("The name %@ must be on one line, 64 characters at most", t)
        }
        return nil
    }

    /// A problem of the sharing in the user's words, with what to do
    /// (`docs/config-sync.md`, "Problems"). A code this version does not
    /// know, from a newer core, is shown rather than hidden.
    static func problem(_ code: String) -> String {
        switch code {
        case "folder_gone":
            L("The folder nicemailer-sync was deleted on the server: this Mac no longer shares the settings of this account. To share them again, turn the sharing off, then on.")
        case "clock_ahead":
            L("The clock of this Mac is ahead of the server's: the other Macs would refuse its changes. They are kept here and leave once the clock is right.")
        case "format_newer":
            L("Another Mac uses a newer NiceMailer: this one applies what it understands. Update NiceMailer.")
        case "stock_too_big":
            L("The shared settings have grown too big to be compacted.")
        default:
            code
        }
    }

    /// Where the sharing stands, in a line: a problem first, else the
    /// changes waiting, else up to date.
    static func state(_ s: AccountConfigSync) -> String {
        if let p = s.problem { return problem(p) }
        if !s.read { return L("The folder nicemailer-sync has not been read yet.") }
        if s.outbox > 0 { return L("Changes of this Mac waiting to leave: %lld.", s.outbox) }
        return L("Up to date.")
    }

    /// The line of the status bar for a Mac never seen before.
    static func alertLine(_ a: SyncAuthorAlert, accountName: String) -> String {
        L("%1$@ now shares the settings of %2$@: click to review", a.author, accountName)
    }

    /// The other Macs of the accounts, by name, once each, in order: the
    /// answers of the History filter (`history.filter_source`).
    static func authors(_ accounts: [AccountConfigSync]) -> [String] {
        Array(Set(accounts.flatMap { $0.authors.map(\.name) })).sorted { $0.localizedStandardCompare($1) == .orderedAscending }
    }

    /// The accounts whose settings other Macs share: their conversation
    /// titles are seen there too (`ui.md`, "Titre privé d'une
    /// conversation"). A Mac whose changes are refused still reads the
    /// mailbox: it counts.
    static func sharedWithOthers(_ accounts: [AccountConfigSync]) -> Set<Int> {
        Set(accounts.filter { !$0.authors.isEmpty && $0.problem != "folder_gone" }.map(\.accountId))
    }
}

// MARK: - The sharing of an account, on its page

/// The block "Shared with other Macs" of an account's page: the sharing
/// turned on or off with the name this Mac goes by (`update_account`), the
/// state of the folder, and the other Macs with what the user can do about
/// each one (`config_sync_status`, `set_sync_author_refused`,
/// `revert_sync_author`).
///
/// Swift note: `@Observable` makes SwiftUI redraw the views that read a
/// property when it changes; `@MainActor` keeps every access on the main
/// thread, the views' thread.
@Observable
@MainActor
final class AccountSharing {
    /// The key of the account in `accounts.toml`.
    var key: String
    /// What `accounts.toml` says, and what the form shows.
    private(set) var originalOn: Bool
    private(set) var originalAuthor: String
    var isOn: Bool {
        didSet { if isOn != oldValue { saved = nil; error = nil } }
    }
    var author: String {
        didSet { if author != oldValue { saved = nil; error = nil } }
    }
    /// The state read from the core; `nil` while the sharing is off, or
    /// before it was read.
    private(set) var status: AccountConfigSync?
    /// The author whose changes the user asked to undo: the page asks to
    /// confirm (`confirmRevert`), since they are undone on every Mac.
    var confirmingRevert: String?
    private(set) var busy: String?
    private(set) var error: String?
    private(set) var saved: String?

    private let client: any CoreCalling
    /// Called once the sharing was turned on or off: the list reloads.
    var onSaved: (() async -> Void)?

    init(client: any CoreCalling, account: AccountInfo) {
        self.client = client
        self.key = account.key
        let author = account.configSyncAuthor ?? ConfigSyncDisplay.defaultAuthor()
        originalOn = account.isConfigSync
        originalAuthor = author
        isOn = account.isConfigSync
        self.author = author
    }

    /// The sharing or the name differs from `accounts.toml`. The name only
    /// counts while the sharing is on: off, it is kept for later.
    var hasChanges: Bool {
        isOn != originalOn || (isOn && author.trimmingCharacters(in: .whitespaces) != originalAuthor)
    }

    /// The account reloaded from the core: the form follows, unless the
    /// user is changing it.
    func sync(from account: AccountInfo) {
        key = account.key
        guard !hasChanges, busy == nil else { return }
        originalOn = account.isConfigSync
        originalAuthor = account.configSyncAuthor ?? originalAuthor
        isOn = originalOn
        author = originalAuthor
        if !originalOn { status = nil }
    }

    /// Reads the state of the account; nothing while the sharing is off.
    /// An older core, or one whose synchronization has not started yet,
    /// leaves the state as it was: the page then shows only the switch.
    func load() async {
        guard originalOn else {
            status = nil
            return
        }
        let requestedKey = key
        guard let r: ConfigSyncStatus = try? await client.call("config_sync_status", ["account": requestedKey]) else { return }
        // Re-check after awaiting: `save()` may have turned sharing off,
        // or the account may have been renamed, while the call was in flight.
        guard !Task.isCancelled, originalOn, key == requestedKey else { return }
        status = r.accounts.first
    }

    /// Turns the sharing on or off, or changes the name, in `accounts.toml`
    /// (`update_account`): the account's worker starts again with it.
    func save() async {
        guard busy == nil, hasChanges else { return }
        let name = author.trimmingCharacters(in: .whitespaces)
        if isOn, let problem = ConfigSyncDisplay.authorProblem(name) {
            error = problem
            return
        }
        var params: [String: Any] = ["account": key, "config_sync": isOn]
        if isOn { params["config_sync_author"] = name }
        error = nil
        saved = nil
        busy = L("Saving account settings…")
        defer { busy = nil }
        do {
            let r: UpdateAccountResult = try await client.call("update_account", params)
            originalOn = r.configSync ?? isOn
            isOn = originalOn
            if isOn { originalAuthor = name; author = name }
            saved = isOn ? L("The settings of this account are shared with other Macs.") : L("This Mac no longer shares the settings of this account.")
            await onSaved?()
            await load()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// Refuses the changes of another Mac from the next read, or accepts
    /// them again: the folder is then read again whole.
    func setRefused(_ name: String, _ refused: Bool) async {
        guard busy == nil else { return }
        error = nil
        saved = nil
        busy = refused ? L("Refusing the changes of %@…", name) : L("Accepting the changes of %@…", name)
        defer { busy = nil }
        do {
            let _: SetSyncAuthorRefusedResult = try await client.call("set_sync_author_refused",
                                                                      ["account": key, "author": name, "refused": refused])
            saved = refused ? L("The changes of %@ are refused from now on. What it changed stays.", name)
                            : L("The changes of %@ apply again.", name)
            await load()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// Asks to undo what another Mac changed: confirmed first.
    func askRevert(_ name: String) {
        error = nil
        saved = nil
        confirmingRevert = name
    }

    /// Puts back what the changes of `confirmingRevert` replaced, unless
    /// someone changed it since (`revert_sync_author`).
    func confirmRevert() async {
        guard busy == nil, let name = confirmingRevert else { return }
        confirmingRevert = nil
        busy = L("Undoing the changes of %@…", name)
        defer { busy = nil }
        do {
            let r: RevertSyncAuthorResult = try await client.call("revert_sync_author", ["account": key, "author": name])
            saved = L("Changes of %@ undone: %lld. Mails already filed stay where they are.", name, r.reverted)
            await load()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

/// What `set_sync_author_refused` answers.
struct SetSyncAuthorRefusedResult: Decodable, Equatable {
    let changed: Bool
}

/// What `revert_sync_author` answers.
struct RevertSyncAuthorResult: Decodable, Equatable {
    let reverted: Int
}
