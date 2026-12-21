import Foundation
import Testing
@testable import NiceMailer

/// Synchronization status sheet of Settings > Accounts (`AccountSyncStatus.swift`,
/// `docs/accounts.md`): decoding `sync_status`, pure formatting helpers mirroring
/// `nicemailer sync status`, and controller behavior against `FakeCore`.
/// `sync-status.uiscript` exercises the button, sheet, refresh and close with
/// real clicks.
@MainActor
struct AccountSyncStatusTests {
    /// Builds a JSON payload matching `nm_api::AccountSync`.
    nonisolated static func accountSyncJSON(
        accountId: Int = 1,
        key: String = "perso",
        readOnly: Bool = false,
        state: String = "idle",
        error: String? = nil,
        mode: String? = "qresync",
        hold: String? = nil,
        loginLimit: Int? = nil,
        lastPass: Int? = 1_765_000_000,
        passes: Int = 3,
        nextRetry: Int? = nil,
        bodiesMissing: Int = 2,
        actionsPending: Int = 1,
        initialArchive: String? = nil,
        initialArchiveError: String? = nil,
        authservId: String? = "mx.example.org",
        bodiesSizeDiffers: Int = 0,
        diskBytes: Int64? = 12_500_000,
        folders: [[String: Any]]? = nil
    ) -> [String: Any] {
        let defaultFolders: [[String: Any]] = [
            ["folder_id": 10, "path": "Sent Items", "role": "sent", "messages": 120, "bodies_missing": 0, "disk_bytes": 9_000_000, "last_sync": 1_765_000_000, "missing_on_server": false],
            ["folder_id": 11, "path": "INBOX", "role": "inbox", "messages": 42, "bodies_missing": 2, "disk_bytes": 3_400_000, "last_sync": 1_765_000_000, "missing_on_server": false],
            ["folder_id": 12, "path": "Old Junk", "role": "junk", "messages": 5, "bodies_missing": 0, "disk_bytes": 100_000, "last_sync": NSNull(), "missing_on_server": true],
        ]
        var obj: [String: Any] = [
            "account_id": accountId,
            "key": key,
            "read_only": readOnly,
            "state": state,
            "error": error ?? NSNull(),
            "mode": mode ?? NSNull(),
            "hold": hold ?? NSNull(),
            "login_limit": loginLimit ?? NSNull(),
            "last_pass": lastPass ?? NSNull(),
            "passes": passes,
            "next_retry": nextRetry ?? NSNull(),
            "bodies_missing": bodiesMissing,
            "actions_pending": actionsPending,
            "initial_archive": initialArchive ?? NSNull(),
            "initial_archive_error": initialArchiveError ?? NSNull(),
            "authserv_id": authservId ?? NSNull(),
            "bodies_size_differs": bodiesSizeDiffers,
            "folders": folders ?? defaultFolders,
        ]
        if let diskBytes { obj["disk_bytes"] = diskBytes }
        return obj
    }

    func account(key: String = "perso", email: String = "alex@example.org") throws -> AccountInfo {
        var row = AccountAlertTests.row(1, key)
        row["email"] = email
        row["in_config"] = true
        return try AccountAlertTests.accounts([row])[0]
    }

    // MARK: Decoding

    @Test func syncStatusDecodesEveryContractField() throws {
        let payload = Self.accountSyncJSON(
            readOnly: true,
            state: "waiting",
            error: "connection reset",
            mode: "condstore",
            hold: "renew 25",
            loginLimit: 12,
            nextRetry: 1_765_000_060,
            initialArchive: "reverted",
            initialArchiveError: "NO Archive",
            bodiesSizeDiffers: 4
        )
        let data = try JSONSerialization.data(withJSONObject: ["accounts": [payload]])
        let decoded = try CoreClient.decoder.decode(SyncStatusResponse.self, from: data)
        let a = try #require(decoded.accounts.first)
        #expect(a.accountId == 1)
        #expect(a.key == "perso")
        #expect(a.readOnly == true)
        #expect(a.state == "waiting")
        #expect(a.error == "connection reset")
        #expect(a.mode == "condstore")
        #expect(a.hold == "renew 25")
        #expect(a.loginLimit == 12)
        #expect(a.passes == 3)
        #expect(a.nextRetry == 1_765_000_060)
        #expect(a.bodiesMissing == 2)
        #expect(a.actionsPending == 1)
        #expect(a.initialArchive == "reverted")
        #expect(a.initialArchiveError == "NO Archive")
        #expect(a.authservId == "mx.example.org")
        #expect(a.bodiesSizeDiffers == 4)
        #expect(a.diskBytes == 12_500_000)
        #expect(a.folders.count == 3)
        #expect(a.folders[0].diskBytes == 9_000_000)
        #expect(a.folders[1].diskBytes == 3_400_000)
        #expect(a.folders[2].diskBytes == 100_000)
        #expect(a.folders[2].missingOnServer == true)
        #expect(a.folders[2].lastSync == nil)

        // Older cores that omit `disk_bytes` still decode cleanly.
        let olderPayload = Self.accountSyncJSON(
            diskBytes: nil,
            folders: [["folder_id": 1, "path": "INBOX", "role": "inbox", "messages": 1, "bodies_missing": 0, "last_sync": 100, "missing_on_server": false]]
        )
        let olderData = try JSONSerialization.data(withJSONObject: ["accounts": [olderPayload]])
        let older = try #require(try CoreClient.decoder.decode(SyncStatusResponse.self, from: olderData).accounts.first)
        #expect(older.diskBytes == nil && older.folders[0].diskBytes == nil)
    }

    // MARK: Formatting (pure functions)

    @Test func stateLabelsTranslateKnownStatesAndKeepUnknownOnes() {
        for (raw, expected) in [
            ("connecting", L("Connecting")),
            ("syncing", L("Synchronizing")),
            ("idle", L("Idle")),
            ("waiting", L("Waiting to retry")),
            ("auth_failed", L("Authentication failed")),
            ("stopped", L("Stopped")),
        ] {
            #expect(SyncStatusDisplay.stateLabel(raw) == expected)
        }
        #expect(SyncStatusDisplay.stateLabel("future_state") == "future_state")
    }

    @Test func modeSummaryMatchesCliFields() throws {
        func decode(_ obj: [String: Any]) throws -> AccountSyncStatus {
            let data = try JSONSerialization.data(withJSONObject: obj)
            return try CoreClient.decoder.decode(AccountSyncStatus.self, from: data)
        }
        let plain = try decode(Self.accountSyncJSON(mode: "qresync"))
        #expect(SyncStatusDisplay.modeSummary(plain) == "QRESYNC")

        let notConnected = try decode(Self.accountSyncJSON(readOnly: true, mode: nil))
        #expect(SyncStatusDisplay.modeSummary(notConnected) == "\(L("Not connected yet")), \(L("Read-only"))")

        let paced = try decode(Self.accountSyncJSON(mode: "none", hold: "poll 600", loginLimit: 20))
        #expect(SyncStatusDisplay.modeSummary(paced) == "\(L("Full comparison")), \(L("Polled every %lld min", 10)), \(L("At most %lld logins an hour", 20))")

        let renewed = try decode(Self.accountSyncJSON(mode: "condstore", hold: "renew 23"))
        #expect(SyncStatusDisplay.modeSummary(renewed) == "CONDSTORE, \(L("IDLE renewed every %lld s", 23))")
    }

    @Test func initialArchiveAndRelativeTimeFormatEveryRange() {
        #expect(SyncStatusDisplay.initialArchiveLabel("done", error: nil) == L("Done"))
        #expect(SyncStatusDisplay.initialArchiveLabel("reverted", error: "NO folder") == "\(L("Failed")) (NO folder)")

        let now = Date(timeIntervalSince1970: 1_765_100_000)
        #expect(SyncStatusDisplay.relativeTime(nil, now: now) == L("Never"))
        #expect(SyncStatusDisplay.relativeTime(1_765_100_030, now: now) == L("in %lld s", 30))
        #expect(SyncStatusDisplay.relativeTime(1_765_099_970, now: now) == L("%lld s ago", 30))
        #expect(SyncStatusDisplay.relativeTime(1_765_099_700, now: now) == L("%lld min ago", 5))
        #expect(SyncStatusDisplay.relativeTime(1_765_092_800, now: now) == L("%lld h ago", 2))
        #expect(SyncStatusDisplay.relativeTime(1_764_840_800, now: now) == L("%lld d ago", 3))
    }

    @Test func foldersSortByWorkflowOrderAndRespectCustomNames() {
        let folders = [
            FolderSyncStatus(folderId: 1, path: "Quarantine", role: "quarantine", messages: 2, bodiesMissing: 0, lastSync: nil, missingOnServer: false),
            FolderSyncStatus(folderId: 2, path: "Custom", role: "other", messages: 1, bodiesMissing: 0, lastSync: nil, missingOnServer: false),
            FolderSyncStatus(folderId: 3, path: "INBOX", role: "inbox", messages: 10, bodiesMissing: 0, lastSync: 100, missingOnServer: false),
            FolderSyncStatus(folderId: 4, path: "Sent Items", role: "sent", messages: 5, bodiesMissing: 0, lastSync: 100, missingOnServer: true),
        ]
        #expect(SyncStatusDisplay.sortedFolders(folders).map(\.role) == ["inbox", "sent", "quarantine", "other"])
        let names = FolderNames(byRole: ["inbox": "Boîte de réception"])
        #expect(SyncStatusDisplay.roleLabel("inbox", folderNames: names) == "Boîte de réception")
        #expect(SyncStatusDisplay.roleLabel("other", folderNames: names) == "other")
        #expect(SyncStatusDisplay.folderLastSync(folders[3]) == L("No longer on the server"))
    }

    // MARK: Controller

    @Test func refreshCallsSyncStatusAndUpdatesState() async throws {
        var callCount = 0
        let core = FakeCore { method, params in
            if method == "sync_status" {
                callCount += 1
                let key = params["account"] as? String ?? ""
                return ["accounts": [Self.accountSyncJSON(key: key, passes: callCount)]]
            }
            return Fixture.answer(method, params)
        }
        let model = AccountSyncStatusModel(client: core, account: try account())
        await model.refresh()
        #expect(model.error == nil)
        #expect(model.loading == false)
        #expect(model.status?.passes == 1)
        #expect(model.status?.folders.count == 3)
        #expect(core.calls("sync_status").count == 1)

        await model.refresh()
        #expect(model.status?.passes == 2)
        #expect(core.calls("sync_status").count == 2)
    }

    @Test func refreshReportsEmptyAnswerAndCoreErrors() async throws {
        let emptyCore = FakeCore { method, params in
            if method == "sync_status" { return ["accounts": []] }
            return Fixture.answer(method, params)
        }
        let m1 = AccountSyncStatusModel(client: emptyCore, account: try account())
        await m1.refresh()
        #expect(m1.status == nil)
        #expect(m1.error == L("No synchronization information is available for this account."))

        let failingCore = FakeCore { method, params in
            if method == "sync_status" {
                return CoreClient.RPCError(
                    code: 1001,
                    message: "account perso is not synchronized",
                    data: ["reason": "account_not_synchronized", "account": "perso"]
                )
            }
            return Fixture.answer(method, params)
        }
        let m2 = AccountSyncStatusModel(client: failingCore, account: try account())
        await m2.refresh()
        #expect(m2.status == nil)
        #expect(m2.error == L("The account %@ is not synchronized", "perso"))
    }
}
