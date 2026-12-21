import SwiftUI

// Synchronization status of one IMAP account (`sync_status`, `docs/sync.md`,
// `docs/accounts.md`), shown on demand from the account's page in
// Settings > Accounts: connection state and mode, pending changes, missing
// bodies, initial archiving, Authentication-Results domain, and the server
// folder associated with each workflow role.
//
// This mirrors what `nicemailer sync status <key>` prints in a terminal
// (`crates/nm-cli/src/main.rs`, `print_sync_status`), formatted for a native
// macOS sheet.

// MARK: - Mirrors of the contract (`crates/nm-api`)

/// Result of `sync_status` (`nm_api::SyncStatus`).
///
/// Swift note: `CoreClient.decoder` uses `.convertFromSnakeCase`, so Rust's
/// `account_id` and `bodies_missing` decode into `accountId` and `bodiesMissing`.
struct SyncStatusResponse: Decodable, Equatable {
    let accounts: [AccountSyncStatus]
}

/// The synchronization state of one IMAP account (`nm_api::AccountSync`).
struct AccountSyncStatus: Decodable, Equatable {
    let accountId: Int
    let key: String
    /// `read_only = true`: nothing is changed on the server.
    let readOnly: Bool
    /// `connecting`, `syncing`, `idle`, `waiting`, `auth_failed`, `stopped`.
    let state: String
    var error: String? = nil
    /// `qresync`, `condstore` or `none`, once connected.
    var mode: String? = nil
    /// How the connection is kept between passes: `renew N` or `poll N`.
    var hold: String? = nil
    /// Maximum logins per hour learnt from a server block (`docs/sync.md`,
    /// "Pace of the connections").
    var loginLimit: Int? = nil
    /// End of the last complete pass, Unix seconds.
    var lastPass: Int? = nil
    /// Passes completed since the core started.
    let passes: Int
    /// Next attempt after an error, Unix seconds.
    var nextRetry: Int? = nil
    /// Messages still without body across all folders of the account.
    let bodiesMissing: Int
    /// Changes made in NiceMailer not sent to the server yet (spool).
    let actionsPending: Int
    /// Server-side initial archiving state (`queued`, `running`, `done`,
    /// `reverted`), if any.
    var initialArchive: String? = nil
    var initialArchiveError: String? = nil
    /// Trusted `authserv-id` for `Authentication-Results`, if configured or
    /// detected.
    var authservId: String? = nil
    /// Bodies stored since core startup whose size differed from `RFC822.SIZE`.
    let bodiesSizeDiffers: Int
    /// Total compressed disk space (`raw_blob.stored_size`) used by this
    /// account's downloaded raw messages, deduplicated across folders, in bytes.
    /// Optional so older cores without `disk_bytes` still decode cleanly.
    var diskBytes: Int64? = nil
    let folders: [FolderSyncStatus]
}

/// One synchronized folder of an account (`nm_api::FolderSync`).
///
/// Swift note: conforming to `Identifiable` lets SwiftUI's `ForEach` identify
/// each row by its database `folderId`.
struct FolderSyncStatus: Decodable, Equatable, Identifiable {
    let folderId: Int
    let path: String
    let role: String
    let messages: Int
    let bodiesMissing: Int
    /// Compressed disk space (`raw_blob.stored_size`) used by this folder's
    /// downloaded raw messages, in bytes. Optional for older cores.
    var diskBytes: Int64? = nil
    /// End of its last synchronization, Unix seconds.
    var lastSync: Int? = nil
    /// The server no longer lists it: kept with its mail, not synchronized.
    let missingOnServer: Bool

    var id: Int { folderId }
}

// MARK: - Formatting (pure functions, unit-tested)

/// Formats `AccountSyncStatus` fields into localized strings, mirroring
/// `print_sync_status` in `crates/nm-cli/src/main.rs`.
///
/// Swift note: an empty `enum` cannot be instantiated and serves as a
/// namespace for static functions.
enum SyncStatusDisplay {
    /// Display order of workflow roles in the folders table: working roles
    /// first, then filing, then rejection, matching `dossiers.md`.
    private static let roleOrder: [String] = [
        "inbox", "todo", "waiting", "archive", "sent", "drafts",
        "newsletter", "paperwork", "quarantine", "deleted", "junk", "banned",
    ]

    /// Localized worker state (`AccountSync.state`). An unknown code from a
    /// newer core is shown as-is rather than hidden.
    static func stateLabel(_ state: String) -> String {
        switch state {
        case "connecting": L("Connecting")
        case "syncing": L("Synchronizing")
        case "idle": L("Idle")
        case "waiting": L("Waiting to retry")
        case "auth_failed": L("Authentication failed")
        case "stopped": L("Stopped")
        default: state
        }
    }

    /// Connection mode and pacing details, mirroring the parenthetical summary
    /// printed by `nicemailer sync status`: mode, read-only flag, IDLE/poll
    /// hold adjustment, and learnt login limit.
    static func modeSummary(_ status: AccountSyncStatus) -> String {
        var parts: [String] = []
        switch status.mode {
        case "qresync": parts.append("QRESYNC")
        case "condstore": parts.append("CONDSTORE")
        case "none": parts.append(L("Full comparison"))
        case nil: parts.append(L("Not connected yet"))
        case let other?: parts.append(other)
        }
        if status.readOnly {
            parts.append(L("Read-only"))
        }
        if let hold = status.hold {
            let tokens = hold.split(separator: " ", maxSplits: 1)
            if tokens.count == 2, let seconds = Int(tokens[1]) {
                switch tokens[0] {
                case "renew": parts.append(L("IDLE renewed every %lld s", seconds))
                case "poll": parts.append(L("Polled every %lld min", seconds / 60))
                default: break
                }
            }
        }
        if let limit = status.loginLimit {
            parts.append(L("At most %lld logins an hour", limit))
        }
        return parts.joined(separator: ", ")
    }

    /// Localized state of initial server-side archiving, with its error if any.
    static func initialArchiveLabel(_ state: String, error: String?) -> String {
        let label: String = switch state {
        case "queued": L("Queued")
        case "running": L("Running")
        case "done": L("Done")
        case "reverted": L("Failed")
        default: state
        }
        if let error, !error.isEmpty {
            return "\(label) (\(error))"
        }
        return label
    }

    /// Relative time from Unix seconds, matching `when()` in
    /// `crates/nm-cli/src/main.rs`. Takes `now` explicitly so unit tests are
    /// deterministic without touching the system clock.
    static func relativeTime(_ unixSeconds: Int?, now: Date = Date()) -> String {
        guard let t = unixSeconds else { return L("Never") }
        let ago = Int(now.timeIntervalSince1970) - t
        if ago < 0 {
            return L("in %lld s", -ago)
        } else if ago < 60 {
            return L("%lld s ago", ago)
        } else if ago < 3600 {
            return L("%lld min ago", ago / 60)
        } else if ago < 86_400 {
            return L("%lld h ago", ago / 3600)
        } else {
            return L("%lld d ago", ago / 86_400)
        }
    }

    /// Workflow role name shown in the folders table: respects `[folder_names]`
    /// from `config.toml` via `FolderNames`, falling back to the raw role id if
    /// unknown.
    static func roleLabel(_ role: String, folderNames: FolderNames = .english) -> String {
        Role.names[role] != nil ? folderNames.name(role) : role
    }

    /// Folders ordered by workflow role, then alphabetically by server path for
    /// any unexpected role, so the table is consistent across refreshes.
    static func sortedFolders(_ folders: [FolderSyncStatus]) -> [FolderSyncStatus] {
        folders.sorted { a, b in
            let ia = roleOrder.firstIndex(of: a.role) ?? roleOrder.count
            let ib = roleOrder.firstIndex(of: b.role) ?? roleOrder.count
            if ia != ib { return ia < ib }
            return a.path.localizedStandardCompare(b.path) == .orderedAscending
        }
    }

    /// Last-sync cell for a folder: flags folders that vanished from the server.
    static func folderLastSync(_ folder: FolderSyncStatus, now: Date = Date()) -> String {
        folder.missingOnServer ? L("No longer on the server") : relativeTime(folder.lastSync, now: now)
    }
}

// MARK: - Controller

/// Loads and presents `sync_status` for one IMAP account on its Settings page.
///
/// Swift note: `@Observable` lets SwiftUI automatically redraw views that read
/// these properties; `@MainActor` keeps all mutations on the main thread;
/// `Identifiable` lets `.sheet(item:)` present and dismiss the sheet from an
/// optional model on `AccountsPane`.
@Observable
@MainActor
final class AccountSyncStatusModel: Identifiable {
    let id = UUID()
    private(set) var key: String
    private(set) var email: String
    /// Last status received from `sync_status`, or `nil` before loading / on error.
    private(set) var status: AccountSyncStatus?
    /// True while a `sync_status` request is in flight.
    private(set) var loading: Bool = false
    /// Localized error message when `sync_status` fails.
    private(set) var error: String?

    private let client: any CoreCalling

    init(client: any CoreCalling, account: AccountInfo) {
        self.client = client
        self.key = account.key
        self.email = account.email ?? account.key
    }

    /// Keeps key and address aligned if the account is updated while its sheet
    /// stays open.
    func sync(from account: AccountInfo) {
        key = account.key
        email = account.email ?? account.key
    }

    /// Queries `sync_status` for this account. Ignores stale answers if the
    /// account was renamed or the task cancelled while in flight.
    func refresh() async {
        let requestedKey = key
        loading = true
        error = nil
        defer { loading = false }
        do {
            let response: SyncStatusResponse = try await client.call("sync_status", ["account": requestedKey])
            guard !Task.isCancelled, key == requestedKey else { return }
            if let first = response.accounts.first {
                status = first
            } else {
                status = nil
                error = L("No synchronization information is available for this account.")
            }
        } catch {
            guard !Task.isCancelled, key == requestedKey else { return }
            status = nil
            self.error = AccountSetup.message(error)
        }
    }
}

// MARK: - Views

/// Section on `AccountDetail` giving access to the account's synchronization
/// status and server folder mapping.
struct AccountSyncStatusSection: View {
    let action: () -> Void

    var body: some View {
        Section {
            Button(L("Synchronization status…"), action: action)
                .uiTarget("prefs-sync-status")
        } header: {
            Text(L("Synchronization"))
        } footer: {
            Text(L("Shows the connection state, pending changes and the server folder associated with each workflow role."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// Sheet (or overlay in UI script mode) displaying the full result of
/// `sync_status` for an account: connection summary and server-folder table.
struct AccountSyncStatusSheet: View {
    @Environment(AppModel.self) private var appModel
    @Bindable var model: AccountSyncStatusModel
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Header
            VStack(alignment: .leading, spacing: 2) {
                Text(L("Synchronization status"))
                    .font(.headline)
                Text(model.email)
                    .font(.callout)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 18)
            .padding(.top, 16)
            .padding(.bottom, 12)
            Divider()

            // Content
            Group {
                if model.loading && model.status == nil {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text(L("Loading synchronization status…"))
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else if let error = model.error {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(error)
                            .foregroundStyle(.red)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .padding(18)
                } else if let status = model.status {
                    ScrollView {
                        VStack(alignment: .leading, spacing: 14) {
                            summaryBlock(status)
                            foldersBlock(status)
                        }
                        .padding(18)
                    }
                }
            }

            Divider()
            // Footer
            HStack(spacing: 10) {
                Button(L("Refresh")) {
                    Task { await model.refresh() }
                }
                .disabled(model.loading)
                .uiTarget("prefs-sync-status-refresh")
                if model.loading && model.status != nil {
                    ProgressView().controlSize(.small)
                }
                Spacer()
                Button(L("Close")) { close() }
                    .keyboardShortcut(.cancelAction)
                    .uiTarget("prefs-sync-status-close")
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
        }
        .frame(width: 740, height: 520)
        .uiTarget("prefs-sync-status-sheet")
    }

    private func summaryBlock(_ s: AccountSyncStatus) -> some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 14, verticalSpacing: 6) {
            summaryRow(L("State"), value: stateText(s), color: s.error != nil ? .red : .primary)
            summaryRow(L("Connection"), value: SyncStatusDisplay.modeSummary(s))
            summaryRow(L("Last pass"), value: SyncStatusDisplay.relativeTime(s.lastPass))
            if let error = s.error, !error.isEmpty {
                summaryRow(L("Error"), value: error, color: .red)
            }
            summaryRow(L("Changes to send"), value: s.actionsPending.formatted())
            summaryRow(L("Bodies left to download"), value: bodiesText(s))
            if let disk = s.diskBytes {
                summaryRow(L("Disk usage"), value: Format.bytes(disk))
            }
            if let archive = s.initialArchive {
                summaryRow(L("Initial archiving"), value: SyncStatusDisplay.initialArchiveLabel(archive, error: s.initialArchiveError))
            }
            summaryRow(
                L("Trusted Authentication-Results"),
                value: s.authservId ?? L("None found yet (every verdict is unknown)"),
                color: s.authservId == nil ? .secondary : .primary
            )
        }
        .font(.callout)
    }

    private func summaryRow(_ label: String, value: String, color: Color = .primary) -> some View {
        GridRow {
            Text(label)
                .foregroundStyle(.secondary)
                .gridColumnAlignment(.trailing)
            Text(value)
                .foregroundStyle(color)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .gridColumnAlignment(.leading)
        }
    }

    private func stateText(_ s: AccountSyncStatus) -> String {
        let base = SyncStatusDisplay.stateLabel(s.state)
        if let retry = s.nextRetry {
            return "\(base) — \(L("next attempt %@", SyncStatusDisplay.relativeTime(retry)))"
        }
        return base
    }

    private func bodiesText(_ s: AccountSyncStatus) -> String {
        if s.bodiesSizeDiffers > 0 {
            return "\(s.bodiesMissing.formatted()) (\(L("%lld stored with a size other than announced", s.bodiesSizeDiffers)))"
        }
        return s.bodiesMissing.formatted()
    }

    private func foldersBlock(_ s: AccountSyncStatus) -> some View {
        let folders = SyncStatusDisplay.sortedFolders(s.folders)
        return VStack(alignment: .leading, spacing: 6) {
            Text(L("Server folders"))
                .font(.subheadline.weight(.semibold))
            if folders.isEmpty {
                Text(L("No folder synchronized yet."))
                    .font(.callout)
                    .foregroundStyle(.secondary)
            } else {
                VStack(spacing: 0) {
                    folderHeaderRow
                    Divider()
                    ForEach(Array(folders.enumerated()), id: \.element.id) { index, folder in
                        if index > 0 { Divider() }
                        folderRow(folder)
                    }
                }
                .background(
                    RoundedRectangle(cornerRadius: 6)
                        .fill(Color(nsColor: .controlBackgroundColor))
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 6)
                        .strokeBorder(Color(nsColor: .separatorColor), lineWidth: 0.5)
                )
            }
        }
    }

    private var folderHeaderRow: some View {
        HStack(spacing: 8) {
            Text(L("Folder"))
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(L("Role"))
                .frame(width: 96, alignment: .leading)
            Text(L("Messages"))
                .frame(width: 64, alignment: .trailing)
            Text(L("No body"))
                .frame(width: 64, alignment: .trailing)
            Text(L("On disk"))
                .frame(width: 76, alignment: .trailing)
            Text(L("Last sync"))
                .frame(width: 145, alignment: .trailing)
        }
        .font(.caption.weight(.semibold))
        .foregroundStyle(.secondary)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
    }

    private func folderRow(_ f: FolderSyncStatus) -> some View {
        HStack(spacing: 8) {
            Text(f.path)
                .font(.system(.callout, design: .monospaced))
                .lineLimit(1)
                .truncationMode(.middle)
                .help(f.path)
                .textSelection(.enabled)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(SyncStatusDisplay.roleLabel(f.role, folderNames: appModel.folderNames))
                .font(.callout)
                .lineLimit(1)
                .frame(width: 96, alignment: .leading)
            Text(f.messages.formatted())
                .font(.callout.monospacedDigit())
                .frame(width: 64, alignment: .trailing)
            Text(f.bodiesMissing.formatted())
                .font(.callout.monospacedDigit())
                .foregroundStyle(f.bodiesMissing > 0 ? .primary : .secondary)
                .frame(width: 64, alignment: .trailing)
            Text(f.diskBytes.map { Format.bytes($0) } ?? "—")
                .font(.callout.monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(width: 76, alignment: .trailing)
            Text(SyncStatusDisplay.folderLastSync(f))
                .font(.callout)
                .foregroundStyle(f.missingOnServer ? Color.red : Color.secondary)
                .multilineTextAlignment(.trailing)
                .lineLimit(2)
                .frame(width: 145, alignment: .trailing)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 5)
        .uiTarget("prefs-sync-folder-\(f.role)")
    }
}
