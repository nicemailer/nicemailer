import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The settings shared between Macs in the app (`ConfigSync.swift`,
/// `docs/config-sync.md`): the words, the block of an account's page, the
/// choice when adding an account, the alert for a Mac never seen before and
/// the History filtered on one Mac, against a core played by the test.
/// `config-sync.uiscript` plays them with real clicks.
@MainActor
struct ConfigSyncTests {
    /// The state of an account as `config_sync_status` gives it.
    nonisolated static func status(accountId: Int = 1, key: String = "perso", author: String = "me", read: Bool = true,
                                   problem: String? = nil, outbox: Int = 0,
                                   authors: [(String, Bool)] = [("alice", false)]) -> AccountConfigSync {
        AccountConfigSync(accountId: accountId, key: key, author: author, folder: "nicemailer-sync", read: read, problem: problem,
                          outbox: outbox, outboxSince: nil, pending: 0,
                          authors: authors.map { SyncAuthorView(name: $0.0, firstSeen: 1_765_000_000, refused: $0.1 ? 1_765_000_100 : nil) })
    }

    /// The same, as JSON.
    nonisolated static func statusJSON(accountId: Int = 1, key: String = "perso", authors: [(String, Bool)] = [("alice", false)]) -> [String: Any] {
        ["account_id": accountId, "key": key, "author": "me", "folder": "nicemailer-sync", "read": true, "problem": NSNull(),
         "outbox": 0, "outbox_since": NSNull(), "pending": 0,
         "authors": authors.map { ["name": $0.0, "first_seen": 1_765_000_000, "refused": $0.1 ? 1_765_000_100 : NSNull()] as [String: Any] }]
    }

    // MARK: Words

    @Test func anAuthorNameIsOneLineOf64CharactersAtMost() {
        #expect(ConfigSyncDisplay.authorProblem("alice") == nil)
        #expect(ConfigSyncDisplay.authorProblem("  jean_martin ") == nil, "spaces at the ends are trimmed, underscores allowed")
        #expect(ConfigSyncDisplay.authorProblem("Élise à Lyon") == nil)
        #expect(ConfigSyncDisplay.authorProblem("   ") == L("Enter the name the other Macs will see."))
        #expect(ConfigSyncDisplay.authorProblem("a\nb") != nil)
        #expect(ConfigSyncDisplay.authorProblem(String(repeating: "a", count: 64)) == nil)
        #expect(ConfigSyncDisplay.authorProblem(String(repeating: "a", count: 65)) == L("The name %@ must be on one line, 64 characters at most", String(repeating: "a", count: 65)))
        // Counted as the core counts: "é" in two parts is two.
        #expect(ConfigSyncDisplay.authorProblem(String(repeating: "e\u{301}", count: 33)) != nil)
    }

    @Test func theStateSaysAProblemFirstThenWhatWaits() {
        #expect(ConfigSyncDisplay.state(Self.status()) == L("Up to date."))
        #expect(ConfigSyncDisplay.state(Self.status(read: false)) == L("The folder nicemailer-sync has not been read yet."))
        #expect(ConfigSyncDisplay.state(Self.status(outbox: 4)) == L("Changes of this Mac waiting to leave: %lld.", 4))
        #expect(ConfigSyncDisplay.state(Self.status(problem: "clock_ahead", outbox: 4)) == ConfigSyncDisplay.problem("clock_ahead"))
        for code in ["folder_gone", "clock_ahead", "format_newer", "stock_too_big"] {
            #expect(ConfigSyncDisplay.problem(code) != code, "\(code) has words")
        }
        // A problem of a newer core is shown rather than hidden.
        #expect(ConfigSyncDisplay.problem("brand_new") == "brand_new")
    }

    @Test func theAuthorsOfEveryAccountComeOnceInOrder() {
        let a = Self.status(accountId: 1, authors: [("bob", false), ("Alice", true)])
        let b = Self.status(accountId: 2, key: "work", authors: [("bob", false), ("carla", false)])
        #expect(ConfigSyncDisplay.authors([a, b]) == ["Alice", "bob", "carla"])
        #expect(ConfigSyncDisplay.authors([]).isEmpty)
    }

    @Test func anAccountIsSharedWithOthersWhenAnotherMacWritesThere() {
        let alone = Self.status(accountId: 1, authors: [])
        let refused = Self.status(accountId: 2, authors: [("bob", true)])
        let gone = Self.status(accountId: 3, problem: "folder_gone", authors: [("bob", false)])
        // A refused Mac still reads the mailbox; a folder deleted shares
        // nothing any more.
        #expect(ConfigSyncDisplay.sharedWithOthers([alone, refused, gone]) == [2])
    }

    @Test func theStateOfAnAccountDecodes() throws {
        let data = try JSONSerialization.data(withJSONObject: ["accounts": [Self.statusJSON(authors: [("alice", false), ("bob", true)])]])
        let s = try CoreClient.decoder.decode(ConfigSyncStatus.self, from: data)
        #expect(s.accounts.first?.authors.map(\.isRefused) == [false, true])
        #expect(s.accounts.first?.folder == "nicemailer-sync")
    }

    // MARK: The page of an account

    func account(configSync: Bool, author: String? = nil) throws -> AccountInfo {
        var row = AccountAlertTests.row(1, "perso")
        row["in_config"] = true
        row["config_sync"] = configSync
        row["config_sync_author"] = author ?? NSNull()
        return try AccountAlertTests.accounts([row])[0]
    }

    func sharingCore(authors: [(String, Bool)] = [("alice", false), ("bob", false)]) -> FakeCore {
        FakeCore { method, params in
            switch method {
            case "update_account": return ["key": "perso", "active": true, "config_sync": params["config_sync"] as? Bool ?? false]
            case "config_sync_status": return ["accounts": [Self.statusJSON(authors: authors)]]
            case "set_sync_author_refused": return ["changed": true]
            case "revert_sync_author": return ["reverted": 3]
            default: return Fixture.answer(method, params)
            }
        }
    }

    @Test func turningTheSharingOnSendsTheNameAndReadsTheState() async throws {
        let core = sharingCore()
        let edit = AccountSharing(client: core, account: try account(configSync: false))
        // Off: nothing read, the name proposed is the macOS user's.
        await edit.load()
        #expect(core.calls("config_sync_status").isEmpty)
        #expect(edit.author == NSUserName())
        #expect(!edit.hasChanges)
        edit.isOn = true
        edit.author = " Alice du bureau "
        #expect(edit.hasChanges)
        await edit.save()
        let call = core.calls("update_account").last
        #expect(call?["account"] as? String == "perso")
        #expect(call?["config_sync"] as? Bool == true)
        #expect(call?["config_sync_author"] as? String == "Alice du bureau")
        #expect(edit.saved == L("The settings of this account are shared with other Macs."))
        #expect(!edit.hasChanges)
        #expect(edit.status?.authors.map(\.name) == ["alice", "bob"])
    }

    @Test func aWrongNameIsSaidWithoutAskingTheCore() async throws {
        let core = sharingCore()
        let edit = AccountSharing(client: core, account: try account(configSync: false))
        edit.isOn = true
        edit.author = "  "
        await edit.save()
        #expect(core.calls("update_account").isEmpty)
        #expect(edit.error == L("Enter the name the other Macs will see."))
        // Typing again clears the error.
        edit.author = "alice"
        #expect(edit.error == nil)
    }

    @Test func turningItOffSendsNoName() async throws {
        let core = sharingCore()
        let edit = AccountSharing(client: core, account: try account(configSync: true, author: "me"))
        await edit.load()
        #expect(edit.status != nil)
        // The name alone changed while off is not a change: it is kept.
        edit.isOn = false
        edit.author = "other"
        await edit.save()
        let call = core.calls("update_account").last
        #expect(call?["config_sync"] as? Bool == false)
        #expect(call?["config_sync_author"] == nil)
        #expect(edit.status == nil)
        #expect(edit.saved == L("This Mac no longer shares the settings of this account."))
    }

    @Test func anotherMacIsRefusedAcceptedAndItsChangesUndoneAfterAConfirmation() async throws {
        let core = sharingCore()
        let edit = AccountSharing(client: core, account: try account(configSync: true, author: "me"))
        await edit.load()
        await edit.setRefused("bob", true)
        var call = core.calls("set_sync_author_refused").last
        #expect(call?["author"] as? String == "bob" && call?["refused"] as? Bool == true && call?["account"] as? String == "perso")
        #expect(edit.saved == L("The changes of %@ are refused from now on. What it changed stays.", "bob"))
        await edit.setRefused("bob", false)
        call = core.calls("set_sync_author_refused").last
        #expect(call?["refused"] as? Bool == false)
        #expect(edit.saved == L("The changes of %@ apply again.", "bob"))
        // Undoing asks first: nothing is sent until confirmed.
        edit.askRevert("alice")
        #expect(edit.confirmingRevert == "alice")
        #expect(core.calls("revert_sync_author").isEmpty)
        edit.confirmingRevert = nil
        edit.askRevert("alice")
        await edit.confirmRevert()
        #expect(core.calls("revert_sync_author").last?["author"] as? String == "alice")
        #expect(edit.confirmingRevert == nil)
        #expect(edit.saved == L("Changes of %@ undone: %lld. Mails already filed stay where they are.", "alice", 3))
    }

    @Test func aRefusalOfTheCoreIsSaidInTheUsersWords() async throws {
        let core = FakeCore { method, params in
            if method == "set_sync_author_refused" {
                return CoreClient.RPCError(code: 1001, message: "no author", data: ["reason": "sync_author_unknown", "author": "zoe"])
            }
            return Fixture.answer(method, params)
        }
        let edit = AccountSharing(client: core, account: try account(configSync: true, author: "me"))
        await edit.setRefused("zoe", true)
        #expect(edit.error == L("No author %@ in the shared settings of this account", "zoe"))
    }

    @Test func theAccountReadAgainIsFollowedUnlessTheUserIsChangingIt() throws {
        let edit = AccountSharing(client: sharingCore(), account: try account(configSync: false))
        edit.sync(from: try account(configSync: true, author: "bureau"))
        #expect(edit.isOn && edit.author == "bureau")
        edit.isOn = false
        edit.sync(from: try account(configSync: true, author: "autre"))
        #expect(!edit.isOn, "a change in progress is kept")
    }

    // MARK: Adding an account

    func setupCore(shared: Any) -> (FakeCore, AccountSetup) {
        let core = FakeCore { method, params in
            switch method {
            case "discover_account": return AccountSetupTests.discovery()
            case "test_account":
                var r = AccountSetupTests.testReport()
                r["shared"] = shared
                return r
            case "test_smtp": return AccountSetupTests.smtpReport(params, outcomes: ["logged_in"])
            case "add_account": return ["account_id": 7, "created": [String](), "roles": [String: String](), "correspondents": 3, "archive_queued": false]
            default: return Fixture.answer(method, params)
            }
        }
        let setup = AccountSetup(client: core)
        setup.email = "pierre@toto.fr"
        setup.password = "secret"
        return (core, setup)
    }

    @Test func aMailboxNoMacSharesAddsTheAccountWithoutSharingByDefault() async {
        let (core, setup) = setupCore(shared: NSNull())
        await setup.submit()
        #expect(setup.plan != nil)
        #expect(!setup.shareSettings && !setup.sharingLocked && !setup.sharing)
        await setup.submit()
        let call = core.calls("add_account").last
        #expect(call?["config_sync"] == nil && call?["config_sync_author"] == nil)
    }

    @Test func sharingAskedSendsTheNameGiven() async {
        let (core, setup) = setupCore(shared: NSNull())
        await setup.submit()
        setup.shareSettings = true
        setup.syncAuthor = "  Pierre au bureau "
        await setup.submit()
        let call = core.calls("add_account").last
        #expect(call?["config_sync"] as? Bool == true)
        #expect(call?["config_sync_author"] as? String == "Pierre au bureau")
    }

    @Test func aSharedMailboxSharesWhateverTheSwitchSays() async {
        let (core, setup) = setupCore(shared: ["authors": ["alice", "bob"], "entries": 42, "newer_format": false])
        await setup.submit()
        #expect(setup.test?.shared?.authors == ["alice", "bob"])
        #expect(setup.shareSettings && setup.sharingLocked && setup.sharing)
        // A name is needed: said at its field, nothing added.
        setup.syncAuthor = ""
        await setup.submit()
        #expect(core.calls("add_account").isEmpty)
        #expect(setup.errorField == .syncAuthor)
        #expect(setup.error == L("Enter the name the other Macs will see."))
        setup.syncAuthor = "pierre"
        await setup.submit()
        let call = core.calls("add_account").last
        #expect(call?["config_sync"] as? Bool == true && call?["config_sync_author"] as? String == "pierre")
        #expect(setup.added == L("%@ added, with the settings other Macs share: its mail is being downloaded.", "pierre@toto.fr"))
    }

    @Test func onlyLookingNeverShares() async {
        let (core, setup) = setupCore(shared: ["authors": ["alice"], "entries": 1, "newer_format": false])
        await setup.submit()
        setup.plan?.lookOnly = true
        #expect(!setup.sharing)
        await setup.submit()
        let call = core.calls("add_account").last
        #expect(call?["read_only"] as? Bool == true)
        #expect(call?["config_sync"] == nil)
    }

    // MARK: A Mac never seen before

    func model(accounts: [[String: Any]] = [AccountAlertTests.row(1, "perso"), AccountAlertTests.row(2, "work")],
               status: [[String: Any]] = []) async -> (AppModel, FakeCore) {
        let core = FakeCore { method, params in
            switch method {
            case "list_accounts": return ["items": accounts]
            case "config_sync_status": return ["accounts": status]
            default: return Fixture.answer(method, params)
            }
        }
        let model = AppModel()
        model.addressBook = FixtureAddressBook(cards: [:])
        await model.attach(core)
        return (model, core)
    }

    @Test func theStateIsReadAtTheConnection() async {
        let (model, _) = await model(status: [Self.statusJSON(accountId: 2, key: "work")])
        #expect(await eventually { model.configSyncAccounts.map(\.accountId) == [2] })
        #expect(model.sharedWithOthers(accountId: 2))
        #expect(!model.sharedWithOthers(accountId: 1))
    }

    @Test func aMacNeverSeenBeforeIsSaidUntilItsAccountIsLookedAt() async {
        let (model, core) = await model()
        _ = await eventually { !model.alertAccounts.isEmpty }
        model.syncAuthorEvent(["account_id": .int(2), "author": .string("alice")])
        #expect(model.syncAuthorAlerts == [SyncAuthorAlert(accountId: 2, key: "work", author: "alice")])
        #expect(model.syncAuthorAlertLine == L("%1$@ now shares the settings of %2$@: click to review", "alice", "work@x.fr"))
        // Said once, however often announced; a second Mac is counted.
        model.syncAuthorEvent(["account_id": .int(2), "author": .string("alice")])
        model.syncAuthorEvent(["account_id": .int(1), "author": .string("bob")])
        #expect(model.syncAuthorAlerts.count == 2)
        #expect(model.syncAuthorAlertLine?.hasSuffix(" (+1)") == true)
        // The status bar opens the account; its page clears its alerts.
        model.syncAuthorsSeen(accountId: 2)
        #expect(model.syncAuthorAlerts.map(\.author) == ["bob"])
        _ = core
    }

    @Test func aMacOfAnAccountNotListedYetWaitsForTheAccounts() async {
        let (model, core) = await model()
        _ = await eventually { !model.alertAccounts.isEmpty }
        let before = core.calls("list_accounts").count
        model.syncAuthorEvent(["account_id": .int(9), "author": .string("carla")])
        #expect(await eventually { core.calls("list_accounts").count == before + 1 })
        // Still not listed: nothing to name, nothing said.
        #expect(model.syncAuthorAlerts.isEmpty)
    }

    // MARK: History

    func history(status: [[String: Any]]) async -> (InterfaceController, AppModel, FakeCore) {
        let row: [String: Any] = ["first_id": 5, "last_id": 5, "count": 1, "date": 1_700_000_000, "source": "config_sync",
                                  "entity": "address", "entity_id": 3, "kind": "decision", "value": "banned",
                                  "title": "promo@shop.example", "author": "alice"]
        let core = FakeCore { method, params in
            switch method {
            case "list_history_groups":
                return ["items": [row], "next_cursor": NSNull(), "as_of": ["epoch": "e", "seq": 0]] as [String: Any]
            case "config_sync_status": return ["accounts": status]
            default: return Fixture.answer(method, params)
            }
        }
        let model = AppModel()
        model.addressBook = FixtureAddressBook(cards: [:])
        let controller = InterfaceController(model: model, defaults: TestDefaults.make(), textSize: TextSize())
        await model.attach(core)
        controller.open(.history)
        _ = await eventually { !controller.history.isEmpty }
        return (controller, model, core)
    }

    private func press(_ controller: InterfaceController, _ chars: String) {
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0,
                                     context: nil, characters: chars, charactersIgnoringModifiers: chars,
                                     isARepeat: false, keyCode: 0)!
        _ = controller.handle(event)
    }

    @Test func aChangeOfAnotherMacIsSaidByItsName() async {
        let (controller, _, _) = await history(status: [])
        #expect(controller.history.first?.author == "alice")
        #expect(HistoryDisplay.who(controller.history[0]) == "alice")
        // Without a name (an older core), the source's words.
        var g = controller.history[0]
        g.author = nil
        #expect(HistoryDisplay.who(g) == L("Another Mac"))
    }

    @Test func theHistoryShowsTheOtherMacsThenOneByName() async {
        let (controller, model, core) = await history(status: [Self.statusJSON(authors: [("bob", false), ("alice", false)])])
        _ = await eventually { !model.configSyncAccounts.isEmpty }
        press(controller, "f")
        let entries = controller.choiceEntries(.historySource)
        #expect(entries.map(\.key) == ["m", "n", "t", "a", "o", "1", "2", "-"])
        #expect(entries.map(\.label).suffix(3) == ["alice", "bob", L("everyone")])
        // Every other Mac.
        press(controller, "o")
        #expect(await eventually { core.calls("list_history_groups").last?["sources"] as? [String] == ["config_sync"] })
        #expect(core.calls("list_history_groups").last?["authors"] == nil)
        #expect(controller.historySourceChip == L("Another Mac"))
        // One of them, by name: its digit.
        press(controller, "f")
        press(controller, "2")
        #expect(await eventually { core.calls("list_history_groups").last?["authors"] as? [String] == ["bob"] })
        #expect(core.calls("list_history_groups").last?["sources"] as? [String] == ["config_sync"])
        #expect(controller.historySourceChip == "bob")
        #expect(controller.choiceEntries(.historySource).first { $0.detail == "•" }?.label == "bob")
        // Another filter forgets the name.
        controller.filterHistory(.me)
        #expect(controller.historyAuthor == nil)
        #expect(await eventually { core.calls("list_history_groups").last?["authors"] == nil })
    }

    @Test func aStaleLoadDoesNotRepopulateStatusAfterTurningOff() async throws {
        // Suspend the first `config_sync_status` call, turn sharing off via
        // `sync(from:)`, then resume the stale response: `status` must stay `nil`.
        final class GatedCore: CoreCalling {
            var continuation: CheckedContinuation<[String: Any], Never>?
            func call<R: Decodable>(_ method: String, _ params: [String: Any]) async throws -> R {
                let obj: [String: Any] = await withCheckedContinuation { c in
                    self.continuation = c
                }
                let data = try JSONSerialization.data(withJSONObject: obj)
                return try JSONDecoder().decode(R.self, from: data)
            }
            func waitEvent(_ method: String) async -> CoreEvent? { nil }
            @MainActor func openExternally(_ url: URL) {}
        }
        let core = GatedCore()
        let on = try account(configSync: true, author: "alice")
        let off = try account(configSync: false, author: "alice")
        let sharing = AccountSharing(client: core, account: on)
        let loadTask = Task { await sharing.load() }
        _ = await eventually { core.continuation != nil }
        sharing.sync(from: off)
        #expect(!sharing.originalOn)
        #expect(sharing.status == nil)
        core.continuation?.resume(returning: ["accounts": [Self.statusJSON(authors: [("bob", false)])]])
        await loadTask.value
        #expect(sharing.status == nil)
    }

    @Test func authorValidationMatchesRustControlRules() {
        #expect(ConfigSyncDisplay.authorProblem("alice\tbob") != nil)
        #expect(ConfigSyncDisplay.authorProblem("alice\u{0000}bob") != nil)
        #expect(ConfigSyncDisplay.authorProblem("alice\u{2028}bob") != nil)
        // Compound emoji with ZWJ (Unicode category Cf, not Cc) is allowed.
        #expect(ConfigSyncDisplay.authorProblem("Mac \u{1F469}\u{200D}\u{1F4BB}") == nil)
    }
}
