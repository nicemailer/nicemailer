import AppKit
import Foundation

// Adding an IMAP account from the app (`docs/accounts.md`, "In the app").
//
// The screen asks for three things only: the address, the password and the
// name shown in "From". Everything else is found by the core
// (`discover_account`: the provider by the domain or by its MX, then the
// IMAP and SMTP servers) and asked only when the attempt shows it is
// needed:
//
// - the IMAP server, when the core finds none for the domain, or cannot
//   connect to the one it found;
// - the password of the SMTP server, when it refuses the IMAP password or
//   belongs to another organization (the IMAP password is never sent
//   there, `docs/sending.md`, "Password");
// - the SMTP server, when none answered;
// - the import choices (`import-initial.md`, section 3), when the Inbox is
//   above the thresholds and the core offers to archive its old mail.
//
// Once the servers work, one more step is always shown before anything is
// written: "On the server", what the account will change there. The folders
// of the workflow, those found and those to create, each one changeable
// (`dossiers.md`, "A la création du compte IMAP dans niceMailer"); or, the
// user's choice, nothing at all: the account is only looked at
// (`read_only`), and organized later from its page (`AccountActivation`,
// `docs/accounts.md`, "Looking first").
//
// This file holds the logic only, without any view, so that each step is
// tested against `FakeCore` (`Tests/NiceMailerTests/AccountSetupTests.swift`).
// The views are in `PreferencesView.swift`.

// MARK: - Mirrors of the contract (`crates/nm-api`)

/// A server of the contract (`ImapParams`, for IMAP and SMTP alike).
struct ServerParams: Decodable, Equatable {
    let host: String
    let port: Int
    let security: String
    let username: String?

    /// The JSON the core takes. Swift note: `[String: Any]` is a
    /// heterogeneous dictionary, what `CoreCalling.call` sends as JSON; an
    /// optional left `nil` is simply not put in it.
    var json: [String: Any] {
        var p: [String: Any] = ["host": host, "port": port, "security": security]
        if let username, !username.isEmpty { p["username"] = username }
        return p
    }
}

/// A server to use or to try, and where it comes from (`ServerCandidate`).
struct ServerCandidate: Decodable, Equatable {
    let server: ServerParams
    let origin: String

    var json: [String: Any] { ["server": server.json, "origin": origin] }
}

/// A provider of the core's database (`ProviderMatch`).
struct ProviderMatch: Decodable, Equatable {
    /// Its id in the providers' database (`googlemail.com`, `infomaniak`):
    /// how the app recognizes the providers that ask for an app password
    /// (`AppPasswordProvider`). Optional: older answers may lack it.
    var id: String? = nil
    let name: String
    /// OAuth2 only: NiceMailer cannot log in there yet.
    let imapUnsupported: Bool
}

/// What `discover_account` found (`DiscoveryReport`).
struct DiscoveryReport: Decodable, Equatable {
    /// The account key proposed: never asked in the app.
    let key: String
    let domain: String
    let byDomain: ProviderMatch?
    let byMx: ProviderMatch?
    let mx: [String]
    let mxLookedUp: Bool
    let mxError: String?
    let imap: ServerCandidate?
    let smtp: [ServerCandidate]
    /// How the account signs in: `password`, or `oauth2`
    /// (`specifications/oauth2.md`). Optional: older answers lack it.
    var auth: String? = nil
    /// The OAuth2 provider, when `auth` is `oauth2` (`microsoft`).
    var oauthProvider: String? = nil

    var provider: ProviderMatch? { byDomain ?? byMx }
    /// An OAuth2 account: the password field is replaced by the sign-in
    /// button, the sign-in happens in the browser.
    var isOAuth2: Bool { auth == "oauth2" }
}

/// What `oauth_begin` returns (`OauthBeginResult`): the flow, the
/// authorization URL to open in the browser, the provider.
struct OauthBeginResult: Decodable, Equatable {
    let flow: String
    let url: String
    let provider: String
}

/// A folder of the server (`ProbeFolder`).
struct ServerFolder: Decodable, Equatable {
    let name: String
    /// `false`: a node of the hierarchy that holds no mail.
    let selectable: Bool
    /// Attributes as the server sent them (`\All`, `\Sent`…); optional for
    /// older cores or minimal fixtures.
    var attributes: [String]? = nil
    /// Message counters from `STATUS` / `LIST-STATUS`.
    var messages: Int? = nil
    var unseen: Int? = nil
    /// Total size of the folder in bytes (`STATUS=SIZE` / `IMAP4rev2`).
    var sizeBytes: Int64? = nil
}

/// Account storage quota from `GETQUOTAROOT INBOX` (`ProbeQuota`).
struct ServerQuota: Decodable, Equatable {
    let usedBytes: Int64
    var limitBytes: Int64? = nil
}

/// The probe of the server (`ProbeReport`): its folders and optional quota.
struct ServerProbe: Decodable, Equatable {
    let folders: [ServerFolder]
    var quota: ServerQuota? = nil
}

/// The folder a workflow role would get (`RolePlan`).
struct RolePlan: Decodable, Equatable {
    /// `inbox`, `todo`, `archive`…
    let role: String
    let path: String
    /// `false`: the server has no such folder, it would be created.
    let exists: Bool
}

/// The report of `test_account` (`TestAccountReport`), also the answer of
/// `prepare_activation`: the counts of the import screen, the folders of
/// the server and the plan of the roles.
struct AccountTestReport: Decodable, Equatable {
    let probe: ServerProbe
    /// In sidebar order, Inbox first.
    let roles: [RolePlan]
    let inboxMessages: Int
    let inboxUnseen: Int
    let inboxUidnext: Int
    let correspondents: Int
    let offerArchive: Bool
    let readBefore: String
    let unreadBefore: String
    let archiveRead: Int
    let archiveUnread: Int
    /// The settings other Macs share already in the mailbox (the folder
    /// `nicemailer-sync`, read without writing anything): the account will
    /// share them too (`synchronisation-configuration.md`, section 7).
    /// `nil` when the mailbox shares nothing, or for an older core.
    var shared: SharedSettings? = nil
}

/// What `test_account` read in the folder `nicemailer-sync` (`SharedSettings`).
struct SharedSettings: Decodable, Equatable {
    /// Who shares the mailbox, by the names their Macs chose.
    let authors: [String]
    /// Entries read: decisions, roles, tags, groups, titles.
    let entries: Int
    /// A message of a newer NiceMailer: this one reads what it understands.
    let newerFormat: Bool
}

/// One SMTP server tried (`SmtpAttempt`).
struct SmtpAttempt: Decodable, Equatable {
    let candidate: ServerCandidate
    /// `logged_in`, `auth_refused`, `reachable`, `no_login`, `failed`.
    let outcome: String
    let detail: String?
}

/// What `test_smtp` did (`SmtpTestReport`).
struct SmtpTestReport: Decodable, Equatable {
    let attempts: [SmtpAttempt]
    /// The server that works.
    let chosen: Int?
    /// None works, but this one refused the password: it needs its own.
    let refused: Int?
}

/// What `add_account` did (`AddAccountResult`).
struct AddAccountResult: Decodable, Equatable {
    let accountId: Int
    let correspondents: Int
    let archiveQueued: Bool
}

/// An account of `list_accounts` (`AccountView`).
struct AccountInfo: Decodable, Identifiable, Equatable {
    let id: Int
    let key: String
    /// `imap` or `archive`.
    let kind: String
    let email: String?
    let displayName: String?
    let enabled: Bool
    /// Why it cannot connect, in English (`message`), and as a reason
    /// (`why`): `shownError` is what the app says.
    let error: String?
    var why: CoreWhy? = nil
    let position: Int
    /// Only looked at (`read_only = true`): nothing is changed on its
    /// server until it is organized. Swift note: an optional property of a
    /// `Decodable` is `nil` when the key is missing, so older answers still
    /// decode.
    var readOnly: Bool? = nil

    var isReadOnly: Bool { readOnly == true }
    /// How the core signs in to it: `password` or `oauth2`; `nil` for an
    /// archive, an account no longer in accounts.toml, or an older core.
    var auth: String? = nil
    /// Whether the account has a table in `accounts.toml` (active, or
    /// inactive with its IMAP and SMTP sections commented out): such an
    /// account can be edited (display name, key, active state).
    var inConfig: Bool? = nil

    var isInConfig: Bool { inConfig ?? (kind == "imap" && enabled) }

    /// Whether Sent correspondents have already been accepted into the Inbox
    /// for this account (`account.correspondents_accepted`). Absent from an
    /// older core (`nil`: treated as `false`).
    var correspondentsAccepted: Bool? = nil

    var isCorrespondentsAccepted: Bool { correspondentsAccepted == true }

    /// `config_sync = true`: the settings of the mailbox are shared with
    /// the other Macs (`docs/config-sync.md`). Absent from an older core.
    var configSync: Bool? = nil
    /// The name the other Macs see for this one's changes, kept in the file
    /// even when the sharing is off.
    var configSyncAuthor: String? = nil

    var isConfigSync: Bool { configSync == true }

    /// The signature of the main address (`signature` in `accounts.toml`).
    var signature: String? = nil
    /// The other addresses the account sends from, with their names and
    /// signatures (`AccountAddressesEdit`).
    var identities: [IdentityInfo]? = nil
    /// Optional hex color assigned to the account in `accounts.toml`
    /// (`#RRGGBB` or `#RRGGBBAA`).
    var color: String? = nil

    /// The account's error in the user's language (`CoreReason`).
    var shownError: String? { CoreReason.text(why: why?.values, message: error) }

    /// What its page offers to sign in again (`AccountSignIn`).
    var signIn: AccountSignIn { AccountSignIn.of(kind: kind, enabled: enabled, auth: auth) }
}

/// What an account's page offers to sign in again: a new password, the
/// browser sign-in of an OAuth2 account (whatever its error: a refused
/// Keychain item too is mended by signing in again), or nothing for an
/// archive or an account no longer in accounts.toml.
enum AccountSignIn: Equatable {
    case password, microsoft, none

    nonisolated static func of(kind: String, enabled: Bool, auth: String?) -> AccountSignIn {
        guard kind == "imap", enabled else { return .none }
        return auth == "oauth2" ? .microsoft : .password
    }
}

struct AccountInfoList: Decodable {
    let items: [AccountInfo]
}

// MARK: - The fields the user may be asked for

/// A server typed by the user. The port is kept as typed (a `String`):
/// a field bound to a number would fight the user while they type.
struct ServerFields: Equatable {
    var host: String
    var port: String
    /// `tls` or `starttls`: `none` is for the loopback only, never offered.
    var security: String
    /// Prefilled with the account's address when the section appears (most
    /// servers log in with it, so keeping it takes nothing and replacing it
    /// is easier than typing the address twice); leaving it empty still
    /// falls back to the address in the core.
    var username: String = ""

    init(host: String, port: Int, security: String, username: String = "") {
        self.host = host
        self.port = String(port)
        self.security = security
        self.username = username
    }

    init(_ p: ServerParams, defaultUsername: String = "") {
        let user = p.username.flatMap { $0.isEmpty ? nil : $0 } ?? defaultUsername
        self.init(host: p.host, port: p.port, security: p.security, username: user)
    }

    /// The server, or `nil` when the host is empty or the port is not a
    /// port number.
    var params: ServerParams? {
        let host = host.trimmingCharacters(in: .whitespaces)
        guard !host.isEmpty, let port = Int(port.trimmingCharacters(in: .whitespaces)), (1...65535).contains(port) else { return nil }
        let user = username.trimmingCharacters(in: .whitespaces)
        return ServerParams(host: host, port: port, security: security, username: user.isEmpty ? nil : user)
    }

    /// The guess shown when the user must give a server: `imap.` or
    /// `smtp.` before the domain, on the port of TLS, with `username`
    /// (typically the account's address) already filled in.
    static func guess(_ prefix: String, domain: String, port: Int, username: String = "") -> ServerFields {
        ServerFields(host: domain.isEmpty ? "" : "\(prefix).\(domain)", port: port, security: "tls", username: username)
    }
}

/// The choices of the import screen (`import-initial.md`, section 3): the
/// defaults of the core, every box checked.
struct ImportChoices: Equatable {
    var archiveRead = true
    var archiveUnread = true
    var acceptCorrespondents = true

    /// Mails that would be archived, from the exact counts of
    /// `test_account` for the default dates. The two sets do not overlap
    /// (read, unread), so the sum is exact without counting again.
    func archived(_ r: AccountTestReport) -> Int {
        (archiveRead ? r.archiveRead : 0) + (archiveUnread ? r.archiveUnread : 0)
    }
}

/// What the account will change on the server, shown before anything is
/// done (`dossiers.md`, "A la création du compte IMAP dans niceMailer";
/// `import-initial.md`, section 3): the folder of each workflow role, those
/// to create, the import choices. Or nothing at all: `lookOnly`.
///
/// The same plan for a new account (`AccountSetup`) and for one only looked
/// at until now (`AccountActivation`).
struct ServerPlan: Equatable {
    /// The folder chosen for a role.
    struct RoleChoice: Equatable, Identifiable {
        let role: String
        var path: String
        /// What the core proposed: an existing folder, or a new one.
        let proposed: String
        var id: String { role }
    }

    /// Change nothing on the server: `read_only` (`docs/sync.md`,
    /// "Read-only accounts").
    var lookOnly = false
    /// Every role but the Inbox (always `INBOX`), in sidebar order.
    var roles: [RoleChoice]
    var importChoices = ImportChoices()
    /// The folders of the server that can hold mail, the Inbox excepted.
    let existing: [String]

    init(roles: [RoleChoice] = [], existing: [String] = []) {
        self.roles = roles
        self.existing = existing
    }

    init(_ r: AccountTestReport) {
        self.init(
            roles: r.roles.filter { $0.role != "inbox" }.map { RoleChoice(role: $0.role, path: $0.path, proposed: $0.path) },
            existing: r.probe.folders.filter { $0.selectable && $0.name.uppercased() != "INBOX" }.map(\.name))
    }

    /// The folders offered for a role: those of the server, and the new
    /// folder the core proposes when the server has none for it.
    func options(_ c: RoleChoice) -> [String] {
        isNew(c.proposed) ? existing + [c.proposed] : existing
    }

    func isNew(_ path: String) -> Bool { !existing.contains(path) }

    /// The folders that will be created on the server, in sidebar order:
    /// none when only looking.
    var created: [String] {
        guard !lookOnly else { return [] }
        var seen = Set<String>()
        // Swift note: `insert` returns whether the element was new, so this
        // keeps the first of each folder, in order.
        return roles.map(\.path).filter { isNew($0) && seen.insert($0).inserted }
    }

    /// A folder chosen for several roles, and those roles: the core keeps
    /// one role per folder, the last one would silently win.
    var sharedFolder: (path: String, roles: [String])? {
        for c in roles {
            let same = roles.filter { $0.path == c.path }
            if same.count > 1 { return (c.path, same.map(\.role)) }
        }
        return nil
    }

    /// The parameters of `add_account` or `activate_account` that come
    /// from the plan and the import screen. Looking only: none of them,
    /// but `read_only` (the people written to are still accepted: a
    /// decision of the database, which the dry screening follows).
    func params(_ t: AccountTestReport) -> [String: Any] {
        if lookOnly { return ["read_only": true, "uidnext": t.inboxUidnext, "correspondents": true] }
        var p: [String: Any] = [
            "roles": Dictionary(uniqueKeysWithValues: roles.map { ($0.role, $0.path) }),
            "uidnext": t.inboxUidnext,
            "correspondents": importChoices.acceptCorrespondents,
        ]
        if t.offerArchive && importChoices.archiveRead { p["archive_read_before"] = t.readBefore }
        if t.offerArchive && importChoices.archiveUnread { p["archive_unread_before"] = t.unreadBefore }
        return p
    }

    /// Mails the plan archives.
    func archived(_ t: AccountTestReport) -> Int {
        !lookOnly && t.offerArchive ? importChoices.archived(t) : 0
    }

    /// Why the plan cannot be applied, if it cannot.
    var problem: String? {
        guard !lookOnly, let shared = sharedFolder else { return nil }
        return L("“%@” is chosen for several roles (%@): choose one folder per role.", shared.path, shared.roles.map { Role.name($0) }.joined(separator: ", "))
    }
}

/// What adding a new account will store on this Mac: message counts per
/// folder, server volume (from `STATUS=SIZE` or `GETQUOTAROOT`), estimated
/// compressed size on disk, and comparison against free space on this Mac.
///
/// Built from `ServerProbe` alone (zero `EXAMINE` / `FETCH` commands) so the
/// connection check stays fast while reassuring the user about disk usage.
struct MailboxStorage: Equatable {
    /// Ratio applied to the server's volume for NiceMailer's zstd-compressed,
    /// deduplicated raw store (`stockage-brut.md` measured 55–59 % at level 9).
    static let compressionRatio: Double = 0.60
    /// Warn when the estimated import leaves less than 5 GB free or takes
    /// at least half of the Mac's remaining free space.
    static let minFreeMarginBytes: Int64 = 5_000_000_000
    static let tightSpaceFraction: Double = 0.50

    struct FolderEntry: Equatable, Identifiable {
        let name: String
        let messages: Int?
        let sizeBytes: Int64?
        var id: String { name }
    }

    enum Volume: Equatable {
        /// Exact sum of folder sizes from `STATUS (SIZE)` (`STATUS=SIZE` / `IMAP4rev2`).
        case byFolder(Int64)
        /// Account quota from `GETQUOTAROOT INBOX`. `sharedWithOtherServices`
        /// is true for Google/Gmail, where the quota can include Drive and Photos.
        case quota(used: Int64, limit: Int64?, sharedWithOtherServices: Bool)

        var bytes: Int64 {
            switch self {
            case .byFolder(let b): b
            case .quota(let used, _, _): used
            }
        }
    }

    let folders: [FolderEntry]
    let totalMessages: Int?
    let serverVolume: Volume?
    let availableDiskBytes: Int64?

    /// Estimated space on this Mac after zstd compression and deduplication.
    var estimatedMacBytes: Int64? {
        guard let bytes = serverVolume?.bytes else { return nil }
        guard bytes > 0 else { return 0 }
        return max(1, Int64((Double(bytes) * Self.compressionRatio).rounded()))
    }

    /// `true` when the estimated volume risks filling this Mac's disk.
    var diskSpaceTight: Bool {
        guard let estimated = estimatedMacBytes, estimated > 0,
              let available = availableDiskBytes else { return false }
        if estimated >= available { return true }
        if available - estimated < Self.minFreeMarginBytes { return true }
        return Double(estimated) >= Double(available) * Self.tightSpaceFraction
    }

    init(probe: ServerProbe, providerId: String? = nil, imapHost: String? = nil,
         availableDiskBytes: Int64? = Self.macAvailableDiskBytes()) {
        let selectable = probe.folders.filter(\.selectable)
        let hasAnySize = selectable.contains { $0.sizeBytes != nil }
        self.folders = selectable
            .map { FolderEntry(name: $0.name, messages: $0.messages, sizeBytes: $0.sizeBytes) }
            .sorted { a, b in
                if hasAnySize {
                    let sa = a.sizeBytes ?? -1, sb = b.sizeBytes ?? -1
                    if sa != sb { return sa > sb }
                }
                let ma = a.messages ?? -1, mb = b.messages ?? -1
                if ma != mb { return ma > mb }
                return a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
            }

        // Avoid double-counting on servers with an `\All` folder (Gmail):
        // `[Gmail]/All Mail` holds every folder except `\Junk` and `\Trash`.
        func hasAttr(_ f: ServerFolder, _ target: String) -> Bool {
            f.attributes?.contains { $0.caseInsensitiveCompare(target) == .orderedSame } == true
        }
        let countingSet: [ServerFolder]
        if let allFolder = selectable.first(where: { hasAttr($0, "\\All") }) {
            let extra = selectable.filter { $0.name != allFolder.name && (hasAttr($0, "\\Junk") || hasAttr($0, "\\Trash")) }
            countingSet = [allFolder] + extra
        } else {
            countingSet = selectable
        }

        let countedMessages = countingSet.compactMap(\.messages)
        self.totalMessages = countedMessages.isEmpty ? nil : countedMessages.reduce(0, +)

        let countedSizes = countingSet.compactMap(\.sizeBytes)
        if !countedSizes.isEmpty {
            self.serverVolume = .byFolder(countedSizes.reduce(0, +))
        } else if let q = probe.quota {
            let host = (imapHost ?? "").lowercased()
            let isGoogle = providerId == "googlemail.com"
                || host == "imap.gmail.com" || host == "imap.googlemail.com"
                || host.hasSuffix(".gmail.com") || host.hasSuffix(".googlemail.com")
            self.serverVolume = .quota(used: q.usedBytes, limit: q.limitBytes, sharedWithOtherServices: isGoogle)
        } else {
            self.serverVolume = nil
        }
        self.availableDiskBytes = availableDiskBytes
    }

    /// Free space on the volume holding this Mac's home directory, in bytes.
    nonisolated static func macAvailableDiskBytes() -> Int64? {
        let url = URL(fileURLWithPath: NSHomeDirectory())
        let keys: Set<URLResourceKey> = [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey]
        guard let values = try? url.resourceValues(forKeys: keys) else { return nil }
        if let important = values.volumeAvailableCapacityForImportantUsage, important >= 0 {
            return important
        }
        return values.volumeAvailableCapacity.map { Int64($0) }
    }
}

// MARK: - The flow

/// The account being added, and where its creation stands.
///
/// Each step's result is kept, so that pressing "Add Account" again after
/// the user filled the field asked for starts where it stopped: the servers
/// are not looked for again once found, the IMAP server not tried again
/// once it accepted the password. Changing a field forgets the results that
/// depend on it (`didSet` below).
///
/// Swift notes:
/// - `@Observable` makes SwiftUI redraw the views that read a property
///   when it changes; `didSet` runs after each assignment, as for any
///   stored property.
/// - `@MainActor`: every access happens on the main thread, the views'
///   thread; the `await` on the core suspends without blocking it.
@Observable
@MainActor
final class AccountSetup {
    /// A field the flow can point at (error, focus).
    enum Field: Hashable {
        case email, password, displayName, imapHost, imapPort, smtpHost, smtpPort, smtpPassword, syncAuthor
    }

    var email = "" {
        didSet { if email != oldValue { forget(from: .discovery) } }
    }
    var password = "" {
        didSet { if password != oldValue { forget(from: .imapTest) } }
    }
    /// The name of "From": proposed from the accounts already set
    /// (`proposeDisplayName`), until the user types their own.
    var displayName = "" {
        didSet { if displayName != oldValue && !proposing { displayNameEdited = true } }
    }

    /// The IMAP server, shown only when it must be given (`imapReason`
    /// says why). `nil`: the one the core found.
    var imapServer: ServerFields? {
        didSet { if imapServer != oldValue { forget(from: .discovery, keepingIMAP: true) } }
    }
    private(set) var imapReason: String?

    /// The SMTP server, shown only when none was found or none answered.
    var smtpServer: ServerFields? {
        didSet { if smtpServer != oldValue { pendingSMTP = nil; forget(from: .smtp) } }
    }
    private(set) var smtpReason: String?
    /// Add the account without a server to send from, for now: offered
    /// with `smtpServer` (`docs/accounts.md`: its mails are then answered
    /// from another account).
    var sendLater = false {
        didSet { if sendLater != oldValue { forget(from: .smtp) } }
    }

    /// The password of the SMTP server, shown only when it needs its own
    /// (`smtpPasswordReason` says why). `nil`: the IMAP password.
    var smtpPassword: String? {
        didSet { if smtpPassword != oldValue { forget(from: .smtp) } }
    }
    private(set) var smtpPasswordReason: String?

    /// A section of the form shown only when needed.
    enum Section: Hashable {
        case imap, smtpPassword, smtp, server, importScreen
    }

    /// The sections shown, in the order of the form.
    var sectionsShown: [Section] {
        [imapServer != nil ? .imap : nil, smtpPassword != nil ? .smtpPassword : nil,
         smtpServer != nil ? .smtp : nil, plan != nil ? .server : nil, importShown ? .importScreen : nil].compactMap { $0 }
    }

    /// "On the server": shown once the servers work, before anything is
    /// written. `nil` until then.
    var plan: ServerPlan?
    /// "On this Mac": message counts, server volume (from `STATUS=SIZE` or
    /// `GETQUOTAROOT`), compressed estimate and free space on this Mac;
    /// shown alongside `plan` (including when only looking).
    private(set) var storage: MailboxStorage?
    /// Injectable free-disk-space provider so unit tests and UI scenarios stay
    /// deterministic and independent of the host Mac's disk.
    @ObservationIgnored var availableDiskBytes: () -> Int64? = MailboxStorage.macAvailableDiskBytes

    /// Share the settings of the mailbox with the other Macs
    /// (`config_sync`): chosen under "On the server", off by default; on,
    /// and not changeable, when the mailbox shares them already
    /// (`sharingLocked`).
    var shareSettings = false
    /// The name the other Macs will see for this one's changes: the short
    /// name of the macOS user until the user types another.
    var syncAuthor = ConfigSyncDisplay.defaultAuthor()

    /// The mailbox shares its settings already (`test_account` found the
    /// folder `nicemailer-sync`): the account shares them too, whatever
    /// the switch says (`synchronisation-configuration.md`, section 7).
    var sharingLocked: Bool { test?.shared != nil }

    /// The account will share its settings: asked, or the mailbox does
    /// already. Never when only looking (`config_sync_read_only`).
    var sharing: Bool { plan?.lookOnly != true && (shareSettings || sharingLocked) }

    /// The import screen, shown with the plan when the core offers to
    /// archive and the account is organized now.
    var importShown: Bool { plan.map { !$0.lookOnly } == true && test?.offerArchive == true }

    /// The provider of the address, when it asks for an app password: said
    /// under the password field as soon as the address is typed, and again
    /// once the servers are found for a domain hosted there (`discovery`).
    var appPassword: AppPasswordProvider? {
        AppPasswordProvider.of(email: email.trimmingCharacters(in: .whitespacesAndNewlines), provider: discovery?.provider)
    }

    /// The step running, said under the button; `nil` when idle.
    private(set) var busy: String?
    private(set) var error: String?
    /// The field the error is about, or the one now asked for.
    private(set) var errorField: Field?
    /// The account just added, said until the next attempt.
    private(set) var added: String?

    private(set) var discovery: DiscoveryReport?
    /// The discovery started as soon as the address field loses the focus
    /// (`discoverEarly`), awaited by `submit` rather than run twice.
    private var earlyDiscovery: Task<Void, Never>?
    /// The OAuth2 flow running, while the user is in the browser: the
    /// password field is replaced by the waiting message, with Cancel and
    /// Reopen. Once finished, its id goes in the calls below, in place of
    /// the password (`specifications/oauth2.md`, sections 8 and 9).
    private(set) var oauthFlow: String?
    /// The authorization URL of the running flow, to reopen it.
    private(set) var oauthUrl: String?
    /// The flow finished: the user is signed in, its tokens wait in the
    /// core for the calls below. The form says so instead of the waiting
    /// message: Cancel would throw the tokens away (`oauth_cancel`), and the
    /// page cannot be used twice.
    private(set) var oauthSignedIn = false
    private(set) var test: AccountTestReport?
    /// The SMTP server to write, once known.
    private var smtpChoice: ServerParams?
    /// The account is added without SMTP (`sendLater`), once decided.
    private var smtpSkipped = false
    /// The server that needs its own password, tried again with it.
    private var pendingSMTP: ServerCandidate?

    private var proposing = false
    private var displayNameEdited = false

    private let client: any CoreCalling
    /// Called once an account was added: the list reloads.
    var onAdded: (() async -> Void)?

    init(client: any CoreCalling) {
        self.client = client
    }

    /// The steps whose results are kept, in order.
    private enum Step: Int, Comparable {
        case discovery, imapTest, smtp
        static func < (a: Step, b: Step) -> Bool { a.rawValue < b.rawValue }
    }

    /// Forgets the results of `step` and of every step after it. A new
    /// address starts again from scratch, the extra fields hidden.
    private func forget(from step: Step, keepingIMAP: Bool = false) {
        if step <= .discovery {
            discovery = nil
            oauthFlow = nil
            oauthUrl = nil
            oauthSignedIn = false
            if !keepingIMAP {
                imapServer = nil
                imapReason = nil
                smtpServer = nil
                smtpReason = nil
                smtpPassword = nil
                smtpPasswordReason = nil
                pendingSMTP = nil
                sendLater = false
            }
        }
        // The plan is made from the test: a new test, a new plan.
        if step <= .imapTest {
            test = nil
            plan = nil
            storage = nil
            shareSettings = false
        }
        if step <= .smtp {
            smtpChoice = nil
            smtpSkipped = false
        }
        added = nil
    }

    /// Proposes the name of "From" of the accounts already set: the first
    /// one, in display order, that has a name (the user writes under one
    /// name, whatever the address). Never replaces a name the user typed.
    func proposeDisplayName(_ accounts: [AccountInfo]) {
        guard !displayNameEdited else { return }
        let name = Self.proposedDisplayName(accounts)
        proposing = true
        displayName = name
        proposing = false
    }

    nonisolated static func proposedDisplayName(_ accounts: [AccountInfo]) -> String {
        accounts.sorted { ($0.position, $0.id) < ($1.position, $1.id) }
            .lazy.compactMap { $0.displayName?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty } ?? ""
    }

    // MARK: Running

    /// Runs the steps from the first whose result is missing, until the
    /// account is added or a step needs the user: then the field to fill
    /// is shown, with why, and the flow stops there.
    func submit() async {
        guard busy == nil else { return }
        error = nil
        errorField = nil
        added = nil
        defer { busy = nil }

        let email = email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.looksLikeAddress(email) else {
            return stop(.email, L("Enter the whole address, like name@example.com."))
        }
        if let f = imapServer, f.params == nil {
            return stop(f.host.trimmingCharacters(in: .whitespaces).isEmpty ? .imapHost : .imapPort, L("Enter the IMAP server and its port."))
        }

        // 1. The servers of the address.
        if discovery == nil {
            busy = L("Looking for the servers of %@…", Self.domain(of: email))
            // Started when the address field lost the focus: its answer,
            // if it is still this address's.
            await earlyDiscovery?.value
        }
        if discovery == nil {
            var p: [String: Any] = ["email": email]
            if let given = imapServer?.params { p["imap"] = given.json }
            do {
                discovery = try await client.call("discover_account", p) as DiscoveryReport
            } catch {
                return stop(.email, Self.message(error))
            }
        }
        guard let d = discovery else { return }

        // OAuth2 (the discovery said so): no password is asked, nor sent —
        // one typed meanwhile stays in the field, unused. The sign-in
        // happens in the browser, from the button that replaced the field.
        let oauth = d.isOAuth2
        if !oauth {
            guard !password.isEmpty else { return stop(.password, L("Enter the password of the mailbox.")) }
        }
        // A password typed meanwhile is not sent (`oauth2.md`, section 9).
        let password = oauth ? "" : password

        // 2. The IMAP server: the one given, else the one found.
        let imap: ServerParams
        if let given = imapServer?.params {
            imap = given
        } else if let found = d.imap?.server, d.provider?.imapUnsupported != true {
            imap = found
        } else {
            showIMAP(ServerFields.guess("imap", domain: d.domain, port: 993, username: email), Self.whyNoIMAP(d))
            return
        }

        // 3. OAuth2: the sign-in first, in the browser. Until the flow
        // finished, the form shows the sign-in button, not this step.
        if oauth && oauthFlow == nil {
            return
        }

        // 4. The IMAP server tried: with the password, or with the
        // finished flow's tokens.
        if test == nil {
            busy = L("Connecting to %@…", imap.host)
            var p: [String: Any] = ["email": email, "imap": imap.json, "password": password]
            if let f = oauthFlow { p["oauth"] = ["flow": f] }
            do {
                test = try await client.call("test_account", p) as AccountTestReport
            } catch let e as CoreClient.RPCError where e.reason == "imap_auth_refused" && oauth {
                // The token of the sign-in refused: there is no password to
                // correct. The flow is over (its token is the refused one):
                // the sign-in button comes back instead of "Signed in", and
                // the message says what to do (`oauth2.md`, section 10).
                oauthFlow = nil
                oauthUrl = nil
                oauthSignedIn = false
                return stop(nil, Self.oauthRefused(host: imap.host, serverText: e.data["server_text"] ?? ""))
            } catch let e as CoreClient.RPCError where e.reason == "imap_auth_refused" {
                // The server's own words, cited (`CoreReason`). A provider
                // that asks for an app password: the likely cause said
                // first, since the hint under the field may have been
                // missed and the server's words can be long (the footer
                // shows three lines).
                let refused = L("%@ refused the password: %@", imap.host, e.data["server_text"] ?? "")
                if let p = AppPasswordProvider.of(email: email, provider: d.provider) {
                    return stop(.password, L("%@ asks for an app password: see the link under the password.", p.name) + " " + refused)
                }
                return stop(.password, refused)
            } catch let e as CoreClient.RPCError where e.reason == "imap_unreachable" {
                showIMAP(imapServer ?? ServerFields(imap, defaultUsername: email), L("NiceMailer could not connect to %@: %@. Check the IMAP server.", imap.host, e.data["server_text"] ?? ""))
                return
            } catch {
                return stop(.email, Self.message(error))
            }
        }
        guard let t = test else { return }

        // 5. The server to send from.
        if smtpChoice == nil && !smtpSkipped {
            if sendLater {
                smtpSkipped = true
            } else {
                guard await findSMTP(email: email, imap: imap, discovery: d) else { return }
            }
        }

        // 6. "On the server" and "On this Mac": what the account will change
        // there and what it will store locally, always shown once before
        // anything is written; the user adds the account from it.
        guard let plan else {
            plan = ServerPlan(t)
            storage = MailboxStorage(
                probe: t.probe,
                providerId: d.provider?.id,
                imapHost: imap.host,
                availableDiskBytes: availableDiskBytes()
            )
            // A shared mailbox: the switch shows it on.
            if t.shared != nil { shareSettings = true }
            errorField = nil
            return
        }
        if let problem = plan.problem { return stop(nil, problem) }
        let author = syncAuthor.trimmingCharacters(in: .whitespaces)
        if sharing, let problem = ConfigSyncDisplay.authorProblem(author) { return stop(.syncAuthor, problem) }

        // 7. The account.
        busy = L("Adding %@…", email)
        let name = displayName.trimmingCharacters(in: .whitespacesAndNewlines)
        // Swift note: `merging(_:uniquingKeysWith:)` joins two
        // dictionaries; the closure says which value wins on a shared key.
        var p: [String: Any] = ["key": d.key, "email": email, "imap": imap.json, "password": password]
            .merging(plan.params(t)) { _, new in new }
        if let f = oauthFlow { p["oauth"] = ["flow": f] }
        if !name.isEmpty { p["display_name"] = name }
        if sharing {
            p["config_sync"] = true
            p["config_sync_author"] = author
        }
        if let s = smtpChoice {
            p["smtp"] = s.json
            if let pw = smtpPassword, !pw.isEmpty { p["smtp_password"] = pw }
        }
        do {
            let _: AddAccountResult = try await client.call("add_account", p)
            let archived = plan.archived(t)
            let shared = sharing ? t.shared : nil
            reset()
            added = plan.lookOnly
                ? L("%@ added: NiceMailer shows its mail and changes nothing on the server. Organize it from its page when you are ready.", email)
                : shared != nil
                ? L("%@ added, with the settings other Macs share: its mail is being downloaded.", email)
                : archived > 0
                ? L("%@ added: %lld old mails are being archived on the server.", email, archived)
                : L("%@ added: its mail is being downloaded.", email)
            await onAdded?()
        } catch {
            stop(nil, Self.message(error))
        }
    }

    /// What the form says when the IMAP server refuses the token of a
    /// finished sign-in.
    nonisolated static func oauthRefused(host: String, serverText: String) -> String {
        L("%@ refused the Microsoft sign-in: %@. Sign in again; if it is refused again, IMAP may be turned off for this mailbox.", host, serverText)
    }

    /// The address field lost the focus (Tab, a click elsewhere): the
    /// servers are looked for at once, so that an OAuth2 account shows the
    /// sign-in button in place of the password field before the user
    /// types a password that could never work (`oauth2.md`, section 9).
    /// Silent: an address that cannot be looked up says why at "Add",
    /// when `submit` tries again.
    func discoverEarly() {
        guard discovery == nil, busy == nil else { return }
        let email = email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard Self.looksLikeAddress(email) else { return }
        let fields = imapServer
        if let f = fields, f.params == nil { return }
        var p: [String: Any] = ["email": email]
        if let given = fields?.params { p["imap"] = given.json }
        earlyDiscovery?.cancel()
        // Swift note: a `Task` created on the main actor runs on it too, so
        // the properties are read and written here without any lock.
        earlyDiscovery = Task { [client] in
            let d = try? await client.call("discover_account", p) as DiscoveryReport
            // The address or the server changed meanwhile, or `submit` got
            // its own answer: this one is not theirs.
            guard !Task.isCancelled, let d, discovery == nil,
                  self.email.trimmingCharacters(in: .whitespacesAndNewlines) == email, imapServer == fields else { return }
            discovery = d
        }
    }

    // MARK: OAuth2 sign-in

    /// `oauth_begin` for the address, then the wait for the flow's
    /// `OAuthFinished`: the URL is opened in the browser, the form says
    /// it waits. On success the flow's id is kept and the adding resumes
    /// where it stopped; on failure the reason is said and the button
    /// comes back (`specifications/oauth2.md`, sections 8 and 9).
    func signIn() async {
        guard busy == nil, let d = discovery, d.isOAuth2 else { return }
        error = nil
        errorField = nil
        let email = email.trimmingCharacters(in: .whitespacesAndNewlines)
        busy = L("Waiting for sign-in in your browser…")
        defer { busy = nil }
        do {
            let b: OauthBeginResult = try await client.call("oauth_begin", ["email": email])
            // From now on the form shows the waiting message (and Cancel):
            // the flow is running, even before it finished.
            oauthFlow = b.flow
            oauthUrl = b.url
            if let u = URL(string: b.url) { client.openExternally(u) }
            while let ev = await client.waitEvent("OAuthFinished") {
                guard ev.params["flow"]?.string == b.flow else { continue }
                if ev.params["ok"]?.bool == true {
                    // `busy` down before the resume: `submit` refuses to run
                    // while a step is marked busy.
                    busy = nil
                    oauthSignedIn = true
                    await submit()
                    return
                }
                let why = Self.whyValues(ev.params["why"])
                // Cancelled by the user: the button just comes back.
                if why?["reason"] != "oauth_cancelled" {
                    error = CoreReason.text(why: why, message: nil) ?? L("The sign-in failed.")
                }
                oauthFlow = nil
                oauthUrl = nil
                return
            }
            // The connection ended while waiting.
            oauthFlow = nil
            oauthUrl = nil
            error = L("Connection to the core lost")
        } catch {
            oauthFlow = nil
            oauthUrl = nil
            stop(nil, Self.message(error))
        }
    }

    /// `oauth_cancel`: the flow stops; its `OAuthFinished` comes back and
    /// ends the wait quietly (`oauth_cancelled`).
    func cancelSignIn() async {
        // A finished flow holds the tokens the adding needs: nothing to
        // cancel any more.
        if let f = oauthFlow, !oauthSignedIn {
            do { let _: IgnoredResult = try await client.call("oauth_cancel", ["flow": f]) } catch { }
        }
    }

    /// Reopens the authorization page ("Reopen the page").
    func reopenSignIn() {
        guard !oauthSignedIn else { return }
        if let u = oauthUrl.flatMap({ URL(string: $0) }) { client.openExternally(u) }
    }

    /// The `why` of an event (`{"reason": …, …values}`), as text with the
    /// keys of the contract.
    nonisolated static func whyValues(_ v: JSONValue?) -> [String: String]? {
        guard case .object(let o) = v else { return nil }
        return o
    }

    /// Tries the SMTP servers; `true` once one is chosen. Otherwise shows
    /// what is needed (its password, or a server) and returns `false`.
    private func findSMTP(email: String, imap: ServerParams, discovery d: DiscoveryReport) async -> Bool {
        let candidates: [ServerCandidate]
        if let given = smtpServer {
            guard let s = given.params else {
                stop(given.host.trimmingCharacters(in: .whitespaces).isEmpty ? .smtpHost : .smtpPort, L("Enter the SMTP server and its port."))
                return false
            }
            candidates = [ServerCandidate(server: s, origin: "given")]
        } else if let p = pendingSMTP {
            candidates = [p]
        } else {
            candidates = d.smtp
        }
        if candidates.isEmpty {
            showSMTP(ServerFields.guess("smtp", domain: d.domain, port: 465, username: email),
                     L("NiceMailer found no server to send mail from %@. Give the SMTP server, or add the account without sending for now.", email))
            return false
        }
        if let pw = smtpPassword, pw.isEmpty {
            stop(.smtpPassword, L("Enter the password of the SMTP server."))
            return false
        }

        busy = L("Trying the server to send mail…")
        var p: [String: Any] = ["email": email, "imap": imap.json, "password": oauthFlow != nil ? "" : password, "candidates": candidates.map(\.json)]
        if let pw = smtpPassword { p["smtp_password"] = pw }
        if let f = oauthFlow { p["oauth"] = ["flow": f] }
        let r: SmtpTestReport
        do {
            r = try await client.call("test_smtp", p)
        } catch {
            stop(nil, Self.message(error))
            return false
        }
        switch Self.smtpVerdict(r, smtpPasswordGiven: smtpPassword != nil) {
        case .use(let c):
            smtpChoice = c.server
            return true
        case .needsPassword(let c, let why):
            pendingSMTP = c
            askSMTPPassword(Self.smtpPasswordMessage(why, server: c.server.host, imap: imap.host))
            return false
        case .noServer(let detail):
            showSMTP(smtpServer ?? candidates.first.map { ServerFields($0.server, defaultUsername: email) } ?? ServerFields.guess("smtp", domain: d.domain, port: 465, username: email),
                     L("No server to send mail worked (%@). Check the SMTP server, or add the account without sending for now.", detail))
            return false
        }
    }

    /// Why an SMTP server needs a password of its own.
    enum SMTPPasswordReason: Equatable {
        /// It refused the IMAP password.
        case refused(String)
        /// It refused the SMTP password typed.
        case refusedAgain(String)
        /// Another organization than the IMAP server: never sent the IMAP
        /// password.
        case otherProvider
    }

    enum SMTPVerdict: Equatable {
        case use(ServerCandidate)
        case needsPassword(ServerCandidate, SMTPPasswordReason)
        case noServer(String)
    }

    /// What a `test_smtp` report means for the flow. Pure: tested apart.
    nonisolated static func smtpVerdict(_ r: SmtpTestReport, smtpPasswordGiven: Bool) -> SMTPVerdict {
        if let i = r.chosen, r.attempts.indices.contains(i) {
            let a = r.attempts[i]
            // `reachable`: the password was not tried. It is the IMAP one
            // that was not sent; with the SMTP password given, the server
            // would have answered `logged_in` or `auth_refused`.
            if a.outcome == "reachable" && !smtpPasswordGiven { return .needsPassword(a.candidate, .otherProvider) }
            return .use(a.candidate)
        }
        if let i = r.refused, r.attempts.indices.contains(i) {
            let a = r.attempts[i]
            let detail = a.detail ?? ""
            return .needsPassword(a.candidate, smtpPasswordGiven ? .refusedAgain(detail) : .refused(detail))
        }
        let details = r.attempts.map { "\($0.candidate.server.host):\($0.candidate.server.port): \($0.detail ?? $0.outcome)" }
        return .noServer(details.isEmpty ? "?" : details.joined(separator: "; "))
    }

    static func smtpPasswordMessage(_ why: SMTPPasswordReason, server: String, imap: String) -> String {
        switch why {
        case .refused(let d):
            return L("%@ refused your mailbox password (%@): it needs a password of its own, such as an app password.", server, d)
        case .refusedAgain(let d):
            return L("%@ refused this password too (%@).", server, d)
        case .otherProvider:
            return L("%@ is not run by the provider of %@: NiceMailer does not send it your mailbox password. Enter the password of this SMTP server.", server, imap)
        }
    }

    /// Why the IMAP server must be given.
    static func whyNoIMAP(_ d: DiscoveryReport) -> String {
        if let p = d.provider, p.imapUnsupported {
            return L("%@ only accepts OAuth2 sign-in, and NiceMailer has no application id yet (the app is not registered in Entra ID): give another IMAP server if your provider has one.", p.name)
        }
        if let e = d.mxError {
            return L("NiceMailer could not look up the mail servers of %@ (%@). Give the IMAP server.", d.domain, e)
        }
        if d.mxLookedUp && d.mx.isEmpty {
            return L("%@ has no mail server (no MX record). Give the IMAP server.", d.domain)
        }
        if let first = d.mx.first {
            return L("NiceMailer does not know the provider of %@ (its mail goes to %@). Give the IMAP server.", d.domain, first)
        }
        return L("NiceMailer does not know the provider of %@. Give the IMAP server.", d.domain)
    }

    // MARK: Helpers

    private func stop(_ field: Field?, _ message: String) {
        error = message
        errorField = field
    }

    private func showIMAP(_ fields: ServerFields, _ why: String) {
        if imapServer == nil { imapServer = fields }
        imapReason = why
        errorField = .imapHost
    }

    private func showSMTP(_ fields: ServerFields, _ why: String) {
        if smtpServer == nil { smtpServer = fields }
        smtpReason = why
        errorField = .smtpHost
    }

    private func askSMTPPassword(_ why: String) {
        // Shown empty: a password typed and refused is cleared, so that
        // the next one is not appended to it.
        smtpPassword = ""
        smtpPasswordReason = why
        errorField = .smtpPassword
    }

    /// Back to an empty form, after an account was added; the name of
    /// "From" stays, the next account is likely to use it too.
    private func reset() {
        let name = displayName
        let edited = displayNameEdited
        email = ""
        password = ""
        forget(from: .discovery)
        proposing = true
        displayName = name
        proposing = false
        displayNameEdited = edited
    }

    nonisolated static func looksLikeAddress(_ s: String) -> Bool {
        let parts = s.split(separator: "@", omittingEmptySubsequences: false)
        return parts.count == 2 && !parts[0].isEmpty && parts[1].contains(".") && !s.contains(" ")
    }

    nonisolated static func domain(of email: String) -> String {
        email.split(separator: "@").last.map(String.init)?.lowercased() ?? email
    }

    /// What to say of an error: for the core's, the sentence of its reason
    /// in the user's language (`CoreReason`).
    nonisolated static func message(_ error: Error) -> String {
        error.localizedDescription
    }
}

// MARK: - Organizing an account only looked at

/// An account added "only to look" (`read_only`), organized later: the same
/// plan as for a new account, read with the password of the Keychain
/// (`prepare_activation`), then applied (`activate_account`,
/// `docs/accounts.md`, "Looking first"). Its mail is not downloaded again;
/// the mails that came meanwhile are not screened, as those already there
/// at a creation (`import-initial.md`, section 1).
@Observable
@MainActor
final class AccountActivation {
    let key: String
    let email: String
    /// The report the plan was made from; `nil` until read.
    private(set) var report: AccountTestReport?
    var plan: ServerPlan?
    private(set) var busy: String?
    private(set) var error: String?
    /// Said once organized.
    private(set) var done: String?

    private let client: any CoreCalling
    /// Called once organized: the list reloads.
    var onDone: (() async -> Void)?

    init(client: any CoreCalling, key: String, email: String) {
        self.client = client
        self.key = key
        self.email = email
    }

    /// The import screen, when the core offers to archive.
    var importShown: Bool { plan != nil && report?.offerArchive == true }

    /// Reads what organizing would do: nothing changes yet.
    func prepare() async {
        guard busy == nil else { return }
        error = nil
        done = nil
        busy = L("Connecting to the server of %@…", email)
        defer { busy = nil }
        do {
            let r: AccountTestReport = try await client.call("prepare_activation", ["account": key])
            report = r
            plan = ServerPlan(r)
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// Back to the account's page, nothing done.
    func cancel() {
        report = nil
        plan = nil
        error = nil
    }

    /// Applies the plan.
    func activate() async {
        guard busy == nil, let r = report, let plan else { return }
        if let problem = plan.problem {
            error = problem
            return
        }
        error = nil
        busy = L("Organizing %@…", email)
        defer { busy = nil }
        var p = plan.params(r)
        p["account"] = key
        do {
            let _: IgnoredResult = try await client.call("activate_account", p)
            let archived = plan.archived(r)
            report = nil
            self.plan = nil
            done = archived > 0
                ? L("%@ is organized: %lld old mails are being archived on the server.", email, archived)
                : L("%@ is organized: new mail is screened from now on.", email)
            await onDone?()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

// MARK: - A new password for an account

/// A new password for an account already set (`set_password`,
/// `docs/accounts.md`, "A new password"): after the user changed the
/// password of the mailbox, or created a new app password (changing the
/// password of a Google account revokes its app passwords). Until now only
/// the CLI could do it (`nicemailer account password`).
///
/// The core saves it in the Keychain without trying it: the account's
/// worker, stopped by the refused password, connects with it at once, and a
/// refusal comes back as the account's error, shown above the field.
@Observable
@MainActor
final class AccountPassword {
    var key: String
    let email: String
    /// Collapsed behind "Change password" on an existing account until the
    /// user asks to enter a new one; collapses again once saved.
    private(set) var editing = false
    /// The password typed; emptied once saved.
    var password = "" {
        didSet { if password != oldValue { saved = nil; error = nil } }
    }
    private(set) var busy: String?
    private(set) var error: String?
    /// Said once saved, until edited again.
    private(set) var saved: String?

    private let client: any CoreCalling
    /// Called once saved: the list reloads, with the account's new state.
    var onSaved: (() async -> Void)?

    init(client: any CoreCalling, key: String, email: String) {
        self.client = client
        self.key = key
        self.email = email
    }

    /// Reveals the password input field and Save button.
    func startEditing() {
        editing = true
        saved = nil
        error = nil
    }

    /// The provider of the account, when it asks for an app password.
    var appPassword: AppPasswordProvider? { AppPasswordProvider.of(email: email, provider: nil) }

    func save() async {
        guard busy == nil else { return }
        guard !password.isEmpty else {
            error = L("Enter the new password.")
            return
        }
        error = nil
        saved = nil
        busy = L("Saving the password…")
        defer { busy = nil }
        do {
            let _: IgnoredResult = try await client.call("set_password", ["account": key, "password": password])
            // Emptied first: the field's `didSet` forgets what was said.
            password = ""
            editing = false
            saved = L("Password saved: NiceMailer connects with it now.")
            await onSaved?()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

// MARK: - Editing account settings in accounts.toml

/// Response of `update_account` (`nm_api::UpdateAccountResult`).
struct UpdateAccountResult: Decodable, Sendable, Equatable {
    let key: String
    let active: Bool
    /// Whether the account shares its settings after the update; `nil`
    /// from an older core.
    var configSync: Bool? = nil
}

/// Edits an account's display name, key in `accounts.toml`, and active state
/// (`update_account`, `docs/accounts.md`). Deactivating comments out the
/// account's IMAP and SMTP sections in `accounts.toml`; activating uncomments
/// them.
@Observable
@MainActor
final class AccountSettingsEdit {
    private(set) var originalKey: String
    private(set) var originalDisplayName: String
    private(set) var originalActive: Bool
    private(set) var originalColor: String

    var displayName: String {
        didSet { if displayName != oldValue { saved = nil; error = nil } }
    }
    var key: String {
        didSet { if key != oldValue { saved = nil; error = nil } }
    }
    var isActive: Bool {
        didSet { if isActive != oldValue { saved = nil; error = nil } }
    }
    /// Hex color (`#RRGGBB` or `#RRGGBBAA`), or empty string when unset.
    var color: String {
        didSet { if color != oldValue { saved = nil; error = nil } }
    }
    private(set) var busy: String?
    private(set) var error: String?
    private(set) var saved: String?

    private let client: any CoreCalling
    var onSaved: (() async -> Void)?

    init(client: any CoreCalling, account: AccountInfo) {
        self.client = client
        self.originalKey = account.key
        self.originalDisplayName = account.displayName ?? ""
        self.originalActive = account.enabled
        self.originalColor = account.color ?? ""
        self.displayName = account.displayName ?? ""
        self.key = account.key
        self.isActive = account.enabled
        self.color = account.color ?? ""
    }

    /// True when at least one editable field differs from what `accounts.toml` holds.
    var hasChanges: Bool {
        displayName.trimmingCharacters(in: .whitespaces) != originalDisplayName
            || key.trimmingCharacters(in: .whitespaces) != originalKey
            || isActive != originalActive
            || normalizedColor(color) != originalColor
    }

    /// Refreshes the baseline when the account reloads from the core, unless
    /// the user currently has unsaved edits in progress.
    func sync(from account: AccountInfo) {
        guard !hasChanges, busy == nil else { return }
        originalKey = account.key
        originalDisplayName = account.displayName ?? ""
        originalActive = account.enabled
        originalColor = account.color ?? ""
        key = account.key
        displayName = account.displayName ?? ""
        isActive = account.enabled
        color = account.color ?? ""
    }

    private func normalizedColor(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespaces)
        if trimmed.isEmpty { return "" }
        return ThemeHex.normalized(trimmed) ?? trimmed
    }

    func save() async {
        guard busy == nil, hasChanges else { return }
        let trimmedName = displayName.trimmingCharacters(in: .whitespaces)
        let trimmedKey = key.trimmingCharacters(in: .whitespaces)
        let trimmedColor = normalizedColor(color)
        guard !trimmedKey.isEmpty else {
            error = L("Enter a key for the account.")
            return
        }
        if !trimmedColor.isEmpty, ThemeHex.normalized(trimmedColor) == nil {
            error = L("%@ is not a valid hex color (#RRGGBB or #RRGGBBAA)", trimmedColor)
            return
        }
        var params: [String: Any] = ["account": originalKey]
        if trimmedName != originalDisplayName { params["display_name"] = trimmedName }
        if trimmedKey != originalKey { params["new_key"] = trimmedKey }
        if isActive != originalActive { params["active"] = isActive }
        if trimmedColor != originalColor { params["color"] = trimmedColor }
        error = nil
        saved = nil
        busy = L("Saving account settings…")
        defer { busy = nil }
        do {
            let r: UpdateAccountResult = try await client.call("update_account", params)
            originalKey = r.key
            originalDisplayName = trimmedName
            originalActive = r.active
            originalColor = trimmedColor
            key = r.key
            displayName = trimmedName
            isActive = r.active
            color = trimmedColor
            saved = L("Account settings saved.")
            await onSaved?()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

// MARK: - Signing in again to an OAuth2 account

/// Signing in again to an OAuth2 account already set (`oauth_begin
/// {account}`), from its page when the core says `oauth_reauth_needed`
/// (`specifications/oauth2.md`, section 9): the same browser flow as when
/// adding, and at the end the core stores the new tokens itself and
/// restarts the synchronization.
@Observable
@MainActor
final class AccountOAuth {
    var key: String
    /// The flow running: the page says it waits for the browser.
    private(set) var flow: String?
    private(set) var busy: String?
    private(set) var error: String?
    /// Said once signed in.
    private(set) var done: String?

    private let client: any CoreCalling
    /// Called once signed in: the list reloads, with the account's new state.
    var onDone: (() async -> Void)?

    init(client: any CoreCalling, key: String) {
        self.client = client
        self.key = key
    }

    /// Starts the flow and waits for its `OAuthFinished`.
    func signIn() async {
        guard busy == nil else { return }
        error = nil
        done = nil
        busy = L("Waiting for sign-in in your browser…")
        defer { busy = nil }
        do {
            let b: OauthBeginResult = try await client.call("oauth_begin", ["account": key])
            flow = b.flow
            if let u = URL(string: b.url) { client.openExternally(u) }
            while let ev = await client.waitEvent("OAuthFinished") {
                guard ev.params["flow"]?.string == b.flow else { continue }
                flow = nil
                if ev.params["ok"]?.bool == true {
                    done = L("Signed in: NiceMailer connects again.")
                    await onDone?()
                    return
                }
                let why = AccountSetup.whyValues(ev.params["why"])
                if why?["reason"] != "oauth_cancelled" {
                    error = CoreReason.text(why: why, message: nil) ?? L("The sign-in failed.")
                }
                return
            }
            flow = nil
            error = L("Connection to the core lost")
        } catch {
            flow = nil
            self.error = AccountSetup.message(error)
        }
    }

    /// `oauth_cancel`: ends the wait quietly (`oauth_cancelled`).
    func cancel() async {
        if let f = flow {
            do { let _: IgnoredResult = try await client.call("oauth_cancel", ["flow": f]) } catch { }
        }
    }
}

// MARK: - Accepting correspondents of an active account

/// Response of `accept_correspondents` (`nm_api::AcceptCorrespondentsResult`).
struct AcceptCorrespondentsResult: Decodable, Sendable, Equatable {
    /// Correspondents that newly got the decision `inbox`.
    let correspondents: Int
    /// Distinct recipients found in Sent, excluding the account's own addresses.
    let total: Int
}

/// Runs `accept_correspondents` for an already active account from its page
/// in Preferences (`docs/accounts.md`): lets the user accept the people they
/// have written to if they skipped the option during setup or activation, or
/// want to run it again later without touching existing decisions.
@Observable
@MainActor
final class AccountCorrespondents {
    var key: String
    private(set) var busy: String?
    private(set) var error: String?
    private(set) var done: String?

    private let client: any CoreCalling
    var onDone: (() async -> Void)?

    init(client: any CoreCalling, key: String) {
        self.client = client
        self.key = key
    }

    func run() async {
        guard busy == nil else { return }
        error = nil
        done = nil
        busy = L("Reading Sent mails…")
        defer { busy = nil }
        do {
            let r: AcceptCorrespondentsResult = try await client.call("accept_correspondents", ["account": key])
            done = Self.summary(r)
            await onDone?()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// User-facing summary of `AcceptCorrespondentsResult`; pure function,
    /// tested on its own (`AccountCorrespondentsTests`).
    static func summary(_ r: AcceptCorrespondentsResult) -> String {
        if r.correspondents > 0 {
            return L("%lld correspondents now arrive straight in the Inbox.", r.correspondents)
        }
        if r.total > 0 {
            return L("All %lld correspondents already have a decision.", r.total)
        }
        return L("No correspondents found in Sent.")
    }
}
