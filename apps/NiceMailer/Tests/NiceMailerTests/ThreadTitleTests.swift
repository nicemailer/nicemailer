import Foundation
import Testing
@testable import NiceMailer

/// What `ctrl-r` does with the text typed (`ThreadTitle`, `ui.md`, "Titre
/// privé d'une conversation"), as pure functions.
struct ThreadTitleTests {
    typealias Plan = ThreadTitle.Plan

    @Test func aNewTitleIsSetTrimmed() {
        #expect(ThreadTitle.plan(typed: "  Payer la facture ", current: nil, subject: "Re: suite") == .set("Payer la facture"))
        #expect(ThreadTitle.plan(typed: "Autre", current: "Payer", subject: "Re: suite") == .set("Autre"))
    }

    @Test func theTitleInEffectChangesNothing() {
        #expect(ThreadTitle.plan(typed: "Payer ", current: "Payer", subject: "Re: suite") == .unchanged)
        // Without a title, the subject typed again (the text the panel
        // opens on) or nothing.
        #expect(ThreadTitle.plan(typed: "Re: suite", current: nil, subject: "Re: suite") == .unchanged)
        #expect(ThreadTitle.plan(typed: "   ", current: nil, subject: "Re: suite") == .unchanged)
    }

    @Test func nothingOrTheSubjectTakesTheTitleAway() {
        #expect(ThreadTitle.plan(typed: "", current: "Payer", subject: "Re: suite") == .clear)
        #expect(ThreadTitle.plan(typed: " Re: suite", current: "Payer", subject: "Re: suite") == .clear)
    }

    @Test func tooLongOrTwoLinesIsRefused() {
        let max = String(repeating: "é", count: ThreadTitle.maxChars)
        #expect(ThreadTitle.plan(typed: max, current: nil, subject: "S") == .set(max))
        #expect(ThreadTitle.plan(typed: max + "x", current: nil, subject: "S") == .invalid)
        #expect(ThreadTitle.plan(typed: "deux\nlignes", current: nil, subject: "S") == .invalid)
        #expect(ThreadTitle.plan(typed: "a\u{2028}b", current: nil, subject: "S") == .invalid)
        // Counted as the core counts: an "é" in two parts is two.
        let decomposed = String(repeating: "e\u{301}", count: ThreadTitle.maxChars / 2 + 1)
        #expect(ThreadTitle.plan(typed: decomposed, current: nil, subject: "S") == .invalid)
    }

    @Test func thePanelOpensOnTheTitleElseTheSubject() {
        #expect(ThreadTitle.initialText(current: "Payer", subject: "Re: suite") == "Payer")
        #expect(ThreadTitle.initialText(current: nil, subject: "Re: suite") == "Re: suite")
    }

    @Test func theFlashSaysWhatChanged() {
        #expect(ThreadTitle.flash(.set("Payer"), subject: "S") == L("Private title: %@ · z: undo", "Payer"))
        #expect(ThreadTitle.flash(.clear, subject: "Re: suite") == L("Subject shown again: %@ · z: undo", "Re: suite"))
        #expect(ThreadTitle.flash(.unchanged, subject: "S") == nil)
    }

    @Test func aRowShowsItsTitleAndKeepsItsSubject() throws {
        let json = """
            {"id": 1, "subject": "Re: suite", "custom_subject": "Payer", "participants": [], "correspondent": null,
             "correspondent_kind": null, "last_is_mine": false, "snippet": null, "date_last_received": 0, "message_count": 1,
             "unread_count": 0, "is_flagged": false, "has_attachments": false, "returned_from": null, "reply_target": null,
             "folder_id": 1, "date_last_modified": 0, "tags": []}
            """
        let row = try CoreClient.decoder.decode(ThreadSummary.self, from: Data(json.utf8))
        #expect(row.subject == "Re: suite")
        #expect(row.customSubject == "Payer")
        #expect(row.shownSubject == "Payer")
        // A copy keeps it (`with`, used when a filtered list keeps a row).
        #expect(row.with(unreadCount: 1, isFlagged: true).customSubject == "Payer")
        // A core before the title sends no key: the subject is shown.
        let old = try CoreClient.decoder.decode(ThreadSummary.self,
                                                from: Data(json.replacingOccurrences(of: "\"custom_subject\": \"Payer\",", with: "").utf8))
        #expect(old.customSubject == nil && old.shownSubject == "Re: suite")
    }
}
