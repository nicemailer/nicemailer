import Foundation
import Testing
@testable import NiceMailer

/// The AI tab of the Preferences (`AISettings`, `docs/ai.md`, "Settings"):
/// what it reads of `ai_status`, what it asks `config_set_ai` to write, the
/// test, and the pure functions behind what it says, against a fake core
/// that keeps the settings as the real one would.
@MainActor
struct AISettingsTests {
    /// The settings the fake core holds, changed by `config_set_ai`.
    final class State {
        var enabled = false
        var provider = "claude"
        var access: [String: String] = ["claude": "cli", "openai": "api", "gemini": "api", "mistral": "api"]
        var text: [String: String] = [:]
        /// What `ai_status` with `check` answers.
        var check: [String: Any] = ["ready": true, "version": "2.1.325", "subscription": "Claude Pro"]
    }

    let state = State()
    let core: FakeCore
    let settings: AISettings

    init() {
        let state = self.state
        core = FakeCore { method, params in
            switch method {
            case "ai_status":
                var s = AISettingsTests.status(state)
                if params["check"] as? Bool == true { s.merge(state.check) { $1 } }
                return s
            case "config_set_ai":
                for c in params["changes"] as? [[String: Any]] ?? [] {
                    let key = c["key"] as? String ?? ""
                    let value = c["value"]
                    switch key {
                    case "enabled": state.enabled = value as? Bool ?? false
                    case "provider": state.provider = value as? String ?? "claude"
                    case let k where k.hasSuffix(".access"): state.access[String(k.dropLast(7))] = value as? String
                    default: state.text[key] = value as? String
                    }
                }
                return AISettingsTests.status(state)
            default: return Fixture.answer(method, params)
            }
        }
        settings = AISettings(client: core)
    }

    /// `ai_status` as the core gives it, for `state`: only Claude by its
    /// subscription runs in this version.
    nonisolated static func status(_ s: State) -> [String: Any] {
        let ids = ["claude", "openai", "gemini", "mistral", "ollama", "openai-compatible"]
        func provider(_ id: String) -> [String: Any] {
            let accesses: [[String: Any]] = switch id {
            case "claude", "openai", "gemini":
                [["access": "cli", "route": id == "claude" ? "claude-code" : id, "available": id == "claude"],
                 ["access": "api", "route": "\(id)-api", "available": false]]
            case "mistral": [["access": "api", "route": "mistral-api", "available": false]]
            default: []
            }
            let models: [String: Any] = ["fast": s.text["\(id).models.fast"] ?? NSNull(), "default": s.text["\(id).models.default"] ?? NSNull()]
            return ["id": id, "accesses": accesses, "access": s.access[id] ?? NSNull(), "available": id == "claude" && s.access["claude"] == "cli",
                    "path": s.text["\(id).path"] ?? NSNull(), "url": s.text["\(id).url"] ?? (id == "ollama" ? "http://localhost:11434" : NSNull()),
                    "name": NSNull(), "context": NSNull(), "models": models,
                    "default_models": id == "claude" ? ["fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5"] : ["fast": NSNull(), "default": NSNull()],
                    "key_saved": false, "key_hint": NSNull()]
        }
        let ready = s.enabled && s.provider == "claude"
        var out: [String: Any] = [
            "enabled": s.enabled, "provider": s.provider, "access": s.access[s.provider] ?? NSNull(),
            "route": s.provider == "claude" ? "claude-code" : s.provider, "model": "claude-sonnet-5-5",
            "models": ["fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5"], "ready": ready,
            "warnings": [String](), "providers": ids.map(provider), "prompts_dir": "/tmp/nicemailer-test/prompts",
            "prompt_problems": [String](), "prompt_warnings": [String](),
        ]
        if !s.enabled {
            out["reason"] = "the AI assistance is off"
            out["reason_code"] = "ai_disabled"
            out["reason_why"] = ["reason": "ai_disabled"]
        } else if s.provider != "claude" {
            out["reason"] = "\(s.provider) is not available"
            out["reason_code"] = "ai_provider_unsupported"
            out["reason_why"] = ["reason": "ai_provider_unsupported", "provider": s.provider]
        }
        return out
    }

    /// The changes `config_set_ai` was asked for, as `key=value`.
    func written() -> [String] {
        core.calls("config_set_ai").flatMap { p in
            (p["changes"] as? [[String: Any]] ?? []).map { c in
                let v = c["value"].map { $0 is NSNull ? "null" : "\($0)" } ?? "null"
                return "\(c["key"] ?? "")=\(v)"
            }
        }
    }

    @Test func theTabReadsTheSettingsOfTheCore() async {
        await settings.load()
        let s = try! #require(settings.status)
        #expect(!s.enabled)
        #expect(s.route == "claude-code")
        #expect(s.models == AIModels(fast: "claude-haiku-5-5", default: "claude-sonnet-5-5"))
        #expect(s.providers.map(\.id) == ["claude", "openai", "gemini", "mistral", "ollama", "openai-compatible"])
        #expect(s.active?.defaultModels.default == "claude-sonnet-5-5")
        // Off: said in the user's language, from its reason.
        #expect(AISettings.reasonText(s) == L("The AI is off: turn it on in Settings > AI"))
    }

    @Test func theSwitchAndTheProviderAreWrittenThroughTheCore() async {
        await settings.load()
        await settings.setEnabled(true)
        #expect(settings.status?.enabled == true)
        // A provider this version does not run is not chosen.
        let ollama = try! #require(settings.status?.providers.first { $0.id == "ollama" })
        #expect(!AISettings.isAvailable(ollama))
        await settings.choose(provider: ollama)
        // Choosing the provider in use again writes nothing.
        let claude = try! #require(settings.status?.providers.first { $0.id == "claude" })
        await settings.choose(provider: claude)
        // Nor an access this version does not run.
        let api = try! #require(claude.accesses.first { $0.access == "api" })
        await settings.choose(access: api)
        #expect(written() == ["enabled=true"])
    }

    @Test func aTextSettingIsSentOnceAndEmptyMeansTheDefault() async {
        await settings.load()
        await settings.setText("models.fast", "  claude-opus-5-5 ")
        #expect(settings.status?.active?.models.fast == "claude-opus-5-5")
        // The same value again: nothing sent (the field is left after Return).
        await settings.setText("models.fast", "claude-opus-5-5")
        // Empty: back to the default, the key removed from the file.
        await settings.setText("models.fast", "")
        await settings.setText("path", "/opt/example/claude")
        #expect(written() == ["claude.models.fast=claude-opus-5-5", "claude.models.fast=null", "claude.path=/opt/example/claude"])
    }

    @Test func aRefusedChangeIsSaidAndTheNextOneClearsIt() async {
        await settings.load()
        let refuse = core.handler
        core.handler = { method, params in
            if method == "config_set_ai" {
                return CoreClient.RPCError(code: -32602, message: "config.toml was not changed: x", data: ["reason": "config_not_written", "detail": "x"])
            }
            return refuse(method, params)
        }
        await settings.setText("models.default", "claude sonnet")
        #expect(settings.error != nil)
        core.handler = refuse
        await settings.setEnabled(true)
        #expect(settings.error == nil)
    }

    @Test func theTestSaysWhatTheProviderAnswers() async {
        await settings.load()
        await settings.setEnabled(true)
        await settings.test()
        #expect(settings.testResult == .ready(L("Ready · %@", "claude-code 2.1.325, Claude Pro")))
        // Not signed in: the reason, in the user's language.
        state.check = ["ready": false, "reason": "not signed in", "reason_code": "ai_not_logged_in", "reason_why": ["reason": "ai_not_logged_in"]]
        await settings.test()
        #expect(settings.testResult == .failed(L("Claude Code is not signed in: run claude in a terminal to sign in")))
        // Changing a setting forgets the result: it was about the other one.
        await settings.setText("path", "/opt/example/claude")
        #expect(settings.testResult == nil)
    }

    @Test func theTestOfAProviderThatAnswersButIsOffSaysReady() {
        let s = AIStatus(enabled: false, provider: "claude", access: "cli", route: "claude-code", models: AIModels(), ready: false,
                         reason: "off", reasonCode: "ai_disabled", reasonWhy: TextMap(["reason": "ai_disabled"]), version: "2.1.325",
                         subscription: nil, providers: [], promptsDir: "")
        #expect(AISettings.testResult(s) == .ready(L("Ready · %@", "claude-code 2.1.325")))
    }

    @Test func anAddressInClearTextToAnotherMachineIsSaid() {
        #expect(AISettings.inClear("http://nas.example:11434"))
        #expect(AISettings.inClear("HTTP://192.168.1.20:11434"))
        for local in ["http://localhost:11434", "http://127.0.0.1:11434/v1", "http://[::1]:11434", "https://llm.example/v1", ""] {
            #expect(!AISettings.inClear(local), "\(local)")
        }
        #expect(AISettings.isLocal("http://127.0.0.1"))
        #expect(!AISettings.isLocal("http://127.0.0.1.example"))
    }

    @Test func eachProviderSaysWhatBecomesOfTheMail() {
        func p(_ id: String, url: String? = nil, name: String? = nil) -> AIProviderInfo {
            AIProviderInfo(id: id, accesses: [], access: nil, available: true, path: nil, url: url, name: name, context: nil,
                           models: AIModels(), defaultModels: AIModels(), keySaved: false, keyHint: nil)
        }
        #expect(AISettings.privacy(p("ollama", url: "http://localhost:11434")) == L("Mail stays on this Mac."))
        #expect(AISettings.privacy(p("ollama", url: "http://nas.example:11434")) == L("Mail goes to the server at this address, under its own terms."))
        #expect(AISettings.privacy(p("gemini")).contains("Google"))
        for id in ["claude", "openai", "gemini", "mistral"] {
            #expect(AISettings.termsURL(p(id)) != nil, "\(id)")
        }
        #expect(AISettings.termsURL(p("ollama")) == nil)
        #expect(AISettings.name(p("openai")) == "ChatGPT")
        #expect(AISettings.name(p("openai-compatible", name: "LM Studio")) == "LM Studio")
        #expect(AISettings.name(p("openai-compatible")) == L("OpenAI-compatible"))
    }

    @Test func theReasonsWhyAreReadWhateverTheKindOfTheirValues() throws {
        let json = #"{"reason": "ai_provider_unsafe", "tools": ["Bash", "Write"], "n": 2, "on": true}"#
        let m = try JSONDecoder().decode(TextMap.self, from: Data(json.utf8))
        #expect(m.values == ["reason": "ai_provider_unsafe", "tools": "Bash, Write", "n": "2", "on": "true"])
    }

    /// `AiStatusChanged` (a setting changed by the CLI or by hand in
    /// config.toml) makes the tab read the settings again.
    @Test func aChangeAnnouncedByTheCoreIsReadAgain() async {
        let model = AppModel()
        let before = model.aiSettingsRevision
        model.handle(CoreClient.Event(method: "AiStatusChanged", epoch: "e_test", seq: 1, params: [:]))
        #expect(model.aiSettingsRevision == before + 1)
    }
}
