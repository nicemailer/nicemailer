import Foundation
import Testing
@testable import NiceMailer

/// The confirmation of a mail an AI agent asks to send (`SendConfirmation`,
/// `docs/mcp.md`, "Sending"): what the window shows, as pure functions, and
/// the model against a fake core that keeps the requests as the real one
/// does: read at the start of a session and at each event, decided by
/// `confirm_send`, a request decided elsewhere dropped. No window is opened
/// and no notification posted: the hooks record them.
@MainActor
struct SendConfirmationTests {
    /// The requests of the fake core, and the decisions it was given.
    final class State {
        var pending: [[String: Any]] = []
        var closed: Set<Int> = []
    }

    let state = State()
    let core: FakeCore
    let model = AppModel()
    let editor: FakeEditor
    /// What the model asked to show and to announce, in order.
    final class Shown {
        var windows: [[Int]] = []
        var announced: [Int] = []
    }

    let shown = Shown()

    static func request(_ id: Int, subject: String = "Devis", to: String = "alice@example.org",
                        strangers: [String] = ["alice@example.org"]) -> [String: Any] {
        var draft = Fixture.draft(replyTo: 10, body: "Bonjour,\n\nVoici le devis.")
        draft["subject"] = subject
        draft["to"] = [["addr": to, "name": "Alice Martin"]]
        draft["state"] = "awaiting_confirmation"
        draft["attachments"] = [["id": 5, "filename": "devis.pdf", "mime_type": "application/pdf", "size": 2048,
                                 "origin": "/Users/someone/Documents/devis.pdf"]]
        return ["request_id": id, "created": 1_800_000_000, "expires": 1_800_003_600, "account": "perso",
                "draft": draft, "never_written": strangers]
    }

    init() {
        let state = self.state
        core = FakeCore { method, params in
            switch method {
            case "list_pending_confirmations":
                return ["items": state.pending, "as_of": ["epoch": "e_test", "seq": 1]]
            case "confirm_send":
                let id = params["request_id"] as? Int ?? 0
                if state.closed.contains(id) {
                    return CoreClient.RPCError(code: 1003, message: "this request to send was already decided (expired)",
                                               data: ["reason": "send_request_closed", "state": "expired"])
                }
                state.closed.insert(id)
                state.pending.removeAll { $0["request_id"] as? Int == id }
                return ["request_id": id, "draft_id": 901, "outcome": (params["accept"] as? Bool ?? false) ? "sent" : "refused",
                        "created": 1_800_000_000, "expires": 1_800_003_600]
            case "cancel_send":
                return Fixture.draft(replyTo: 10, body: "Bonjour,\n\nVoici le devis.")
            default:
                return Fixture.answer(method, params)
            }
        }
        let shown = self.shown
        editor = FakeEditor(model: model)
        model.presentSendConfirmations = { shown.windows.append($0.map(\.id)) }
        model.announceSendConfirmations = { shown.announced += $0.map(\.id) }
        model.openFile = { _ in }
    }

    // MARK: What the window shows

    @Test func theStrangersAreMarkedWhateverTheCase() throws {
        let data = try JSONSerialization.data(withJSONObject: Self.request(7, to: "Alice@Example.org"))
        let c = try CoreClient.decoder.decode(SendConfirmation.self, from: data)
        let rows = SendConfirmationText.recipients(c)
        #expect(rows.count == 1)
        #expect(rows[0].text == "Alice Martin <Alice@Example.org>")
        #expect(rows[0].stranger)
        #expect(SendConfirmationText.from(c).hasSuffix("· perso"))
    }

    @Test func aFileShowsItsSizeAndWhereItCameFrom() throws {
        let data = try JSONSerialization.data(withJSONObject: Self.request(7))
        let c = try CoreClient.decoder.decode(SendConfirmation.self, from: data)
        let a = SendConfirmationText.attachment(c.draft.attachments[0])
        #expect(a.name.hasPrefix("devis.pdf · "))
        #expect(a.origin == "/Users/someone/Documents/devis.pdf")
    }

    @Test func aFormattedBodyIsShownAsItsText() throws {
        var r = Self.request(7)
        var d = r["draft"] as! [String: Any]
        d["body"] = "<style>p{color:red}</style><p>Bonjour <strong>Alice</strong> &amp; Bob<img src=\"https://tracker.example/p.png\"></p><script>evil()</script>"
        d["body_format"] = "html"
        r["draft"] = d
        let c = try CoreClient.decoder.decode(SendConfirmation.self, from: JSONSerialization.data(withJSONObject: r))
        let body = SendConfirmationText.body(c)
        #expect(body == "Bonjour Alice & Bob")
        #expect(!body.contains("<"))
        #expect(!body.contains("evil"))
        #expect(!body.contains("color:red"))
        #expect(SendConfirmationText.title(c) == "Devis")

        // When the core provides `body_text`, it is used directly.
        r["body_text"] = "Texte du noyau"
        let cWithText = try CoreClient.decoder.decode(SendConfirmation.self, from: JSONSerialization.data(withJSONObject: r))
        #expect(SendConfirmationText.body(cWithText) == "Texte du noyau")
    }

    // MARK: The model

    @Test func theRequestsWaitingAreShownAtTheStartAndAnnounced() async {
        state.pending = [Self.request(7)]
        await model.attach(core)
        #expect(model.sendConfirmations.map(\.id) == [7])
        // A first event sets the position of the events.
        model.handle(CoreClient.Event(method: "AccountChanged", epoch: "e_test", seq: 1, params: [:]))
        #expect(shown.windows.last == [7])
        #expect(shown.announced == [7])
        // A second request: announced alone, both shown.
        state.pending.append(Self.request(8, subject: "Planning"))
        model.handle(CoreClient.Event(method: "SendConfirmationRequested", epoch: "e_test", seq: 2, params: ["request_id": .int(8)]))
        #expect(await eventually { self.model.sendConfirmations.count == 2 })
        #expect(shown.windows.last == [7, 8])
        #expect(shown.announced == [7, 8])
    }

    @Test func aDecisionGoesToTheCoreAndClosesTheWindow() async throws {
        state.pending = [Self.request(7), Self.request(8)]
        await model.attach(core)
        let first = try #require(model.sendConfirmations.first)
        await model.decideSend(first, accept: true)
        let sent = core.calls("confirm_send")
        #expect(sent.count == 1)
        #expect(sent.first?["request_id"] as? Int == 7)
        #expect(sent.first?["accept"] as? Bool == true)
        #expect(model.sendConfirmations.map(\.id) == [8])
        #expect(shown.windows.last == [8])
        #expect(model.flash?.contains("z") == true)
        // Pressing `z` cancels the confirmed sending during the undo delay.
        #expect(model.undoStack.last?.cancelSend == first.draft.id)
        #expect(model.sending[first.draft.id] == first.draft.subject)
        await model.undoLast()
        let cancelled = core.calls("cancel_send")
        #expect(cancelled.count == 1)
        #expect(cancelled.first?["id"] as? Int == first.draft.id)
        let second = try #require(model.sendConfirmations.first)
        await model.decideSend(second, accept: false)
        #expect(core.calls("confirm_send").last?["accept"] as? Bool == false)
        #expect(model.sendConfirmations.isEmpty)
        #expect(shown.windows.last == [])
    }

    @Test func aRequestDecidedMeanwhileIsDroppedAndSaid() async throws {
        state.pending = [Self.request(7)]
        await model.attach(core)
        let c = try #require(model.sendConfirmations.first)
        // Expired in the core before the click.
        state.closed.insert(7)
        state.pending = []
        await model.decideSend(c, accept: true)
        #expect(model.sendConfirmations.isEmpty)
        #expect(model.sendConfirmationErrors[7] == nil)
        #expect(model.flash != nil)
    }

    @Test func aResolvedEventClosesTheWindow() async {
        state.pending = [Self.request(7)]
        await model.attach(core)
        state.pending = []
        // Even after missed events (a gap), the list is read again.
        model.handle(CoreClient.Event(method: "SendConfirmationResolved", epoch: "e_test", seq: 5,
                                      params: ["request_id": .int(7), "outcome": .string("expired")]))
        #expect(await eventually { self.model.sendConfirmations.isEmpty })
        #expect(shown.windows.last == [])
    }

    @Test func aReplyAwaitingTheUsersDecisionIsNotOpened() async {
        let flash = AppModel.composeErrorFlash(CoreClient.RPCError(
            code: 1013, message: "an AI agent asked to send this draft", data: ["reason": "draft_awaiting_confirmation"]))
        #expect(flash != AppModel.composeErrorFlash(CoreClient.RPCError(code: 1013, message: "being sent")))
    }
}
