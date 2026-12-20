import AppKit
import SwiftUI

// The AI tab of the Preferences (`specifications/ui.md`, "Préférences";
// `specifications/ia.md`, section 3), in two parts: the AI NiceMailer calls
// (the switch, the provider in use and its state, the prompts folder), then
// the outside agents that read the mailbox (`AgentsSections`). The setting
// up of the provider, seldom changed, is in a sheet (`AIProviderSheet`):
// its access and connection, a test, the model of each level, and what the
// provider does with the mail.
//
// Everything goes through the core: `ai_status` reads, `config_set_ai`
// writes `config.toml` (the app never writes the file itself), and
// `AiStatusChanged` says when to read again, a change made by hand in the
// file included.

// MARK: - What the core says

/// `ai_status`, as the tab reads it.
struct AIStatus: Decodable, Equatable {
    var enabled: Bool
    var provider: String
    var access: String?
    var route: String
    var models: AIModels
    var ready: Bool
    var reason: String?
    var reasonCode: String?
    var reasonWhy: CoreWhy?
    var version: String?
    var subscription: String?
    var providers: [AIProviderInfo]
    var promptsDir: String

    /// The provider in use, as listed.
    var active: AIProviderInfo? { providers.first { $0.id == provider } }
}

/// The model of each level (`ia.md`, section 3, "Modèle"). Swift note:
/// `default` is a keyword; written in backquotes it can name a property.
struct AIModels: Decodable, Equatable {
    var fast: String?
    var `default`: String?
    var high: String?
}

/// An access of a provider: `cli` (the subscription) or `api` (a key), and
/// whether this version runs it.
struct AIAccessInfo: Decodable, Equatable {
    var access: String
    var route: String
    var available: Bool
}

/// One provider of `ai_status`, with its settings.
struct AIProviderInfo: Decodable, Equatable, Identifiable {
    var id: String
    var accesses: [AIAccessInfo]
    var access: String?
    var available: Bool
    var path: String?
    var url: String?
    var name: String?
    var context: Int?
    var models: AIModels
    var defaultModels: AIModels
    var keySaved: Bool
    var keyHint: String?
    /// Whether it could be used as it is set, were it chosen (its key
    /// saved, its binary found, a model chosen): the mark of the list.
    /// Swift note: optional, so that an answer of an older core, without
    /// the field, still decodes.
    var configured: Bool?
}

/// `ai_models`: the models a provider offers, or its models by default
/// when it could not be asked (`defaults`).
struct AIModelList: Decodable, Equatable {
    struct Model: Decodable, Equatable, Hashable {
        var id: String
        var name: String?
    }
    var models: [Model]
    var defaults: Bool
}

// MARK: - The model of the tab

/// The AI settings as the tab shows them, and the changes it asks the core
/// for. Each change is applied at once, as in the Mac's own settings: there
/// is no "Save" button.
@Observable
@MainActor
final class AISettings {
    private(set) var status: AIStatus?
    /// Why the last change was refused, in the user's language.
    private(set) var error: String?
    /// The result of "Test", until the provider or its access changes.
    private(set) var testResult: TestResult?
    private(set) var testing = false
    /// The models of the provider in use, for the menus next to the model
    /// fields; `nil` until read, and when they cannot be.
    private(set) var models: AIModelList?
    /// Why the provider's model list could not be fetched (`ui.md`, "Modèles").
    private(set) var modelsError: String?
    /// The API key being typed, not saved yet: the field and "Test" share
    /// it, so that "Test" saves it first. Never written anywhere but to the
    /// core, by `saveKey`.
    var draftKey = ""
    /// "Replace…" shows the field again over a saved key.
    var replacingKey = false
    /// The sheet "Configure…" is open.
    var configuring = false
    /// Unsubmitted edits in `CommittedField`s inside the provider sheet,
    /// keyed by `"<provider>.<key>"`. Flushed explicitly by
    /// `finishConfiguring()` before `storeKey` / `test()` so there is no
    /// race with `.onDisappear`, and discarded by `cancelConfiguring()` /
    /// `cleanup()` so Escape never saves half-typed text.
    @ObservationIgnored var pendingEdits: [String: (provider: String, key: String, value: String)] = [:]
    /// The prompts folder opened, in UI script mode (no Finder there).
    private(set) var openedPromptsFolder: String?

    /// Monotonic counters so slow responses from a previous provider or test
    /// never overwrite newer state after the user switched tabs or providers.
    private var loadGeneration = 0
    private var testGeneration = 0
    private var modelsGeneration = 0
    /// Fingerprint of the settings that affect `ai_models`, avoiding duplicate
    /// network calls when unrelated fields (`enabled`, `models.*`, `name`) change.
    private var lastModelsKey: String?

    enum TestResult: Equatable {
        case ready(String)
        case failed(String)
    }

    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
    }

    var loaded: Bool { status != nil }

    private static func modelsKey(_ s: AIStatus?) -> String? {
        guard let p = s?.active else { return nil }
        return "\(p.id)|\(p.access ?? "")|\(p.url ?? "")|\(p.keySaved)"
    }

    func load(forceModels: Bool = false) async {
        loadGeneration += 1
        let gen = loadGeneration
        do {
            let s: AIStatus = try await client.call("ai_status")
            guard gen == loadGeneration else { return }
            // The provider was changed elsewhere (the CLI, config.toml by
            // hand): the last test says nothing of it any more.
            if let old = status, old.active != s.active { testResult = nil }
            status = s
        } catch {
            guard gen == loadGeneration else { return }
            self.error = AccountSetup.message(error)
        }
        let key = Self.modelsKey(status)
        if forceModels || key != lastModelsKey {
            await loadModels()
        }
    }

    /// The models of the provider in use (`ai_models`), asked to it when it
    /// can be: read again when the provider, its access, its address or its
    /// key changes. A provider that cannot be reached leaves the menu empty
    /// and explains why: the field still takes any model (`ui.md`, "Modèles").
    func loadModels() async {
        guard let p = status?.provider else { return }
        let key = Self.modelsKey(status)
        modelsGeneration += 1
        let gen = modelsGeneration
        do {
            let list: AIModelList = try await client.call("ai_models", ["provider": p])
            // The answer of another provider, chosen meanwhile, is dropped.
            guard gen == modelsGeneration, status?.provider == p else { return }
            models = list
            modelsError = nil
            lastModelsKey = key
        } catch {
            guard gen == modelsGeneration, status?.provider == p else { return }
            models = nil
            modelsError = AccountSetup.message(error)
            lastModelsKey = key
        }
    }

    /// Writes settings: each a key under `[ai]` and its value, `nil` for
    /// the default (the key is then removed from the file).
    func set(_ changes: [(key: String, value: Any?)]) async {
        // Swift note: `NSNull()` is how a JSON `null` is written in the
        // dictionaries sent to the core.
        let list: [[String: Any]] = changes.map { ["key": $0.key, "value": $0.value ?? NSNull()] }
        do {
            status = try await client.call("config_set_ai", ["changes": list])
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    func setEnabled(_ on: Bool) async {
        await set([("enabled", on)])
    }

    /// Makes `provider` the one in use; its settings, and the others', are
    /// kept. A provider this version does not run is not chosen.
    func choose(provider: AIProviderInfo) async {
        guard Self.isAvailable(provider), provider.id != status?.provider else { return }
        testGeneration += 1
        testing = false
        testResult = nil
        // A key typed for the other provider is not this one's.
        draftKey = ""
        replacingKey = false
        models = nil
        modelsError = nil
        lastModelsKey = nil
        await set([("provider", provider.id)])
        await loadModels()
    }

    /// The access of the provider in use: `cli` or `api`.
    func choose(access: AIAccessInfo) async {
        guard access.available, let p = status?.active, p.access != access.access else { return }
        testGeneration += 1
        testing = false
        testResult = nil
        // Switching access (e.g. API key -> Subscription) drops any unsaved key
        // so clicking Test on CLI never saves an abandoned API key.
        draftKey = ""
        replacingKey = false
        pendingEdits.removeAll()
        modelsError = nil
        lastModelsKey = nil
        await set([("\(p.id).access", access.access)])
        await loadModels()
    }

    /// A text setting of a provider (`path`, `url`, `name`, `models.fast`,
    /// `models.default`, `models.high`): empty goes back to the default.
    /// Passing `provider` explicitly keeps a field losing focus during a
    /// provider switch from writing into the newly chosen provider.
    func setText(provider providerId: String? = nil, _ key: String, _ text: String) async {
        let targetId = providerId ?? status?.provider
        guard let id = targetId, let p = status?.providers.first(where: { $0.id == id }) else { return }
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard value != (Self.text(of: key, in: p) ?? "") else { return }
        testGeneration += 1
        testing = false
        testResult = nil
        await set([("\(p.id).\(key)", value.isEmpty ? nil : value)])
        if key == "url", status?.provider == p.id {
            lastModelsKey = nil
            await loadModels()
        }
    }

    /// Saves the API key of the provider in use in the Keychain, through
    /// the core (`set_ai_key`): the app never keeps it, and never gets it
    /// back. Then tests it, as the spec asks (`ui.md`, "Préférences").
    /// Returns whether it was saved, for the field to forget what it holds.
    @discardableResult
    func saveKey(_ key: String) async -> Bool {
        guard await storeKey(key) else { return false }
        await test()
        await loadModels()
        return true
    }

    /// The first half of `saveKey`: the key given to the core, not tested.
    private func storeKey(_ key: String) async -> Bool {
        guard let p = status?.active, !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        do {
            status = try await client.call("set_ai_key", ["provider": p.id, "key": key])
            error = nil
            // Forget the plaintext key immediately once the core has saved it,
            // before starting the slower test and model list network calls.
            draftKey = ""
            replacingKey = false
        } catch {
            self.error = AccountSetup.message(error)
            return false
        }
        testGeneration += 1
        testing = false
        testResult = nil
        lastModelsKey = nil
        return true
    }

    /// "Done" in the sheet: any unsubmitted text edits are saved first, then
    /// a key typed but not sent is saved, so that closing never loses them
    /// and the test that follows runs against the new settings. The sheet
    /// closes as soon as the core has the key; the test that follows, slower,
    /// shows its result in the tab. A key the core refuses keeps the sheet
    /// open, with the reason.
    func finishConfiguring() async {
        let edits = Array(pendingEdits.values)
        pendingEdits.removeAll()
        for e in edits {
            await setText(provider: e.provider, e.key, e.value)
        }
        let typed = !draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        guard typed, status?.active.map(Self.takesKey) == true else { return cancelConfiguring() }
        guard await storeKey(draftKey) else { return }
        configuring = false
        await test()
        await loadModels()
    }

    /// Escape in the sheet: closed, a key or text field half typed forgotten.
    /// Changes already committed stay applied.
    func cancelConfiguring() {
        draftKey = ""
        replacingKey = false
        pendingEdits.removeAll()
        configuring = false
    }

    /// "Test", and Return in the key's field: the key typed is saved first
    /// (which tests it); without one, the provider is tested as it is set.
    func testOrSaveKey() async {
        guard !testing else { return }
        let hasDraft = !draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        if hasDraft, status?.active.map(Self.takesKey) == true {
            _ = await saveKey(draftKey)
        } else {
            await test()
        }
    }

    /// Removes the API key of the provider in use from the Keychain.
    func removeKey() async {
        guard let p = status?.active else { return }
        testGeneration += 1
        testing = false
        testResult = nil
        lastModelsKey = nil
        do {
            status = try await client.call("set_ai_key", ["provider": p.id, "key": NSNull()])
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
        await loadModels()
    }

    /// Asks the provider whether it answers, without sending anything of
    /// the user's (`ai_status` with `check`).
    func test() async {
        testGeneration += 1
        let gen = testGeneration
        let expectedProvider = status?.provider
        let expectedAccess = status?.access
        testing = true
        defer { if gen == testGeneration { testing = false } }
        do {
            let s: AIStatus = try await client.call("ai_status", ["check": true])
            // Drop stale test results if the user switched providers/settings meanwhile.
            guard gen == testGeneration,
                  expectedProvider == nil || status?.provider == expectedProvider,
                  expectedAccess == nil || status?.access == expectedAccess
            else { return }
            status = s
            testResult = Self.testResult(s)
        } catch {
            guard gen == testGeneration else { return }
            testResult = .failed(AccountSetup.message(error))
        }
    }

    /// Clears transient secrets and invalidates in-flight probes when the tab
    /// disappears or Preferences closes.
    func cleanup() {
        configuring = false
        draftKey = ""
        replacingKey = false
        pendingEdits.removeAll()
        testGeneration += 1
        modelsGeneration += 1
        loadGeneration += 1
        testing = false
    }

    /// Opens the user's prompts folder in the Finder. The core prepares it
    /// first (`ai_prompts_dir`): created when missing, and given the example
    /// prompts the first time (accept or decline what a mail asks for), for
    /// the user to adopt them and write others.
    func openPromptsFolder() async {
        struct Prepared: Decodable { var path: String }
        do {
            let d: Prepared = try await client.call("ai_prompts_dir")
            if UIScript.isActive {
                // A scenario never brings the Finder to the front.
                openedPromptsFolder = d.path
                return
            }
            client.openExternally(URL(fileURLWithPath: d.path, isDirectory: true))
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    // MARK: Pure functions, tested apart

    /// The value of a text setting of `p`, as written in the file.
    nonisolated static func text(of key: String, in p: AIProviderInfo) -> String? {
        switch key {
        case "path": p.path
        case "url": p.url
        case "name": p.name
        case "models.fast": p.models.fast
        case "models.default": p.models.default
        case "models.high": p.models.high
        default: nil
        }
    }

    /// Whether "Test" is shown: once there is something to test. A provider
    /// reached by a key needs one, saved or typed; the others (a CLI,
    /// Ollama, a compatible server, whose key is optional) are always
    /// tested as they are set.
    nonisolated static func showsTest(_ p: AIProviderInfo, draftKey: String) -> Bool {
        guard takesKey(p), p.id != "openai-compatible" else { return true }
        return p.keySaved || !draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// The accesses offered as a choice: those this version runs. A single
    /// one is no choice and shows no row, unless the settings name an
    /// access no longer offered, which must stay changeable.
    nonisolated static func accessRows(_ p: AIProviderInfo) -> [AIAccessInfo] {
        let offered = p.accesses.filter(\.available)
        let chosenOffered = offered.contains { $0.access == p.access }
        return offered.count > 1 || (!chosenOffered && !offered.isEmpty) ? offered : []
    }

    /// A row of the menu of providers: its name and whether it is
    /// configured.
    nonisolated static func choiceLabel(_ p: AIProviderInfo) -> String {
        let state = p.configured == true ? L("configured") : L("not configured")
        return "\(name(p)) — \(state)"
    }

    /// The mark before a row of the menu: filled when the provider is
    /// configured.
    nonisolated static func choiceSymbol(_ p: AIProviderInfo) -> String {
        p.configured == true ? "checkmark.circle.fill" : "circle.dashed"
    }

    /// Whether this version runs the provider by at least one access.
    nonisolated static func isAvailable(_ p: AIProviderInfo) -> Bool {
        p.accesses.isEmpty ? p.available : p.accesses.contains(where: \.available)
    }

    /// The provider's name as the user knows it: OpenAI is "ChatGPT"; an
    /// OpenAI-compatible server has the name the user gave it.
    nonisolated static func name(_ p: AIProviderInfo) -> String {
        switch p.id {
        case "claude": "Claude"
        case "openai": "ChatGPT"
        case "gemini": "Gemini"
        case "mistral": "Mistral"
        case "ollama": "Ollama"
        default: (p.name?.isEmpty == false ? p.name : nil) ?? L("OpenAI-compatible")
        }
    }

    /// Whether `url` sends mail in clear text to another machine: `http`
    /// to a host that is not this Mac. The core says the same
    /// (`nm_engine::config::ai_url_in_clear`); the tab says it under the
    /// field as soon as the address is there.
    nonisolated static func inClear(_ url: String) -> Bool {
        let lower = url.trimmingCharacters(in: .whitespaces).lowercased()
        guard lower.hasPrefix("http://") else { return false }
        return !isLocal(lower)
    }

    /// Whether `url` names this Mac: `localhost`, `127.x.x.x`, `::1`.
    nonisolated static func isLocal(_ url: String) -> Bool {
        var rest = url.lowercased()
        for scheme in ["http://", "https://"] where rest.hasPrefix(scheme) {
            rest.removeFirst(scheme.count)
        }
        let authority = rest.split(whereSeparator: { "/?#".contains($0) }).first.map(String.init) ?? ""
        let host: String
        if authority.hasPrefix("[") {
            host = String(authority.dropFirst().prefix { $0 != "]" })
        } else {
            host = String(authority.prefix { $0 != ":" })
        }
        if host == "localhost" || host == "::1" { return true }
        let parts = host.split(separator: ".")
        return parts.count == 4 && parts[0] == "127" && parts.allSatisfy { UInt8($0) != nil }
    }

    /// What the provider does with what is sent, in one neutral sentence
    /// (`ui.md`, "Préférences", "Données"). Checked against the providers'
    /// terms at each version.
    nonisolated static func privacy(_ p: AIProviderInfo) -> String {
        switch p.id {
        case "claude": L("What you send goes to Anthropic, under the terms of your Claude plan or of your API account.")
        case "openai": L("What you send goes to OpenAI, under the terms of your ChatGPT plan or of your API account.")
        // Google's terms of 23 March 2026, "Unpaid Services": content used to
        // improve its products, read by reviewers; not in the European
        // Economic Area, Switzerland and the United Kingdom, where the terms
        // of the paid services apply to all.
        case "gemini": L("What you send goes to Google. With a free API key, outside the European Economic Area, Switzerland and the UK, Google may use it to improve its products, and people may read it.")
        case "mistral": L("What you send goes to Mistral AI, under the terms of your API account.")
        default:
            isLocal(p.url ?? "") ? L("Mail stays on this Mac.") : L("Mail goes to the server at this address, under its own terms.")
        }
    }

    /// Whether the provider in use, as set, is reached with an API key: the
    /// key access of Claude, ChatGPT and Gemini, Mistral, and an
    /// OpenAI-compatible server (which may ask for none).
    nonisolated static func takesKey(_ p: AIProviderInfo) -> Bool {
        p.id == "openai-compatible" || p.access == "api"
    }

    /// The line that says a key is saved: its last four characters when
    /// the core gives them.
    nonisolated static func keyLine(_ p: AIProviderInfo) -> String {
        if let h = p.keyHint, !h.isEmpty { return L("Key saved · …%@", h) }
        return L("Key saved")
    }

    /// The page where the provider gives keys.
    nonisolated static func keysURL(_ p: AIProviderInfo) -> URL? {
        switch p.id {
        case "claude": URL(string: "https://console.anthropic.com/settings/keys")
        case "openai": URL(string: "https://platform.openai.com/api-keys")
        case "gemini": URL(string: "https://aistudio.google.com/apikey")
        case "mistral": URL(string: "https://console.mistral.ai/api-keys")
        default: nil
        }
    }

    /// The page of the provider's terms, for the link under the sentence.
    nonisolated static func termsURL(_ p: AIProviderInfo) -> URL? {
        switch p.id {
        case "claude": URL(string: "https://www.anthropic.com/legal/privacy")
        case "openai": URL(string: "https://openai.com/policies/")
        case "gemini": URL(string: "https://aistudio.google.com/docs/terms")
        case "mistral": URL(string: "https://mistral.ai/terms")
        default: nil
        }
    }

    /// The line of the tab under the provider: the result of the last test,
    /// else whether the provider is set up, else what is missing. Never
    /// "Ready" without a test: the tab does not ask the provider anything
    /// when it opens. `ok`: nothing to do.
    nonisolated static func summary(_ s: AIStatus, test: TestResult?) -> (text: String, ok: Bool) {
        switch test {
        case .ready(let t): return (t, true)
        case .failed(let t): return (t, false)
        case nil: break
        }
        // Off, the core gives that as the only reason: whether the provider
        // itself is set up is then in `configured`.
        let off = s.reasonCode == "ai_disabled"
        if s.ready || (off && s.active?.configured == true) {
            let access: String? = switch s.active?.access {
            case "cli": L("Subscription")
            case "api": L("API key")
            default: nil
            }
            return ([L("Configured"), access].compactMap { $0 }.joined(separator: " · "), true)
        }
        return ((off ? nil : reasonText(s)) ?? L("Not configured yet"), false)
    }

    /// Why a run cannot start, in the user's language: the sentence of the
    /// reason, else the core's English text.
    nonisolated static func reasonText(_ s: AIStatus) -> String? {
        guard !s.ready else { return nil }
        return CoreReason.text(why: s.reasonWhy?.values, message: s.reason)
    }

    /// The line "Test" shows.
    nonisolated static func testResult(_ s: AIStatus) -> TestResult {
        // Ready but off: the provider answers, the switch is what stops.
        if s.ready || s.reasonCode == "ai_disabled" {
            // Avoid a double prefix when the version already starts with the
            // route name (e.g. Ollama sends `version = "Ollama 0.12.3"`).
            let versionText = s.version.map { v in
                v.lowercased().hasPrefix(s.route.lowercased()) ? v : "\(s.route) \(v)"
            }
            let about = [versionText, s.subscription].compactMap { $0 }
            return .ready(about.isEmpty ? L("Ready") : L("Ready · %@", about.joined(separator: ", ")))
        }
        return .failed(reasonText(s) ?? L("Not ready"))
    }
}

// MARK: - The view

/// The tab. Built like the accounts' pages: a grouped form of the Mac's
/// standard controls.
struct AIPane: View {
    @Environment(AppModel.self) private var model
    @State private var settings: AISettings
    @State private var agents: AgentsSettings

    init(client: any CoreCalling) {
        _settings = State(initialValue: AISettings(client: client))
        _agents = State(initialValue: AgentsSettings(client: client))
    }

    var body: some View {
        Group {
            // In UI script mode the sheet takes the tab's place, in the
            // window the script clicks in (a sheet is a window of its own,
            // out of its reach). Not over the tab, as the other sheets are:
            // the script would scroll the form underneath.
            if UIScript.isActive, settings.configuring {
                AIProviderSheet(settings: settings)
            } else {
                form
            }
        }
        // Two tasks, side by side: the state of Claude Desktop is asked to
        // a helper process, which must not delay the provider.
        .task {
            await settings.load()
            UIScript.preferencesAIOpened(settings)
        }
        .task {
            await agents.load()
            UIScript.preferencesAgentsOpened(agents)
        }
        // A setting changed elsewhere (the CLI, config.toml by hand): read
        // again.
        .onChange(of: model.aiSettingsRevision) { Task { await settings.load() } }
        .onDisappear { settings.cleanup() }
        .sheet(isPresented: UIScript.isActive ? .constant(false) : $settings.configuring) {
            AIProviderSheet(settings: settings)
        }
    }

    private var form: some View {
        Form {
            if let s = settings.status {
                aiSection(s)
            } else if let e = settings.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled)
            } else {
                Text(L("Connecting to the core…")).foregroundStyle(.secondary)
            }
            // Below and apart: the switch above does not stop the agents.
            AgentsSections(settings: agents)
        }
        .formStyle(.grouped)
    }

    /// The AI NiceMailer calls: the switch, the provider in use and whether
    /// it is set up, the prompts.
    private func aiSection(_ s: AIStatus) -> some View {
        Section(L("AI in NiceMailer")) {
            VStack(alignment: .leading, spacing: 4) {
                // Swift note: `Binding(get:set:)` makes a two-way link from two
                // closures: the toggle reads the core's state and writes
                // through the core, never a copy of its own.
                Toggle(L("Use AI in NiceMailer"), isOn: Binding(get: { s.enabled }, set: { on in Task { await settings.setEnabled(on) } }))
                    .toggleStyle(.checkbox)
                    .uiTarget("prefs-ai-enabled")
                Text(L("Nothing is sent without your action: each call starts from a command you run."))
                    .font(.callout).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let e = settings.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled)
            }
            providerPicker(s)
            summaryRow(s)
            if let url = s.active?.url, AISettings.inClear(url) {
                ClearTextWarning()
            }
            LabeledContent(L("Prompts")) {
                Button(L("Open the Prompts Folder")) { Task { await settings.openPromptsFolder() } }
                    .uiTarget("prefs-ai-prompts")
            }
        }
    }

    /// The provider in use, chosen in one pop-up menu whose rows say
    /// whether each provider is configured.
    private func providerPicker(_ s: AIStatus) -> some View {
        // Swift note: the binding reads the core's provider and asks the
        // core to change it; the menu never holds a value of its own.
        Picker(L("Provider"), selection: Binding(get: { s.provider }, set: { id in
            if let p = s.providers.first(where: { $0.id == id }) { Task { await settings.choose(provider: p) } }
        })) {
            ForEach(s.providers) { p in
                Label(AISettings.choiceLabel(p), systemImage: AISettings.choiceSymbol(p))
                    .tag(p.id)
            }
        }
        .pickerStyle(.menu)
        .help(L("You can set up several providers, each with its own key: they are all kept, but only the one chosen here is used."))
        .uiPicker("prefs-ai-provider", titles: s.providers.map(AISettings.choiceLabel)) { i in
            Task { await settings.choose(provider: s.providers[i]) }
        }
    }

    /// Whether the provider in use is set up, and the way to its sheet.
    private func summaryRow(_ s: AIStatus) -> some View {
        let summary = AISettings.summary(s, test: settings.testResult)
        return HStack {
            Label {
                Text(summary.text).foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            } icon: {
                Image(systemName: summary.ok ? "checkmark.circle" : "exclamationmark.triangle")
                    .foregroundStyle(summary.ok ? .green : .orange)
            }
            if settings.testing { ProgressView().controlSize(.small) }
            Spacer()
            Button(L("Configure…")) { settings.configuring = true }
                .disabled(s.active == nil)
                .uiTarget("prefs-ai-configure")
        }
    }
}

/// The address in use sends mail in clear text: said in the tab and under
/// the address, as long as it is so (`ia.md`, section 3).
private struct ClearTextWarning: View {
    var body: some View {
        Label(L("Mail will go over the network in clear text."), systemImage: "exclamationmark.triangle")
            .foregroundStyle(.orange)
    }
}

/// "Configure…": the setting up of the provider in use, in the order it is
/// done: its connection, the test, then the models. Each change is applied
/// at once, so the sheet has "Done" and no "Cancel".
struct AIProviderSheet: View {
    let settings: AISettings

    var body: some View {
        VStack(spacing: 0) {
            if let s = settings.status, let p = s.active {
                Text(L("Configure %@", AISettings.name(p)))
                    .font(.headline)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20)
                    .padding(.top, 16)
                Form {
                    connectionSection(s, p)
                    modelsSection(p)
                    dataSection(p)
                }
                .formStyle(.grouped)
            }
            Divider()
            HStack {
                // The tab's own line for errors is behind the sheet.
                if let e = settings.error {
                    Text(e).font(.callout).foregroundStyle(.red).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                // Not the default button: Return in a field sends the field,
                // it does not close the sheet.
                Button(L("Done")) { Task { await settings.finishConfiguring() } }
                    .uiTarget("prefs-ai-done")
            }
            .padding(12)
        }
        .frame(width: 600, height: 500)
        // Escape closes without saving a key half typed. SwiftUI note: a
        // shortcut needs a button; this one is there for its key only.
        .background {
            Button("") { settings.cancelConfiguring() }
                .keyboardShortcut(.cancelAction)
                .opacity(0)
                .accessibilityHidden(true)
        }
    }

    @ViewBuilder
    private func connectionSection(_ s: AIStatus, _ p: AIProviderInfo) -> some View {
        Section(L("Connection")) {
            ForEach(AISettings.accessRows(p), id: \.access) { a in
                RadioRow(selected: a.access == p.access, enabled: true) {
                    Text(a.access == "cli" ? L("Subscription, through its command-line tool") : L("API key"))
                } action: {
                    Task { await settings.choose(access: a) }
                }
                .uiTarget("prefs-ai-access-\(a.access)")
            }
            let pid = p.id
            if p.access == "cli", p.available {
                HStack {
                    CommittedField(label: L("Program"), prompt: L("Found automatically"), value: p.path ?? "", target: "prefs-ai-path",
                                   settings: settings, provider: pid, settingKey: "path")
                    .id(pid)
                    Button(L("Choose…")) { choosePath() }
                        .uiTarget("prefs-ai-path-choose")
                }
            }
            if AISettings.takesKey(p) {
                KeyRows(provider: p, settings: settings)
            }
            if p.id == "openai-compatible" {
                CommittedField(label: L("Name"), prompt: L("OpenAI-compatible"), value: p.name ?? "", target: "prefs-ai-name",
                               settings: settings, provider: pid, settingKey: "name")
                .id(pid)
            }
            if p.id == "ollama" || p.id == "openai-compatible" {
                CommittedField(label: L("Address"), prompt: p.id == "ollama" ? "http://localhost:11434" : "http://localhost:1234/v1",
                               value: p.url ?? "", target: "prefs-ai-url",
                               settings: settings, provider: pid, settingKey: "url")
                .id(pid)
                if AISettings.inClear(p.url ?? "") { ClearTextWarning() }
            }
            if AISettings.showsTest(p, draftKey: settings.draftKey) {
                testRow(s)
            }
        }
    }

    private func modelsSection(_ p: AIProviderInfo) -> some View {
        let pid = p.id
        return Section {
            CommittedField(label: L("Fast"), prompt: p.defaultModels.fast ?? p.models.default ?? L("The standard model"),
                           value: p.models.fast ?? "", target: "prefs-ai-model-fast", choices: settings.models?.models ?? [],
                           settings: settings, provider: pid, settingKey: "models.fast")
            .id(pid)
            CommittedField(label: L("Standard"), prompt: p.defaultModels.default ?? L("Required"),
                           value: p.models.default ?? "", target: "prefs-ai-model-default", choices: settings.models?.models ?? [],
                           settings: settings, provider: pid, settingKey: "models.default")
            .id(pid)
            CommittedField(label: L("Powerful"), prompt: p.defaultModels.high ?? p.models.default ?? L("The standard model"),
                           value: p.models.high ?? "", target: "prefs-ai-model-high", choices: settings.models?.models ?? [],
                           settings: settings, provider: pid, settingKey: "models.high")
            .id(pid)
            if let err = settings.modelsError {
                Text(err).font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
        } header: {
            Text(L("Models"))
        } footer: {
            Text(L("Fast sorts the Quarantine; Powerful serves the prompts that ask for it; Standard does the rest. Left empty, the provider’s default."))
                .font(.callout).foregroundStyle(.secondary)
                .multilineTextAlignment(.leading)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func testRow(_ s: AIStatus) -> some View {
        HStack {
            Button(L("Test")) { Task { await settings.testOrSaveKey() } }
                .disabled(settings.testing)
                .uiTarget("prefs-ai-test")
            if settings.testing { ProgressView().controlSize(.small) }
            switch settings.testResult {
            case .ready(let t): Label(t, systemImage: "checkmark.circle").foregroundStyle(.green)
            case .failed(let t): Label(t, systemImage: "xmark.circle").foregroundStyle(.red)
            case nil:
                // While a key is being typed, why it is not ready is
                // what the test will tell.
                if let r = AISettings.reasonText(s), s.reasonCode != "ai_disabled",
                   settings.draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    Text(r).foregroundStyle(.secondary)
                }
            }
        }
    }

    private func dataSection(_ p: AIProviderInfo) -> some View {
        Section(L("Your data")) {
            Text(AISettings.privacy(p)).fixedSize(horizontal: false, vertical: true)
            if let url = AISettings.termsURL(p) {
                Link(L("Read the provider’s terms"), destination: url)
            }
        }
    }

    /// The binary of the CLI, chosen in an open panel.
    private func choosePath() {
        guard !UIScript.isActive else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            let pid = settings.status?.provider
            Task { await settings.setText(provider: pid, "path", url.path) }
        }
    }
}

/// The API key of the provider in use: a secure field until one is saved,
/// then only its last four characters, with Replace and Remove. The key
/// typed is sent to the core on Return and forgotten by the field.
private struct KeyRows: View {
    let provider: AIProviderInfo
    // Swift note: `@Bindable` gives bindings (`$settings.draftKey`) to the
    // properties of an `@Observable` object the view did not create.
    @Bindable var settings: AISettings

    var body: some View {
        if provider.keySaved && !settings.replacingKey {
            LabeledContent(L("API key")) {
                HStack {
                    Text(AISettings.keyLine(provider)).foregroundStyle(.secondary)
                    Button(L("Replace…")) { settings.replacingKey = true }
                        .uiTarget("prefs-ai-key-replace")
                    Button(L("Remove")) { Task { await settings.removeKey() } }
                        .uiTarget("prefs-ai-key-remove")
                }
            }
        } else {
            LabeledContent(provider.id == "openai-compatible" ? L("API key, if the server asks for one") : L("API key")) {
                // Swift note: `SecureField` shows dots and keeps the text out
                // of the pasteboard history. The bordered style makes it
                // look like a field to type in, which the plain field of a
                // grouped form, aligned to the right without a frame, did
                // not.
                HStack {
                    SecureField(L("API key"), text: $settings.draftKey, prompt: Text(L("Paste the key, then press Return")))
                        .textFieldStyle(.roundedBorder)
                        .labelsHidden()
                        .frame(minWidth: 300)
                        .onSubmit { Task { await settings.testOrSaveKey() } }
                        .uiTarget("prefs-ai-key")
                    if provider.keySaved && settings.replacingKey {
                        Button(L("Cancel")) {
                            settings.draftKey = ""
                            settings.replacingKey = false
                        }
                        .uiTarget("prefs-ai-key-cancel")
                    }
                }
            }
            if let url = AISettings.keysURL(provider) {
                Link(L("Get a key"), destination: url)
            }
        }
    }
}

/// One choice of a list, drawn as a radio button: each row is its own
/// view, so a UI script can click it (a standard radio group is one view).
private struct RadioRow<Label: View>: View {
    let selected: Bool
    let enabled: Bool
    @ViewBuilder let label: () -> Label
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: selected ? "largecircle.fill.circle" : "circle")
                    .foregroundStyle(selected ? Color.accentColor : .secondary)
                label()
                Spacer()
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A text field whose value is sent when Return is pressed or the field is
/// left, not at each key: the core writes `config.toml` at each change.
private struct CommittedField: View {
    let label: String
    let prompt: String
    let value: String
    let target: String
    /// The models a menu next to the field offers (`ai_models`); none: no
    /// menu. The field still takes a model not listed.
    var choices: [AIModelList.Model] = []
    let settings: AISettings
    let provider: String
    let settingKey: String
    @State private var text = ""
    @FocusState private var focused: Bool

    private var editKey: String { "\(provider).\(settingKey)" }

    private func send(_ current: String) {
        settings.pendingEdits.removeValue(forKey: editKey)
        Task { await settings.setText(provider: provider, settingKey, current) }
    }

    var body: some View {
        if choices.isEmpty {
            field
        } else {
            LabeledContent(label) {
                HStack(spacing: 4) {
                    field.labelsHidden()
                    // Swift note: a `Menu` with the borderless style is the
                    // small pop-down arrow of a combo box.
                    Menu {
                        ForEach(choices, id: \.self) { m in
                            Button(m.name.map { "\($0) (\(m.id))" } ?? m.id) {
                                text = m.id
                                send(m.id)
                            }
                        }
                    } label: {
                        Image(systemName: "chevron.down")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .accessibilityLabel(L("Models"))
                    .uiTarget("\(target)-menu")
                }
            }
        }
    }

    private var field: some View {
        TextField(label, text: $text, prompt: Text(verbatim: prompt))
            .focused($focused)
            .onSubmit { send(text) }
            // Left without Return: sent too.
            .onChange(of: focused) { _, now in if !now { send(text) } }
            // The core's value, at first and when it changes elsewhere.
            .onAppear { text = value }
            .onChange(of: value) { _, v in
                text = v
                settings.pendingEdits.removeValue(forKey: editKey)
            }
            // Track unsubmitted typing so "Done" flushes it before testing
            // and Escape drops it cleanly without racing `.onDisappear`.
            .onChange(of: text) { _, t in
                if t != value {
                    settings.pendingEdits[editKey] = (provider, settingKey, t)
                } else {
                    settings.pendingEdits.removeValue(forKey: editKey)
                }
            }
            .uiTarget(target)
    }
}
