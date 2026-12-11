import Foundation
import Testing
@testable import NiceMailer

/// The alias a mail used (`ui.md`, "Alias"): the core names it
/// (`ThreadSummary::alias`, `MessageView::alias`); the list shows its name
/// after the subject, the reader the whole address with the recipients.
@MainActor
struct AliasTests {
    /// The fake core, with an alias on the second conversation of the
    /// Inbox and on the first mail of the conversation opened.
    static func answer(_ method: String, _ params: [String: Any]) -> Any {
        switch method {
        case "list_threads":
            var page = Fixture.answer(method, params) as! [String: Any]
            page["items"] = (page["items"] as! [[String: Any]]).map { row in
                var row = row
                if row["id"] as? Int == 2 { row["alias"] = "billing@perso.example" }
                return row
            }
            return page
        case "get_thread":
            var thread = Fixture.threadView(params["thread_id"] as? Int ?? 1)
            var messages = thread["messages"] as! [[String: Any]]
            messages[0]["alias"] = "billing@perso.example"
            messages[0]["show_recipients"] = false
            thread["messages"] = messages
            return thread
        default:
            return Fixture.answer(method, params)
        }
    }

    @Test func theLabelNamesTheAliasShortInTheListAndWholeInTheReader() {
        #expect(AliasLabel.short("billing@perso.example") == "billing")
        // An address without `@`, never sent by the core, stays whole.
        #expect(AliasLabel.short("billing") == "billing")
        #expect(AliasLabel.short("@x") == "@x")
        #expect(AliasLabel.list("billing@perso.example") == L("via %@", "billing"))
        #expect(AliasLabel.full("billing@perso.example") == L("via %@", "billing@perso.example"))
    }

    @Test func aRowDecodesItsAliasAndKeepsItWhenCopied() throws {
        var json = Fixture.thread(1)
        json["alias"] = "billing@perso.example"
        let row = try CoreClient.decoder.decode(ThreadSummary.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(row.alias == "billing@perso.example")
        #expect(row.with(unreadCount: 0, isFlagged: true).alias == "billing@perso.example")
        // An older core that does not send the key: no alias.
        let old = try CoreClient.decoder.decode(ThreadSummary.self, from: JSONSerialization.data(withJSONObject: Fixture.thread(1)))
        #expect(old.alias == nil)
    }

    /// The reader shows the alias with the recipients, and even alone: a
    /// mail received on an alias in Bcc names nobody of the user's.
    @Test func theReaderShowsTheAliasEvenWithoutRecipients() async {
        let core = FakeCore(handler: Self.answer)
        let model = AppModel()
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
        #expect(model.threads.map(\.alias) == [nil, "billing@perso.example", nil, nil, nil, nil, nil, nil])
        let first = try? #require(model.openThread?.messages.first)
        guard let first else { return }
        #expect(first.alias == "billing@perso.example")
        #expect(ThreadDisplay.recipients(first, .init()) == L("via %@", "billing@perso.example"))
        // Last on the line, after the recipients `T` shows.
        let all = ThreadDisplay.recipients(first, .init(showAll: true))
        #expect(all?.hasSuffix(L("via %@", "billing@perso.example")) == true)
    }
}
