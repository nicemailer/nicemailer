import SwiftUI

// The addresses of an account and their signatures, on its page in
// Settings > Accounts (`configuration.md`, section 6, "Identités" and
// "Signatures"; `docs/accounts.md`, "Addresses and signatures").
//
// An account sends from its main address and from its identities: the
// aliases of the same mailbox (billing@, sales@), or other domains
// delivered to it. Each address may have a signature, written under `-- `
// in the drafts sent from it. All of it lives in `accounts.toml`, written
// by the core (`update_account`): the app only edits a copy and sends the
// whole list when the user saves.

/// An identity as `list_accounts` gives it (`nm_api::IdentityView`).
struct IdentityInfo: Decodable, Equatable {
    let email: String
    var name: String? = nil
    var signature: String? = nil
}

/// An identity as the page edits it. Swift note: `Identifiable` gives each
/// row a stable `id`, so that SwiftUI keeps the right row's fields (and
/// their focus) when a row above is removed; two rows typed with the same
/// address are still two rows.
struct IdentityRow: Identifiable, Equatable {
    let id = UUID()
    var email: String
    var name: String
    var signature: String

    init(email: String = "", name: String = "", signature: String = "") {
        self.email = email
        self.name = name
        self.signature = signature
    }

    init(_ i: IdentityInfo) {
        self.init(email: i.email, name: i.name ?? "", signature: i.signature ?? "")
    }

    /// What the row says, without its `id`: two lists are the same when
    /// their rows say the same, in the same order.
    var fields: [String] { [email, name, signature] }
}

/// The addresses of one account, edited (`update_account` with
/// `signature` and `identities`). Swift note: `@Observable` makes SwiftUI
/// redraw the views that read a property when it changes; `@MainActor`
/// keeps every change on the main thread, where the views read them.
@Observable
@MainActor
final class AccountAddressesEdit {
    private(set) var key: String
    /// The main address, shown, not edited here (it is the login).
    private(set) var email: String
    /// The name the identities take when they have none of their own.
    private(set) var displayName: String
    private(set) var originalSignature: String
    private(set) var originalRows: [IdentityRow]

    var signature: String {
        didSet { if signature != oldValue { touched() } }
    }
    var rows: [IdentityRow] {
        didSet { if rows != oldValue { touched() } }
    }
    private(set) var busy: String?
    private(set) var error: String?
    private(set) var saved: String?

    private let client: any CoreCalling
    var onSaved: (() async -> Void)?

    init(client: any CoreCalling, account: AccountInfo) {
        self.client = client
        key = account.key
        email = account.email ?? ""
        displayName = account.displayName ?? ""
        let rows = (account.identities ?? []).map(IdentityRow.init)
        originalSignature = account.signature ?? ""
        originalRows = rows
        signature = account.signature ?? ""
        self.rows = rows
    }

    private func touched() {
        saved = nil
        error = nil
    }

    /// True when the page differs from what `accounts.toml` holds.
    var hasChanges: Bool {
        signature != originalSignature || rows.map(\.fields) != originalRows.map(\.fields)
    }

    /// A new, empty row at the end, for the user to type the address in.
    func add() {
        rows.append(IdentityRow())
    }

    func remove(_ id: IdentityRow.ID) {
        rows.removeAll { $0.id == id }
    }

    /// Takes the account as the core reloaded it, unless the user is
    /// editing: their typing is never replaced under them.
    func sync(from account: AccountInfo) {
        key = account.key
        email = account.email ?? ""
        displayName = account.displayName ?? ""
        guard !hasChanges, busy == nil else { return }
        let rows = (account.identities ?? []).map(IdentityRow.init)
        originalSignature = account.signature ?? ""
        if signature != originalSignature { signature = originalSignature }
        // The same rows again (the reload after a save): kept, with their
        // ids, so that SwiftUI keeps their fields and "Addresses saved."
        // stays said.
        if rows.map(\.fields) != self.rows.map(\.fields) { self.rows = rows }
        originalRows = self.rows
    }

    /// The parameters of `update_account`, or why they cannot be sent: a
    /// row without an address. The rest (an address that is not one, a
    /// duplicate, a signature too long) is the core's to say, with its
    /// reason. A pure function, tested on its own.
    nonisolated static func params(key: String, signature: String, rows: [IdentityRow]) -> Result<[String: Any], ParamsError> {
        if rows.contains(where: { $0.email.trimmingCharacters(in: .whitespaces).isEmpty }) {
            return .failure(.missingAddress)
        }
        let identities: [[String: Any]] = rows.map { r in
            var i: [String: Any] = ["email": r.email.trimmingCharacters(in: .whitespaces)]
            let name = r.name.trimmingCharacters(in: .whitespaces)
            if !name.isEmpty { i["name"] = name }
            if !r.signature.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { i["signature"] = r.signature }
            return i
        }
        // An empty signature removes it: the core reads "" as "none".
        return .success(["account": key, "signature": signature, "identities": identities])
    }

    enum ParamsError: Error, Equatable {
        case missingAddress
    }

    func save() async {
        guard busy == nil, hasChanges else { return }
        let params: [String: Any]
        switch Self.params(key: key, signature: signature, rows: rows) {
        case .failure(.missingAddress):
            error = L("Type the address of each identity, or remove its row.")
            return
        case .success(let p):
            params = p
        }
        error = nil
        saved = nil
        busy = L("Saving the addresses…")
        defer { busy = nil }
        do {
            let _: UpdateAccountResult = try await client.call("update_account", params)
            // The page is what was saved: `sync` then takes the core's
            // version of it (cleaned: no spaces at line ends, no `-- `).
            originalSignature = signature
            originalRows = rows
            saved = L("Addresses saved.")
            await onSaved?()
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}

/// The section of the addresses on an account's page: the main address
/// and its signature, then each identity with its address, its name and
/// its signature, a button to remove it, one to add one, and Save.
struct AccountAddressesSection: View {
    @Bindable var edit: AccountAddressesEdit

    var body: some View {
        Section {
            VStack(alignment: .leading, spacing: 6) {
                Text(edit.email.isEmpty ? "—" : edit.email).font(.body.weight(.medium))
                Text(L("Main address")).font(.caption).foregroundStyle(.secondary)
                SignatureEditor(text: $edit.signature, target: "prefs-signature-main")
            }
            .padding(.vertical, 2)
            ForEach($edit.rows) { $row in
                IdentityRowView(row: $row, defaultName: edit.displayName, index: edit.rows.firstIndex { $0.id == row.id } ?? 0) {
                    edit.remove(row.id)
                }
            }
            HStack(spacing: 10) {
                Button(L("Add an address")) { edit.add() }
                    .uiTarget("prefs-identity-add")
                Button(L("Save")) { Task { await edit.save() } }
                    .disabled(!edit.hasChanges || edit.busy != nil)
                    .uiTarget("prefs-save-addresses")
                if let busy = edit.busy {
                    ProgressView().controlSize(.small)
                    Text(busy).font(.callout).foregroundStyle(.secondary)
                } else if let e = edit.error {
                    Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
                } else if let saved = edit.saved {
                    Text(saved).font(.callout).foregroundStyle(.green)
                }
                Spacer()
            }
        } header: {
            Text(L("Addresses and signatures"))
        } footer: {
            Text(L("Identities are the other addresses this mailbox receives and sends from: aliases, or other domains. A reply goes from the address the mail was sent to. The mail server must allow sending from them. A signature is written under “-- ” in each mail sent from its address, above the quoted mail."))
                .font(.caption).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }
}

/// One identity: its address, its name, its signature, and a button to
/// remove it. The fields of the n-th row are the UI script's targets
/// `prefs-identity-email-<n>` and so on, counted from 1.
private struct IdentityRowView: View {
    @Binding var row: IdentityRow
    let defaultName: String
    let index: Int
    let remove: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                // Labels hidden: a grouped form lays a labelled field out
                // as a row of its own, and two side by side would get no
                // room (`PasswordSection`). The placeholder says what to
                // type; VoiceOver still reads the label.
                TextField(L("Address"), text: $row.email, prompt: Text(verbatim: "billing@example.com"))
                    .labelsHidden()
                    .frame(maxWidth: .infinity)
                    .uiTarget("prefs-identity-email-\(index + 1)")
                TextField(L("Name shown in “From”"), text: $row.name,
                          prompt: Text(defaultName.isEmpty ? L("Name shown in “From”") : defaultName))
                    .labelsHidden()
                    .frame(maxWidth: .infinity)
                    .uiTarget("prefs-identity-name-\(index + 1)")
                Button(role: .destructive, action: remove) {
                    Image(systemName: "minus.circle")
                }
                .buttonStyle(.borderless)
                .help(L("Remove this address"))
                .accessibilityLabel(L("Remove this address"))
                .uiTarget("prefs-identity-remove-\(index + 1)")
            }
            SignatureEditor(text: $row.signature, target: "prefs-signature-\(index + 1)")
        }
        .padding(.vertical, 2)
    }
}

/// A signature: a few lines of plain text, with what it is above. Swift
/// note: `TextEditor` is SwiftUI's multi-line text field; it has no
/// placeholder of its own, so an empty one shows a hint drawn under it.
private struct SignatureEditor: View {
    @Binding var text: String
    let target: String

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(L("Signature")).font(.caption).foregroundStyle(.secondary)
            ZStack(alignment: .topLeading) {
                if text.isEmpty {
                    Text(L("No signature"))
                        .foregroundStyle(.tertiary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .allowsHitTesting(false)
                }
                TextEditor(text: $text)
                    .font(.body)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 48, maxHeight: 120)
                    .accessibilityLabel(L("Signature"))
            }
            .padding(4)
            .background(RoundedRectangle(cornerRadius: 5).strokeBorder(.quaternary))
            .uiTarget(target)
        }
    }
}
