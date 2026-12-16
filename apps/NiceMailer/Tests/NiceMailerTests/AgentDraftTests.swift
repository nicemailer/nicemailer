import Foundation
import Testing
@testable import NiceMailer

/// A draft an AI agent wrote says so under its header
/// (`MessageView.draftByAgent`, `ThreadDisplay.origin`; `docs/mcp.md`,
/// "Drafts"): a reply in Drafts looks like a mail of the user, and the text
/// is the agent's, to read before it leaves.
@MainActor
struct AgentDraftTests {
    func message(_ id: Int, role: String, byAgent: Bool?) -> MessageView {
        var m = MessageView(
            id: id, folderId: 1, folderRole: role, subject: "S", fromName: "Me", fromAddr: "me@x.example",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_000 + id, bodyText: "Bonjour",
            isSeen: true, isFlagged: false, isAnswered: false, hasAttachments: false, authResult: "unknown",
            bodyHtml: nil, hasRemoteContent: false, fromBodyFormat: nil,
            segments: [SegmentView(kind: "text", text: "Bonjour", depth: 0, hidden: false, inThread: false)],
            onlyQuotes: false, noText: false, expanded: true, showRecipients: false, attachments: [])
        m.draftByAgent = byAgent
        return m
    }

    /// Who wrote each message, by id, as the reader shows it: at the end of
    /// the line of the draft's actions; and the notes of their own.
    func origins(_ messages: [MessageView]) -> (origins: [Int: String], notes: [Int: String]) {
        let thread = ThreadView(id: 1, subject: "S", messages: messages, asOf: Position(epoch: "e", seq: 0))
        var origins: [Int: String] = [:], notes: [Int: String] = [:]
        for block in ThreadDisplay.blocks(thread, .init()) {
            if case .draftActions(let id, _, _, let origin?) = block { origins[id] = origin }
            if case .note(let id, let text) = block { notes[id] = text }
        }
        return (origins, notes)
    }

    @Test func onlyTheDraftOfAnAgentSaysWhoWroteIt() {
        let shown = origins([
            message(1, role: "inbox", byAgent: nil),
            message(2, role: "drafts", byAgent: false),
            message(3, role: "drafts", byAgent: true),
        ])
        // On the line of Review · Discard, not on a line of its own.
        #expect(shown.origins == [3: L("Written by an AI agent")])
        #expect(shown.notes.isEmpty)
        #expect(ThreadDisplay.origin(message(4, role: "drafts", byAgent: nil)) == nil)
    }

    @Test func theMentionIsInEveryLanguage() {
        #expect(L(in: "fr", "Written by an AI agent") == "Écrit par un agent IA")
        #expect(L(in: "de", "Written by an AI agent") == "Von einem KI-Agenten geschrieben")
        for language in ["da", "es", "fi", "it", "ja", "ko", "nb", "nl", "pl", "pt-BR", "pt-PT", "ru", "sv", "uk", "zh-Hans", "zh-Hant"] {
            #expect(L(in: language, "Written by an AI agent") != "Written by an AI agent", "\(language)")
        }
    }

    /// As the core writes it; an older core leaves the field out.
    @Test func theFieldDecodesFromTheCoreAndIsOptional() throws {
        var json = Fixture.threadView(2)
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        var t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.messages[0].draftByAgent == nil)
        var messages = json["messages"] as! [[String: Any]]
        messages[0]["folder_role"] = "drafts"
        messages[0]["draft_by_agent"] = true
        json["messages"] = messages
        t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.messages[0].draftByAgent == true)
    }
}
