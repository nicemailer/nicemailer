import Foundation
import Testing
@testable import NiceMailer

/// A mail whose parent is not in NiceMailer says so under its header
/// (`MessageView.parentMissing`; `docs/thread-display.md`, "Order and
/// missing mails"): the gap in the exchange is seen, in the text reader
/// (`ThreadDisplay.blocks`) as in the HTML one.
@MainActor
struct MissingParentTests {
    func message(_ id: Int, parentMissing: Bool?) -> MessageView {
        var m = MessageView(
            id: id, folderId: 1, folderRole: "inbox", subject: "S", fromName: "Alice", fromAddr: "a@x.example",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_000 + id, bodyText: "Bonjour",
            isSeen: true, isFlagged: false, isAnswered: false, hasAttachments: false, authResult: "unknown",
            bodyHtml: nil, hasRemoteContent: false, fromBodyFormat: nil,
            segments: [SegmentView(kind: "text", text: "Bonjour", depth: 0, hidden: false, inThread: false)],
            onlyQuotes: false, noText: false, expanded: true, showRecipients: false, attachments: [])
        m.parentMissing = parentMissing
        return m
    }

    func notes(_ messages: [MessageView]) -> [Int: String] {
        let thread = ThreadView(id: 1, subject: "S", messages: messages, asOf: Position(epoch: "e", seq: 0))
        var out: [Int: String] = [:]
        for case .note(let id, let text) in ThreadDisplay.blocks(thread, .init()) { out[id] = text }
        return out
    }

    @Test func aMailWhoseParentIsMissingSaysSo() {
        let notes = notes([message(1, parentMissing: nil), message(2, parentMissing: true), message(3, parentMissing: false)])
        #expect(notes == [2: L("in reply to a mail that is not in NiceMailer")])
        #expect(L(in: "fr", "in reply to a mail that is not in NiceMailer") == "en réponse à un mail absent de NiceMailer")
    }

    /// As the core writes it; an older core leaves the fields out.
    @Test func theTreeDecodesFromTheCoreAndIsOptional() throws {
        var json = Fixture.threadView(2)
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        var t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.messages.allSatisfy { $0.parentId == nil && $0.parentMissing == nil })
        // A second mail, answering the first one, whose parent is absent.
        var messages = json["messages"] as! [[String: Any]]
        var reply = messages[0]
        reply["id"] = (messages[0]["id"] as! Int) + 1
        reply["parent_id"] = messages[0]["id"]
        reply["parent_missing"] = true
        messages.append(reply)
        json["messages"] = messages
        t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.messages[1].parentId == t.messages[0].id)
        #expect(t.messages[1].parentMissing == true)
    }
}
