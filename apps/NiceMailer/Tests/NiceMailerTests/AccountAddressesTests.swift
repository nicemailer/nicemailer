import Testing
@testable import NiceMailer

/// The addresses of an account and their signatures, on its page in
/// Settings (`AccountAddressesEdit`, `configuration.md`, section 6,
/// "Identités" and "Signatures").
@MainActor
struct AccountAddressesTests {
    static func info(signature: String? = nil, identities: [IdentityInfo]? = nil) -> AccountInfo {
        var a = AccountInfo(id: 1, key: "pro", kind: "imap", email: "me@acme.example",
                            displayName: "Robin", enabled: true, error: nil, position: 0, inConfig: true)
        a.signature = signature
        a.identities = identities
        return a
    }

    /// The whole list goes to the core, trimmed; a blank name or signature
    /// is left out, an empty main signature removes it.
    @Test func theParamsCarryTheWholeListTrimmed() throws {
        let rows = [IdentityRow(email: " billing@acme.example ", name: " Billing ", signature: "Billing\nAcme"),
                    IdentityRow(email: "sales@acme.example", name: "  ", signature: " \n ")]
        let p = try AccountAddressesEdit.params(key: "pro", signature: "", rows: rows).get()
        #expect(p["account"] as? String == "pro")
        #expect(p["signature"] as? String == "")
        let ids = try #require(p["identities"] as? [[String: Any]])
        #expect(ids.count == 2)
        #expect(ids[0]["email"] as? String == "billing@acme.example")
        #expect(ids[0]["name"] as? String == "Billing")
        #expect(ids[0]["signature"] as? String == "Billing\nAcme")
        #expect(ids[1]["name"] == nil && ids[1]["signature"] == nil)
        // A row without an address is not sent: said to the user instead.
        let blank = AccountAddressesEdit.params(key: "pro", signature: "", rows: [IdentityRow(email: "  ")])
        #expect(throws: AccountAddressesEdit.ParamsError.missingAddress) { try blank.get() }
    }

    @Test func addingRemovingAndSaving() async {
        let core = FakeCore { method, params in
            method == "update_account" ? ["key": "pro", "active": true] : Fixture.answer(method, params)
        }
        var reloaded = false
        let edit = AccountAddressesEdit(client: core, account: Self.info(signature: "Robin",
                                                                         identities: [IdentityInfo(email: "old@acme.example")]))
        edit.onSaved = { reloaded = true }
        #expect(!edit.hasChanges && edit.rows.map(\.email) == ["old@acme.example"] && edit.signature == "Robin")

        // An empty row added: not sent until it has an address.
        edit.add()
        #expect(edit.hasChanges && edit.rows.count == 2)
        await edit.save()
        #expect(edit.error == L("Type the address of each identity, or remove its row."))
        #expect(core.calls("update_account").isEmpty)

        edit.rows[1].email = "billing@acme.example"
        edit.rows[1].signature = "Billing"
        edit.remove(edit.rows[0].id)
        edit.signature = "Robin\nAcme"
        await edit.save()
        let call = core.calls("update_account").first
        #expect(call?["signature"] as? String == "Robin\nAcme")
        #expect((call?["identities"] as? [[String: Any]])?.map { $0["email"] as? String } == ["billing@acme.example"])
        #expect(edit.saved == L("Addresses saved.") && edit.error == nil && !edit.hasChanges && reloaded)
    }

    @Test func aRefusalOfTheCoreIsSaidInTheUsersLanguage() async {
        let core = FakeCore { method, params in
            if method == "update_account" {
                return CoreClient.RPCError(code: -32602, message: "me@acme.example is already an address of the account pro",
                                           data: ["reason": "identity_duplicate", "address": "me@acme.example", "account": "pro"])
            }
            return Fixture.answer(method, params)
        }
        let edit = AccountAddressesEdit(client: core, account: Self.info())
        edit.add()
        edit.rows[0].email = "me@acme.example"
        await edit.save()
        #expect(edit.error == L("%@ is already an address of the account %@", "me@acme.example", "pro"))
        #expect(edit.hasChanges, "kept, for the user to correct")
    }

    /// A reload while the user types never takes their text away; once
    /// saved, the core's version (cleaned) is taken.
    @Test func syncKeepsWhatIsBeingTyped() {
        let edit = AccountAddressesEdit(client: FakeCore { m, p in Fixture.answer(m, p) }, account: Self.info())
        edit.sync(from: Self.info(signature: "From the file", identities: [IdentityInfo(email: "a@acme.example", name: "A")]))
        #expect(edit.signature == "From the file" && edit.rows.map(\.email) == ["a@acme.example"] && edit.rows[0].name == "A")
        edit.signature = "Typing"
        edit.sync(from: Self.info(signature: "Other", identities: []))
        #expect(edit.signature == "Typing" && edit.rows.count == 1)
    }
}
