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
        /// The keys saved, by provider: their last four characters.
        var keys: [String: String] = [:]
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
            case "ai_prompts_dir":
                return ["path": "/tmp/nicemailer-test/prompts", "examples": true]
            case "ai_models":
                // Claude with a key is asked; the others give their models
                // by default.
                if params["provider"] as? String == "claude", state.keys["claude"] != nil {
                    return ["models": [["id": "claude-sonnet-5-5", "name": "Claude Sonnet 5.5"], ["id": "claude-opus-5-5", "name": NSNull()]], "defaults": false]
                }
                return ["models": [["id": "default-model", "name": NSNull()]], "defaults": true]
            case "set_ai_key":
                let provider = params["provider"] as? String ?? ""
                if let key = params["key"] as? String {
                    if key.contains(" ") {
                        return CoreClient.RPCError(code: -32602, message: "this is not an API key", data: ["reason": "ai_key_invalid", "detail": "x"])
                    }
                    state.keys[provider] = String(key.suffix(4))
                } else {
                    state.keys[provider] = nil
                }
                return AISettingsTests.status(state)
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
            let models: [String: Any] = ["high": s.text["\(id).models.high"] ?? NSNull(), "fast": s.text["\(id).models.fast"] ?? NSNull(), "default": s.text["\(id).models.default"] ?? NSNull()]
            return ["id": id, "accesses": accesses, "access": s.access[id] ?? NSNull(), "available": id == "claude" && s.access["claude"] == "cli",
                    "path": s.text["\(id).path"] ?? NSNull(), "url": s.text["\(id).url"] ?? (id == "ollama" ? "http://localhost:11434" : NSNull()),
                    "name": NSNull(), "context": NSNull(), "models": models,
                    "default_models": id == "claude" ? ["fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5", "high": "claude-opus-5-5"] : ["fast": NSNull(), "default": NSNull(), "high": NSNull()],
                    "key_saved": s.keys[id] != nil, "key_hint": s.keys[id] ?? NSNull(),
                    "configured": id == "claude" || s.keys[id] != nil]
        }
        let ready = s.enabled && s.provider == "claude"
        var out: [String: Any] = [
            "enabled": s.enabled, "provider": s.provider, "access": s.access[s.provider] ?? NSNull(),
            "route": s.provider == "claude" ? "claude-code" : s.provider, "model": "claude-sonnet-5-5",
            "models": ["fast": "claude-haiku-5-5", "default": "claude-sonnet-5-5", "high": "claude-opus-5-5"], "ready": ready,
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
        #expect(s.models == AIModels(fast: "claude-haiku-5-5", default: "claude-sonnet-5-5", high: "claude-opus-5-5"))
        #expect(s.active?.defaultModels.high == "claude-opus-5-5")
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

    /// A key is sent to the core (`set_ai_key`), never kept by the app, then
    /// tested; only its last four characters come back.
    @Test func aKeyIsSentToTheCoreThenTested() async {
        state.access["claude"] = "api"
        await settings.load()
        let claude = try! #require(settings.status?.active)
        #expect(AISettings.takesKey(claude))
        #expect(await settings.saveKey("sk-example-0000-a1b2"))
        #expect(core.calls("set_ai_key").first?["provider"] as? String == "claude")
        #expect(settings.status?.active?.keySaved == true)
        #expect(AISettings.keyLine(try! #require(settings.status?.active)) == L("Key saved · …%@", "a1b2"))
        // Tested at once: `ai_status` with `check` after the key, then the
        // models, which the key may now list.
        #expect(core.calls.map(\.method).suffix(3) == ["set_ai_key", "ai_status", "ai_models"])
        #expect(core.calls("ai_status").last?["check"] as? Bool == true)
        // Removed.
        await settings.removeKey()
        #expect(core.calls("set_ai_key").last?["key"] is NSNull)
        #expect(settings.status?.active?.keySaved == false)
        #expect(settings.testResult == nil)
    }

    /// A key refused by the core is said, and the field keeps it to fix.
    @Test func aKeyRefusedIsSaid() async {
        state.access["claude"] = "api"
        await settings.load()
        #expect(!(await settings.saveKey("two words")))
        #expect(settings.error == L("This is not an API key: it is empty, or holds a space"))
        // Nothing typed: nothing sent.
        #expect(!(await settings.saveKey("  ")))
        #expect(core.calls("set_ai_key").count == 1)
    }

    @Test func whoTakesAKeyAndWhereToGetOne() {
        func p(_ id: String, access: String?, hint: String? = nil) -> AIProviderInfo {
            AIProviderInfo(id: id, accesses: [], access: access, available: true, path: nil, url: nil, name: nil, context: nil,
                           models: AIModels(), defaultModels: AIModels(), keySaved: true, keyHint: hint)
        }
        #expect(!AISettings.takesKey(p("claude", access: "cli")))
        #expect(AISettings.takesKey(p("mistral", access: "api")))
        #expect(AISettings.takesKey(p("openai-compatible", access: nil)))
        #expect(!AISettings.takesKey(p("ollama", access: nil)))
        #expect(AISettings.keyLine(p("mistral", access: "api")) == L("Key saved"))
        for id in ["claude", "openai", "gemini", "mistral"] {
            #expect(AISettings.keysURL(p(id, access: "api")) != nil, "\(id)")
        }
        #expect(AISettings.keysURL(p("openai-compatible", access: nil)) == nil)
    }

    /// The menus of the model fields: the provider's list, read again when
    /// its key arrives.
    @Test func theModelsAreReadFromTheProviderOnceItHasAKey() async {
        state.access["claude"] = "api"
        await settings.load()
        #expect(settings.models == AIModelList(models: [.init(id: "default-model", name: nil)], defaults: true))
        await settings.saveKey("sk-example-0000-a1b2")
        #expect(settings.models?.defaults == false)
        #expect(settings.models?.models.map(\.id) == ["claude-sonnet-5-5", "claude-opus-5-5"])
        #expect(core.calls("ai_models").allSatisfy { $0["provider"] as? String == "claude" })
        // Chosen from the menu: written as typed.
        await settings.setText("models.default", "claude-opus-5-5")
        #expect(written().last == "claude.models.default=claude-opus-5-5")
        // The third level, as the two others.
        await settings.setText("models.high", "claude-fable-5-2")
        #expect(written().last == "claude.models.high=claude-fable-5-2")
        #expect(settings.status?.active?.models.high == "claude-fable-5-2")
    }

    /// The menu of providers marks those configured.
    @Test func theMenuOfProvidersSaysWhichAreConfigured() async {
        await settings.load()
        let ps = try! #require(settings.status?.providers)
        #expect(AISettings.choiceLabel(ps[0]) == "Claude — " + L("configured"))
        #expect(AISettings.choiceSymbol(ps[0]) == "checkmark.circle.fill")
        #expect(AISettings.choiceLabel(ps[1]) == "ChatGPT — " + L("not configured"))
        #expect(AISettings.choiceSymbol(ps[1]) == "circle.dashed")
        // Its key saved (by the CLI, say), Mistral is, at the next reading.
        state.keys["mistral"] = "0000"
        await settings.load()
        #expect(settings.status?.providers[3].configured == true)
        #expect(AISettings.choiceSymbol(try! #require(settings.status?.providers[3])) == "checkmark.circle.fill")
    }

    /// "Test" saves the key typed first; without one, it tests as it is.
    @Test func testSavesTheKeyTypedFirst() async {
        state.access["claude"] = "api"
        await settings.load()
        settings.draftKey = "sk-example-0000-a1b2"
        await settings.testOrSaveKey()
        #expect(core.calls("set_ai_key").count == 1)
        #expect(settings.draftKey.isEmpty && settings.testResult != nil)
        await settings.testOrSaveKey()
        #expect(core.calls("set_ai_key").count == 1, "nothing typed: tested, not saved again")
    }

    @Test func testShowsOnceThereIsSomethingToTest() {
        func p(_ id: String, access: String?, saved: Bool, accesses: [AIAccessInfo] = []) -> AIProviderInfo {
            AIProviderInfo(id: id, accesses: accesses, access: access, available: true, path: nil, url: nil, name: nil, context: nil,
                           models: AIModels(), defaultModels: AIModels(), keySaved: saved, keyHint: nil)
        }
        #expect(!AISettings.showsTest(p("mistral", access: "api", saved: false), draftKey: " "))
        #expect(AISettings.showsTest(p("mistral", access: "api", saved: false), draftKey: "k"))
        #expect(AISettings.showsTest(p("mistral", access: "api", saved: true), draftKey: ""))
        #expect(AISettings.showsTest(p("claude", access: "cli", saved: false), draftKey: ""))
        #expect(AISettings.showsTest(p("ollama", access: nil, saved: false), draftKey: ""))
        #expect(AISettings.showsTest(p("openai-compatible", access: nil, saved: false), draftKey: ""))
        // The accesses offered: those this version runs, a choice only when
        // there are two, or when the settings name one no longer offered.
        let cli = AIAccessInfo(access: "cli", route: "codex", available: false)
        let api = AIAccessInfo(access: "api", route: "openai-api", available: true)
        #expect(AISettings.accessRows(p("openai", access: "api", saved: false, accesses: [cli, api])).isEmpty)
        #expect(AISettings.accessRows(p("openai", access: "cli", saved: false, accesses: [cli, api])).map(\.access) == ["api"])
        let claudeCli = AIAccessInfo(access: "cli", route: "claude-code", available: true)
        #expect(AISettings.accessRows(p("claude", access: "cli", saved: false, accesses: [claudeCli, api])).count == 2)
    }

    /// The line under the provider: the last test, else whether it is set
    /// up, else what is missing; the switch being off is not a fault of the
    /// provider.
    @Test func theTabSumsUpTheProvider() async {
        await settings.load()
        let off = try! #require(settings.status)
        #expect(!off.enabled)
        // Claude by its subscription, the AI off: nothing to do.
        #expect(AISettings.summary(off, test: nil) == (L("Configured") + " · " + L("Subscription"), true))
        #expect(AISettings.summary(off, test: .ready("Ready · x")) == ("Ready · x", true))
        #expect(AISettings.summary(off, test: .failed("no")) == ("no", false))
        // Off and not set up: the core's reason is only that it is off.
        await settings.choose(provider: AIProviderInfo(id: "mistral", accesses: [], access: "api", available: true, path: nil, url: nil, name: nil,
                                                       context: nil, models: AIModels(), defaultModels: AIModels(), keySaved: false, keyHint: nil))
        #expect(AISettings.summary(try! #require(settings.status), test: nil) == (L("Not configured yet"), false))
        // On: the reason itself.
        await settings.setEnabled(true)
        let on = try! #require(settings.status)
        #expect(AISettings.summary(on, test: nil) == (AISettings.reasonText(on) ?? "", false))
    }

    /// "Done" saves a key typed but not sent, then closes; a key refused
    /// keeps the sheet open; Escape forgets it.
    @Test func doneSavesTheKeyTypedAndEscapeForgetsIt() async {
        state.access["claude"] = "api"
        await settings.load()
        settings.configuring = true
        settings.draftKey = "not a key"
        await settings.finishConfiguring()
        #expect(settings.configuring && settings.error != nil, "refused: still open")
        settings.draftKey = "sk-example-0000-a1b2"
        await settings.finishConfiguring()
        #expect(!settings.configuring && settings.draftKey.isEmpty && settings.error == nil)
        #expect(settings.testResult != nil, "tested once saved")
        #expect(core.calls("set_ai_key").count == 2)

        settings.configuring = true
        settings.replacingKey = true
        settings.draftKey = "sk-example-half"
        settings.cancelConfiguring()
        #expect(!settings.configuring && !settings.replacingKey && settings.draftKey.isEmpty)
        // Nothing typed: "Done" only closes.
        settings.configuring = true
        await settings.finishConfiguring()
        #expect(!settings.configuring)
        #expect(core.calls("set_ai_key").count == 2)
    }

    /// The provider changed elsewhere: the last test no longer speaks of it.
    @Test func aChangeMadeElsewhereForgetsTheTest() async {
        await settings.load()
        await settings.test()
        #expect(settings.testResult != nil)
        await settings.load()
        #expect(settings.testResult != nil, "nothing changed")
        state.provider = "mistral"
        await settings.load()
        #expect(settings.testResult == nil)
    }

    /// The prompts folder is prepared by the core (created with the
    /// examples), then opened; in a scenario, never in the Finder.
    @Test func thePromptsFolderIsPreparedByTheCore() async {
        await settings.load()
        await settings.openPromptsFolder()
        #expect(core.calls("ai_prompts_dir").count == 1)
        // Opened through the core's link: the fake core records it, so the
        // test never brings the Finder to the front.
        #expect(core.opened.count == 1 && core.opened.first?.isFileURL == true)
    }

    @Test func theTestOfAProviderThatAnswersButIsOffSaysReady() {
        let s = AIStatus(enabled: false, provider: "claude", access: "cli", route: "claude-code", models: AIModels(), ready: false,
                         reason: "off", reasonCode: "ai_disabled", reasonWhy: CoreWhy(values: ["reason": "ai_disabled"]), version: "2.1.325",
                         subscription: nil, providers: [], promptsDir: "")
        #expect(AISettings.testResult(s) == .ready(L("Ready · %@", "claude-code 2.1.325")))
        // Ollama already prefixes its version with "Ollama": never doubled as "ollama Ollama".
        let ollama = AIStatus(enabled: true, provider: "ollama", access: nil, route: "ollama", models: AIModels(), ready: true,
                              reason: nil, reasonCode: nil, reasonWhy: nil, version: "Ollama 0.12.3",
                              subscription: nil, providers: [], promptsDir: "")
        #expect(AISettings.testResult(ollama) == .ready(L("Ready · %@", "Ollama 0.12.3")))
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
        // Decoded with `CoreClient.decoder` (.convertFromSnakeCase): snake_case
        // keys (`system_text`, `provider_text`, `mcp_servers`) must survive so
        // `CoreReason.text` populates placeholders instead of leaving blanks.
        let json = #"{"reason": "ai_unreachable", "system_text": "connection refused", "tools": ["Bash", "Write"], "n": 2, "on": true}"#
        let m = try CoreClient.decoder.decode(CoreWhy.self, from: Data(json.utf8))
        #expect(m.values == ["reason": "ai_unreachable", "system_text": "connection refused", "tools": "Bash, Write", "n": "2", "on": "true"])
        let s = AIStatus(enabled: true, provider: "openai-compatible", access: nil, route: "openai-compatible", models: AIModels(), ready: false,
                         reason: "fallback", reasonCode: "ai_unreachable", reasonWhy: m, version: nil, subscription: nil, providers: [], promptsDir: "")
        #expect(AISettings.reasonText(s) == L("The AI provider cannot be reached: %@", "connection refused"))
    }

    @Test func switchingAccessClearsDraftKeyAndDoesNotSaveOnCliTest() async {
        // Make Claude's API access available too so we can switch api -> cli.
        let orig = core.handler
        core.handler = { method, params in
            var ans = orig(method, params)
            if var dict = ans as? [String: Any], var providers = dict["providers"] as? [[String: Any]] {
                for i in providers.indices where providers[i]["id"] as? String == "claude" {
                    providers[i]["accesses"] = [
                        ["access": "cli", "route": "claude-code", "available": true],
                        ["access": "api", "route": "anthropic-api", "available": true],
                    ]
                    providers[i]["available"] = true
                }
                dict["providers"] = providers
                ans = dict
            }
            return ans
        }
        state.access["claude"] = "api"
        await settings.load()
        settings.draftKey = "sk-abandoned-0000"
        settings.replacingKey = true
        let cli = AIAccessInfo(access: "cli", route: "claude-code", available: true)
        await settings.choose(access: cli)
        #expect(settings.draftKey.isEmpty)
        #expect(!settings.replacingKey)
        // Even if draftKey were non-empty on CLI, Test must not save it.
        settings.draftKey = "sk-should-not-save"
        await settings.testOrSaveKey()
        #expect(core.calls("set_ai_key").isEmpty)
    }

    @Test func failedModelsListShowsReasonAndSetTextTargetsCapturedProvider() async {
        let orig = core.handler
        core.handler = { method, params in
            if method == "ai_models" {
                return CoreClient.RPCError(code: -32000, message: "unreachable", data: ["reason": "ai_unreachable", "system_text": "connection refused"])
            }
            return orig(method, params)
        }
        await settings.load()
        #expect(settings.models == nil)
        #expect(settings.modelsError == L("The AI provider cannot be reached: %@", "connection refused"))
        // Explicit provider ID targets that provider even if another is active.
        core.handler = orig
        await settings.setText(provider: "ollama", "url", "http://nas.example:11434")
        #expect(written().last == "ollama.url=http://nas.example:11434")
        // Cleanup clears draftKey, replacingKey and pendingEdits.
        settings.draftKey = "sk-transient"
        settings.replacingKey = true
        settings.pendingEdits["ollama.url"] = ("ollama", "url", "http://half-typed")
        settings.cleanup()
        #expect(settings.draftKey.isEmpty && !settings.replacingKey && settings.pendingEdits.isEmpty)
    }

    @Test func finishConfiguringFlushesPendingEditsBeforeTestingAndCancelDiscardsThem() async {
        state.provider = "openai-compatible"
        await settings.load()
        settings.configuring = true
        // Cancel (Escape) discards pending edits without calling config_set_ai.
        settings.pendingEdits["openai-compatible.url"] = ("openai-compatible", "url", "http://abandoned")
        settings.cancelConfiguring()
        #expect(!settings.configuring && settings.pendingEdits.isEmpty)
        #expect(!written().contains("openai-compatible.url=http://abandoned"))

        // Done flushes pending text edits BEFORE saving the key and testing.
        settings.configuring = true
        settings.pendingEdits["openai-compatible.url"] = ("openai-compatible", "url", "https://api.example/v1")
        settings.draftKey = "sk-new-key-9999"
        await settings.finishConfiguring()
        #expect(!settings.configuring && settings.pendingEdits.isEmpty)
        #expect(written().contains("openai-compatible.url=https://api.example/v1"))
        #expect(settings.testResult != nil)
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
