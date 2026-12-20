import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// A draft in a conversation (`DraftMarks`; `docs/thread-display.md`,
/// "Drafts in a conversation"): its badge before the header, its actions
/// under it, in both readers; the mark of the list; and the actions run
/// against `FakeCore`: Continue, Discard, and Return on the draft.
@MainActor
struct DraftMarksTests {
    let core = FakeCore(handler: DraftMarksTests.answer)
    let model = AppModel()
    let controller: InterfaceController

    init() async {
        model.openFile = { _ in }
        let defaults = TestDefaults.make()
        controller = InterfaceController(model: model, defaults: defaults, textSize: TextSize())
        controller.pasteboard = NSPasteboard(name: NSPasteboard.Name("NiceMailerTests-\(UUID().uuidString)"))
        await model.attach(core)
        _ = await eventually { model.openThread?.messages.count == 2 }
    }

    /// Thread 1: Alice writes (10), the user's reply waits in Drafts (11).
    /// `prepare_draft` on the copy in Drafts gives back its draft, 901.
    static func answer(_ method: String, _ params: [String: Any]) -> Any {
        switch method {
        case "get_thread":
            var thread = Fixture.threadView(1)
            var received = (thread["messages"] as! [[String: Any]])[0]
            received["id"] = 10
            var draft = received
            draft["id"] = 11
            draft["folder_role"] = "drafts"
            draft["from_addr"] = "me@example.org"
            draft["body_text"] = "Merci, à jeudi."
            thread["messages"] = [received, draft]
            return thread
        case "prepare_draft" where params["reply_to"] as? Int == 11:
            return ["draft": Fixture.draft(replyTo: 10, body: "Merci, à jeudi."), "reused": true]
        default:
            return Fixture.answer(method, params)
        }
    }

    static func message(_ id: Int, role: String, byAgent: Bool? = nil, expanded: Bool = true) -> MessageView {
        var m = MessageView(
            id: id, folderId: 1, folderRole: role, subject: "S", fromName: "Me", fromAddr: "me@x.example",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_000 + id, bodyText: "Bonjour",
            isSeen: true, isFlagged: false, isAnswered: false, hasAttachments: false, authResult: "unknown",
            bodyHtml: nil, hasRemoteContent: false, fromBodyFormat: nil,
            segments: [SegmentView(kind: "text", text: "Bonjour", depth: 0, hidden: false, inThread: false)],
            onlyQuotes: false, noText: false, expanded: expanded, showRecipients: false, attachments: [])
        m.draftByAgent = byAgent
        return m
    }

    func blocks(_ messages: [MessageView]) -> [ThreadDisplay.Block] {
        ThreadDisplay.blocks(ThreadView(id: 1, subject: "S", messages: messages, asOf: Position(epoch: "e", seq: 0)), .init())
    }

    // MARK: - The marks

    @Test func aDraftHasItsBadgeBeforeItsHeaderAndItsActionsUnderIt() {
        let b = blocks([Self.message(1, role: "inbox"), Self.message(2, role: "drafts")])
        // The received mail: neither.
        #expect(!b.contains { if case .draftBadge(1, _) = $0 { true } else { false } })
        // The draft: the badge right before its header, the actions after.
        let badge = b.firstIndex(of: .draftBadge(messageId: 2, foldable: true))
        let header = b.firstIndex { if case .header(2, _, _, _, _, _, _, _, _) = $0 { true } else { false } }
        #expect(badge != nil && header == badge.map { $0 + 1 })
        #expect(b.contains(.draftActions(messageId: 2, actions: [.resume, .discard],
                                         labels: [L("Continue"), L("Discard")], origin: nil)))
    }

    @Test func aFoldedDraftKeepsItsBadgeNotItsActions() {
        let b = blocks([Self.message(1, role: "inbox"), Self.message(2, role: "drafts", expanded: false)])
        #expect(b.contains(.draftBadge(messageId: 2, foldable: true)))
        #expect(!b.contains { if case .draftActions = $0 { true } else { false } })
    }

    @Test func aDraftOfAnAgentIsReviewedBeforeItIsSent() {
        let m = Self.message(2, role: "drafts", byAgent: true)
        #expect(DraftMarks.actions(m).map(\.action) == [.resume, .discard])
        #expect(DraftMarks.actions(m).map(\.label) == [L("Review"), L("Discard")])
        #expect(DraftMarks.actions(Self.message(3, role: "sent")).isEmpty)
    }

    @Test func theLinksSayTheActionAndTheMessage() {
        for action in DraftMarks.Action.allCases {
            let url = URL(string: DraftMarks.link(action, messageId: 42))!
            #expect(DraftMarks.parse(url)! == (action, 42))
        }
        #expect(DraftMarks.parse(URL(string: "nm://draft/42/send-now")!) == nil)
        #expect(DraftMarks.parse(URL(string: "nm://fold/42")!) == nil)
        #expect(DraftMarks.parse(URL(string: "nm://draft/x/resume")!) == nil)
    }

    @Test func theListMarksAConversationWithADraftByWhoWroteIt() throws {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        func row(_ fields: [String: Any]) throws -> ThreadSummary {
            try decoder.decode(ThreadSummary.self, from: JSONSerialization.data(withJSONObject: Fixture.thread(1).merging(fields) { $1 }))
        }
        // An older core says nothing: no mark.
        let old = try row([:])
        #expect(old.hasDraft == nil && old.draftByAgent == nil && DraftMarks.listMark(old) == nil)
        #expect(DraftMarks.listMark(try row(["has_draft": false])) == nil)
        // The user's: the icon of the folder Drafts.
        let mine = DraftMarks.listMark(try row(["has_draft": true]))
        #expect(mine?.icon == "square.and.pencil" && mine?.icon == FolderIcon.symbol(forRole: "drafts"))
        #expect(mine?.label == L("Draft"))
        #expect(DraftMarks.listMark(try row(["has_draft": true, "draft_by_agent": false]))?.icon == "square.and.pencil")
        // An agent's: the AI icon, and the label says who wrote it.
        let agent = DraftMarks.listMark(try row(["has_draft": true, "draft_by_agent": true]))
        #expect(agent?.icon == "sparkles")
        #expect(agent?.label == L("Draft") + " · " + L("Written by an AI agent"))
        // No draft left: no mark, whatever the other field says.
        #expect(DraftMarks.listMark(try row(["has_draft": false, "draft_by_agent": true])) == nil)
    }

    @Test func theLabelsAreInEveryLanguage() {
        #expect(L(in: "fr", "Draft") == "Brouillon")
        #expect(L(in: "fr", "Continue") == "Continuer")
        #expect(L(in: "fr", "Review") == "Relire")
        #expect(L(in: "fr", "Discard") == "Abandonner")
        let languages = ["da", "de", "es", "fi", "it", "ja", "ko", "nb", "nl", "pl", "pt-BR", "pt-PT", "ru", "sv", "uk", "zh-Hans", "zh-Hant"]
        for key in ["Continue", "Review", "Discard", "This draft was written elsewhere: delete it from Drafts"] {
            for language in languages {
                #expect(L(in: language, key) != key, "\(key) in \(language)")
            }
        }
    }

    // MARK: - The actions

    @Test func continueOpensTheDraftOfItsCopy() async {
        #expect(controller.readerLink(URL(string: "nm://draft/11/resume")!, command: false))
        _ = await eventually { model.composer != nil }
        #expect(core.calls("prepare_draft").last?["reply_to"] as? Int == 11)
        #expect(model.composer?.draft.id == 901)
        #expect(controller.readerState.current == 11)
    }

    @Test func noButtonSends() {
        // Sending stays in the editor: no action sends, and a link `send`
        // is not an action.
        #expect(DraftMarks.Action.allCases == [.resume, .discard])
        #expect(DraftMarks.parse(URL(string: "nm://draft/11/send")!) == nil)
    }

    @Test func discardAbandonsItWithoutTheEditorAndZRestoresIt() async {
        #expect(controller.readerLink(URL(string: "nm://draft/11/discard")!, command: false))
        _ = await eventually { model.flash == L("Reply abandoned · z to restore it") }
        #expect(core.calls("discard_draft").map { $0["id"] as? Int } == [901])
        #expect(model.composer == nil)
        #expect(model.undoStack.last?.restoreDraft == DiscardedDraft(replyTo: 10, body: "Merci, à jeudi.", account: 1))
    }

    @Test func discardLeavesADraftItCannotFind() async {
        // A copy in Drafts without a draft of NiceMailer (the phone's):
        // the real core refuses `prepare_draft` with `draft_cannot_be_answered`.
        core.handler = { method, params in
            if method == "prepare_draft" {
                return CoreClient.RPCError(code: 1003, message: "a draft cannot be answered",
                                           data: ["reason": "draft_cannot_be_answered"])
            }
            return DraftMarksTests.answer(method, params)
        }
        #expect(controller.readerLink(URL(string: "nm://draft/11/discard")!, command: false))
        _ = await eventually { model.flash != nil }
        #expect(model.flash == L("This draft was written elsewhere: delete it from Drafts"))
        #expect(core.calls("discard_draft").isEmpty)
        // Also handled if `prepare_draft` returns `reused: false`.
        model.flash = nil
        core.handler = { method, params in
            method == "prepare_draft" ? Fixture.answer(method, params) : DraftMarksTests.answer(method, params)
        }
        #expect(controller.readerLink(URL(string: "nm://draft/11/discard")!, command: false))
        _ = await eventually { model.flash != nil }
        #expect(model.flash == L("This draft was written elsewhere: delete it from Drafts"))
    }

    @Test func discardWithoutParentDoesNotPushBrokenUndo() async {
        // A reply/forward whose parent message was deleted (`reply_to` and `forward_of` nil):
        // still abandoned, with no restore undo step pushed.
        core.handler = { method, params in
            if method == "prepare_draft" {
                var d = Fixture.draft(replyTo: 10, body: "Orphan")
                d["reply_to"] = NSNull()
                return ["draft": d, "reused": true]
            }
            return DraftMarksTests.answer(method, params)
        }
        #expect(controller.readerLink(URL(string: "nm://draft/11/discard")!, command: false))
        _ = await eventually { model.flash == L("Reply abandoned") }
        #expect(model.undoStack.isEmpty)
    }

    @Test func returnInDraftsFolderTargetsTheDraftCopyDirectly() async {
        // In the Drafts folder, Return (and click) passes the draft's own
        // message id (11) to `prepare_draft` rather than the earlier received
        // mail (10), so forwards and multi-message threads resume instead of
        // creating a new reply.
        let draftsCore = FakeCore { method, params in
            if method == "list_folders" {
                var folders = Fixture.folders
                folders.append(Fixture.folder(6, "drafts", "Drafts", "R", targets: ["deleted"]))
                return ["items": folders, "as_of": Fixture.position]
            }
            if method == "list_threads" {
                let f = (params["folder_ids"] as? [Int])?.first ?? params["folder_id"] as? Int ?? 1
                if f == 6 {
                    return ["items": [Fixture.thread(1, folder: 6)], "next_cursor": NSNull(), "as_of": Fixture.position]
                }
            }
            return DraftMarksTests.answer(method, params)
        }
        let m = AppModel()
        let c = InterfaceController(model: m, defaults: TestDefaults.make(), textSize: TextSize())
        await m.attach(draftsCore)
        _ = await eventually { m.openThread != nil }
        func press(_ chars: String, keyCode: UInt16 = 0) {
            let e = NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: keyCode)!
            _ = c.handle(e)
        }
        press(";"); press("r")
        #expect(await eventually { m.currentRole == "drafts" && m.openThread?.messages.count == 2 })
        var s = c.readerState
        s.current = nil
        c.readerState = s
        press("\r", keyCode: KeyCode.returnKey)
        #expect(await eventually { m.composer != nil })
        #expect(draftsCore.calls("prepare_draft").last?["reply_to"] as? Int == 11)
    }

    @Test func returnOnTheDraftReopensIt() async {
        controller.columns = 2
        // The latest message is the draft: Return opens it.
        #expect(controller.draftUnderCursor == 11)
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
            characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: KeyCode.returnKey)!
        #expect(controller.handle(event))
        _ = await eventually { model.composer != nil }
        #expect(model.composer?.draft.id == 901)
    }

    @Test func returnOnTheReceivedMailDoesNotOpenTheDraft() {
        var s = controller.readerState
        s.current = 10
        controller.readerState = s
        #expect(controller.draftUnderCursor == nil)
    }
}
