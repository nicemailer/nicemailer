import AppKit
import SwiftUI

// The part "External agents" of the AI tab of the Preferences
// (`specifications/mcp.md`, section 9; `docs/mcp.md`, "In the app"; the tab
// itself is `AIPane`): connecting an AI client to NiceMailer, the
// state of Claude Desktop's entry, the right to file mail, and what agents
// did.
//
// The right is a protected setting (`configuration.md`, section 7): kept in
// the database by the core, changed by this app only (`set_protected_setting`),
// never in `config.toml`, which an agent able to write files could edit to
// give itself the right.

// MARK: - The model

/// What this part of the tab shows, and the changes it asks for. Each change applies at
/// once, as in the Mac's own settings.
@Observable
@MainActor
final class AgentsSettings {
    /// Claude Desktop's entry; `nil` until read, and without the helper
    /// (`swift run`).
    private(set) var desktop: AgentSetup.DesktopState?
    /// `mcp.allow_filing`; `nil` until read.
    private(set) var allowFiling: Bool?
    /// What the last gesture did (connected, copied), or why it failed, in
    /// the user's language. The status bar of the main window is out of
    /// sight here, so the tab says it itself.
    private(set) var message: String?
    /// Why the right could not be changed or read.
    private(set) var error: String?
    /// A gesture of the helper is running: its buttons wait.
    private(set) var working = false
    /// Where the copy buttons write: the Mac's, or a scenario's own
    /// (`UIScript.privatePasteboard`), never the user's during a test.
    @ObservationIgnored var pasteboard: NSPasteboard = UIScript.isActive ? UIScript.privatePasteboard : .general

    private let client: any CoreCalling
    /// The helper and the configuration of Claude Desktop; `nil` when the
    /// app runs without its bundle (`swift run`).
    let setup: AgentSetup?

    init(client: any CoreCalling, setup: AgentSetup? = AgentSetup.find()) {
        self.client = client
        self.setup = setup
    }

    /// Read once both were asked: the scenarios wait for it.
    private(set) var loaded = false

    /// Reads the right (`config_status`, `protected`) and the state of
    /// Claude Desktop's entry (the helper).
    func load() async {
        do {
            let status: ConfigStatusView = try await client.call("config_status", [:])
            // An older core does not give them: every right off, as it
            // enforces.
            allowFiling = status.protected?.mcp.allowFiling ?? false
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
        if let setup { desktop = await setup.claudeDesktopState() }
        loaded = true
    }

    /// Gives or takes back the right to file mail. The core answers the
    /// settings as they now are: the switch shows that, not what was asked.
    func setAllowFiling(_ on: Bool) async {
        do {
            let now: ProtectedSettings = try await client.call("set_protected_setting", ["key": "mcp.allow_filing", "value": on])
            allowFiling = now.mcp.allowFiling
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// "Connect" (or, over another copy's entry, "Connect again").
    func connectDesktop() async {
        guard let setup else { return }
        working = true
        let msg = AgentSetup.message(await setup.connectClaudeDesktop(repair: false))
        message = msg.isEmpty ? nil : msg
        desktop = await setup.claudeDesktopState()
        working = false
    }

    /// "Disconnect": NiceMailer's entry taken out of Claude Desktop's
    /// configuration, the rest of the file kept.
    func disconnectDesktop() async {
        guard let setup else { return }
        working = true
        let msg = AgentSetup.message(await setup.disconnectClaudeDesktop(), disconnecting: true)
        message = msg.isEmpty ? nil : msg
        desktop = await setup.claudeDesktopState()
        working = false
    }

    /// "Copy Command", for Claude Code.
    func copyClaudeCode() {
        guard let setup else { return }
        pasteboard.clearContents()
        pasteboard.setString(AgentSetup.claudeCodeCommand(helper: setup.helper.path), forType: .string)
        message = L("Command copied: paste it in a terminal")
    }

    /// "Copy MCP Configuration".
    func copyConfiguration() {
        guard let setup else { return }
        pasteboard.clearContents()
        pasteboard.setString(AgentSetup.configBlock(helper: setup.helper.path), forType: .string)
        message = L("Configuration copied: paste it in the settings of your AI client")
    }

    /// The buttons of Claude Desktop for a state: connect when it is not
    /// connected to this app, disconnect when an entry exists.
    nonisolated static func desktopActions(_ state: AgentSetup.DesktopState) -> (connect: String?, disconnect: Bool) {
        switch state {
        case .absent: (L("Connect"), false)
        case .configured: (nil, true)
        case .elsewhere: (L("Connect Again"), true)
        // A file the helper cannot read is never written: nothing to offer
        // but the block to copy, below.
        case .failed: (nil, false)
        }
    }
}

// MARK: - The view

/// The agents' section of the AI tab's form: connecting the clients, the
/// right to file mail, and what agents did.
struct AgentsSections: View {
    @Environment(AppModel.self) private var model
    let settings: AgentsSettings

    var body: some View {
        Section {
            if settings.setup == nil {
                Text(L("This build of NiceMailer has no MCP server: it comes with NiceMailer.app."))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } else {
                clientRows
            }
            filingRow
            LabeledContent(L("Activity")) {
                Button(L("Show What Agents Did")) { model.showAgentHistory?() }
                    .help(L("The History, filtered on AI agents: the drafts and the groups they changed."))
                    .uiTarget("prefs-agents-history")
            }
        } header: {
            Text(L("External agents"))
        } footer: {
            // The switch "Use AI in NiceMailer", above, reads as if it
            // stopped the agents too: it does not, and this says so.
            Text(L("A connected agent reads your mail and writes drafts, even when AI is off above. A mail it wants to send waits for your confirmation."))
                .font(.callout).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder
    private var clientRows: some View {
        if let state = settings.desktop {
            let actions = AgentsSettings.desktopActions(state)
            LabeledContent(L("Claude Desktop")) {
                HStack {
                    Text(AgentSetup.describe(state))
                        .fixedSize(horizontal: false, vertical: true)
                        .uiTarget("prefs-agents-desktop-state")
                    if let connect = actions.connect {
                        Button(connect) { Task { await settings.connectDesktop() } }
                            .uiTarget("prefs-agents-desktop-connect")
                    }
                    if actions.disconnect {
                        Button(L("Disconnect")) { Task { await settings.disconnectDesktop() } }
                            .uiTarget("prefs-agents-desktop-disconnect")
                    }
                }
                .disabled(settings.working)
            }
        }
        LabeledContent(L("Claude Code")) {
            Button(L("Copy Command")) { settings.copyClaudeCode() }
                .uiTarget("prefs-agents-claude-code")
        }
        LabeledContent(L("Other clients")) {
            Button(L("Copy MCP Configuration")) { settings.copyConfiguration() }
                .uiTarget("prefs-agents-config")
        }
        if let m = settings.message, !m.isEmpty {
            Text(m).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder
    private var filingRow: some View {
        if let on = settings.allowFiling {
            VStack(alignment: .leading, spacing: 4) {
                // Swift note: `Binding(get:set:)` reads the core's value and
                // asks the core to change it; the switch keeps no copy.
                Toggle(L("Allow agents to file mail"), isOn: Binding(get: { on }, set: { v in Task { await settings.setAllowFiling(v) } }))
                    .toggleStyle(.checkbox)
                    .uiTarget("prefs-agents-filing")
                Text(L("Move conversations, mark them as read, flag and tag them, and undo. Changed here only: an agent cannot give itself this right."))
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        if let e = settings.error {
            Text(e).foregroundStyle(.red).textSelection(.enabled)
        }
    }
}
