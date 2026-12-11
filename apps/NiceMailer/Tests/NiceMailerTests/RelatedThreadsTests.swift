import Foundation
import Testing
@testable import NiceMailer

/// The line of the same exchange in another account (`RelatedThreads`,
/// `docs/thread-display.md`, "Conversation continued in another account"),
/// and of a list's conversation and its private replies ("Private replies
/// to a list"): its texts, as pure functions, and its decoding from the
/// core.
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

    /// A list's conversation names each private exchange by its person; an
    /// exchange names the list's conversation by the list. In French with
    /// "vous" nowhere: these lines speak of the mails, not to the user.
    @Test func aListAndItsPrivateRepliesNameTheListAndThePerson() {
        var list = Self.related(.earlier)
        list.kind = .list
        list.with = "Club"
        #expect(RelatedThreads.title(list) == L("Private reply to a mail sent to %@", "Club"))
        #expect(L(in: "fr", "Private reply to a mail sent to %@", "Club") == "Réponse privée à un mail envoyé à Club")
        var exchange = Self.related(.later)
        exchange.kind = .private
        exchange.with = "Alice Martin"
        #expect(RelatedThreads.title(exchange) == L("Private exchange with %@", "Alice Martin"))
        #expect(L(in: "fr", "Private exchange with %@", "Alice Martin") == "Échange privé avec Alice Martin")
        // Same account: the tooltip does not name it.
        #expect(RelatedThreads.help(exchange) == L("Open the conversation “%@”", "La Palme"))
        // Without a name from the core, the subject.
        exchange.with = nil
        #expect(RelatedThreads.title(exchange) == L("Private exchange with %@", "La Palme"))
    }

    @Test func theKindDecodesAndDefaultsToAnotherAccount() throws {
        var json = Fixture.threadView(2)
        json["related"] = [[
            "thread_id": 5, "account_id": 2, "account_name": "perso", "subject": "Sortie", "message_count": 3,
            "date_first": 1_773_140_000, "date_last": 1_784_800_000, "position": "later", "kind": "private",
            "with": "Alice Martin", "message_id": 52, "folder_id": 3,
        ]]
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let t = try decoder.decode(ThreadView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(t.related?.first?.kind == .private)
        #expect(t.related?.first?.with == "Alice Martin")
        #expect(Self.related(.earlier).kind == nil)
        #expect(RelatedThreads.title(Self.related(.earlier)) == L("Earlier in %@", "hey"))
    }
}
