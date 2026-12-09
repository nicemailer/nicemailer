import Foundation
import Testing
@testable import NiceMailer

/// The accounts that cannot connect, said in the top bar of the window
/// (`AccountAlert`, `AppModel+Accounts.swift`, `docs/accounts.md`, "In the
/// app"): read from `list_accounts`, taken at once from `AccountError`,
/// gone at `AccountChanged`.
@MainActor
struct AccountAlertTests {
    /// A row of `list_accounts`, as the core gives it.
    nonisolated static func row(_ id: Int, _ key: String, kind: String = "imap", enabled: Bool = true,
                                error: String? = nil, why: [String: String]? = nil) -> [String: Any] {
        ["id": id, "key": key, "kind": kind, "email": "\(key)@x.fr", "display_name": NSNull(), "enabled": enabled,
         "error": error ?? NSNull(), "why": why ?? NSNull(), "position": id]
    }

    static func accounts(_ rows: [[String: Any]]) throws -> [AccountInfo] {
        let data = try JSONSerialization.data(withJSONObject: ["items": rows])
        return try CoreClient.decoder.decode(AccountInfoList.self, from: data).items
    }

    static let refused: [String: String] = ["reason": "imap_auth_refused", "server_text": "AUTHENTICATIONFAILED"]

    // MARK: Pure functions

    @Test func onlyTheAccountsWithAServerAndAnErrorAreSaid() throws {
        let accounts = try Self.accounts([
            Self.row(1, "perso", error: "the server refused the login: AUTHENTICATIONFAILED", why: Self.refused),
            Self.row(2, "work"),
            // An archive has no server; an account no longer in
            // accounts.toml has nothing to connect to.
            Self.row(3, "old", kind: "archive", error: "x"),
            Self.row(4, "gone", enabled: false, error: "x"),
        ])
        let alerts = AppModel.accountAlerts(accounts)
        #expect(alerts.map(\.key) == ["perso"])
        #expect(alerts.first?.name == "perso@x.fr")
        // The reason in the user's language, the server's words cited.
        // Swift note: the tests run in the Mac's language, so the expected
        // texts go through `L` too.
        #expect(alerts.first?.text == L("The server refused the login: %@", "AUTHENTICATIONFAILED"))
    }

    /// A pause the server imposed, kept across a restart of the core
    /// without the server's words (`imap_logins_held_back`, `docs/sync.md`,
    /// "Pace of the connections"): the time of the next attempt and the
    /// limit, in the user's language.
    @Test func loginsHeldBackSayTheNextAttemptAndTheLimit() throws {
        let why = ["reason": "imap_logins_held_back", "limit": "3", "time": "11:42"]
        let accounts = try Self.accounts([
            Self.row(1, "gmail", error: "logins held back after the server refused them: at most 3 an hour, next attempt at 11:42", why: why),
        ])
        let text = try #require(AppModel.accountAlerts(accounts).first?.text)
        #expect(text == L("The server refused the last logins: next attempt at %1$@ (at most %2$@ logins an hour)", "11:42", "3"))
        #expect(text.contains("11:42") && text.contains("3"))
    }

    @Test func anAccountWithoutAddressIsNamedByItsKey() throws {
        var row = Self.row(1, "perso", error: "no password")
        row["email"] = NSNull()
        #expect(AppModel.accountAlerts(try Self.accounts([row])).first?.name == "perso")
    }

    @Test func theLineNamesTheFirstAccountAndCountsTheOthers() {
        #expect(AppModel.accountAlertLine([]) == nil)
        let a = AccountAlert(accountId: 1, key: "perso", name: "perso@x.fr", text: "The server refused the login: no")
        let b = AccountAlert(accountId: 2, key: "work", name: "work@x.fr", text: "down")
        let line = L("%1$@ cannot connect: %2$@", "perso@x.fr", a.text)
        #expect(AppModel.accountAlertLine([a]) == line)
        #expect(AppModel.accountAlertLine([a, b]) == line + " (+1)")
    }

    @Test func anErrorEventAddsItsAccountInTheOrderOfTheAccounts() throws {
        let accounts = try Self.accounts([Self.row(1, "a"), Self.row(2, "b"), Self.row(3, "c")])
        let c = AccountAlert(accountId: 3, key: "c", name: "c@x.fr", text: "down")
        let added = AppModel.accountAlerts([c], accounts: accounts, error: 1, why: Self.refused, message: "")
        #expect(added?.map(\.key) == ["a", "c"])
        #expect(added?.first?.text == L("The server refused the login: %@", "AUTHENTICATIONFAILED"))
        // A new reason for an account already said replaces it in place.
        let replaced = AppModel.accountAlerts(added ?? [], accounts: accounts, error: 3, why: [:], message: "timeout")
        #expect(replaced?.map(\.key) == ["a", "c"])
        #expect(replaced?.last?.text == "timeout")
        // An account the app has not listed: the accounts must be read again.
        #expect(AppModel.accountAlerts([], accounts: accounts, error: 9, why: [:], message: "x") == nil)
    }

    // MARK: The model

    /// The rows `list_accounts` answers, changed by the tests.
    final class Rows: @unchecked Sendable {
        var items: [[String: Any]] = []
    }

    let rows = Rows()
    let core: FakeCore
    let model = AppModel()

    init() async {
        rows.items = [Self.row(1, "perso", error: "the server refused the login: no", why: Self.refused), Self.row(2, "work")]
        let rows = rows
        core = FakeCore { method, params in
            method == "list_accounts" ? ["items": rows.items, "as_of": Fixture.position] : Fixture.answer(method, params)
        }
        await model.attach(core)
        // A first event sets the position of the events: the next ones are
        // in order, not gaps that read everything again.
        model.handle(CoreClient.Event(method: "AccountChanged", epoch: "e_test", seq: 1, params: [:]))
        _ = await eventually { core.calls("list_accounts").count >= 2 }
        await model.refreshSettled()
    }

    @Test func theErrorsKnownAtTheConnectionAreSaid() {
        #expect(model.accountAlerts.map(\.key) == ["perso"])
        #expect(model.accountAlertLine == L("%1$@ cannot connect: %2$@", "perso@x.fr", L("The server refused the login: %@", "AUTHENTICATIONFAILED")))
    }

    @Test func anErrorAnnouncedIsSaidAtOnceWithoutAskingTheCore() async {
        let before = core.calls("list_accounts").count
        model.handle(CoreClient.Event(method: "AccountError", epoch: "e_test", seq: 2, params: [
            "account_id": .int(2), "error": .string("connection refused"),
            "why": .object(["reason": "imap_failed", "server_text": "connection refused"]),
        ]))
        #expect(model.accountAlerts.map(\.key) == ["perso", "work"])
        #expect(model.accountAlertLine?.hasSuffix("(+1)") == true)
        try? await Task.sleep(for: .milliseconds(50))
        #expect(core.calls("list_accounts").count == before)
    }

    @Test func anErrorGoneLeavesTheBar() async {
        // A new password given: the core connects and says the account changed.
        rows.items = [Self.row(1, "perso"), Self.row(2, "work")]
        model.handle(CoreClient.Event(method: "AccountChanged", epoch: "e_test", seq: 2, params: ["account_id": .int(1)]))
        #expect(await eventually { model.accountAlerts.isEmpty })
        #expect(model.accountAlertLine == nil)
    }

    @Test func anErrorOfAnAccountNotListedYetReadsTheAccounts() async {
        rows.items.append(Self.row(3, "new", error: "down"))
        let before = core.calls("list_accounts").count
        model.handle(CoreClient.Event(method: "AccountError", epoch: "e_test", seq: 2, params: [
            "account_id": .int(3), "error": .string("down"),
        ]))
        #expect(await eventually { model.accountAlerts.map(\.key) == ["perso", "new"] })
        #expect(core.calls("list_accounts").count > before)
    }

    @Test func aClickOnTheAlertAsksThePreferencesForItsAccount() {
        model.requestAccountSettings("perso")
        #expect(model.preferencesAccountRequest == "perso")
    }
}
