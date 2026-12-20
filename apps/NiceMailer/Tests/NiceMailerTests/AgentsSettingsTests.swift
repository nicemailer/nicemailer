import Foundation
import Testing
@testable import NiceMailer

/// Settings > AI (`AgentsSettings`, `docs/mcp.md`, "In the app"):
/// the right to file mail read from `config_status` and changed through
/// `set_protected_setting`, against a fake core that keeps it as the real
/// one does; the switch shows the core's answer, never what was asked.
@MainActor
struct AgentsSettingsTests {
    final class State {
        var allowFiling = false
        /// The core refuses the next change (a client that is not the app).
        var refuse = false
    }

    let state = State()
    let core: FakeCore

    init() {
        let state = self.state
        core = FakeCore { method, params in
            switch method {
            case "config_status":
                return ["protected": ["mcp": ["allow_filing": state.allowFiling]]]
            case "set_protected_setting":
                if state.refuse {
                    return CoreClient.RPCError(code: 1007, message: "the protected settings are changed in the Settings of NiceMailer.app only",
                                               data: ["reason": "protected_by_app"])
                }
                state.allowFiling = params["value"] as? Bool ?? false
                return ["mcp": ["allow_filing": state.allowFiling]]
            default:
                return NSNull()
            }
        }
    }

    @Test func theRightIsReadAndChangedThroughTheCore() async {
        // Without the helper (`swift test`), only the right and the history.
        let settings = AgentsSettings(client: core, setup: nil)
        #expect(settings.allowFiling == nil)
        await settings.load()
        #expect(settings.loaded)
        #expect(settings.allowFiling == false)
        #expect(settings.desktop == nil)
        await settings.setAllowFiling(true)
        #expect(settings.allowFiling == true)
        let sent = core.calls("set_protected_setting")
        #expect(sent.count == 1)
        #expect(sent.first?["key"] as? String == "mcp.allow_filing")
        #expect(sent.first?["value"] as? Bool == true)
        #expect(settings.error == nil)
    }

    @Test func aRefusalKeepsTheCoresValueAndSaysWhy() async {
        let settings = AgentsSettings(client: core, setup: nil)
        await settings.load()
        state.refuse = true
        await settings.setAllowFiling(true)
        #expect(settings.allowFiling == false)
        #expect(settings.error?.isEmpty == false)
    }

    @Test func anOlderCoreGivesNoRight() async {
        let old = FakeCore { method, _ in method == "config_status" ? (["ui": NSNull()] as Any) : (NSNull() as Any) }
        let settings = AgentsSettings(client: old, setup: nil)
        await settings.load()
        #expect(settings.allowFiling == false)
    }

    @Test func disconnectReportsDisconnectFailureAndClearsMessageWhenAbsent() async throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("agents-settings-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let script = dir.appendingPathComponent("nicemailer-mcp")
        // First: `remove` fails -> message says "could not be disconnected".
        try """
        #!/bin/sh
        if [ "$2" = "remove" ]; then printf '{"outcome":"error","message":"denied"}'; else printf '{"outcome":"configured"}'; fi
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        let setup = AgentSetup(helper: script, desktopConfig: dir.appendingPathComponent("claude.json"))
        let settings = AgentsSettings(client: core, setup: setup)
        await settings.disconnectDesktop()
        #expect(settings.message == L("Claude Desktop could not be disconnected: %@", "denied"))

        // Second: `remove` returns `absent` -> message is nil (no empty Form row).
        try """
        #!/bin/sh
        if [ "$2" = "remove" ]; then printf '{"outcome":"absent"}'; else printf '{"outcome":"absent"}'; fi
        """.write(to: script, atomically: true, encoding: .utf8)
        await settings.disconnectDesktop()
        #expect(settings.message == nil)
    }
}
