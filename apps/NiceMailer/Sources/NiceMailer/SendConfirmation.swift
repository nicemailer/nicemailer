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

    /// The text of a formatted draft is its HTML: shown as text, the tags
    /// dropped, so that the user reads what the recipient reads.
    static func body(_ d: DraftView) -> String {
        guard d.bodyFormat == "html" else { return d.body }
        let data = Data(d.body.utf8)
        let text = try? NSAttributedString(data: data, options: [.documentType: NSAttributedString.DocumentType.html,
                                                                 .characterEncoding: String.Encoding.utf8.rawValue],
                                           documentAttributes: nil).string
        return text ?? d.body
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
        }
        for c in list where windows[c.id] == nil {
            let w = Self.makeWindow(for: c, model: model)
            windows[c.id] = w
        }
    }

    private static func makeWindow(for c: SendConfirmation, model: AppModel) -> NSWindow {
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
        w.orderFrontRegardless()
        return w
    }
}

/// The mail as it would leave, and the two buttons. No keyboard shortcut,
/// not even Return: only a click decides.
struct SendConfirmationView: View {
    let confirmation: SendConfirmation
    @Environment(AppModel.self) private var model
    @State private var deciding = false

    var body: some View {
        let c = confirmation
        VStack(alignment: .leading, spacing: 10) {
            Text(L("An AI agent asks to send this mail. Nothing leaves unless you click Send."))
                .font(.headline)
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
            ScrollView {
                Text(SendConfirmationText.body(c.draft))
                    .font(.system(.body, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(8)
            }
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
