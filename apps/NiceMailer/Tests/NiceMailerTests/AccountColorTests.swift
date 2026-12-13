import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// Account colors (`accounts.toml` `color`, `AccountColorDisplay`),
/// theme display options (`layout.account_colors`, `account_color_style`,
/// `show_account_name`, `folder_icons`), and folder icons (`FolderIcon`).
@MainActor
struct AccountColorTests {
    @Test func accountColorModesRespectUnifiedState() {
        #expect(!AccountColorDisplay.applies(mode: .off, isUnified: true))
        #expect(!AccountColorDisplay.applies(mode: .off, isUnified: false))
        #expect(AccountColorDisplay.applies(mode: .unified, isUnified: true))
        #expect(!AccountColorDisplay.applies(mode: .unified, isUnified: false))
        #expect(AccountColorDisplay.applies(mode: .always, isUnified: true))
        #expect(AccountColorDisplay.applies(mode: .always, isUnified: false))
    }

    @Test func resolvedColorParsesOpaqueAndTranslucentHex() {
        #expect(AccountColorDisplay.resolvedColor(hex: "#3B82F6", mode: .unified, isUnified: true) != nil)
        #expect(AccountColorDisplay.resolvedColor(hex: "#3B82F680", mode: .always, isUnified: false) != nil)
        #expect(AccountColorDisplay.resolvedColor(hex: "#3B82F6", mode: .unified, isUnified: false) == nil)
        #expect(AccountColorDisplay.resolvedColor(hex: "#3B82F6", mode: .off, isUnified: true) == nil)
        #expect(AccountColorDisplay.resolvedColor(hex: "invalid", mode: .always, isUnified: true) == nil)
        #expect(AccountColorDisplay.resolvedColor(hex: nil, mode: .always, isUnified: true) == nil)
    }

    @Test func opacityRoundTripsThroughHexAlpha() {
        #expect(AccountColorDisplay.opacity(of: "#3B82F6") == 1.0)
        let half = AccountColorDisplay.settingOpacity(0.5, on: "#3B82F6")
        #expect(half == "#3B82F680")
        let readBack = AccountColorDisplay.opacity(of: half ?? "")
        #expect(abs(readBack - 0.5) < 0.01)
        // Full opacity drops the alpha channel to keep `#RRGGBB` compact.
        #expect(AccountColorDisplay.settingOpacity(1.0, on: "#3B82F680") == "#3B82F6")
        #expect(AccountColorDisplay.settingOpacity(0.5, on: "nope") == nil)
    }

    @Test func everyWorkflowAndVirtualFolderHasADistinctIcon() {
        let roles = ["inbox", "todo", "waiting", "archive", "sent", "drafts",
                     "newsletter", "paperwork", "quarantine", "deleted", "junk", "banned"]
        let roleSymbols = roles.map { FolderIcon.symbol(forRole: $0) }
        #expect(Set(roleSymbols).count == roles.count)
        // Quarantine move targets match `ToolbarLayout.targetIcon(for:)`.
        for r in ["inbox", "newsletter", "paperwork", "junk", "banned", "deleted"] {
            #expect(ToolbarLayout.targetIcon(for: r) == FolderIcon.symbol(forRole: r))
        }
        let virtualSymbols = AppModel.Virtual.allCases.map { FolderIcon.symbol(forVirtual: $0) }
        #expect(Set(virtualSymbols).count == AppModel.Virtual.allCases.count)
        #expect(FolderIcon.symbol(forRole: nil) == "folder")
    }

    @Test func accountSettingsEditSavesValidatesAndClearsColor() async {
        let core = FakeCore { method, params in
            if method == "update_account" {
                return ["key": params["new_key"] as? String ?? params["account"] as? String ?? "perso", "active": true, "config_sync": false]
            }
            return Fixture.answer(method, params)
        }
        let account = AccountInfo(id: 1, key: "perso", kind: "imap", email: "me@example.org", displayName: "Me",
                                  enabled: true, error: nil, position: 0, inConfig: true, color: nil)
        let edit = AccountSettingsEdit(client: core, account: account)
        #expect(!edit.hasChanges)

        // Invalid color is refused before calling the core.
        edit.color = "not-hex"
        #expect(edit.hasChanges)
        await edit.save()
        #expect(edit.error != nil)
        #expect(core.calls("update_account").isEmpty)

        // Valid translucent hex is normalized and sent.
        edit.color = "#3b82f680"
        await edit.save()
        #expect(edit.error == nil)
        #expect(edit.color == "#3B82F680")
        #expect(!edit.hasChanges)
        #expect(core.calls("update_account").last?["color"] as? String == "#3B82F680")

        // Clearing sends an empty string.
        edit.color = ""
        #expect(edit.hasChanges)
        await edit.save()
        #expect(core.calls("update_account").last?["color"] as? String == "")
        #expect(edit.color.isEmpty)
    }

    @Test func accountPickerCarriesConfiguredColorsAndReflectsLiveUpdates() async {
        let core = FakeCore { method, params in
            switch method {
            case "list_folders":
                return [
                    "items": [
                        ["id": 1, "role": "inbox", "name": "INBOX", "letter": "i", "category": "work",
                         "total_count": 2, "unread_count": 1, "move_targets": ["archive"],
                         "account_id": 1, "account_name": "perso", "account_color": "#3B82F680", "account_kind": "imap"],
                        ["id": 2, "role": "inbox", "name": "INBOX", "letter": "i", "category": "work",
                         "total_count": 1, "unread_count": 0, "move_targets": ["archive"],
                         "account_id": 2, "account_name": "pro", "account_color": "#10B981", "account_kind": "imap"],
                    ],
                    "as_of": ["epoch": "e", "seq": 1],
                ]
            case "list_accounts":
                return [
                    "items": [
                        ["id": 1, "key": "perso", "kind": "imap", "email": "me@perso.example",
                         "display_name": "Me", "enabled": true, "error": NSNull(), "position": 0,
                         "in_config": true, "color": "#EF4444CC"],
                        ["id": 2, "key": "pro", "kind": "imap", "email": "me@pro.example",
                         "display_name": "Me", "enabled": true, "error": NSNull(), "position": 1,
                         "in_config": true, "color": NSNull()],
                    ],
                ]
            default:
                return Fixture.answer(method, params)
            }
        }
        let model = AppModel()
        let controller = InterfaceController(model: model)
        await model.attach(core)
        await model.loadAccountAlerts()
        // `alertAccounts` overrides `folders` so live `ConfigChanged` updates
        // (including clearing a color to `nil`) take effect immediately.
        #expect(model.accountColor(id: 1) == "#EF4444CC")
        #expect(model.accountColor(id: 2) == nil)
        let entries = controller.pickerEntries(.accounts)
        #expect(entries.first(where: { $0.label == "perso" })?.colorHex == "#EF4444CC")
        #expect(entries.first(where: { $0.label == "pro" })?.colorHex == nil)
    }
}
