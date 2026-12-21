import Foundation

/// The core of the Preferences in UI script mode (`UITests/README.md`,
/// `preferences`): the real core for everything, except the methods that
/// create an account, answered here for made-up domains. A scenario then
/// plays every step of the form (servers not found, SMTP password asked,
/// import screen) without any DNS lookup nor mail server, and without
/// writing an account into the scenario's `accounts.toml`.
///
/// The domains, by what they make the flow ask for:
///
/// | Address | What happens |
/// | --- | --- |
/// | `…@known.test` | servers found by the domain; the SMTP server refuses the IMAP password and takes `smtp-pw`; a big Inbox: the import screen; the server has Sent, Drafts, Trash, Junk and Archive |
/// | `…@hosted.test` | the domain unknown, its MX `mx.hosted.test` unknown too: the IMAP server is asked; with it, SMTP guesses that take the IMAP password; a small Inbox; the server has Sent and Drafts only |
/// | `…@other.test` | the SMTP server of another organization: its password is asked, any one works |
/// | `…@nosmtp.test` | no SMTP server answers: the SMTP server is asked, or "without sending" |
/// | `…@look.test` | servers found by the domain, the SMTP server takes the IMAP password; a small Inbox: nothing asked but "On the server" |
/// | `…@gmail.com` | as `look.test`, its provider Google's (`googlemail.com`): the app-password hint |
/// | `…@ik.me` | as `look.test`, its provider Infomaniak (`infomaniak`): the app-password hint |
/// | `…@ik-hosted.test` | a custom domain hosted at Infomaniak (`by_mx` id `infomaniak`): the app-password hint after discovery |
/// | `…@shared.test` | as `look.test`, and its mailbox shares its settings already, with `alice` and `bob`: the sharing is on and locked; once added, its page shows them (`config_sync_status`, answered here for the accounts added here) |
/// | `…@outlook.test` | OAuth2: no password field but the "Sign in with Microsoft" button; `oauth_begin` is answered here, the `OAuthFinished` event is pushed by the script (`event OAuthFinished {…}`) |
///
/// The password `wrong` is refused by every IMAP server. `set_password` is
/// answered here too, recorded and never saved. An account
/// "added" is listed after the real ones (ids from 9001), and left out of
/// `set_account_order` before it reaches the core. Added `read_only`, it
/// is organized by `prepare_activation` and `activate_account`, answered
/// here too, with the report of its domain.
final class UIScriptSetupCore: CoreCalling, @unchecked Sendable {
    private let real: any CoreCalling
    private let lock = NSLock()
    private var added: [[String: Any]] = []
    /// Accounts whose correspondents were already accepted in this session
    /// (first call accepts 12, later calls report 0 new of 12).
    private var correspondentsAccepted: Set<String> = []
    /// Every creation method answered here, in order: `method key=value…`,
    /// passwords reduced to whether they were given.
    private var recorded: [String] = []
    /// The API keys "saved" (`set_ai_key`), by provider: their last four
    /// characters, `nil` once removed. Never the real core's: it would
    /// write the Keychain of the Mac running the scenario.
    private var aiKeys: [String: String?] = [:]
    /// Each `set_ai_key` answered: `provider=… key=set|removed`, never the
    /// key.
    private var aiKeyRecorded: [String] = []
    /// The other Macs of the accounts added here that share their settings,
    /// by account id: each name, and whether its changes are refused.
    private var syncAuthors: [Int: [(name: String, refused: Bool)]] = [:]
    /// Passes counted for `sync_status` of each account added here, so a UI
    /// scenario sees Refresh ask the core again.
    private var syncPasses: [Int: Int] = [:]

    /// The pages the app asked to open outside it (the OAuth2 sign-in):
    /// recorded, never opened, as the rest of the script mode keeps off the
    /// user's screen.
    private var openedURLs: [String] = []

    init(real: any CoreCalling) {
        self.real = real
    }

    var opened: [String] { lock.withLock { openedURLs } }

    func openExternally(_ url: URL) {
        lock.withLock { openedURLs.append(url.absoluteString) }
    }

    var calls: [String] { lock.withLock { recorded } }
    var aiKeyCalls: [String] { lock.withLock { aiKeyRecorded } }

    func call<R: Decodable>(_ method: String, _ params: [String: Any]) async throws -> R {
        let answer: Any
        switch method {
        case "discover_account": answer = Self.discover(params)
        case "test_account": answer = try Self.testAccount(params)
        case "test_smtp": answer = Self.testSMTP(params)
        case "add_account": answer = add(params)
        case "prepare_activation": answer = try prepare(params)
        case "activate_account": answer = try activate(params)
        case "accept_correspondents": answer = acceptCorrespondents(params)
        case "update_account": answer = try updateAccount(params)
        // The shared settings of the accounts added here; the others' are
        // the real core's.
        case "config_sync_status":
            if let key = params["account"] as? String, let i = lock.withLock({ added.firstIndex { $0["key"] as? String == key } }) {
                answer = ["accounts": sharingStatus(at: i).map { [$0] } ?? []]
            } else {
                return try await real.call(method, params)
            }
        case "sync_status":
            if let key = params["account"] as? String, let i = lock.withLock({ added.firstIndex { $0["key"] as? String == key } }) {
                answer = ["accounts": [syncStatus(at: i)]]
            } else {
                return try await real.call(method, params)
            }
        case "set_sync_author_refused": answer = try setAuthorRefused(params)
        case "revert_sync_author": answer = try revertAuthor(params)
        // Never the real core's: it would write the scenario's Keychain.
        case "set_password": answer = ["changed": 0]
        // The OAuth2 flow of `…@outlook.test`: answered here, the
        // `OAuthFinished` event is pushed by the script (`event …`).
        case "oauth_begin": answer = ["flow": "uiscript-flow", "url": "http://127.0.0.1:1/authorize?fake=1", "provider": "microsoft"]
        case "oauth_cancel": answer = ["changed": 0]
        case "list_accounts":
            let r: AccountInfoListJSON = try await real.call(method, params)
            // Swift note: `withLock` holds the lock for the closure only,
            // the way to lock from an `async` function.
            let mine = lock.withLock { added }
            answer = ["items": UIScriptAccountErrors.shared.apply(to: r.items) + mine]
        case "set_account_order":
            var p = params
            p["account_ids"] = (params["account_ids"] as? [Int] ?? []).filter { $0 < 9001 }
            return try await real.call(method, p)
        case "set_ai_key":
            let provider = params["provider"] as? String ?? ""
            let key = params["key"] as? String
            let trimmed = key?.trimmingCharacters(in: .whitespacesAndNewlines)
            lock.withLock {
                // Swift note: assigning `.some(nil)` keeps the entry, with
                // "no key" as its value; assigning `nil` would remove it.
                aiKeys[provider] = .some(trimmed.map { $0.count >= 12 ? String($0.suffix(4)) : "" })
                aiKeyRecorded.append("provider=\(provider) key=\(trimmed == nil ? "removed" : "set")")
            }
            return try await withAIKeys("ai_status", [:])
        // A scenario never reaches an external AI provider: `check` is dropped
        // (what the core knows without asking stays), and `ai_models` returns
        // the provider's defaults. Keychain writes go to the scenario's own
        // throwaway keychain (`NICEMAILER_KEYCHAIN`), or are intercepted here
        // in setup-mock mode.
        case "ai_status":
            var p = params
            p["check"] = false
            return try await withAIKeys(method, p)
        case "config_set_ai":
            return try await withAIKeys(method, params)
        case "ai_models":
            let raw: AnyJSON = try await real.call("ai_status", [:])
            let providers = (raw.value as? [String: Any])?["providers"] as? [[String: Any]] ?? []
            let defaults = providers.first { $0["id"] as? String == params["provider"] as? String }?["defaultModels"] as? [String: Any] ?? [:]
            // Each model once: a provider may give two levels the same one.
            let ids = ["fast", "default", "high"].compactMap { defaults[$0] as? String }.reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
            answer = ["models": ids.map { ["id": $0, "name": NSNull()] }, "defaults": true]
        default:
            return try await real.call(method, params)
        }
        record(method, params)
        let data = try JSONSerialization.data(withJSONObject: answer, options: .fragmentsAllowed)
        return try CoreClient.decoder.decode(R.self, from: data)
    }

    private func acceptCorrespondents(_ p: [String: Any]) -> [String: Any] {
        let key = p["account"] as? String ?? ""
        let first = lock.withLock {
            if let i = added.firstIndex(where: { $0["key"] as? String == key }) {
                added[i]["correspondents_accepted"] = true
            }
            return correspondentsAccepted.insert(key).inserted
        }
        return ["correspondents": first ? 12 : 0, "total": 12]
    }

    private func updateAccount(_ p: [String: Any]) throws -> [String: Any] {
        let key = p["account"] as? String ?? ""
        return try lock.withLock {
            guard let i = added.firstIndex(where: { $0["key"] as? String == key }) else {
                throw CoreClient.RPCError(code: 1001, message: "unknown account \(key)",
                                          data: ["reason": "account_unknown", "account": key])
            }
            var newKey = key
            if let to = (p["new_key"] as? String)?.trimmingCharacters(in: .whitespaces), !to.isEmpty, to != key {
                added[i]["key"] = to
                newKey = to
            }
            if let name = p["display_name"] as? String {
                let trimmed = name.trimmingCharacters(in: .whitespaces)
                added[i]["display_name"] = trimmed.isEmpty ? NSNull() : trimmed
            }
            if let active = p["active"] as? Bool {
                added[i]["enabled"] = active
            }
            if let sig = p["signature"] as? String {
                added[i]["signature"] = sig.isEmpty ? NSNull() : sig
            }
            if let ids = p["identities"] as? [[String: Any]] {
                added[i]["identities"] = ids
            }
            if let on = p["config_sync"] as? Bool {
                added[i]["config_sync"] = on
                if let author = p["config_sync_author"] as? String { added[i]["config_sync_author"] = author }
            }
            if let rawColor = p["color"] as? String {
                let trimmed = rawColor.trimmingCharacters(in: .whitespaces)
                added[i]["color"] = trimmed.isEmpty ? NSNull() : (ThemeHex.normalized(trimmed) ?? trimmed)
            }
            let active = added[i]["enabled"] as? Bool ?? true
            return ["key": newKey, "active": active, "config_sync": added[i]["config_sync"] as? Bool ?? false]
        }
    }

    /// The real core's `ai_status` (or `config_set_ai`), with the keys
    /// saved here in place of the Keychain's.
    private func withAIKeys<R: Decodable>(_ method: String, _ params: [String: Any]) async throws -> R {
        let raw: AnyJSON = try await real.call(method, params)
        guard var status = raw.value as? [String: Any] else { return try decode(raw.value) }
        let keys = lock.withLock { aiKeys }
        // The keys came through the decoder's `convertFromSnakeCase`: they
        // are camel case here, which decoding again leaves as they are.
        status["providers"] = (status["providers"] as? [[String: Any]] ?? []).map { p in
            var p = p
            if let id = p["id"] as? String, let saved = keys[id] {
                let hasKey = saved != nil
                p["keySaved"] = hasKey
                p["keyHint"] = saved.flatMap { $0.isEmpty ? nil : $0 } ?? NSNull()
                if (p["access"] as? String) == "api" {
                    p["configured"] = hasKey && (p["available"] as? Bool ?? false)
                }
            }
            return p
        }
        return try decode(status)
    }

    private func decode<R: Decodable>(_ value: Any) throws -> R {
        let data = try JSONSerialization.data(withJSONObject: value, options: .fragmentsAllowed)
        return try CoreClient.decoder.decode(R.self, from: data)
    }

    private func record(_ method: String, _ p: [String: Any]) {
        var parts = [method]
        for key in p.keys.sorted() {
            let v = p[key]!
            if key.contains("password") {
                parts.append("\(key)=\((v as? String)?.isEmpty == false ? "set" : "empty")")
            } else if key == "roles", let roles = v as? [String: String] {
                // Only the folders that are not the role's English name:
                // what the user changed, short enough to read.
                let changed = roles.keys.sorted().filter { roles[$0] != Role.name($0) }.map { "\($0):\(roles[$0]!)" }
                parts.append("roles=\(roles.count)\(changed.isEmpty ? "" : "(" + changed.joined(separator: ",") + ")")")
            } else if key == "oauth", let o = v as? [String: Any] {
                parts.append("oauth=\(o["flow"] ?? "?")")
            } else if let server = v as? [String: Any] {
                parts.append("\(key)=\(server["host"] ?? "?"):\(server["port"] ?? "?")")
            } else if key == "identities", let ids = v as? [[String: Any]] {
                // Each address, with `=signature` when it has one.
                let shown = ids.map { i in "\(i["email"] ?? "?")" + (i["signature"] != nil ? "+sig" : "") }
                parts.append("identities=\(shown.joined(separator: ","))")
            } else if key == "signature", let sig = v as? String {
                parts.append("signature=\(sig.replacingOccurrences(of: "\n", with: "/"))")
            } else if key == "candidates" {
                let hosts = (v as? [[String: Any]] ?? []).map { (($0["server"] as? [String: Any])?["host"] as? String) ?? "?" }
                parts.append("\(key)=\(hosts.joined(separator: "+"))")
            } else {
                parts.append("\(key)=\(v)")
            }
        }
        lock.withLock { recorded.append(parts.joined(separator: " ")) }
    }

    private static func domain(_ p: [String: Any]) -> String {
        AccountSetup.domain(of: p["email"] as? String ?? "")
    }

    /// The events wait on the real core, answered here: forwarded.
    func waitEvent(_ method: String) async -> CoreEvent? {
        await real.waitEvent(method)
    }

    private static func server(_ host: String, _ port: Int, _ security: String = "tls") -> [String: Any] {
        ["host": host, "port": port, "security": security]
    }

    private static func discover(_ p: [String: Any]) -> [String: Any] {
        let d = domain(p)
        let given = p["imap"] as? [String: Any]
        var r: [String: Any] = [
            "key": d.split(separator: ".").first.map(String.init) ?? d, "key_source": "domain", "domain_key": d,
            "domain_account": NSNull(), "domain": d, "by_domain": NSNull(), "mx": [String](), "mx_looked_up": false,
            "mx_error": NSNull(), "by_mx": NSNull(), "imap": NSNull(), "smtp": [Any](),
        ]
        let providerId = d == "gmail.com" ? "googlemail.com" : d == "ik.me" ? "infomaniak" : d
        let provider: [String: Any] = ["id": providerId, "name": "Provider of \(d)", "source": "local", "matched": d, "mx_host": NSNull(), "imap_unsupported": false]
        switch d {
        case "outlook.test":
            // An OAuth2 account: the password field is replaced by the
            // sign-in button, the flow is answered here (`oauth_begin`).
            r["by_domain"] = ["id": "hotmail.com", "name": "Outlook.com (Microsoft)", "source": "thunderbird", "matched": d, "mx_host": NSNull(), "imap_unsupported": false]
            r["auth"] = "oauth2"
            r["oauth_provider"] = "microsoft"
            r["imap"] = ["server": server("outlook.office365.com", 993), "origin": "provider"]
            r["smtp"] = [["server": server("smtp.office365.com", 587, "starttls"), "origin": "provider"]]
        case "ik-hosted.test":
            // A custom domain hosted at Infomaniak, found by its MX: the
            // app-password hint appears as soon as discovery answers.
            r["mx_looked_up"] = true
            r["mx"] = ["mta-gw.infomaniak.ch"]
            r["by_mx"] = ["id": "infomaniak", "name": "Infomaniak", "source": "local", "matched": "infomaniak.ch", "mx_host": "mta-gw.infomaniak.ch", "imap_unsupported": false]
            r["imap"] = ["server": server("mail.infomaniak.com", 993), "origin": "provider"]
            r["smtp"] = [["server": server("mail.infomaniak.com", 587, "starttls"), "origin": "provider"]]
        case "known.test", "other.test", "nosmtp.test", "look.test", "gmail.com", "ik.me", "shared.test":
            r["by_domain"] = provider
            r["imap"] = ["server": server("imap.\(d)", 993), "origin": "provider"]
            let smtpHost = d == "other.test" ? "smtp.elsewhere.example" : "smtp.\(d)"
            r["smtp"] = [["server": server(smtpHost, 465), "origin": "provider"]]
        default:
            r["mx_looked_up"] = true
            r["mx"] = ["mx.\(d)"]
        }
        if let given, let host = given["host"] as? String {
            r["imap"] = ["server": given, "origin": "given"]
            let smtpName = host.replacingOccurrences(of: "imap", with: "smtp")
            r["smtp"] = [["server": server(smtpName, 465), "origin": "smtp_name"], ["server": server(smtpName, 587, "starttls"), "origin": "smtp_name"]]
        }
        return r
    }

    fileprivate static func testAccount(_ p: [String: Any]) throws -> [String: Any] {
        if p["password"] as? String == "wrong" {
            let host = (p["imap"] as? [String: Any])?["host"] as? String ?? "?"
            throw CoreClient.RPCError(code: 1009, message: "the server refused the login: [AUTHENTICATIONFAILED] Invalid credentials (\(host))",
                                      data: ["reason": "imap_auth_refused", "server_text": "[AUTHENTICATIONFAILED] Invalid credentials (\(host))"])
        }
        let d = domain(p)
        let big = d == "known.test"
        // The folders of the server, with proposed role, message count, and
        // optional size in bytes (`STATUS=SIZE`). `known.test` simulates a
        // server with per-folder sizes; `hosted.test` simulates a server with
        // `GETQUOTAROOT` only; `look.test` reports message counts only.
        let folders: [(name: String, role: String?, messages: Int, sizeBytes: Int64?)] = big
            ? [
                ("INBOX", "inbox", 18_052, 3_200_000_000),
                ("Archive", "archive", 19_410, 3_900_000_000),
                ("Drafts", "drafts", 12, 1_400_000),
                ("Junk", "junk", 46, 2_100_000),
                ("Sent", "sent", 4_120, 1_100_000_000),
                ("Trash", "deleted", 180, 85_000_000),
            ]
            : [
                ("INBOX", "inbox", 40, nil),
                ("Drafts", "drafts", 2, nil),
                ("Sent", "sent", 15, nil),
            ]
        let english = ["inbox": "INBOX", "todo": "Todo", "waiting": "Waiting", "archive": "Archive", "sent": "Sent", "drafts": "Drafts",
                       "newsletter": "Newsletter", "paperwork": "Paperwork", "quarantine": "Quarantine", "deleted": "Deleted", "junk": "Junk", "banned": "Banned"]
        let order = ["inbox", "todo", "waiting", "archive", "sent", "drafts", "newsletter", "paperwork", "quarantine", "deleted", "junk", "banned"]
        let roles: [[String: Any]] = order.map { role in
            let found = folders.first { $0.role == role }?.name
            return ["role": role, "path": found ?? english[role]!, "exists": found != nil]
        }
        // The mailbox of `shared.test` shares its settings already.
        let shared: Any = d == "shared.test"
            ? ["authors": ["alice", "bob"], "entries": 42, "newer_format": false] as [String: Any]
            : NSNull()
        let quota: Any = d == "hosted.test"
            ? ["used_bytes": 120_000_000, "limit_bytes": 5_000_000_000] as [String: Any]
            : NSNull()
        return [
            "shared": shared,
            "probe": ["server": "x", "security": "tls", "capabilities_before_login": [String](), "capabilities": [String](), "enabled": [String](),
                      "namespace": NSNull(), "quota": quota, "connect_ms": 1, "login_ms": 1, "list_ms": 1,
                      "folders": folders.map { f in
                          var row: [String: Any] = [
                              "name": f.name, "delimiter": "/", "attributes": [String](), "selectable": true,
                              "proposed_role": f.role ?? NSNull(), "role_from": f.role == nil ? NSNull() : "name" as Any,
                              "messages": f.messages, "unseen": f.name == "INBOX" ? (big ? 3_921 : 2) : 0,
                          ]
                          if let sz = f.sizeBytes { row["size_bytes"] = sz }
                          return row
                      }],
            "roles": roles,
            "inbox_messages": big ? 18052 : 40, "inbox_unseen": big ? 3921 : 2, "inbox_uidnext": 20000,
            "correspondents": big ? 284 : 3, "offer_archive": big,
            "read_before": "2026-11-17", "unread_before": "2026-10-18",
            "archive_read": big ? 14_100 : 0, "archive_unread": big ? 3_860 : 0,
        ]
    }

    private static func testSMTP(_ p: [String: Any]) -> [String: Any] {
        let candidates = p["candidates"] as? [[String: Any]] ?? []
        let smtpPassword = p["smtp_password"] as? String
        var attempts: [[String: Any]] = []
        var chosen: Any = NSNull()
        var refused: Any = NSNull()
        for c in candidates {
            let host = (c["server"] as? [String: Any])?["host"] as? String ?? ""
            let (outcome, detail): (String, Any)
            switch host {
            case "smtp.known.test":
                (outcome, detail) = smtpPassword == "smtp-pw" ? ("logged_in", NSNull()) : ("auth_refused", "the server refused the login: 535 5.7.8 Application-specific password required")
            case "smtp.elsewhere.example":
                (outcome, detail) = smtpPassword == nil ? ("reachable", NSNull()) : ("logged_in", NSNull())
            case "smtp.nosmtp.test":
                (outcome, detail) = ("failed", "cannot connect to smtp.nosmtp.test:465")
            case "smtp.office365.com":
                // outlook.test: the token is enough, no password.
                (outcome, detail) = ("logged_in", NSNull())
            default:
                (outcome, detail) = host.hasSuffix(".test") || host.hasSuffix(".example") ? ("logged_in", NSNull()) : ("failed", "cannot connect to \(host)")
            }
            attempts.append(["candidate": c, "outcome": outcome, "detail": detail])
            if outcome == "logged_in" || outcome == "reachable" {
                chosen = attempts.count - 1
                break
            }
        }
        if chosen is NSNull, let i = attempts.firstIndex(where: { $0["outcome"] as? String == "auth_refused" }) { refused = i }
        return ["attempts": attempts, "chosen": chosen, "refused": refused]
    }

    fileprivate func lockedIndex(_ key: String) -> Int? {
        lock.withLock { added.firstIndex { $0["key"] as? String == key && $0["read_only"] as? Bool == true } }
    }

    fileprivate func email(at i: Int) -> String {
        lock.withLock { added[i]["email"] as? String ?? "" }
    }

    fileprivate func setReadOnly(at i: Int, _ on: Bool) {
        lock.withLock { added[i]["read_only"] = on }
    }

    private func add(_ p: [String: Any]) -> [String: Any] {
        let id: Int = lock.withLock {
            let id = 9001 + added.count
            added.append([
                "id": id, "key": p["key"] ?? "?", "kind": "imap", "email": p["email"] ?? NSNull(),
                "display_name": p["display_name"] ?? NSNull(), "enabled": true, "error": NSNull(), "position": 1000 + id,
                "read_only": p["read_only"] as? Bool ?? false,
                "auth": p["oauth"] != nil ? "oauth2" : "password",
                "in_config": true,
                "correspondents_accepted": p["correspondents"] as? Bool ?? true,
                // A mailbox that shares its settings already shares them
                // whatever was asked, as the core does.
                "config_sync": p["config_sync"] as? Bool ?? false || Self.domain(p) == "shared.test",
                "config_sync_author": p["config_sync_author"] ?? NSNull(),
            ])
            if Self.domain(p) == "shared.test" { syncAuthors[id] = [("alice", false), ("bob", false)] }
            return id
        }
        return ["account_id": id, "created": [String](), "roles": [String: String](), "correspondents": 3,
                "archive_queued": p["archive_read_before"] != nil || p["archive_unread_before"] != nil]
    }
}

extension UIScriptSetupCore {
    /// The synchronization status of an account added here (`sync_status`):
    /// realistic connection state and server-folder mapping, with `passes`
    /// incremented on each call so Refresh is observable in UI scenarios.
    fileprivate func syncStatus(at i: Int) -> [String: Any] {
        lock.withLock {
            let a = added[i]
            let id = a["id"] as? Int ?? 9001
            let key = a["key"] as? String ?? ""
            let readOnly = a["read_only"] as? Bool ?? false
            let passes = (syncPasses[id] ?? 0) + 1
            syncPasses[id] = passes
            let now = Int(Date().timeIntervalSince1970)
            let folders: [[String: Any]] = [
                ["folder_id": id * 100 + 1, "path": "INBOX", "role": "inbox", "messages": 42, "bodies_missing": 0, "disk_bytes": 18_400_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 2, "path": "Todo", "role": "todo", "messages": 5, "bodies_missing": 0, "disk_bytes": 1_200_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 3, "path": "Waiting", "role": "waiting", "messages": 3, "bodies_missing": 0, "disk_bytes": 650_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 4, "path": "Archives", "role": "archive", "messages": 1240, "bodies_missing": 2, "disk_bytes": 412_000_000, "last_sync": now - 120, "missing_on_server": false],
                ["folder_id": id * 100 + 5, "path": "Sent Items", "role": "sent", "messages": 310, "bodies_missing": 0, "disk_bytes": 96_500_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 6, "path": "Drafts", "role": "drafts", "messages": 1, "bodies_missing": 0, "disk_bytes": 140_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 7, "path": "Quarantine", "role": "quarantine", "messages": 8, "bodies_missing": 0, "disk_bytes": 2_100_000, "last_sync": now - 15, "missing_on_server": false],
                ["folder_id": id * 100 + 8, "path": "Old Junk", "role": "junk", "messages": 14, "bodies_missing": 0, "disk_bytes": 4_300_000, "last_sync": NSNull(), "missing_on_server": true],
            ]
            return [
                "account_id": id,
                "key": key,
                "read_only": readOnly,
                "state": "idle",
                "error": NSNull(),
                "mode": "qresync",
                "hold": NSNull(),
                "login_limit": NSNull(),
                "last_pass": now - 15,
                "passes": passes,
                "next_retry": NSNull(),
                "bodies_missing": 2,
                "actions_pending": 0,
                "initial_archive": NSNull(),
                "initial_archive_error": NSNull(),
                "authserv_id": "mx.look.test",
                "bodies_size_differs": 0,
                "disk_bytes": 535_290_000,
                "folders": folders,
            ]
        }
    }

    /// The state of an account added here, while it shares its settings.
    fileprivate func sharingStatus(at i: Int) -> [String: Any]? {
        lock.withLock {
            let a = added[i]
            guard a["config_sync"] as? Bool == true, let id = a["id"] as? Int else { return nil }
            let authors = (syncAuthors[id] ?? []).map { ["name": $0.name, "first_seen": 1_765_000_000, "refused": $0.refused ? 1_765_000_100 : NSNull()] as [String: Any] }
            return ["account_id": id, "key": a["key"] ?? "", "author": a["config_sync_author"] ?? "", "folder": "nicemailer-sync",
                    "read": true, "problem": NSNull(), "outbox": 0, "outbox_since": NSNull(), "pending": 0, "authors": authors]
        }
    }

    /// The other Macs of an added account, or the core's refusal.
    fileprivate func sharingAuthor(_ p: [String: Any]) throws -> (id: Int, name: String) {
        let key = p["account"] as? String ?? "", name = p["author"] as? String ?? ""
        let id: Int? = lock.withLock { added.first { $0["key"] as? String == key }?["id"] as? Int }
        guard let id, lock.withLock({ syncAuthors[id]?.contains { $0.name == name } == true }) else {
            throw CoreClient.RPCError(code: 1001, message: "no author \(name) in the shared settings of this account",
                                      data: ["reason": "sync_author_unknown", "author": name])
        }
        return (id, name)
    }

    fileprivate func setAuthorRefused(_ p: [String: Any]) throws -> [String: Any] {
        let (id, name) = try sharingAuthor(p)
        let refused = p["refused"] as? Bool ?? true
        let changed: Bool = lock.withLock {
            guard let i = syncAuthors[id]?.firstIndex(where: { $0.name == name }), syncAuthors[id]![i].refused != refused else { return false }
            syncAuthors[id]![i].refused = refused
            return true
        }
        return ["changed": changed]
    }

    fileprivate func revertAuthor(_ p: [String: Any]) throws -> [String: Any] {
        _ = try sharingAuthor(p)
        return ["reverted": 3]
    }

    /// The account added here under a key, read-only, or an error as the
    /// core's.
    fileprivate func lookedAt(_ p: [String: Any]) throws -> Int {
        let key = p["account"] as? String ?? ""
        let i: Int? = lockedIndex(key)
        guard let i else {
            throw CoreClient.RPCError(code: -32602, message: "the account \(key) is not read-only: it is set up already",
                                      data: ["reason": "account_set_up", "account": key])
        }
        return i
    }

    fileprivate func prepare(_ p: [String: Any]) throws -> [String: Any] {
        let i = try lookedAt(p)
        return try Self.testAccount(["email": email(at: i), "password": "secret"])
    }

    fileprivate func activate(_ p: [String: Any]) throws -> [String: Any] {
        let i = try lookedAt(p)
        let report = try Self.testAccount(["email": email(at: i), "password": "secret"])
        let created = (report["roles"] as? [[String: Any]] ?? []).compactMap { r -> String? in
            let path = (p["roles"] as? [String: String])?[r["role"] as? String ?? ""] ?? r["path"] as? String
            let existing = ((report["probe"] as? [String: Any])?["folders"] as? [[String: Any]] ?? []).compactMap { $0["name"] as? String }
            return path.flatMap { existing.contains($0) ? nil : $0 }
        }
        setReadOnly(at: i, false)
        if p["correspondents"] as? Bool ?? true {
            lock.withLock { added[i]["correspondents_accepted"] = true }
        }
        return ["created": created, "roles": p["roles"] ?? [String: String](), "correspondents": 0,
                "archive_queued": p["archive_read_before"] != nil || p["archive_unread_before"] != nil]
    }
}

/// The errors the scenario's events gave the accounts, kept as the real
/// core keeps those of its workers for `list_accounts`
/// (`docs/sync.md`, "Failures"). The core of a scenario has no mail
/// server, so its workers never fail: `event AccountError {…}` plays the
/// failure, and without this the Preferences would list the account as
/// connected while the window's bar says it cannot connect, the very bug
/// the real core had. `AccountChanged` stands for the account connecting
/// again. Shared by every opening of the Preferences: the event may come
/// while they are closed. Laid on any row, even inactive: the accounts of
/// a scenario are not in its `accounts.toml` (no worker may try a real
/// server), so its `perso` plays an active account here, as it does for
/// the window's bar. The real core gives no error to an inactive account
/// (`crates/nm-engine/tests/engine.rs`).
final class UIScriptAccountErrors: @unchecked Sendable {
    static let shared = UIScriptAccountErrors()
    private let lock = NSLock()
    /// `error` and `why` of each account in error, by account id.
    private var byId: [Int: [String: Any]] = [:]

    /// An event the script sends (`event …`), before the app handles it.
    func event(_ method: String, _ params: [String: Any]) {
        guard let id = params["account_id"] as? Int else { return }
        lock.withLock {
            switch method {
            case "AccountError": byId[id] = ["error": params["error"] ?? NSNull(), "why": params["why"] ?? NSNull()]
            case "AccountChanged": byId[id] = nil
            default: break
            }
        }
    }

    /// The rows of `list_accounts` with the errors of the events laid over.
    func apply(to items: [Any]) -> [Any] {
        let errors = lock.withLock { byId }
        return items.map { item in
            guard var row = item as? [String: Any], let id = row["id"] as? Int, let e = errors[id] else { return item }
            row.merge(e) { _, new in new }
            return row
        }
    }
}

/// `list_accounts` as plain JSON, to append the accounts added here.
private struct AccountInfoListJSON: Decodable {
    let items: [Any]

    init(from decoder: Decoder) throws {
        // Swift note: the rows are kept as JSON objects, not decoded into
        // `AccountInfo`, so that they go back to the caller unchanged.
        let c = try decoder.container(keyedBy: Key.self)
        let rows = try c.decode([Row].self, forKey: .items)
        items = rows.map(\.json)
    }

    private enum Key: String, CodingKey { case items }

    private struct Row: Decodable {
        let json: [String: Any]
        init(from decoder: Decoder) throws {
            let a = try AccountInfo(from: decoder)
            json = ["id": a.id, "key": a.key, "kind": a.kind, "email": a.email ?? NSNull(), "display_name": a.displayName ?? NSNull(),
                    "enabled": a.enabled, "error": a.error ?? NSNull(), "why": a.why?.values ?? NSNull(),
                    "position": a.position, "read_only": a.isReadOnly,
                    "auth": a.auth ?? NSNull(), "in_config": a.isInConfig,
                    "correspondents_accepted": a.isCorrespondentsAccepted,
                    "config_sync": a.isConfigSync, "config_sync_author": a.configSyncAuthor ?? NSNull(),
                    "signature": a.signature ?? NSNull(),
                    "color": a.color ?? NSNull(),
                    "identities": (a.identities ?? []).map { i in
                        ["email": i.email, "name": i.name ?? NSNull(), "signature": i.signature ?? NSNull()] as [String: Any]
                    }]
        }
    }
}

/// Any JSON, read as Foundation values (`[String: Any]`, `[Any]`, strings,
/// numbers, booleans, `NSNull`), to pass an answer on with a change.
private struct AnyJSON: Decodable {
    let value: Any

    init(from decoder: Decoder) throws {
        struct Key: CodingKey {
            var stringValue: String
            var intValue: Int? { nil }
            init(stringValue: String) { self.stringValue = stringValue }
            init?(intValue: Int) { nil }
        }
        if let c = try? decoder.container(keyedBy: Key.self) {
            var out: [String: Any] = [:]
            for k in c.allKeys { out[k.stringValue] = try c.decode(AnyJSON.self, forKey: k).value }
            value = out
        } else if var c = try? decoder.unkeyedContainer() {
            var out: [Any] = []
            while !c.isAtEnd { out.append(try c.decode(AnyJSON.self).value) }
            value = out
        } else {
            let c = try decoder.singleValueContainer()
            if c.decodeNil() { value = NSNull() }
            else if let b = try? c.decode(Bool.self) { value = b }
            else if let i = try? c.decode(Int.self) { value = i }
            else if let d = try? c.decode(Double.self) { value = d }
            else { value = try c.decode(String.self) }
        }
    }
}
