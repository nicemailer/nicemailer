import Foundation
import Testing
@testable import NiceMailer

/// The line of the same exchange in another account (`RelatedThreads`,
/// `docs/thread-display.md`, "Conversation continued in another account"):
/// its texts, as pure functions, and its decoding from the core.
struct RelatedThreadsTests {
    static func related(_ position: RelatedThread.Position, count: Int = 9, first: Int = 1_773_140_000,
                        last: Int = 1_784_800_000) -> RelatedThread {
        RelatedThread(threadId: 5, accountId: 2, accountName: "hey", subject: "La Palme", messageCount: count,
                      dateFirst: first, dateLast: last, position: position, messageId: 52, folderId: 3)
    }

    @Test func theTitleSaysOnWhichSideAndInWhichAccount() {
        #expect(RelatedThreads.title(Self.related(.earlier)) == L("Earlier in %@", "hey"))
        #expect(RelatedThreads.title(Self.related(.later)) == L("Continued in %@", "hey"))
        #expect(L(in: "fr", "Earlier in %@", "hey") == "Avant, dans hey")
        #expect(L(in: "fr", "Continued in %@", "bertes") == "Suite dans bertes")
        #expect(RelatedThreads.symbol(Self.related(.earlier)) != RelatedThreads.symbol(Self.related(.later)))
    }

    /// The size, with the plural of the language, and the days it spans;
    /// one day when it began and ended on the same.
    @Test func theDetailGivesTheMailsAndTheDays() {
        let r = Self.related(.earlier)
        let first = Format.day(r.dateFirst), last = Format.day(r.dateLast)
        #expect(first != last)
        #expect(RelatedThreads.detail(r) == "\(L("%lld mails", 9)) · \(first) – \(last)")
        let one = Self.related(.later, count: 1, first: 1_784_800_000, last: 1_784_800_100)
        #expect(RelatedThreads.detail(one) == "\(L("%lld mails", 1)) · \(Format.day(one.dateFirst))")
        #expect(L(in: "fr", "%lld mails", 1) == "1 mail")
        #expect(RelatedThreads.line(one) == "\(RelatedThreads.title(one)) · \(RelatedThreads.detail(one))")
    }

    /// The tooltip names the subject there, or its private title.
    @Test func theTooltipNamesTheConversation() {
        var r = Self.related(.earlier)
        #expect(RelatedThreads.help(r) == L("Open the conversation “%@” of the account %@", "La Palme", "hey"))
        r.customSubject = "Vente La Palme"
        #expect(RelatedThreads.help(r).contains("Vente La Palme"))
    }

    /// As the core writes it; a core that does not send `related` still
    /// gives a thread, without any.
    @Test func itDecodesFromTheCoreAndIsOptional() throws {
        var json = Fixture.threadView(2)
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        var t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.related == nil)
        json["related"] = [[
            "thread_id": 5, "account_id": 2, "account_name": "hey", "subject": "La Palme", "custom_subject": NSNull(),
            "message_count": 9, "date_first": 1_773_140_000, "date_last": 1_784_800_000, "position": "earlier",
            "message_id": 52, "folder_id": 3,
        ]]
        t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.related == [Self.related(.earlier)])
    }
}
