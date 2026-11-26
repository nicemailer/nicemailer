import Foundation

/// An account that cannot connect, as the top bar of the window says it
/// (`docs/accounts.md`, "In the app"): a refused password, a password
/// missing from the Keychain, a server that does not answer.
///
/// Before, the reason was only in the Preferences and the core's log: a
/// refused password went unnoticed until the user wondered why no mail came.
struct AccountAlert: Equatable, Sendable {
    let accountId: Int
    /// The key in accounts.toml: the Preferences select the account by it.
    let key: String
    /// The address, else the key: what the user recognizes.
    let name: String
    /// Why it cannot connect, in the user's language (`CoreReason`).
    let text: String
}

extension AppModel {
    /// The accounts that cannot connect, from `list_accounts`: the archives
    /// (no server) and the accounts no longer in accounts.toml (nothing to
    /// connect to) never are. A pure function, tested alone.
    nonisolated static func accountAlerts(_ accounts: [AccountInfo]) -> [AccountAlert] {
        accounts.compactMap { a in
            guard a.kind != "archive", a.enabled, let text = a.shownError else { return nil }
            return AccountAlert(accountId: a.id, key: a.key, name: a.email ?? a.key, text: text)
        }
    }

    /// The alerts after an `AccountError` event: the account's alert added,
    /// or replaced in place (the order stays the order of the accounts).
    /// `nil` when the account is not among `accounts`, which must then be
    /// read again (an account just added).
    nonisolated static func accountAlerts(_ alerts: [AccountAlert], accounts: [AccountInfo],
                                          error accountId: Int, why: [String: String], message: String) -> [AccountAlert]? {
        guard let a = accounts.first(where: { $0.id == accountId }) else { return nil }
        let alert = AccountAlert(accountId: a.id, key: a.key, name: a.email ?? a.key,
                                 text: CoreReason.text(why: why, message: message) ?? message)
        var out = alerts
        if let i = out.firstIndex(where: { $0.accountId == accountId }) {
            out[i] = alert
        } else {
            // Placed after the alerts of the accounts listed before it.
            let order = accounts.map(\.id)
            let rank = { (id: Int) in order.firstIndex(of: id) ?? Int.max }
            let i = out.firstIndex { rank($0.accountId) > rank(accountId) } ?? out.endIndex
            out.insert(alert, at: i)
        }
        return out
    }

    /// The line of the top bar: the first account and its reason, and how
    /// many others cannot connect either. `nil` when every account
    /// connects. A pure function, tested alone.
    nonisolated static func accountAlertLine(_ alerts: [AccountAlert]) -> String? {
        guard let first = alerts.first else { return nil }
        let line = L("%1$@ cannot connect: %2$@", first.name, first.text)
        return alerts.count == 1 ? line : line + " (+\(alerts.count - 1))"
    }

    /// The line shown in the top bar, or `nil`.
    var accountAlertLine: String? { Self.accountAlertLine(accountAlerts) }

    /// Reads the accounts again (`list_accounts`) and the alerts with them:
    /// at the connection, and when the core announces that an account
    /// changed (`AccountChanged`: an error gone, an account added or
    /// disabled) or that the settings changed (`ConfigChanged`).
    ///
    /// An `AccountError` that comes while the request is under way is
    /// newer than its answer may be: the answer is then dropped and the
    /// accounts read again, so that a list read just before the error
    /// never hides it.
    func loadAccountAlerts() async {
        guard let core else { return }
        // A few tries at most: errors announced without pause must not
        // keep the app asking forever.
        for _ in 0..<3 {
            let generation = accountAlertsGeneration
            // Swift note: `try?` turns a thrown error into `nil`: a core
            // that cannot list its accounts (an older one, a fake one in the
            // unit tests) leaves the alerts as they were.
            guard let r: AccountInfoList = try? await core.call("list_accounts") else { return }
            guard generation == accountAlertsGeneration else { continue }
            alertAccounts = r.items
            accountAlerts = Self.accountAlerts(r.items)
            return
        }
    }

    /// `AccountError {account_id, error, why}`: the alert is shown at once,
    /// from the event itself, without a request to the core.
    func accountErrorEvent(_ params: [String: JSONValue]) {
        accountAlertsGeneration += 1
        guard let id = params["account_id"]?.int,
              let alerts = Self.accountAlerts(accountAlerts, accounts: alertAccounts, error: id,
                                              why: params["why"]?.object ?? [:],
                                              message: params["error"]?.string ?? "")
        else {
            // An account the app has not listed yet: read them all.
            Task { await loadAccountAlerts() }
            return
        }
        accountAlerts = alerts
    }

    /// A click on the alert: the Preferences open on the account, where its
    /// password can be given again (`AccountsPane` reads the request).
    func requestAccountSettings(_ key: String) {
        preferencesAccountRequest = key
    }
}
