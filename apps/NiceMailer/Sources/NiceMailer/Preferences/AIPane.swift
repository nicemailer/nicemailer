import AppKit
import SwiftUI

// The AI tab of the Preferences (`specifications/ui.md`, "Préférences";
// `specifications/ia.md`, section 3): the switch, the provider, its access
// and connection, the model of each level, a test, what the provider does
// with the mail, and the prompts folder.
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
    var reasonWhy: TextMap?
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

/// A JSON object whose values are read as text: the `why` of a reason,
/// whose values may be strings, numbers or lists (`CoreReason`).
struct TextMap: Decodable, Equatable {
    var values: [String: String]

    init(_ values: [String: String]) { self.values = values }

    /// Swift note: a type decodes itself by hand when the JSON does not
    /// fit plain properties; here each value is tried as each kind in turn.
    init(from decoder: Decoder) throws {
        struct Key: CodingKey {
            var stringValue: String
            var intValue: Int? { nil }
            init(stringValue: String) { self.stringValue = stringValue }
            init?(intValue: Int) { nil }
        }
        let c = try decoder.container(keyedBy: Key.self)
        var out: [String: String] = [:]
        for k in c.allKeys {
            if let s = try? c.decode(String.self, forKey: k) { out[k.stringValue] = s }
            else if let n = try? c.decode(Int.self, forKey: k) { out[k.stringValue] = String(n) }
            else if let b = try? c.decode(Bool.self, forKey: k) { out[k.stringValue] = String(b) }
            else if let l = try? c.decode([String].self, forKey: k) { out[k.stringValue] = l.joined(separator: ", ") }
        }
        values = out
    }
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
    /// The API key being typed, not saved yet: the field and "Test" share
    /// it, so that "Test" saves it first. Never written anywhere but to the
    /// core, by `saveKey`.
    var draftKey = ""
    /// "Replace…" shows the field again over a saved key.
    var replacingKey = false
    /// The prompts folder opened, in UI script mode (no Finder there).
    private(set) var openedPromptsFolder: String?

    enum TestResult: Equatable {
        case ready(String)
        case failed(String)
    }

    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
    }

    var loaded: Bool { status != nil }

    func load() async {
        do {
            status = try await client.call("ai_status")
        } catch {
            self.error = AccountSetup.message(error)
        }
        await loadModels()
    }

    /// The models of the provider in use (`ai_models`), asked to it when it
    /// can be: read again when the provider, its access or its key changes.
    /// A provider that cannot be reached leaves the menu empty: the field
    /// still takes any model.
    func loadModels() async {
        guard let p = status?.provider else { return }
        do {
            let list: AIModelList = try await client.call("ai_models", ["provider": p])
            // The answer of another provider, chosen meanwhile, is dropped.
            if status?.provider == p { models = list }
        } catch {
            models = nil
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
        testResult = nil
        // A key typed for the other provider is not this one's.
        draftKey = ""
        replacingKey = false
        models = nil
        await set([("provider", provider.id)])
        await loadModels()
    }

    /// The access of the provider in use: `cli` or `api`.
    func choose(access: AIAccessInfo) async {
        guard access.available, let p = status?.active, p.access != access.access else { return }
        testResult = nil
        await set([("\(p.id).access", access.access)])
        await loadModels()
    }

    /// A text setting of the provider in use (`path`, `url`, `name`,
    /// `models.fast`, `models.default`): empty goes back to the default.
    func setText(_ key: String, _ text: String) async {
        guard let p = status?.active else { return }
        let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard value != (Self.text(of: key, in: p) ?? "") else { return }
        testResult = nil
        await set([("\(p.id).\(key)", value.isEmpty ? nil : value)])
    }

    /// Saves the API key of the provider in use in the Keychain, through
    /// the core (`set_ai_key`): the app never keeps it, and never gets it
    /// back. Then tests it, as the spec asks (`ui.md`, "Préférences").
    /// Returns whether it was saved, for the field to forget what it holds.
    @discardableResult
    func saveKey(_ key: String) async -> Bool {
        guard let p = status?.active, !key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
        do {
            status = try await client.call("set_ai_key", ["provider": p.id, "key": key])
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
            return false
        }
        await test()
        await loadModels()
        return true
    }

    /// "Test", and Return in the key's field: the key typed is saved first
    /// (which tests it); without one, the provider is tested as it is set.
    func testOrSaveKey() async {
        if draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            await test()
        } else if await saveKey(draftKey) {
            draftKey = ""
            replacingKey = false
        }
    }

    /// Removes the API key of the provider in use from the Keychain.
    func removeKey() async {
        guard let p = status?.active else { return }
        testResult = nil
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
        testing = true
        defer { testing = false }
        do {
            let s: AIStatus = try await client.call("ai_status", ["check": true])
            status = s
            testResult = Self.testResult(s)
        } catch {
            testResult = .failed(AccountSetup.message(error))
        }
    }

    /// Opens the user's prompts folder in the Finder. The core prepares it
    /// first (`ai_prompts_dir`): created when missing, with the example
    /// prompts in it (accept or decline what a mail asks for), for the user
    /// to adopt them and write others.
    func openPromptsFolder() async {
        struct Prepared: Decodable { var path: String; var created: Bool }
        do {
            let d: Prepared = try await client.call("ai_prompts_dir")
            if UIScript.isActive {
                // A scenario never brings the Finder to the front.
                openedPromptsFolder = d.path
                return
            }
            NSWorkspace.shared.open(URL(fileURLWithPath: d.path, isDirectory: true))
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
        default: p.name ?? L("OpenAI-compatible")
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
            let about = [s.version.map { "\(s.route) \($0)" }, s.subscription].compactMap { $0 }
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

    init(client: any CoreCalling) {
        _settings = State(initialValue: AISettings(client: client))
    }

    var body: some View {
        Form {
            if let s = settings.status {
                switchSection(s)
                providerSection(s)
                if let p = s.active {
                    // In the order of the setting up: the provider, its key,
                    // the test, then the models.
                    connectionSection(s, p)
                    if AISettings.showsTest(p, draftKey: settings.draftKey) {
                        testSection(s)
                    }
                    modelsSection(p)
                    dataSection(p)
                }
                promptsSection
            } else if let e = settings.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled)
            } else {
                Text(L("Connecting to the core…")).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .task {
            await settings.load()
            UIScript.preferencesAIOpened(settings)
        }
        // A setting changed elsewhere (the CLI, config.toml by hand): read
        // again.
        .onChange(of: model.aiSettingsRevision) { Task { await settings.load() } }
    }

    private func switchSection(_ s: AIStatus) -> some View {
        Section {
            // Swift note: `Binding(get:set:)` makes a two-way link from two
            // closures: the toggle reads the core's state and writes
            // through the core, never a copy of its own.
            Toggle(L("Use AI"), isOn: Binding(get: { s.enabled }, set: { on in Task { await settings.setEnabled(on) } }))
                .toggleStyle(.checkbox)
                .uiTarget("prefs-ai-enabled")
            Text(L("Nothing is sent without your action: each call starts from a command you run."))
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            if let e = settings.error {
                Text(e).foregroundStyle(.red).textSelection(.enabled)
            }
        }
    }

    /// The provider in use, chosen in one pop-up menu whose rows say
    /// whether each provider is configured; then why only one is in use.
    private func providerSection(_ s: AIStatus) -> some View {
        Section {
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
            .uiPicker("prefs-ai-provider", titles: s.providers.map(AISettings.choiceLabel)) { i in
                Task { await settings.choose(provider: s.providers[i]) }
            }
            Text(L("You can set up several providers, each with its own key: they are all kept, but only the one chosen here is used."))
                .font(.callout).foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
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
            if p.access == "cli" {
                CommittedField(label: L("Program"), prompt: L("Found automatically"), value: p.path ?? "", target: "prefs-ai-path") {
                    await settings.setText("path", $0)
                }
                Button(L("Choose…")) { choosePath() }
            }
            if AISettings.takesKey(p) {
                KeyRows(provider: p, settings: settings)
            }
            if p.id == "openai-compatible" {
                CommittedField(label: L("Name"), prompt: L("OpenAI-compatible"), value: p.name ?? "", target: "prefs-ai-name") {
                    await settings.setText("name", $0)
                }
            }
            if p.id == "ollama" || p.id == "openai-compatible" {
                CommittedField(label: L("Address"), prompt: p.id == "ollama" ? "http://localhost:11434" : "http://localhost:1234/v1",
                               value: p.url ?? "", target: "prefs-ai-url") {
                    await settings.setText("url", $0)
                }
                if AISettings.inClear(p.url ?? "") {
                    Label(L("Mail will go over the network in clear text."), systemImage: "exclamationmark.triangle")
                        .foregroundStyle(.orange)
                }
            }
        }
    }

    private func modelsSection(_ p: AIProviderInfo) -> some View {
        Section {
            CommittedField(label: L("Fast"), prompt: p.defaultModels.fast ?? p.models.default ?? L("The standard model"),
                           value: p.models.fast ?? "", target: "prefs-ai-model-fast", choices: settings.models?.models ?? []) {
                await settings.setText("models.fast", $0)
            }
            CommittedField(label: L("Standard"), prompt: p.defaultModels.default ?? L("Required"),
                           value: p.models.default ?? "", target: "prefs-ai-model-default", choices: settings.models?.models ?? []) {
                await settings.setText("models.default", $0)
            }
            CommittedField(label: L("Powerful"), prompt: p.defaultModels.high ?? p.models.default ?? L("The standard model"),
                           value: p.models.high ?? "", target: "prefs-ai-model-high", choices: settings.models?.models ?? []) {
                await settings.setText("models.high", $0)
            }
        } header: {
            Text(L("Models"))
        } footer: {
            Text(L("Fast sorts the Quarantine; Powerful serves the prompts that ask for it; Standard does the rest. Left empty, the provider’s default."))
                .font(.callout).foregroundStyle(.secondary)
        }
    }

    private func testSection(_ s: AIStatus) -> some View {
        Section {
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
    }

    private func dataSection(_ p: AIProviderInfo) -> some View {
        Section(L("Your data")) {
            Text(AISettings.privacy(p)).fixedSize(horizontal: false, vertical: true)
            if let url = AISettings.termsURL(p) {
                Link(L("Read the provider’s terms"), destination: url)
            }
        }
    }

    private var promptsSection: some View {
        Section(L("Prompts")) {
            Button(L("Open the Prompts Folder")) { Task { await settings.openPromptsFolder() } }
                .uiTarget("prefs-ai-prompts")
        }
    }

    /// The binary of the CLI, chosen in an open panel.
    private func choosePath() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            Task { await settings.setText("path", url.path) }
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
                SecureField("", text: $settings.draftKey, prompt: Text(L("Paste the key, then press Return")))
                    .textFieldStyle(.roundedBorder)
                    .labelsHidden()
                    .frame(minWidth: 300)
                    .onSubmit { Task { await settings.testOrSaveKey() } }
                    .uiTarget("prefs-ai-key")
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
    let commit: (String) async -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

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
                                Task { await commit(m.id) }
                            }
                        }
                    } label: {
                        Image(systemName: "chevron.down")
                    }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .accessibilityLabel(L("Models"))
                }
            }
        }
    }

    private var field: some View {
        TextField(label, text: $text, prompt: Text(verbatim: prompt))
            .focused($focused)
            .onSubmit { Task { await commit(text) } }
            // Left without Return: sent too.
            .onChange(of: focused) { _, now in if !now { Task { await commit(text) } } }
            // The core's value, at first and when it changes elsewhere.
            .onAppear { text = value }
            .onChange(of: value) { _, v in text = v }
            .uiTarget(target)
    }
}
