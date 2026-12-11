import AppKit
import SwiftUI
import UserNotifications

// The confirmation of a mail an AI agent asks to send
// (`specifications/mcp.md`, sections 6 and 17; `docs/mcp.md`, "Sending").
//
// An agent's `send_draft` sends nothing: the core freezes the draft and
// announces `SendConfirmationRequested`. The app reads the requests
// waiting (`list_pending_confirmations`) and shows each in a window of its
// own, the mail as it would leave; only the app may answer
// (`confirm_send`). The window never takes the keyboard by itself, and its
// buttons have no key: a key typed for another window decides nothing.

/// A request to send waiting for the user (`ConfirmationView` of the
/// contract): the draft as it would leave, the key of the account that
/// sends it, and the recipients the user never wrote to.
struct SendConfirmation: Decodable, Identifiable, Equatable {
    let requestId: Int
    let created: Int
    let expires: Int
    let account: String
    let draft: DraftView
    /// Plain text of a formatted (`html`) draft, produced offline by the core
    /// (`mail_html::to_text`): never handed to WebKit.
    var bodyText: String? = nil
    let neverWritten: [String]

    /// Swift note: `Identifiable` asks for an `id`; SwiftUI's `ForEach` and
    /// the windows below key on it.
    var id: Int { requestId }
}

struct SendConfirmationList: Decodable {
    let items: [SendConfirmation]
}

/// The answer of `confirm_send` (`SendRequestView`): what became of the
/// request.
struct SendRequestOutcome: Decodable {
    let requestId: Int
    let outcome: String
}

/// What the window shows, as pure functions of the request (tested alone).
enum SendConfirmationText {
    /// One recipient line: its field, the address as shown, and whether the
    /// user never wrote to it (marked in the window).
    struct Recipient: Equatable {
        let field: String
        let text: String
        let stranger: Bool
    }

    /// The recipients, To then Cc then Bcc, each marked when the user never
    /// wrote to it (`never_written`, compared without case as the core
    /// compares addresses).
    static func recipients(_ c: SendConfirmation) -> [Recipient] {
        let strangers = Set(c.neverWritten.map { $0.lowercased() })
        func rows(_ list: [AddressView], _ field: String) -> [Recipient] {
            list.map { a in
                Recipient(field: field, text: a.name.map { "\($0) <\(a.addr)>" } ?? a.addr,
                          stranger: strangers.contains(a.addr.lowercased()))
            }
        }
        return rows(c.draft.to, L("To")) + rows(c.draft.cc, L("Cc")) + rows(c.draft.bcc, L("Bcc"))
    }

    /// The sender line: the account's key, then the address.
    static func from(_ c: SendConfirmation) -> String {
        let addr = c.draft.from.name.map { "\($0) <\(c.draft.from.addr)>" } ?? c.draft.from.addr
        return c.account.isEmpty ? addr : "\(addr) · \(c.account)"
    }

    /// An attachment: its name and size, then where the agent took it from.
    static func attachment(_ a: DraftAttachmentView) -> (name: String, origin: String?) {
        let size = ByteCountFormatter.string(fromByteCount: Int64(a.size), countStyle: .file)
        return ("\(a.filename) · \(size)", a.origin)
    }

    /// The body shown in the confirmation window: prefers `bodyText` produced
    /// offline by the core for formatted drafts, otherwise converts locally
    /// without WebKit so no remote image or resource is ever fetched before
    /// the user decides.
    static func body(_ c: SendConfirmation) -> String {
        if let text = c.bodyText { return text }
        return body(c.draft)
    }

    /// Pure-Swift fallback for a formatted draft when `body_text` is absent
    /// (older core or unit test): drops tags and scripts/styles offline,
    /// never invoking WebKit (`NSAttributedString(.html)` would load remote
    /// resources and block the main thread).
    static func body(_ d: DraftView) -> String {
        guard d.bodyFormat == "html" else { return d.body }
        return stripHTML(d.body)
    }

    /// Minimal offline HTML-to-text stripper: removes `<script>`/`<style>`
    /// blocks, turns block-closing tags and `<br>` into line breaks, strips
    /// remaining tags, and decodes common HTML entities.
    static func stripHTML(_ html: String) -> String {
        var s = html
        let patterns: [(String, String)] = [
            (#"(?is)<(script|style)\b[^>]*>.*?</\1>"#, ""),
            (#"(?i)<br\s*/?>"#, "\n"),
            (#"(?i)</(p|div|li|tr|blockquote|h[1-6])>"#, "\n"),
            (#"<[^>]+>"#, ""),
        ]
        for (pattern, replacement) in patterns {
            s = s.replacingOccurrences(of: pattern, with: replacement, options: .regularExpression)
        }
        return decodeEntities(s).trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func decodeEntities(_ text: String) -> String {
        guard text.contains("&") else { return text }
        var out = text
        let named: [(String, String)] = [
            ("&nbsp;", " "),
            ("&lt;", "<"),
            ("&gt;", ">"),
            ("&quot;", "\""),
            ("&#39;", "'"),
            ("&apos;", "'"),
        ]
        // Decode numeric entities (`&#123;`, `&#x1F;`) first, and `&amp;` last
        // so `&amp;lt;` becomes `&lt;` rather than `<`.
        if let rx = try? NSRegularExpression(pattern: #"&#(?:x([0-9a-fA-F]+)|([0-9]+));"#) {
            let ns = out as NSString
            let matches = rx.matches(in: out, range: NSRange(location: 0, length: ns.length))
            for m in matches.reversed() {
                let code: UInt32? = if m.range(at: 1).location != NSNotFound {
                    UInt32(ns.substring(with: m.range(at: 1)), radix: 16)
                } else {
                    UInt32(ns.substring(with: m.range(at: 2)), radix: 10)
                }
                if let code, let scalar = UnicodeScalar(code), let range = Range(m.range, in: out) {
                    out.replaceSubrange(range, with: String(scalar))
                }
            }
        }
        for (entity, value) in named {
            out = out.replacingOccurrences(of: entity, with: value)
        }
        return out.replacingOccurrences(of: "&amp;", with: "&")
    }

    /// The title of the window: the subject, or "(no subject)".
    static func title(_ c: SendConfirmation) -> String {
        c.draft.subject.isEmpty ? L("(no subject)") : c.draft.subject
    }

    /// The sentence of the status bar once the user decided.
    static func decided(_ outcome: String) -> String {
        switch outcome {
        case "sent": return L("Mail of the AI agent sent · z cancels it during the delay")
        case "refused": return L("Mail of the AI agent refused: it stays in Drafts")
        case "expired": return L("Too late: the request of the AI agent expired, the mail stays in Drafts")
        default: return L("The mail of the AI agent could not be sent: it stays in Drafts")
        }
    }
}

extension AppModel {
    /// Reads the requests waiting (`list_pending_confirmations`) and shows
    /// a window for each new one; closes those decided elsewhere or
    /// expired. At the start of a session and at each event of a request.
    func loadSendConfirmations() async {
        guard let core else { return }
        sendConfirmationsGeneration += 1
        let generation = sendConfirmationsGeneration
        // An older core, or a fake one, leaves the list as it was.
        guard let r: SendConfirmationList = try? await core.call("list_pending_confirmations") else { return }
        guard generation == sendConfirmationsGeneration else { return }
        let known = Set(sendConfirmations.map(\.id))
        sendConfirmations = r.items
        let new = r.items.filter { !known.contains($0.id) }
        if !new.isEmpty { (announceSendConfirmations ?? postNotifications)(new) }
        showSendConfirmations(sendConfirmations)
    }

    /// `SendConfirmationRequested`, `SendConfirmationResolved`: the list
    /// read again (it holds the mail as the core froze it).
    func sendConfirmationEvent(_ params: [String: JSONValue]) {
        Task { await loadSendConfirmations() }
    }

    /// The user's decision, from the window: sent (after the undo delay)
    /// or refused. The window closes whatever the outcome, which the status
    /// bar says; an error keeps it open, with the reason.
    func decideSend(_ c: SendConfirmation, accept: Bool) async {
        guard let core else { return }
        sendConfirmationErrors[c.id] = nil
        do {
            let r: SendRequestOutcome = try await core.call("confirm_send", ["request_id": c.requestId, "accept": accept])
            if r.outcome == "sent" {
                // Record the sending on `sending` and `undoStack` just like a
                // send from the composer (`AppModel+Compose.swift`), so `z`
                // cancels it during the undo delay and `DraftSent` /
                // `SendFailed` clear it.
                sending[c.draft.id] = c.draft.subject
                pushUndo(UndoStep(tokens: [], label: L("sending of the reply"), cancelSend: c.draft.id))
            }
            flash = SendConfirmationText.decided(r.outcome)
            sendConfirmations.removeAll { $0.id == c.id }
            showSendConfirmations(sendConfirmations)
        } catch let e as CoreClient.RPCError where e.reason == "send_request_closed" {
            // Decided meanwhile (expired, or answered from another copy of
            // the window): the list says what is left.
            flash = CoreReason.text(e)
            await loadSendConfirmations()
        } catch {
            sendConfirmationErrors[c.id] = error.localizedDescription
        }
    }

    /// A macOS notification for each new request, when the app is not in
    /// front: the window may be behind another app's. Not in UI script
    /// mode, nor outside a bundle (`swift run`), where the system has no
    /// app to notify for: recorded instead.
    private func postNotifications(_ new: [SendConfirmation]) {
        let titles = new.map { SendConfirmationText.title($0) }
        if UIScript.isActive || Bundle.main.bundleIdentifier == nil {
            UIScript.notifications += titles
            return
        }
        guard !NSApp.isActive else { return }
        let center = UNUserNotificationCenter.current()
        Task {
            // Swift note: `try?` drops the error of a refusal; the window
            // is shown anyway.
            guard (try? await center.requestAuthorization(options: [.alert, .sound])) == true else { return }
            for (c, title) in zip(new, titles) {
                let content = UNMutableNotificationContent()
                content.title = L("An AI agent asks to send a mail")
                content.body = title
                content.sound = .default
                try? await center.add(UNNotificationRequest(identifier: "send-request-\(c.requestId)", content: content, trigger: nil))
            }
        }
    }

    private func showSendConfirmations(_ list: [SendConfirmation]) {
        if let present = presentSendConfirmations {
            present(list)
        } else {
            SendConfirmationWindows.shared.show(list, model: self)
        }
    }
}

/// The windows of the requests, one each, opened without taking the
/// keyboard (`orderFrontRegardless`, never `makeKey`): a key typed in the
/// main window, or in another app, keeps going there.
@MainActor
final class SendConfirmationWindows {
    static let shared = SendConfirmationWindows()

    private var windows: [Int: NSWindow] = [:]
    private var slots: [Int: Int] = [:]

    /// The window of the oldest request still open, for the UI scenarios.
    var first: NSWindow? { windows.keys.min().flatMap { windows[$0] } }
    var count: Int { windows.count }

    /// Opens the window of each request not shown yet, closes those no
    /// longer listed.
    func show(_ list: [SendConfirmation], model: AppModel) {
        let ids = Set(list.map(\.id))
        for (id, w) in windows where !ids.contains(id) {
            w.close()
            windows[id] = nil
            slots[id] = nil
        }
        for c in list where windows[c.id] == nil {
            let used = Set(slots.values)
            let slot = (0...).first { !used.contains($0) } ?? 0
            let w = Self.makeWindow(for: c, model: model, cascadeIndex: slot)
            windows[c.id] = w
            slots[c.id] = slot
        }
    }

    private static func makeWindow(for c: SendConfirmation, model: AppModel, cascadeIndex: Int) -> NSWindow {
        let host = NSHostingView(rootView: SendConfirmationView(confirmation: c).environment(model))
        if UIScript.isActive {
            // Out of sight and transparent, like the scenario's main window
            // (`UIScript.openWindow`).
            let w = ScriptWindow(contentRect: NSRect(x: -34_000, y: -30_000, width: 560, height: 620),
                                 styleMask: [.borderless], backing: .buffered, defer: false)
            w.contentView = host
            w.isReleasedWhenClosed = false
            w.alphaValue = 0
            w.orderFrontRegardless()
            return w
        }
        // A panel that becomes key only if a view needs the keyboard (it
        // has none): clicking its buttons never moves the keys to it. No
        // close button: closed without a decision, the request would wait
        // unseen until it expires; Refuse is the way to say no.
        let w = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 560, height: 620),
                        styleMask: [.titled, .resizable, .utilityWindow, .nonactivatingPanel],
                        backing: .buffered, defer: false)
        w.becomesKeyOnlyIfNeeded = true
        w.hidesOnDeactivate = false
        w.level = .floating
        w.title = L("An AI agent asks to send a mail")
        w.contentView = host
        w.isReleasedWhenClosed = false
        w.center()
        // Cascade multiple concurrent requests (at most 3) so they do not
        // hide directly behind one another.
        if cascadeIndex > 0 {
            let shift = CGFloat(cascadeIndex) * 24
            w.setFrameOrigin(NSPoint(x: w.frame.origin.x + shift, y: w.frame.origin.y - shift))
        }
        w.orderFrontRegardless()
        return w
    }
}

/// The mail as it would leave, and the two buttons. No keyboard shortcut,
/// not even Return: only a click decides.
struct SendConfirmationView: View {
    let confirmation: SendConfirmation
    /// Precomputed once at creation so SwiftUI re-renders never re-strip HTML.
    private let bodyText: String
    @Environment(AppModel.self) private var model
    @State private var deciding = false

    init(confirmation: SendConfirmation) {
        self.confirmation = confirmation
        self.bodyText = SendConfirmationText.body(confirmation)
    }

    var body: some View {
        let c = confirmation
        VStack(alignment: .leading, spacing: 10) {
            Text(L("An AI agent asks to send this mail. Nothing leaves unless you click Send."))
                .font(.headline)
            // Keep the mail headers, body and attachments in one scrollable
            // area so a long recipient or attachment list can never crush the
            // body or push Refuse / Send out of sight.
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 4) {
                        GridRow {
                            Text(L("From")).foregroundStyle(.secondary)
                            Text(SendConfirmationText.from(c)).textSelection(.enabled)
                        }
                        ForEach(Array(SendConfirmationText.recipients(c).enumerated()), id: \.offset) { _, r in
                            GridRow {
                                Text(r.field).foregroundStyle(.secondary)
                                HStack(spacing: 6) {
                                    Text(r.text).textSelection(.enabled)
                                    if r.stranger {
                                        Text(L("never written to"))
                                            .font(.caption.bold())
                                            .foregroundStyle(.white)
                                            .padding(.horizontal, 5)
                                            .background(Capsule().fill(Color.red))
                                    }
                                }
                            }
                        }
                        GridRow {
                            Text(L("Subject")).foregroundStyle(.secondary)
                            Text(SendConfirmationText.title(c)).bold().textSelection(.enabled)
                        }
                    }
                    Text(bodyText)
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, minHeight: 120, alignment: .topLeading)
                        .padding(8)
                        .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .textBackgroundColor)))
                    if !c.draft.attachments.isEmpty {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(L("Attachments")).foregroundStyle(.secondary)
                            ForEach(c.draft.attachments, id: \.id) { a in
                                let shown = SendConfirmationText.attachment(a)
                                Text(shown.name)
                                if let origin = shown.origin {
                                    Text(origin).font(.caption).foregroundStyle(.secondary).textSelection(.enabled)
                                }
                            }
                        }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            if let error = model.sendConfirmationErrors[c.id] {
                Text(error).foregroundStyle(.red)
            }
            HStack {
                Text(L("Asked at %@ · expires at %@", Self.time(c.created), Self.time(c.expires)))
                    .font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button(L("Refuse")) { decide(accept: false) }
                    .disabled(deciding)
                    .uiTarget("confirm-refuse-\(c.id)")
                Button(L("Send")) { decide(accept: true) }
                    .disabled(deciding)
                    .uiTarget("confirm-send-\(c.id)")
            }
        }
        .padding(16)
        .frame(minWidth: 480, minHeight: 420)
        // The window's own background, in light and dark: a borderless
        // window (the UI scenarios') draws none.
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private func decide(accept: Bool) {
        deciding = true
        Task {
            await model.decideSend(confirmation, accept: accept)
            deciding = false
        }
    }

    private static func time(_ t: Int) -> String {
        Date(timeIntervalSince1970: TimeInterval(t)).formatted(date: .omitted, time: .shortened)
    }
}
