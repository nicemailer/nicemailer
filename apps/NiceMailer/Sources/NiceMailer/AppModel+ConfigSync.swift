import Foundation

/// The settings shared between Macs, as the window uses them
/// (`docs/config-sync.md`, "State"): which accounts other Macs share (the
/// panel of `ctrl-r` says their titles are seen there, the History offers
/// their names), and the Macs never seen before, said in the status bar.
extension AppModel {
    /// Reads the state of the accounts that share their settings
    /// (`config_sync_status`): at the connection, and when the core
    /// announces a change of an account or of its shared settings.
    func loadConfigSync() async {
        guard let core else { return }
        configSyncGeneration += 1
        let generation = configSyncGeneration
        // Swift note: `try?` turns a thrown error into `nil`: an older core,
        // or a fake one in the unit tests, leaves the state as it was.
        guard let r: ConfigSyncStatus = try? await core.call("config_sync_status") else { return }
        guard generation == configSyncGeneration else { return }
        configSyncAccounts = r.accounts
    }

    /// `ConfigSyncNewAuthor {account_id, author}`: the alert, at once. The
    /// key of the account comes from the accounts read for the alerts of
    /// the top bar; one not listed yet is read with them first.
    func syncAuthorEvent(_ params: [String: JSONValue]) {
        guard let id = params["account_id"]?.int, let author = params["author"]?.string else { return }
        let add = { [weak self] in
            guard let self, let a = self.alertAccounts.first(where: { $0.id == id }) else { return }
            self.syncAuthorAlerts = Self.syncAuthorAlerts(self.syncAuthorAlerts,
                                                          adding: SyncAuthorAlert(accountId: id, key: a.key, author: author))
        }
        if alertAccounts.contains(where: { $0.id == id }) {
            add()
        } else {
            Task {
                await loadAccountAlerts()
                add()
            }
        }
    }

    /// The alerts with `alert` added, once: a Mac announced twice (a read
    /// again after a gap) is said once. A pure function, tested alone.
    nonisolated static func syncAuthorAlerts(_ alerts: [SyncAuthorAlert], adding alert: SyncAuthorAlert) -> [SyncAuthorAlert] {
        alerts.contains(alert) ? alerts : alerts + [alert]
    }

    /// The page of an account was looked at: its other Macs are there, the
    /// alerts about them go (`docs/config-sync.md`, "State").
    func syncAuthorsSeen(accountId: Int) {
        syncAuthorAlerts.removeAll { $0.accountId == accountId }
    }

    /// The line of the status bar for the first Mac never seen before, and
    /// how many others; `nil` when there is none.
    var syncAuthorAlertLine: String? {
        guard let first = syncAuthorAlerts.first else { return nil }
        let name = alertAccounts.first { $0.id == first.accountId }.flatMap { $0.email } ?? first.key
        let line = ConfigSyncDisplay.alertLine(first, accountName: name)
        return syncAuthorAlerts.count == 1 ? line : line + " (+\(syncAuthorAlerts.count - 1))"
    }

    /// Whether other Macs share the settings of the account: what they see
    /// of it includes the private titles of its conversations.
    func sharedWithOthers(accountId: Int) -> Bool {
        ConfigSyncDisplay.sharedWithOthers(configSyncAccounts).contains(accountId)
    }

    /// The account of a folder, for the panel of `ctrl-r`.
    func accountId(ofFolder id: Int) -> Int? {
        folders.first { $0.id == id }?.accountId
    }
}
