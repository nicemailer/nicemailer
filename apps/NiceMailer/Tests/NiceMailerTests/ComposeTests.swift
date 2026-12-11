import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The pure rules of the reply screen (`Compose`).
struct ComposeRulesTests {
    func message(_ id: Int, role: String = "inbox", name: String? = "Alice Martin", addr: String? = "alice@x.fr", date: Int = 1_794_042_720) throws -> MessageView {
        let json: [String: Any] = [
            "id": id, "folder_id": 1, "folder_role": role, "subject": "S", "from_name": name ?? NSNull(),
            "from_addr": addr ?? NSNull(), "to": [], "cc": [], "date_sent": date, "date_received": date,
            "body_text": "x", "is_seen": true, "is_flagged": false, "is_answered": false, "has_attachments": false,
            "auth_result": "pass", "body_html": NSNull(), "has_remote_content": false, "from_body_format": NSNull(),
            "segments": [], "only_quotes": false, "no_text": false, "expanded": true, "show_recipients": false,
            "attachments": [], "unsubscribe": NSNull(), "tracking_pixels": 0, "links": [],
        ]
        return try CoreClient.decoder.decode(MessageView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    func thread(_ messages: [MessageView]) -> ThreadView {
        ThreadView(id: 1, subject: "S", messages: messages, asOf: Position(epoch: "e", seq: 0))
    }

    @Test func theReplyGoesToTheMailUnderTheCursorElseTheLatestReceived() throws {
        let t = thread([try message(1), try message(2), try message(3, role: "sent")])
        // No cursor: the latest received, not my own reply in Sent.
        #expect(Compose.replyTarget(t, current: nil)?.id == 2)
        // The cursor moved with ctrl-k / ctrl-j.
        #expect(Compose.replyTarget(t, current: 1)?.id == 1)
        // A cursor on a message no longer there: the rule again.
        #expect(Compose.replyTarget(t, current: 99)?.id == 2)
        // Only my own mails: the latest.
        #expect(Compose.replyTarget(thread([try message(5, role: "sent")]), current: nil)?.id == 5)
        #expect(Compose.replyTarget(thread([]), current: nil) == nil)
    }

    @Test func theQuoteHeaderIsInTheAppsLanguage() throws {
        let utc = TimeZone(identifier: "UTC")!
        let m = try message(1)
        let en = Compose.quoteHeader(m, locale: Locale(identifier: "en_US"), timeZone: utc)
        #expect(en.contains("Nov 7, 2026"), "\(en)")
        #expect(en.contains("Alice Martin <alice@x.fr>"))
        #expect(en.hasSuffix(":"))
        // Without a name, the address alone.
        let bare = Compose.quoteHeader(try message(1, name: nil), locale: Locale(identifier: "en_US"), timeZone: utc)
        #expect(bare.contains(" alice@x.fr "), "\(bare)")
        #expect(!bare.contains("<"))
        // English words, the order and the clock of a Mac set to France
        // (`localisation.md`, section 3.2).
        let enFR = interfaceLocale(language: "en", settings: Locale(identifier: "fr_FR"))
        let evening = try message(1, date: 1_794_085_980)
        let h = Compose.quoteHeader(evening, locale: enFR, timeZone: utc)
        #expect(h.contains("7 Nov 2026") && h.contains("21:13") && !h.contains("PM"), "\(h)")
        let f = Compose.forwardHeader(evening, locale: enFR, timeZone: utc)
        #expect(f.contains("7 Nov 2026") && f.contains("21:13"), "\(f)")
    }

    @Test func recipientsFitOnOneLine() {
        let a = AddressView(addr: "alice@x.fr", name: "Alice")
        let b = AddressView(addr: "bob@x.fr", name: nil)
        #expect(Compose.recipients([a, b]) == "Alice <alice@x.fr>, bob@x.fr")
        let many = (1...10).map { AddressView(addr: "person\($0)@example.org", name: nil) }
        let line = Compose.recipients(many, limit: 60)
        #expect(line.hasPrefix("person1@example.org, person2@example.org"))
        #expect(line.hasSuffix("+8"), "\(line)")
        #expect(Compose.recipients([]) == "")
    }

    func draft(target: String?, chosen: String?) throws -> DraftView {
        var json = Fixture.draft(replyTo: 10)
        json["after_send_target"] = target ?? NSNull()
        json["after_send"] = chosen ?? NSNull()
        return try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    /// The filing that applies (`reponse.md`, section 8): the one chosen
    /// with ⇧⌘↩ wins over the preselection, `stay` leaves the conversation,
    /// and nothing applies where the core offers no filing.
    @Test func theFilingChosenWinsOverThePreselection() throws {
        #expect(Compose.afterSend(try draft(target: "archive", chosen: nil)) == "archive")
        #expect(Compose.afterSend(try draft(target: "archive", chosen: "waiting")) == "waiting")
        #expect(Compose.afterSend(try draft(target: "archive", chosen: "stay")) == nil)
        #expect(Compose.afterSend(try draft(target: nil, chosen: "todo")) == nil)
        // The line "Filing": absent where nothing can be filed, else the
        // folder, or that the conversation stays.
        #expect(Compose.filingValue(try draft(target: nil, chosen: nil)) == nil)
        #expect(Compose.filingValue(try draft(target: "archive", chosen: nil)) == Role.name("archive"))
        #expect(Compose.filingValue(try draft(target: "archive", chosen: "todo")) == Role.name("todo"))
        #expect(Compose.filingValue(try draft(target: "archive", chosen: "stay")) == L("stays where it is"))
        // A choice made on the line, not saved yet, wins over the draft's.
        let saved = try draft(target: "archive", chosen: "todo")
        #expect(Compose.filingValue(saved, chosen: "waiting") == Role.name("waiting"))
        #expect(Compose.afterSend(saved, chosen: "stay") == nil)
        #expect(Compose.sendChoices(saved, chosen: "waiting").filter(\.current).map(\.key) == ["w"])
    }

    /// The answers of ⇧⌘↩: the three filings, then the trial option, the
    /// one ⌘↩ would apply marked.
    @Test func theChoicesOfSendThen() throws {
        let choices = Compose.sendChoices(try draft(target: "waiting", chosen: nil))
        #expect(choices.map(\.key) == ["a", "w", "t", "s"])
        #expect(choices.map(\.afterSend) == ["archive", "waiting", "todo", "stay"])
        #expect(choices.filter(\.current).map(\.key) == ["w"])
        #expect(choices.last?.label == L("leave it where it is"))
        // The keys and names of Settings > Folders: Todo on `x`, Archive
        // renamed; a folder without a key keeps its letter.
        let mine = Compose.sendChoices(try draft(target: "waiting", chosen: nil),
                                       names: FolderNames(byRole: ["archive": "Classé"]),
                                       keys: { ["todo": "x", "archive": "s"][$0] })
        #expect(mine.map(\.key) == ["s", "w", "x", "l"], "Archive took `s`: stays goes on `l`")
        #expect(mine.first?.label == "Classé")
        let chosen = Compose.sendChoices(try draft(target: "waiting", chosen: "stay"))
        #expect(chosen.filter(\.current).map(\.key) == ["s"])
    }

    /// A draft of `kind`, with no conversation to file: a new mail, a
    /// forward.
    func ownDraft(kind: String, chosen: String?) throws -> DraftView {
        var json = Fixture.draft(replyTo: 10)
        json["kind"] = kind
        json["reply_to"] = NSNull()
        json["forward_of"] = kind == "forward" ? 10 : NSNull()
        json["thread_id"] = NSNull()
        json["after_send_target"] = NSNull()
        json["after_send"] = chosen ?? NSNull()
        return try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    /// A new mail files itself (`reponse.md`, section 8, "Nouveau mail"):
    /// ⇧⌘↩ offers the three folders, Sent being where it stays; a forward
    /// files nothing at all.
    @Test func aNewMailFilesTheMailWritten() throws {
        let fresh = try ownDraft(kind: "new", chosen: nil)
        #expect(Compose.offersFiling(fresh) && Compose.filesItself(fresh))
        // Nothing chosen: it stays in Sent, and the line says so.
        #expect(Compose.afterSend(fresh) == nil)
        #expect(Compose.filingValue(fresh) == L("stays in %@", Role.name("sent")))
        let choices = Compose.sendChoices(fresh)
        #expect(choices.map(\.afterSend) == ["archive", "waiting", "todo", "stay"])
        #expect(choices.filter(\.current).map(\.key) == ["s"])
        #expect(choices.last?.label == L("leave it in Sent"))
        // Chosen: it applies, and the headers show it.
        let waiting = try ownDraft(kind: "new", chosen: "waiting")
        #expect(Compose.afterSend(waiting) == "waiting")
        #expect(Compose.filingValue(waiting) == Role.name("waiting"))
        #expect(Compose.sendChoices(waiting).filter(\.current).map(\.key) == ["w"])
        #expect(Compose.filingValue(try ownDraft(kind: "new", chosen: "stay")) == L("stays in %@", Role.name("sent")))
        // A forward: nothing is offered, whatever a client stored.
        let forward = try ownDraft(kind: "forward", chosen: nil)
        #expect(!Compose.offersFiling(forward) && !Compose.filesItself(forward))
        #expect(Compose.afterSend(try ownDraft(kind: "forward", chosen: "todo")) == nil)
        #expect(Compose.filingValue(forward) == nil)
    }

    /// The lines "From" and "Filing" say in their tooltip that a click
    /// changes them, with the key that does the same.
    @Test func theClickableLinesSayTheirKey() {
        #expect(Compose.fromHelp(key: "⌥⌘F") == L("Click to send from another address (%@)", "⌥⌘F"))
        #expect(Compose.fromHelp(key: "⌥⌘F").hasSuffix("(⌥⌘F)"))
        #expect(Compose.filingHelp(key: "⌥⌘R").hasSuffix("(⌥⌘R)"))
    }

    /// The line "Filing" is a field of Tab after the subject (and the
    /// files), only where something can be filed; its choice is saved with
    /// the headers (`after_send` of `update_draft`).
    @Test func theFilingLineIsAFieldAndItsChoiceIsSaved() throws {
        var c = Composer(draft: try draft(target: "archive", chosen: nil), kind: .replyAll, quoteHeader: "")
        #expect(c.fields == [.to, .cc, .subject, .filing, .body])
        #expect(c.field(after: .subject, backward: false) == .filing)
        #expect(c.field(after: .filing, backward: false) == .body)
        #expect(Compose.saveParams(c)["after_send"] == nil)
        c.headers.afterSend = "todo"
        #expect(c.isDirty)
        #expect(Compose.saveParams(c)["after_send"] as? String == "todo")
        // A forward has no line.
        let f = Composer(draft: try ownDraft(kind: "forward", chosen: nil), kind: .forward, quoteHeader: "")
        #expect(!f.fields.contains(.filing))
    }

    /// Tab goes through To, Cc, (Bcc when shown), Subject, Filing and the text,
    /// turning around; ⇧Tab the other way.
    @Test func tabGoesFromFieldToField() throws {
        var c = Composer(draft: try draft(target: "archive", chosen: nil))
        #expect(c.focus == .body)
        #expect(c.fields == [.to, .cc, .subject, .filing, .body])
        #expect(c.field(after: .body, backward: false) == .to)
        #expect(c.field(after: .to, backward: true) == .body)
        #expect(c.field(after: .cc, backward: false) == .subject)
        c.showsBcc = true
        #expect(c.field(after: .cc, backward: false) == .bcc)
    }

    /// An address is in one line only; ⌫ on an empty line takes the last
    /// one back, selected.
    @Test func addressesAreAddedOnceAndTakenBack() throws {
        var c = Composer(draft: try draft(target: "archive", chosen: nil))
        let sender = c.headers.to[0]
        let already = c.add([AddressView(addr: sender.addr.uppercased(), name: nil), AddressView(addr: "new@x.fr", name: nil)], to: .cc)
        #expect(already.map(\.addr) == [sender.addr.uppercased()])
        #expect(c.headers.cc.map(\.addr) == ["new@x.fr"])
        #expect(c.isDirty)
        let took = c.takeBackLast(of: .cc)
        #expect(took)
        #expect(c.line.text == "new@x.fr")
        #expect(c.headers.cc.isEmpty)
        let none = c.takeBackLast(of: .bcc)
        #expect(!none)
    }

    /// The address taken back is selected (`reponse.md`, section 6,
    /// "Corriger"): one ⌫ wipes it, typing replaces it, an arrow turns it
    /// into an ordinary text to correct. Any address can be taken, not
    /// only the last, which a click on it does.
    @Test func theAddressTakenBackIsSelected() throws {
        var c = Composer(draft: try draft(target: "archive", chosen: nil))
        c.add([AddressView(addr: "a@x.fr", name: nil), AddressView(addr: "b@x.fr", name: "Bee")], to: .cc)
        var took = c.takeBackLast(of: .cc)
        #expect(took && c.line.selectedAll)
        // One Delete, and nothing is left of it.
        c.line.deleteBackward()
        #expect(c.line.text.isEmpty)
        // Typing replaces it whole.
        took = c.takeBackLast(of: .cc)
        #expect(took)
        #expect((c.line.text, c.line.selectedAll) == ("a@x.fr", true))
        c.line.insert("z@x.fr")
        #expect(c.line.text == "z@x.fr")
        // An arrow keeps it, to correct it letter by letter.
        c.add([AddressView(addr: "c@x.fr", name: nil)], to: .cc)
        took = c.takeBackLast(of: .cc)
        #expect(took)
        c.line.moveRight()
        #expect((c.line.text, c.line.selectedAll, c.line.cursor) == ("c@x.fr", false, 6))
        // By index: the first of the line, the others untouched; a name
        // is left out, the address alone comes back.
        c.line = LineEdit()
        c.add([AddressView(addr: "d@x.fr", name: nil), AddressView(addr: "e@x.fr", name: "Eve")], to: .to)
        let all = c.headers.to.map(\.addr)
        took = c.takeBack(0, of: .to)
        #expect(took)
        #expect((c.line.text, c.line.selectedAll) == (all[0], true))
        #expect(c.headers.to.map(\.addr) == Array(all.dropFirst()))
        let none = c.takeBack(9, of: .to)
        #expect(!none)
    }

    /// `update_draft` carries the body, and the headers only when edited.
    @Test func onlyWhatChangedIsSaved() throws {
        var c = Composer(draft: try draft(target: "archive", chosen: nil))
        #expect(Set(Compose.saveParams(c).keys) == ["id", "revision"])
        c.body = "x" + c.body
        #expect(Set(Compose.saveParams(c).keys) == ["id", "revision", "body", "body_format"])
        c.saved = c.body
        // The mode alone changing is saved too, with the body.
        c.format = .html
        #expect(Compose.saveParams(c)["body_format"] as? String == "html")
        c.savedFormat = .html
        c.headers.bcc = [AddressView(addr: "b@x.fr", name: "B")]
        c.headers.subject = "Autre"
        let p = Compose.saveParams(c)
        #expect(Set(p.keys) == ["id", "revision", "bcc", "subject"])
        #expect((p["bcc"] as? [[String: Any]])?.first?["addr"] as? String == "b@x.fr")
    }

    func decode(_ json: [String: Any]) throws -> DraftView {
        try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    /// A proposal (`prepare_draft`, id 0) is written with what it was
    /// opened as and the text typed: the mail answered for a reply, the
    /// mail forwarded for a forward, the account for a new mail.
    @Test func aProposalIsWrittenWithWhatItWasOpenedAs() throws {
        let proposal = try decode(Fixture.opened("prepare_draft", Fixture.draft(replyTo: 10)))
        var c = Composer(draft: proposal, kind: .replySender, quoteHeader: "On Nov 7, Sender 1 wrote:")
        #expect(!c.isWritten)
        c.body = "Merci " + c.body
        let p = Compose.createParams(c)
        #expect(p["kind"] as? String == "reply_sender")
        #expect(p["reply_to"] as? Int == 10)
        #expect(p["quote_header"] as? String == "On Nov 7, Sender 1 wrote:")
        #expect(p["body"] as? String == c.body)
        #expect(p["body_format"] as? String == "text")
        #expect(p["account"] == nil)
        var forward = Fixture.draft(replyTo: 10)
        forward["kind"] = "forward"
        forward["reply_to"] = NSNull()
        forward["forward_of"] = 10
        let f = Compose.createParams(Composer(draft: try decode(Fixture.opened("prepare_draft", forward))))
        #expect(f["kind"] as? String == "forward")
        #expect(f["reply_to"] as? Int == 10)
        var new = Fixture.draft(replyTo: 10)
        new["kind"] = "new"
        new["reply_to"] = NSNull()
        let n = Compose.createParams(Composer(draft: try decode(Fixture.opened("prepare_draft", new))))
        #expect(n["kind"] as? String == "new")
        #expect(n["account"] as? Int == 1)
        #expect(n["reply_to"] == nil)
    }

    /// Written, the composer takes the draft's id, revision and files; the
    /// text and the headers typed meanwhile stay, still to save.
    @Test func writtenTheComposerKeepsWhatWasTyped() throws {
        var forward = Fixture.draft(replyTo: 10)
        forward["kind"] = "forward"
        forward["attachments"] = [["id": 77, "filename": "devis.pdf", "mime_type": "application/pdf", "size": 8]]
        var c = Composer(draft: try decode(Fixture.opened("prepare_draft", forward)))
        #expect(c.attachments.map(\.id) == [-1])
        c.body = "Voici" + c.body
        let typed = c.body
        // The core wrote "Voi": the start of the text, typed before the call.
        c.written(try decode(forward.merging(["body": "Voi"]) { $1 }))
        #expect(c.isWritten && c.draft.id == 901 && c.revision == 1)
        #expect(c.attachments.map(\.id) == [77])
        #expect(c.body == typed)
        // "ci" typed while `create_draft` ran: saved next.
        #expect(c.isDirty)
    }

    /// Escape on a proposal left as it was: nothing was ever written.
    @Test func escapeOnAProposalSaysNothingWasKept() throws {
        let c = Composer(draft: try decode(Fixture.opened("prepare_draft", Fixture.draft(replyTo: 10))))
        #expect(Compose.keptFlash(c) == L("Nothing written: no draft kept"))
        var typed = c
        typed.body = "x" + typed.body
        #expect(Compose.keptFlash(typed) == L("Reply kept in Drafts · r to resume"))
        let written = Composer(draft: try decode(Fixture.draft(replyTo: 10)))
        #expect(Compose.keptFlash(written) == L("Reply kept in Drafts · r to resume"))
        // An address still typed in a line is kept on the way out.
        var pending = c
        pending.focus = .cc
        pending.line = LineEdit("bob@x.fr")
        #expect(Compose.keptFlash(pending) == L("Reply kept in Drafts · r to resume"))
    }

    /// "Send from" (`reponse.md`, section 4 ter): every address of every
    /// account that can send, keyed 1 to 9, the current one marked; the
    /// sender changed goes with the next save, with its account.
    @Test func theSenderIsChosenAmongTheAccountsThatCanSend() throws {
        let senders = try CoreClient.decoder.decode([SenderView].self, from: JSONSerialization.data(withJSONObject: Fixture.senders))
        var c = Composer(draft: try draft(target: "archive", chosen: nil))
        let choices = Compose.senderChoices(senders, current: c.headers)
        #expect(choices.map(\.key) == ["1", "2", "3"])
        #expect(choices.filter(\.current).map(\.sender.addr) == ["me@example.org"])
        #expect(choices[1].label == "Me at work <me@work.example> · work")
        #expect(choices[2].label == "sales@work.example · work")
        #expect(Compose.fromLine(c.headers, senders: senders) == "Me <me@example.org> · perso")
        #expect(Compose.fromLine(c.headers, senders: []) == "Me <me@example.org>")
        c.headers.from = AddressView(addr: "sales@work.example", name: nil)
        c.headers.sendAccountId = 2
        #expect(c.isDirty)
        let p = Compose.saveParams(c)
        #expect(Set(p.keys) == ["id", "revision", "from"])
        let from = try #require(p["from"] as? [String: Any])
        #expect(from["account_id"] as? Int == 2)
        #expect(from["addr"] as? String == "sales@work.example")
        #expect(Compose.senderChoices(senders, current: c.headers).filter(\.current).map(\.key) == ["3"])
    }

    /// A reply the core started from another account than the mail's (it
    /// cannot send) says so; a reply from its own account, or a new mail,
    /// says nothing.
    @Test func aReplyFromAnotherAccountSaysSo() throws {
        let senders = try CoreClient.decoder.decode([SenderView].self, from: JSONSerialization.data(withJSONObject: Fixture.senders))
        #expect(Compose.otherSenderFlash(try draft(target: "archive", chosen: nil), senders: senders) == nil)
        var json = Fixture.draft(replyTo: 10)
        json["account_id"] = 7
        json["send_account_id"] = 2
        json["from"] = ["addr": "me@work.example", "name": "Me at work"]
        let d = try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(Compose.otherSenderFlash(d, senders: senders) == L("This account cannot send: from %@ · %@ to change", "Me at work <me@work.example> · work", "⌥⌘F"))
        json["kind"] = "new"
        let n = try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(Compose.otherSenderFlash(n, senders: senders) == nil)
    }

    @Test func theLinesOfTheStatusBar() {
        #expect(Compose.sendingFlash(seconds: 5) == L("Sending in %lld s · z to cancel", 5))
        #expect(Compose.sendingFlash(seconds: 0) == L("Sending…"))
        #expect(Compose.sentFlash(movedTo: "archive", undo: true) == L("Sent") + " · " + L("filed in %@", Role.name("archive")) + " · " + L("z: undo the filing"))
        #expect(Compose.sentFlash(movedTo: nil, undo: false) == L("Sent"))
        #expect(Compose.sentFlash(movedTo: nil, undo: true) == L("Sent") + " · " + L("z: undo"))
        // A new mail's own filing: said the same way, but `z` only offers
        // the decisions back (section 8, "Nouveau mail").
        #expect(Compose.sentFlash(movedTo: nil, filing: "waiting", undo: true)
            == L("Sent") + " · " + L("filed in %@", Role.name("waiting")) + " · " + L("z: undo"))
    }

    @Test func theComposerStartsAboveTheQuotation() throws {
        let json = Fixture.draft(replyTo: 10)
        let d = try CoreClient.decoder.decode(DraftView.self, from: JSONSerialization.data(withJSONObject: json))
        let c = Composer(draft: d)
        #expect(c.body == d.body)
        #expect(c.format == .text)
        #expect(!c.isDirty)
        #expect(c.revision == 1)
    }

    @Test func errorsOfTheCoreAreSaidInTheAppsLanguage() {
        let pending = CoreClient.RPCError(code: ComposeError.bodyPending, message: "x")
        #expect(AppModel.composeErrorFlash(pending) == L("This mail is still downloading: try again in a moment"))
        let cannot = CoreClient.RPCError(code: ComposeError.cannotSend, message: "x", data: ["reason": "no_smtp_server", "account": "perso"])
        #expect(AppModel.composeErrorFlash(cannot) == L("The account %@ has no SMTP server: it cannot send", "perso"))
    }
}

/// The reply through the keys of the geek theme (`InterfaceController`), against
/// a fake core: `r`, the text typed, the saves, ⌘↩, Escape, ⌘⌫, `z`.
@MainActor
struct ComposeControllerTests {
    let core = FakeCore(handler: Fixture.answer)
    let model = AppModel()
    let controller: InterfaceController
    let editor: FakeEditor

    init() async {
        let defaults = TestDefaults.make()
        editor = FakeEditor(model: model)
        controller = InterfaceController(model: model, defaults: defaults, textSize: TextSize())
        let c = controller
        editor.onLeave = { c.leaveText() }
        controller.pasteboard = NSPasteboard(name: NSPasteboard.Name("NiceMailerTests-\(UUID().uuidString)"))
        model.openFile = { _ in }
        model.addressBook = FixtureAddressBook(cards: [:])
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
    }

    func press(_ name: String) {
        var chars = name
        var code: UInt16 = 0
        var mods: NSEvent.ModifierFlags = []
        switch name {
        case "esc": chars = "\u{1b}"; code = KeyCode.escape
        case "ret": chars = "\r"; code = KeyCode.returnKey
        case "cmd-ret": chars = "\r"; code = KeyCode.returnKey; mods = .command
        case "shift-cmd-ret": chars = "\r"; code = KeyCode.returnKey; mods = [.command, .shift]
        case "del": chars = "\u{7f}"; code = KeyCode.delete
        case "cmd-del": chars = "\u{7f}"; code = KeyCode.delete; mods = .command
        case "cmd-esc": chars = "\u{1b}"; code = KeyCode.escape; mods = .command
        case "shift-cmd-t": chars = "T"; mods = [.command, .shift]
        case "shift-alt-cmd-v": chars = "v"; mods = [.command, .shift, .option]
        case "alt-del": chars = "\u{7f}"; code = KeyCode.delete; mods = .option
        case "left": chars = "\u{F702}"; code = KeyCode.left; mods = .function
        case "right": chars = "\u{F703}"; code = KeyCode.right; mods = .function
        case "up": chars = "\u{F700}"; code = KeyCode.up; mods = .function
        case "down": chars = "\u{F701}"; code = KeyCode.down; mods = .function
        case "cmd-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .command]
        case "shift-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift]
        case "shift-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .shift]
        case "shift-alt-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift, .option]
        case "shift-cmd-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .shift, .command]
        case "shift-cmd-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .shift, .command]
        case "shift-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .shift]
        case "cmd-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .command]
        case "cmd-left": chars = "\u{F702}"; code = KeyCode.left; mods = [.function, .command]
        case "shift-alt-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .shift, .option]
        case "shift-alt-right": chars = "\u{F703}"; code = KeyCode.right; mods = [.function, .shift, .option]
        case "cmd-q": chars = "q"; mods = .command
        case "cmd-A": chars = "A"; mods = [.command, .shift]
        case "tab": chars = "\t"; code = KeyCode.tab
        case "shift-tab": chars = "\u{19}"; code = KeyCode.tab; mods = .shift
        case "alt-cmd-b": chars = "b"; code = 11; mods = [.command, .option]
        case "alt-cmd-f": chars = "f"; code = 3; mods = [.command, .option]
        case "alt-cmd-r": chars = "r"; code = 15; mods = [.command, .option]
        case "space": chars = " "; code = 49
        case "cmd-v": chars = "v"; mods = .command
        default:
            if name.hasPrefix("cmd-") { mods = .command; chars = String(name.dropFirst(4)) }
            if name.hasPrefix("ctrl-") { mods = .control; chars = String(name.dropFirst(5)) }
        }
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil,
            characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        // What the app does not take, while the text has the keys, goes to
        // the editor (`handleBodyKey`); with ⌘ or ⌃, nothing is typed.
        if !controller.handle(event), model.composer?.focus == .body, controller.overlay == .none,
           mods.intersection([.command, .control]).isEmpty {
            editor.key(chars)
        }
    }

    func type(_ text: String) {
        for c in text { press(String(c)) }
    }

    /// `r` on the first mail, and the composer open.
    func reply() async {
        press("r")
        _ = await eventually { model.composer != nil }
    }

    @Test func rOpensAReplyToTheMailUnderTheCursor() async throws {
        await reply()
        // Proposed, not written (`reponse.md`, section 5).
        #expect(core.calls("create_draft").isEmpty)
        #expect(model.composer?.isWritten == false)
        let calls = core.calls("prepare_draft")
        #expect(calls.count == 1)
        #expect(calls.first?["reply_to"] as? Int == 10)
        let header = try #require(calls.first?["quote_header"] as? String)
        #expect(header.contains("Sender 1 <sender1@example.org>"), "\(header)")
        let c = try #require(model.composer)
        #expect(c.draft.subject == "Re: Subject 1")
        // The editor opened on the draft, in text only, the cursor at the
        // start (above the quotation), with the keys.
        let load = try #require(editor.loads.last)
        #expect(load == FakeEditor.Load(mode: .text, content: c.draft.body, fromText: false, cursor: 0, focus: true))
        // `r` again while writing: a letter of the text, not a second draft.
        press("r")
        #expect(core.calls("prepare_draft").count == 1)
        #expect(model.composer?.body.hasPrefix("r") == true)
    }

    /// A proposal opens formatted when `compose.format` says so: converted
    /// by the editor, but still a text draft until something changes, so
    /// that leaving it writes nothing (`edition.md`, section 3).
    @Test func aProposalOpensFormattedWhenTheSettingSaysSo() async throws {
        model.composeFormats = ComposeFormats(fonts: [], sizes: [], colors: [], defaultFormat: "html")
        await reply()
        let load = try #require(editor.loads.last)
        #expect(load.mode == .html && load.fromText)
        #expect(model.composer?.format == .text)
        #expect(model.composer?.isDirty == false)
        press("esc")
        #expect(await eventually { model.composer == nil })
        #expect(core.calls("create_draft").isEmpty)
    }

    @Test func lettersAreTextNotCommands() async {
        await reply()
        type("djk;m")
        #expect(model.composer?.body.hasPrefix("djk;m\n") == true)
        #expect(core.calls("move_thread").isEmpty)
        #expect(controller.overlay == .none)
        #expect(model.selectedThreadId == model.threads.first?.id)
    }

    /// In the text, every key but the app's few commands goes to the editor
    /// (`edition.md`, section 7): the Mac's editing keys, ⌘B ⌘I ⌘U, ⌘Z,
    /// ⌘A, ⌘C ⌘X ⌘V, ⌘⌫, ⇥ and ⇧⇥.
    @Test func theEditingKeysAreTheEditors() async {
        await reply()
        let event = { (chars: String, code: UInt16, mods: NSEvent.ModifierFlags) in
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil,
                             characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        }
        let left: [(String, UInt16, NSEvent.ModifierFlags)] = [
            ("b", 11, .command), ("i", 34, .command), ("u", 32, .command), ("k", 40, [.command, .option]), ("z", 6, .command),
            ("Z", 6, [.command, .shift]), ("a", 0, .command), ("c", 8, .command), ("x", 7, .command), ("v", 9, .command),
            ("\u{7f}", KeyCode.delete, .command), ("\u{7f}", KeyCode.delete, .option), ("\u{F702}", KeyCode.left, [.function, .option]),
            ("\u{F700}", KeyCode.up, [.function, .shift, .option]), ("\t", KeyCode.tab, []), ("\u{19}", KeyCode.tab, .shift),
            ("e", 14, .control), ("1", 18, [.command, .option]), ("7", 26, [.command, .shift]), ("q", 12, .command),
        ]
        for (chars, code, mods) in left {
            #expect(controller.handle(event(chars, code, mods)) == false, "\(chars) \(mods)")
        }
        #expect(model.composer != nil)
        #expect(model.composer?.focus == .body)
        #expect(core.calls("discard_draft").isEmpty)
    }

    /// ⌃I opens the AI menu (⌘I is the italic); ⌘⎋ abandons the draft (⌘⌫
    /// is the Mac's "delete to the start of the line").
    @Test func theAppsCommandsInTheText() async {
        await reply()
        press("cmd-del")
        #expect(model.composer != nil, "⌘⌫ is the editor's")
        press("cmd-esc")
        #expect(await eventually { model.composer == nil })
        #expect(model.flash == L("Reply abandoned · z to restore it"))
    }

    /// Escape belongs to a dialog of the editor while one is open (the
    /// link, a menu of the bar), then leaves the reply again.
    @Test func escapeIsTheEditorsWhileItsDialogIsOpen() async {
        await reply()
        var s = EditorStateView()
        s.modal = true
        editor.post(s)
        let esc = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                                   characters: "\u{1b}", charactersIgnoringModifiers: "\u{1b}", isARepeat: false, keyCode: KeyCode.escape)!
        #expect(controller.handle(esc) == false)
        #expect(model.composer != nil)
        editor.post(EditorStateView())
        press("esc")
        #expect(await eventually { model.composer == nil })
    }

    /// ⌥⇧⌘V puts the text of the pasteboard alone in place of the
    /// selection; files copied in the Finder are attached either way.
    @Test func pasteAndMatchStyle() async {
        await reply()
        controller.pasteboard.clearContents()
        controller.pasteboard.setString("one\ntwo", forType: .string)
        press("shift-alt-cmd-v")
        #expect(editor.replacements == ["one\ntwo"])
        #expect(model.composer?.body.hasPrefix("one\ntwo") == true)
    }

    /// A click in the text while another field has the keys gives them to
    /// the text: the editor says it has the focus.
    @Test func aClickInTheTextGivesItTheKeys() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        #expect(model.composer?.focus == .subject)
        #expect(editor.blurCount == 1)
        var s = EditorStateView()
        s.focused = true
        controller.editorStateChanged(s)
        #expect(model.composer?.focus == .body)
        #expect(editor.focusCount >= 1)
    }

    /// What another app writes into the text (Writing Tools, a grammar
    /// checker) is the editor's change like any other: saved.
    @Test func anotherAppsChangeIsSaved() async {
        await reply()
        editor.userTyped("Merci beaucoup ", at: 0)
        let saved = { (core.calls("update_draft").last ?? core.calls("create_draft").last)?["body"] as? String }
        #expect(await eventually { saved()?.hasPrefix("Merci beaucoup ") == true })
    }

    /// The first pause writes the draft proposed, with the text typed
    /// (`create_draft`); the next ones save it (`update_draft`).
    @Test func theTextIsSavedAfterAPause() async {
        await reply()
        type("Merci")
        #expect(core.calls("create_draft").isEmpty)
        #expect(await eventually { core.calls("create_draft").count == 1 })
        let write = core.calls("create_draft")[0]
        #expect(write["kind"] as? String == "reply_all")
        #expect(write["reply_to"] as? Int == 10)
        #expect((write["body"] as? String)?.hasPrefix("Merci\n\n") == true)
        #expect(await eventually { model.composer?.isWritten == true && model.composer?.isDirty == false })
        #expect(model.composer?.draft.id == 901)
        #expect(model.composer?.revision == 1)
        #expect(core.calls("update_draft").isEmpty)
        // The next save sends the revision of the draft written.
        type("!")
        #expect(await eventually { core.calls("update_draft").count == 1 })
        #expect(core.calls("update_draft")[0]["revision"] as? Int == 1)
        #expect(await eventually { model.composer?.revision == 2 })
        #expect(core.calls("create_draft").count == 1)
    }

    @Test func commandReturnSendsAndZCancelsDuringTheDelay() async {
        await reply()
        type("Merci")
        press("cmd-ret")
        #expect(await eventually { model.composer == nil })
        let send = core.calls("send_draft")
        #expect(send.count == 1)
        #expect(send.first?["id"] as? Int == 901)
        #expect((send.first?["body"] as? String)?.hasPrefix("Merci") == true)
        #expect(model.flash == L("Sending in %lld s · z to cancel", 5) || model.flash == L("Sending in %lld s · z to cancel", 4))
        #expect(model.undoStack.last?.cancelSend == 901)
        // `z`: the mail does not leave, the reply is open again.
        press("z")
        #expect(await eventually { model.composer != nil })
        #expect(core.calls("cancel_send").first?["id"] as? Int == 901)
        #expect(model.composer?.body.hasPrefix("Merci") == true)
        // The flash comes after the reply is open again (`cancelSend` says
        // it once `openComposer` returned): wait for it too, or a busy
        // machine reads the flash of the sending.
        #expect(await eventually { model.flash == L("Sending cancelled: the reply is open again") })
    }

    /// ⇧⌘↩ asks where the conversation goes, then sends with that choice;
    /// Escape goes back to the text without sending.
    @Test func shiftCommandReturnChoosesTheFilingThenSends() async {
        await reply()
        type("Merci")
        press("shift-cmd-ret")
        #expect(controller.activeChoice == .sendThen)
        #expect(controller.modeLabel == "ASK")
        // The current filing marked; the trial option apart.
        let entries = controller.choiceEntries(.sendThen)
        #expect(entries.map(\.key) == ["a", "w", "t", "s", "esc"])
        #expect(entries.first?.detail == "•")
        #expect(entries[3].gapBefore)
        // Escape: back to the text, nothing sent, letters are text again.
        press("esc")
        #expect(controller.activeChoice == nil)
        #expect(model.composer != nil)
        type("!")
        #expect(model.composer?.body.hasPrefix("Merci!") == true)
        #expect(core.calls("send_draft").isEmpty)
        // `w`: sent, the conversation to go to Waiting.
        press("shift-cmd-ret")
        press("w")
        #expect(await eventually { model.composer == nil })
        let send = core.calls("send_draft")
        #expect(send.count == 1)
        #expect(send.first?["after_send"] as? String == "waiting")
        #expect((send.first?["body"] as? String)?.hasPrefix("Merci!") == true)
    }

    /// The line "Filing" (`reponse.md`, section 8): ⌥⌘R, or Return on the
    /// line reached by Tab, opens its choice in place; a choice changes
    /// the line and the draft without sending, and ⌘↩ applies it.
    @Test func theFilingLineChoosesWithoutSending() async {
        await reply()
        type("Merci")
        press("alt-cmd-r")
        #expect(controller.activeChoice == .filing)
        // The keys stay in the text: Escape gives them back there.
        #expect(model.composer?.focus == .body)
        #expect(controller.choiceEntries(.filing).map(\.key) == ["a", "w", "t", "s", "esc"])
        press("esc")
        #expect(controller.activeChoice == nil)
        #expect(model.composer?.focus == .body)
        // ⇧Tab from the text reaches the line; a key of the panel chooses
        // at once there.
        press("shift-tab")
        #expect(model.composer?.focus == .filing)
        press("w")
        #expect(model.composer?.headers.afterSend == "waiting")
        #expect(Compose.filingValue(model.composer!.draft, chosen: model.composer?.headers.afterSend) == Role.name("waiting"))
        #expect(await eventually { core.calls("update_draft").contains { $0["after_send"] as? String == "waiting" } })
        // Return opens the panel; `s`: it stays where it is.
        press("ret")
        #expect(controller.activeChoice == .filing)
        press("s")
        #expect(controller.activeChoice == nil)
        #expect(model.composer?.headers.afterSend == "stay")
        #expect(core.calls("send_draft").isEmpty)
        // Tab goes on to the text; ⌘↩ sends with the choice made.
        press("tab")
        #expect(model.composer?.focus == .body)
        press("w")
        #expect(model.composer?.headers.afterSend == "stay", "a letter in the text is text")
        press("alt-cmd-r")
        press("t")
        press("cmd-ret")
        #expect(await eventually { model.composer == nil })
        #expect(core.calls("update_draft").contains { $0["after_send"] as? String == "todo" })
    }

    /// ⌘↩ sends without a choice: the core keeps the one made earlier, or
    /// applies its preselection.
    @Test func commandReturnSendsWithoutAChoice() async {
        await reply()
        press("cmd-ret")
        #expect(await eventually { core.calls("send_draft").count == 1 })
        #expect(core.calls("send_draft").first?["after_send"] == nil)
    }

    /// A new mail files itself (`reponse.md`, section 8, "Nouveau mail"):
    /// ⇧⌘↩ asks where the mail written goes, Sent being the preselection,
    /// and the choice is sent with it.
    @Test func shiftCommandReturnFilesANewMail() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: 10)
            d["kind"] = "new"
            d["reply_to"] = NSNull()
            d["thread_id"] = NSNull()
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        press("c")
        #expect(await eventually { model.composer != nil })
        type("Bonjour")
        press("shift-cmd-ret")
        #expect(controller.activeChoice == .sendThen)
        // The mail, not a conversation; Sent is where it stays by default.
        #expect(controller.choiceTitle(.sendThen) == L("Send, then file this mail in"))
        let entries = controller.choiceEntries(.sendThen)
        #expect(entries.map(\.key) == ["a", "w", "t", "s", "esc"])
        #expect(entries[3].label == L("leave it in Sent"))
        #expect(entries[3].detail == "•")
        #expect(entries.first?.detail == nil)
        // `w`: sent, the mail to go to Waiting.
        press("w")
        #expect(await eventually { core.calls("send_draft").count == 1 })
        #expect(core.calls("send_draft").first?["after_send"] as? String == "waiting")
    }

    /// A forward files nothing (`reponse.md`, section 8): ⇧⌘↩ says so and
    /// sends nothing.
    @Test func aForwardHasNothingToFile() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: 10)
            d["kind"] = "forward"
            d["reply_to"] = NSNull()
            d["forward_of"] = 10
            d["thread_id"] = NSNull()
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        press("F")
        #expect(await eventually { model.composer != nil })
        press("shift-cmd-ret")
        #expect(controller.activeChoice == nil)
        #expect(model.flash == L("A forward files nothing: %@ to send", "⌘↩"))
        #expect(core.calls("send_draft").isEmpty)
    }

    /// No filing offered (a conversation in Archive, Newsletter…): ⇧⌘↩
    /// says so and sends nothing.
    @Test func nothingToChooseOutsideTheWorkFolders() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: params["reply_to"] as? Int ?? 10)
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        await reply()
        press("shift-cmd-ret")
        #expect(controller.activeChoice == nil)
        #expect(model.flash == L("This conversation stays where it is: nothing to choose · %@ to send", "⌘↩"))
        #expect(core.calls("send_draft").isEmpty)
    }

    /// The recipient lines (`reponse.md`, section 6): typed text becomes
    /// an address on Return or a comma, the suggestions are chosen with the
    /// arrows, ⌫ takes the last one back, what is not an address stays.
    @Test func recipientsAreTypedAndSuggested() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        #expect(model.composer?.focus == .to)
        // Letters are text of the line, not commands nor the body.
        type("al")
        #expect(model.composer?.line.text == "al")
        #expect(await eventually { model.composer?.suggestions.map(\.addr) == ["alice@example.org", "albert@example.org"] })
        #expect(model.composer?.suggestionIndex == 0)
        press("down")
        press("ret")
        #expect(model.composer?.headers.to.last?.addr == "albert@example.org")
        #expect(model.composer?.line.text == "")
        // A typed address, ended by a comma.
        type("carl@example.org,")
        #expect(await eventually { model.composer?.headers.to.last?.addr == "carl@example.org" })
        // Not an address: it stays, said in the status bar.
        type("nope")
        press("ret")
        #expect(await eventually { model.flash == L("Not an address: %@", "nope") })
        #expect(model.composer?.line.text == "nope")
        // ⌫ until the line is empty, then once more: carl comes back,
        // selected, and one more ⌫ removes it whole.
        for _ in 0..<5 { press("del") }
        #expect(model.composer?.line.text == "carl@example.org")
        #expect(model.composer?.line.selectedAll == true)
        #expect(model.composer?.headers.to.last?.addr == "albert@example.org")
        press("del")
        #expect(model.composer?.line.text == "")
        #expect(model.composer?.line.selectedAll == false)
        // Saved with the next pause: the whole To line.
        #expect(await eventually { core.calls("update_draft").contains { ($0["to"] as? [[String: Any]])?.count == 2 } })
        #expect(core.calls("update_draft").allSatisfy { $0["body"] == nil })
    }

    /// A click on an address takes that one back into its line, selected,
    /// wherever it sits (`reponse.md`, section 6, "Corriger"): removing or
    /// correcting an address no longer means taking back every one after
    /// it. What was being typed becomes an address first, so nothing typed
    /// is lost.
    @Test func aClickOnAnAddressTakesItBack() async {
        await reply()
        controller.focusCompose(.to)
        type("zoe@example.org,")
        #expect(await eventually { model.composer?.headers.to.count == 2 })
        let first = model.composer?.headers.to.first?.addr ?? ""
        type("dan@example.org")
        controller.clickRecipient(.to, 0)
        #expect(await eventually { model.composer?.line.text == first })
        #expect(model.composer?.line.selectedAll == true)
        #expect(model.composer?.focus == .to)
        let left = model.composer?.headers.to.map(\.addr) ?? []
        #expect(!left.contains(first))
        #expect(left == ["zoe@example.org", "dan@example.org"])
        // Delete: the address is gone, and the line is free again.
        press("del")
        #expect(model.composer?.line.text == "")
        #expect(model.composer?.headers.to.map(\.addr) == ["zoe@example.org", "dan@example.org"])
    }

    /// ⌥⌘B shows the Bcc line; an address typed and not ended is sent
    /// with the mail: saved before `send_draft`.
    @Test func bccAndAPendingAddressGoWithTheMail() async {
        await reply()
        press("alt-cmd-b")
        #expect(model.composer?.showsBcc == true)
        #expect(model.composer?.focus == .bcc)
        type("boss@example.org")
        press("cmd-ret")
        #expect(await eventually { core.calls("send_draft").count == 1 })
        let update = core.calls("update_draft").last
        #expect((update?["bcc"] as? [[String: Any]])?.first?["addr"] as? String == "boss@example.org")
    }

    /// The button of the Cc line opens the Bcc line and gives it the keys;
    /// a second click hides it, the keys going back to Cc.
    @Test func theBccButtonShowsAndHidesTheLine() async {
        await reply()
        #expect(model.composer?.showsBcc == false)
        controller.toggleBcc()
        #expect(model.composer?.showsBcc == true)
        #expect(model.composer?.focus == .bcc)
        controller.toggleBcc()
        #expect(model.composer?.showsBcc == false)
        #expect(model.composer?.focus == .cc)
    }

    /// Hiding the line leaves the keys where they are when it did not have
    /// them: the text being written keeps its cursor.
    @Test func hidingTheBccLineLeavesTheKeysElsewhere() async {
        await reply()
        controller.toggleBcc()
        controller.focusCompose(.subject)
        controller.toggleBcc()
        #expect(model.composer?.showsBcc == false)
        #expect(model.composer?.focus == .subject)
    }

    /// A Bcc line that holds an address, or one being typed, stays on
    /// screen: the mail must not go to someone the window no longer shows.
    @Test func aBccLineWithAnAddressCannotBeHidden() async {
        await reply()
        controller.toggleBcc()
        type("boss@example.org")
        controller.toggleBcc()
        #expect(model.composer?.showsBcc == true)
        #expect(model.composer?.focus == .bcc)
        #expect(model.composer?.line.text == "boss@example.org")
        press("ret")
        #expect(await eventually { model.composer?.headers.bcc.count == 1 })
        controller.toggleBcc()
        #expect(model.composer?.showsBcc == true)
        #expect(model.composer?.headers.bcc.map(\.addr) == ["boss@example.org"])
    }

    /// A text that is not an address stops the sending.
    @Test func aWrongAddressStopsTheSending() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        type("nope")
        press("cmd-ret")
        #expect(await eventually { model.flash == L("Not an address: %@", "nope") })
        #expect(core.calls("send_draft").isEmpty)
        #expect(model.composer != nil)
    }

    /// The subject is a line of its own: ⇧Tab from the text, Return back
    /// to the text, saved like the rest.
    @Test func theSubjectIsEdited() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        #expect(model.composer?.focus == .subject)
        #expect(model.composer?.subjectLine.text == "Re: Subject 1")
        type(" (suite)")
        #expect(model.composer?.headers.subject == "Re: Subject 1 (suite)")
        press("ret")
        #expect(model.composer?.focus == .body)
        type("x")
        #expect(model.composer?.body.hasPrefix("x") == true)
        #expect(await eventually { core.calls("update_draft").last?["subject"] as? String == "Re: Subject 1 (suite)" })
    }

    /// The subject answers the editing keys of every macOS field: ⇧⌥← a
    /// word, ⌘A all, ⌘C ⌘X ⌘V, typing over a selection.
    @Test func theSubjectSelectsLikeAMacField() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        #expect(model.composer?.focus == .subject)
        press("shift-alt-left")
        #expect(model.composer?.subjectLine.selectedText == "1")
        press("shift-alt-left")
        #expect(model.composer?.subjectLine.selectedText == "Subject 1")
        press("cmd-c")
        #expect(controller.pasteboard.string(forType: .string) == "Subject 1")
        type("Devis")
        #expect(model.composer?.headers.subject == "Re: Devis")
        press("cmd-a")
        #expect(model.composer?.subjectLine.selectedAll == true)
        press("cmd-x")
        #expect(model.composer?.headers.subject == "")
        #expect(controller.pasteboard.string(forType: .string) == "Re: Devis")
        press("cmd-v")
        #expect(model.composer?.headers.subject == "Re: Devis")
        // ⇧⌥→ from the start selects the first word; ⌘A is not the list's
        // "mark all" here.
        press("cmd-left")
        press("shift-alt-right")
        #expect(model.composer?.subjectLine.selectedText == "Re")
        #expect(model.marked.isEmpty)
        #expect(await eventually { core.calls("update_draft").last?["subject"] as? String == "Re: Devis" })
    }

    /// Escape closes the suggestions first, then leaves the reply.
    @Test func escapeClosesTheSuggestionsFirst() async {
        await reply()
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        press("shift-tab")
        type("b")
        #expect(await eventually { model.composer?.suggestions.isEmpty == false })
        press("esc")
        #expect(model.composer?.suggestions.isEmpty == true)
        #expect(model.composer != nil)
        // `b` is not an address: the line is emptied before leaving.
        press("del")
        press("esc")
        #expect(await eventually { model.composer == nil })
    }

    /// A temporary folder standing for `incoming.noindex`, and a file to
    /// attach outside it.
    func attachmentFixture() throws -> (incoming: URL, file: URL) {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("nm-attach-\(UUID().uuidString)")
        let incoming = root.appendingPathComponent("incoming.noindex")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let file = root.appendingPathComponent("devis été.pdf")
        try Data("%PDF".utf8).write(to: file)
        model.incomingDirectory = incoming
        return (incoming, file)
    }

    /// ⇧⌘A (`brouillons.md`, section 7): the file chosen is copied into
    /// `incoming.noindex` under a plain name, then given to the core; Tab
    /// reaches the line of files, ⌫ removes the one selected.
    @Test func filesAreAttachedAndRemoved() async throws {
        let (incoming, file) = try attachmentFixture()
        model.chooseFiles = { [file] }
        await reply()
        press("cmd-A")
        #expect(await eventually { model.composer?.attachments.count == 1 })
        let call = core.calls("add_draft_attachment").first
        #expect(call?["filename"] as? String == "devis été.pdf")
        #expect(call?["mime_type"] as? String == "application/pdf")
        #expect(call?["revision"] as? Int == 1)
        let staged = try #require(call?["staged"] as? String)
        #expect(staged.allSatisfy { $0.isLetter || $0.isNumber || $0 == "-" })
        #expect(FileManager.default.fileExists(atPath: incoming.appendingPathComponent(staged).path))
        #expect(model.composer?.revision == 2)
        #expect(model.flash == L("Attached %@", "devis été.pdf"))
        // The line of files is a field: ⇧Tab from the text reaches it.
        // Over the line "Filing" first, between the subject and the text.
        press("shift-tab")
        press("shift-tab")
        #expect(model.composer?.focus == .attachments)
        press("del")
        #expect(await eventually { model.composer?.attachments.isEmpty == true })
        #expect(core.calls("remove_draft_attachment").first?["revision"] as? Int == 2)
        #expect(model.composer?.focus == .body)
    }

    /// Files copied in the Finder and pasted with ⌘V in the text are
    /// attached, not typed; a folder is refused.
    @Test func pastedFilesAreAttachedAndFoldersRefused() async throws {
        let (incoming, file) = try attachmentFixture()
        await reply()
        controller.pasteboard.clearContents()
        controller.pasteboard.writeObjects([file as NSURL])
        press("cmd-v")
        #expect(await eventually { model.composer?.attachments.count == 1 })
        #expect(model.composer?.body.hasPrefix("\n") == true)
        #expect(editor.keys.isEmpty, "not pasted as text")
        await model.attach([incoming.deletingLastPathComponent()])
        #expect(model.flash == L("A folder cannot be attached: %@", incoming.deletingLastPathComponent().lastPathComponent))
        #expect(core.calls("add_draft_attachment").count == 1)
    }

    @Test func tooLateToCancel() async {
        core.handler = { method, params in
            method == "cancel_send" ? CoreClient.RPCError(code: ComposeError.sendStarted, message: "too late") : Fixture.answer(method, params)
        }
        await reply()
        press("cmd-ret")
        _ = await eventually { model.composer == nil }
        press("z")
        #expect(await eventually { model.flash == L("Too late: the mail is leaving") })
        #expect(model.composer == nil)
    }

    @Test func escapeKeepsTheDraftAndRResumesIt() async {
        await reply()
        type("Merci")
        press("esc")
        #expect(await eventually { model.composer == nil })
        #expect(model.flash == L("Reply kept in Drafts · r to resume"))
        // Written at once, without waiting for the pause, then closed: the
        // core files it in Drafts.
        #expect(await eventually { core.calls("create_draft").count == 1 })
        #expect((core.calls("create_draft").first?["body"] as? String)?.hasPrefix("Merci") == true)
        #expect(await eventually { core.calls("close_draft").first?["id"] as? Int == 901 })
        // Keys are commands again.
        press("j")
        #expect(model.selectedThreadId == model.threads[1].id)
    }

    /// Each button of the title line of the reply runs what its key runs
    /// (`InterfaceController.runComposeCommand`, `reponse.md`, section 6).
    @Test func eachCommandOfTheTitleLineDoesWhatItsKeyDoes() async throws {
        let (_, file) = try attachmentFixture()
        model.chooseFiles = { [file] }
        await reply()
        type("Merci")
        // Attach: the open panel, then the file attached, as ⇧⌘A.
        controller.runComposeCommand(.attach)
        #expect(await eventually { model.composer?.attachments.count == 1 })
        // Send then…: the question of the filing, as ⇧⌘↩.
        controller.runComposeCommand(.sendThen)
        #expect(controller.activeChoice == .sendThen)
        press("esc")
        #expect(controller.activeChoice == nil)
        // From: "Send from", as ⌥⌘F (one address here: the status bar
        // says so).
        controller.runComposeCommand(.from)
        #expect(model.flash != nil || controller.activeChoice == .sendFrom)
        // Format: the editor converts, as ⇧⌘T.
        controller.runComposeCommand(.format)
        #expect(await eventually { editor.modes.last?.mode == .html })
        // Keep: back to the mail, the reply in Drafts, as Escape.
        controller.runComposeCommand(.keep)
        #expect(await eventually { model.composer == nil })
        #expect(await eventually { core.calls("close_draft").count == 1 })
    }

    /// The button abandon drops the reply, as ⌘⎋.
    @Test func theButtonAbandonDropsTheReply() async {
        await reply()
        type("Encore")
        #expect(await eventually { core.calls("create_draft").count == 1 })
        controller.runComposeCommand(.abandon)
        #expect(await eventually { model.composer == nil })
        #expect(await eventually { core.calls("discard_draft").count == 1 })
    }

    /// The button send queues the reply, as ⌘↩.
    @Test func theButtonSendSendsTheReply() async {
        await reply()
        type("Envoi")
        controller.runComposeCommand(.send)
        #expect(await eventually { core.calls("send_draft").count == 1 })
    }

    /// Tooltips show after 300 ms, registered as a default: a value the
    /// user wrote wins.
    @Test func tooltipsShowSoonUnlessTheUserSaysOtherwise() throws {
        let name = "NiceMailerTests-tooltips-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: name))
        defer { defaults.removePersistentDomain(forName: name) }
        Tooltips.register(in: defaults)
        #expect(defaults.integer(forKey: Tooltips.delayKey) == 300)
        defaults.set(1000, forKey: Tooltips.delayKey)
        Tooltips.register(in: defaults)
        #expect(defaults.integer(forKey: Tooltips.delayKey) == 1000)
    }

    /// The tooltip of the Bcc button says what a click does now.
    @Test func theBccButtonSaysWhatAClickDoes() {
        #expect(Compose.bccHelp(shown: false, canHide: true) == L("Show the Bcc line: recipients the others do not see"))
        #expect(Compose.bccHelp(shown: true, canHide: true) == L("Hide the Bcc line"))
        #expect(Compose.bccHelp(shown: true, canHide: false) == L("The Bcc line holds addresses: it stays shown"))
    }

    /// The buttons follow the keys of `keymap.toml`, in the order of the
    /// line; keep is Escape, which no keymap changes.
    @Test func theButtonsRemindTheKeysInEffect() {
        let keymap = model.keymap
        #expect(ComposeCommand.allCases.map(\.rawValue) == ["send", "send-then", "attach", "from", "format", "keep", "abandon"])
        #expect(ComposeCommand.attach.key(keymap) == keymap.mention(.composeAttach, in: Keymap.composeChain))
        #expect(ComposeCommand.send.key(keymap) == keymap.mention(.composeSend, in: Keymap.composeChain))
        #expect(ComposeCommand.format.key(keymap) == "⇧⌘T")
        // Escape written as the other keys write it: "esc", as in "⌘esc".
        #expect(ComposeCommand.keep.key(keymap) == KeyChord.display("esc"))
        #expect(ComposeCommand.abandon.key(keymap).hasSuffix(ComposeCommand.keep.key(keymap)))
        #expect(ComposeCommand.keep.action == nil)
        // Each has its own icon for a narrow line, a symbol of the system.
        let icons = ComposeCommand.allCases.map(\.icon)
        #expect(Set(icons).count == icons.count)
        #expect(icons.allSatisfy { NSImage(systemSymbolName: $0, accessibilityDescription: nil) != nil })
        // Every button explains itself in its tooltip.
        #expect(ComposeCommand.allCases.allSatisfy { !$0.help.isEmpty && $0.help != $0.name })
    }

    @Test func commandDeleteAbandonsAndZRestores() async {
        await reply()
        type("Mon texte")
        // Written at the pause, then abandoned: the core drops it.
        #expect(await eventually { core.calls("create_draft").count == 1 })
        press("cmd-esc")
        #expect(await eventually { model.composer == nil })
        #expect(core.calls("discard_draft").first?["id"] as? Int == 901)
        #expect(model.flash == L("Reply abandoned · z to restore it"))
        // `z`: proposed again with its text, open at once, written at the
        // pause even if nothing more is typed.
        press("z")
        #expect(await eventually { model.composer != nil })
        let restore = core.calls("prepare_draft").last
        #expect(restore?["reply_to"] as? Int == 10)
        #expect((restore?["body"] as? String)?.hasPrefix("Mon texte") == true)
        #expect(await eventually { core.calls("create_draft").count == 2 })
        #expect((core.calls("create_draft").last?["body"] as? String)?.hasPrefix("Mon texte") == true)
    }

    /// Abandoned before the pause: never written, nothing to discard in
    /// the core; `z` gives the text back all the same.
    @Test func aReplyAbandonedBeforeThePauseWasNeverWritten() async {
        await reply()
        editor.reportsChanges = false
        type("Vite")
        press("cmd-esc")
        #expect(await eventually { model.composer == nil })
        #expect(core.calls("create_draft").isEmpty)
        #expect(core.calls("discard_draft").isEmpty)
        #expect(model.flash == L("Reply abandoned · z to restore it"))
        press("z")
        // The text the editor still held (its pause had not come) is given
        // back too: taken with `flush` before abandoning.
        #expect(await eventually { model.composer?.body.hasPrefix("Vite") == true })
    }

    /// `r` then Escape without a word: nothing written, nothing closed,
    /// and the status bar says so. During an import, `r` never waits for
    /// the database (`reponse.md`, section 5).
    @Test func aReplyLeftAsProposedLeavesNothing() async {
        await reply()
        press("esc")
        #expect(await eventually { model.composer == nil })
        #expect(model.flash == L("Nothing written: no draft kept"))
        try? await Task.sleep(for: .milliseconds(700))
        #expect(core.calls("create_draft").isEmpty)
        #expect(core.calls("update_draft").isEmpty)
        #expect(core.calls("close_draft").isEmpty)
    }

    /// Sent without a word typed: written first, then sent, the id of the
    /// draft written.
    @Test func aProposalSentIsWrittenFirst() async {
        await reply()
        press("cmd-ret")
        #expect(await eventually { core.calls("send_draft").count == 1 })
        let order = core.calls.map(\.method).filter { ["create_draft", "send_draft"].contains($0) }
        #expect(order == ["create_draft", "send_draft"])
        #expect(core.calls("send_draft").first?["id"] as? Int == 901)
        #expect(core.calls("send_draft").first?["revision"] as? Int == 1)
    }

    /// Several things need the draft written at once (a file dropped while
    /// the pause saves): it is written once, the others wait for it.
    @Test func theDraftIsWrittenOnce() async {
        await reply()
        model.composer?.body = "Merci"
        async let a = model.ensureWritten()
        async let b = model.ensureWritten()
        let (x, y) = await (a, b)
        #expect(x && y)
        #expect(core.calls("create_draft").count == 1)
        #expect(model.composer?.draft.id == 901)
    }

    /// The core cannot write it (the mail's body is gone…): the reply stays
    /// open with its text, the status bar says why, nothing else is called.
    @Test func aDraftThatCannotBeWrittenStaysOpen() async {
        core.handler = { method, params in
            method == "create_draft" ? Self.noSMTP : Fixture.answer(method, params)
        }
        await reply()
        type("Merci")
        #expect(await eventually { model.flash == L("No account can send: add an SMTP server to one") })
        #expect(model.composer?.isWritten == false)
        #expect(model.composer?.body.hasPrefix("Merci") == true)
        #expect(core.calls("update_draft").isEmpty)
    }

    @Test func theEventsOfTheSending() async {
        await reply()
        press("cmd-ret")
        _ = await eventually { model.composer == nil }
        // Accepted: the step that cancelled the sending becomes the one
        // that undoes the filing.
        model.draftEvent("DraftSent", ["draft_id": .int(901), "moved_to": .string("archive"), "undo": .string("5:9")])
        #expect(model.flash == L("Sent") + " · " + L("filed in %@", Role.name("archive")) + " · " + L("z: undo the filing"))
        #expect(model.undoStack.last?.tokens == ["5:9"])
        #expect(!model.undoStack.contains { $0.cancelSend == 901 })
        #expect(model.sending.isEmpty)
        press("z")
        #expect(await eventually { core.calls("undo").first?["token"] as? String == "5:9" })
        // Refused for good, or in part.
        model.draftEvent("SendFailed", ["draft_id": .int(902), "message": .string("the mail server refused the mail: 550 no such user"),
                                        "why": .object(["reason": "smtp_refused", "server_text": "550 no such user"])])
        #expect(model.flash == L("Not sent: %@ · r on the mail to reopen the reply", L("The mail server refused the mail: %@", "550 no such user")))
        model.draftEvent("SendPartial", ["draft_id": .int(903), "refused": .strings(["bad@x.fr (550 unknown)"])])
        #expect(model.flash == L("Sent, but the server refused: %@", "bad@x.fr (550 unknown)"))
        // A new mail filed with ⇧⌘↩: the core applies it once the copy in
        // Sent is made (`filing`), so `z` only offers the decisions back.
        model.draftEvent("DraftSent", ["draft_id": .int(904), "filing": .string("waiting"), "undo": .string("11:12")])
        #expect(model.flash == L("Sent") + " · " + L("filed in %@", Role.name("waiting")) + " · " + L("z: undo"))
        #expect(model.undoStack.last?.label == L("decisions of the sending"))
    }

    /// ⌥⌘F: "Send from", the addresses of every account that can send;
    /// a key chooses one, saved with the draft and sent with it. A click
    /// on "From" opens the same choice; Escape leaves the sender as it was.
    @Test func commandOptionFChoosesTheSender() async {
        await reply()
        #expect(await eventually { model.senders.count == 3 })
        press("alt-cmd-f")
        #expect(controller.activeChoice == .sendFrom)
        let entries = controller.choiceEntries(.sendFrom)
        #expect(entries.map(\.key) == ["1", "2", "3", "esc"])
        #expect(entries.first?.detail == "•")
        press("esc")
        #expect(controller.activeChoice == nil)
        #expect(model.composer?.headers.sendAccountId == 1)
        controller.chooseSender()
        press("2")
        #expect(controller.activeChoice == nil)
        #expect(model.composer?.headers.from.addr == "me@work.example")
        #expect(model.composer?.headers.sendAccountId == 2)
        #expect(model.flash == L("Sending from %@", "Me at work <me@work.example> · work"))
        // Letters are text again.
        type("x")
        #expect(model.composer?.body.hasPrefix("x") == true)
        press("cmd-ret")
        #expect(await eventually { core.calls("send_draft").count == 1 })
        let from = core.calls("update_draft").compactMap { $0["from"] as? [String: Any] }.last
        #expect(from?["account_id"] as? Int == 2)
        #expect(from?["addr"] as? String == "me@work.example")
    }

    /// Changing the sender changes the signature (`reponse.md`, section 4,
    /// "Signature"): saved at once, the core answers with the change, which
    /// the editor applies as one step of undo; not when the user typed
    /// meanwhile, the offsets no longer being where the signature is.
    @Test func changingTheSenderPutsItsSignatureInTheEditor() async {
        let change: [String: Any] = ["start": 2, "end": 10, "text": "-- \nSales"]
        core.handler = { method, params in
            if method == "update_draft", params["from"] != nil {
                return ["revision": (params["revision"] as? Int ?? 1) + 1, "signature": change]
            }
            return Fixture.answer(method, params)
        }
        await reply()
        #expect(await eventually { model.senders.count == 3 })
        controller.chooseSender()
        press("3")
        // Saved without waiting for the pause of typing.
        #expect(await eventually { core.calls("update_draft").contains { $0["from"] != nil } })
        #expect(await eventually { editor.ranges.count == 1 })
        #expect(editor.ranges.first?.start == 2 && editor.ranges.first?.end == 10 && editor.ranges.first?.text == "-- \nSales")
        #expect(editor.keptCursor == [true], "the cursor stays where the user writes")

        // Typed meanwhile: the editor's text is no longer the one saved.
        editor.answersFlush = true
        core.handler = { method, params in
            if method == "update_draft", params["from"] != nil {
                // The user types while the core answers.
                Task { @MainActor in self.type("y") }
                return ["revision": (params["revision"] as? Int ?? 1) + 1, "signature": change]
            }
            return Fixture.answer(method, params)
        }
        controller.chooseSender()
        press("1")
        #expect(await eventually { core.calls("update_draft").filter { $0["from"] != nil }.count == 2 })
        try? await Task.sleep(for: .milliseconds(200))
        #expect(editor.ranges.count == 1, "left as it was rather than broken")
    }

    /// A single address that can send: nothing to choose, the status bar
    /// says which.
    @Test func withOneSenderThereIsNothingToChoose() async {
        core.handler = { method, params in
            method == "list_senders" ? ["items": [Fixture.senders[0]]] : Fixture.answer(method, params)
        }
        await reply()
        #expect(await eventually { model.senders.count == 1 })
        press("alt-cmd-f")
        #expect(controller.activeChoice == nil)
        #expect(model.flash == L("Only one address can send: %@", "Me <me@example.org> · perso"))
    }

    /// `r` on a mail of an account that cannot send: the core chose another
    /// account, and the status bar says from which.
    @Test func aReplyFromAnotherAccountIsAnnounced() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: params["reply_to"] as? Int ?? 10)
            d["send_account_id"] = 2
            d["from"] = ["addr": "me@work.example", "name": "Me at work"]
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        await reply()
        #expect(await eventually { model.flash == L("This account cannot send: from %@ · %@ to change", "Me at work <me@work.example> · work", "⌥⌘F") })
    }

    /// The core's refusal when no account can send.
    static let noSMTP = CoreClient.RPCError(code: ComposeError.cannotSend, message: "no account of accounts.toml can send",
                                            data: ["reason": "no_account_can_send"])

    @Test func aMailThatCannotBeAnsweredSaysWhy() async {
        core.handler = { method, params in
            method == "prepare_draft" ? Self.noSMTP : Fixture.answer(method, params)
        }
        press("r")
        #expect(await eventually { model.flash == L("No account can send: add an SMTP server to one") })
        #expect(model.composer == nil)
    }

    /// `R`: a reply to the sender alone, the keys in the text.
    @Test func capitalRRepliesToTheSenderOnly() async {
        press("R")
        #expect(await eventually { model.composer != nil })
        #expect(core.calls("prepare_draft").first?["kind"] as? String == "reply_sender")
        #expect(model.composer?.focus == .body)
    }

    /// `f`: a forward, with the block that introduces the mail in the
    /// app's language; the keys go to To, empty.
    @Test func fForwardsTheMail() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: params["reply_to"] as? Int ?? 10)
            d["kind"] = "forward"
            d["reply_to"] = NSNull()
            d["forward_of"] = params["reply_to"] ?? NSNull()
            d["to"] = []
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false, "warning": NSNull()]
        }
        press("F")
        #expect(await eventually { model.composer != nil })
        let call = core.calls("prepare_draft").first
        #expect(call?["kind"] as? String == "forward")
        let header = call?["quote_header"] as? String ?? ""
        #expect(header.hasPrefix(L("---------- Forwarded message ---------")))
        #expect(header.contains(L("Subject: %@", "Subject 1")))
        #expect(model.composer?.focus == .to)
        type("x")
        #expect(model.composer?.line.text == "x")
        // Not an address: Escape keeps the draft open, to correct it.
        press("esc")
        #expect(await eventually { model.flash == L("Not an address: %@", "x") })
        #expect(model.composer != nil)
        press("del")
        type("dan@example.org")
        press("esc")
        #expect(await eventually { model.composer == nil })
        #expect(model.flash == L("Forward kept in Drafts · f to resume"))
        // Written as a forward of the mail, then given its recipient.
        let written = core.calls("create_draft").first
        #expect(written?["kind"] as? String == "forward")
        #expect(written?["reply_to"] as? Int == 10)
        #expect(written?["quote_header"] as? String == header)
        #expect(await eventually { (core.calls("update_draft").first?["to"] as? [[String: Any]])?.first?["addr"] as? String == "dan@example.org" })
    }

    /// `c`: a new mail from the account of the view; left empty, Escape
    /// says it is dropped.
    @Test func cWritesANewMail() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: 10)
            d["kind"] = "new"
            d["reply_to"] = NSNull()
            d["to"] = []
            d["cc"] = []
            d["subject"] = ""
            d["body"] = ""
            d["thread_id"] = NSNull()
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        press("c")
        #expect(await eventually { model.composer != nil })
        let call = core.calls("prepare_draft").first
        #expect(call?["kind"] as? String == "new")
        #expect(call?["account"] as? Int == 1)
        #expect(call?["reply_to"] == nil)
        #expect(model.composer?.focus == .to)
        #expect(model.composer?.isBlank == true)
        press("esc")
        #expect(await eventually { model.composer == nil })
        #expect(model.flash == L("Empty mail dropped"))
        // Never written: nothing to write, nothing to close.
        #expect(core.calls("create_draft").isEmpty)
        #expect(core.calls("close_draft").isEmpty)
    }

    /// A new mail is in the account that sends it (the core moves it there
    /// when its sender changes account, `docs/sending.md`): abandoned with
    /// ⌘⎋, `z` writes it again from that account, not from the one it was
    /// started in.
    @Test func aNewMailAbandonedComesBackInTheAccountChosen() async {
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: 10)
            d["kind"] = "new"
            d["reply_to"] = NSNull()
            d["thread_id"] = NSNull()
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        press("c")
        #expect(await eventually { model.composer != nil && model.senders.count == 3 })
        type("Bonjour")
        press("alt-cmd-f")
        press("2")
        #expect(model.composer?.headers.sendAccountId == 2)
        press("cmd-esc")
        #expect(await eventually { model.composer == nil })
        press("z")
        #expect(await eventually { core.calls("prepare_draft").count == 2 })
        #expect(core.calls("prepare_draft").last?["account"] as? Int == 2)
    }

    /// Quarantine refuses the reply to the sender and the forward like the
    /// reply to all (`r`, `R`, `F` by default), not a new mail (`c`).
    @Test func quarantineRefusesTheRepliesAndTheForward() {
        #expect(InterfaceController.quarantineRefused.isSuperset(of: [.composeReplyAll, .composeReplySender, .composeForward]))
        #expect(!InterfaceController.quarantineRefused.contains(.composeNew))
    }

    @Test func oneColumnShowsTheReplyInTheWholeWindow() async {
        controller.columns = 1
        await reply()
        #expect(await eventually { controller.reading })
        press("esc")
        _ = await eventually { model.composer == nil }
        // Back to the mail, still in the whole window.
        #expect(controller.reading)
    }
}

/// The editor's text and the core: ⌘↩ sends the very last key, ⇧⌘T
/// switches the mode (`edition.md`, sections 3 and 8).
@MainActor
struct EditorFlowTests {
    let core = FakeCore(handler: Fixture.answer)
    let model = AppModel()
    let controller: InterfaceController
    let editor: FakeEditor

    init() async {
        let defaults = TestDefaults.make()
        editor = FakeEditor(model: model)
        controller = InterfaceController(model: model, defaults: defaults, textSize: TextSize())
        let c = controller
        editor.onLeave = { c.leaveText() }
        controller.pasteboard = NSPasteboard(name: NSPasteboard.Name("NiceMailerTests-\(UUID().uuidString)"))
        model.openFile = { _ in }
        model.addressBook = FixtureAddressBook(cards: [:])
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
        controller.handle(Self.key("r"))
        _ = await eventually { model.composer != nil }
    }

    static func key(_ chars: String, code: UInt16 = 0, _ mods: NSEvent.ModifierFlags = []) -> NSEvent {
        NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil,
                         characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
    }

    /// The editor had not reported the last keys yet (its pause): ⌘↩ asks
    /// for them first, and they leave with the mail.
    @Test func commandReturnSendsTheLastKeyTyped() async {
        editor.reportsChanges = false
        editor.key("M")
        editor.key("!")
        #expect(model.composer?.body.hasPrefix("M!") == false)
        controller.handle(Self.key("\r", code: KeyCode.returnKey, .command))
        #expect(await eventually { core.calls("send_draft").count == 1 })
        #expect(editor.flushCount >= 1)
        #expect((core.calls("send_draft").first?["body"] as? String)?.hasPrefix("M!") == true)
        #expect(core.calls("send_draft").first?["body_format"] as? String == "text")
    }

    /// An editor that does not answer: nothing is sent on an older text.
    @Test func noAnswerNoSending() async {
        editor.answersFlush = false
        controller.handle(Self.key("\r", code: KeyCode.returnKey, .command))
        #expect(await eventually { model.flash == L("Not sent: the text could not be read · try again") })
        #expect(core.calls("send_draft").isEmpty)
        #expect(model.composer != nil)
    }

    /// Escape keeps the last keys too.
    @Test func escapeKeepsTheLastKeyTyped() async {
        editor.reportsChanges = false
        editor.key("K")
        controller.handle(Self.key("\u{1b}", code: KeyCode.escape))
        #expect(await eventually { core.calls("create_draft").count == 1 })
        #expect((core.calls("create_draft").first?["body"] as? String)?.hasPrefix("K") == true)
    }

    /// ⇧⌘T: to formatted, the editor converts the text and the draft is
    /// saved as HTML; back to text only, the core gives the text.
    @Test func shiftCommandTSwitchesTheMode() async throws {
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { editor.modes.count == 1 })
        #expect(editor.modes.first?.mode == .html)
        #expect(await eventually { model.composer?.format == .html })
        let saved = { (core.calls("update_draft").last ?? core.calls("create_draft").last) }
        #expect(await eventually { saved()?["body_format"] as? String == "html" })
        #expect((saved()?["body"] as? String)?.hasPrefix("<p>") == true)
        // Back: the core makes the text of the HTML (`html_to_text`).
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { editor.modes.count == 2 })
        #expect(core.calls("html_to_text").count == 1)
        #expect(editor.modes.last?.mode == .text)
        #expect(await eventually { model.composer?.format == .text })
    }

    /// ⇧⌘T makes the mode it converts to the mode of the next mails: the
    /// core writes `compose.format` (`edition.md`, section 3), and the next
    /// reply opens formatted.
    @Test func shiftCommandTWritesTheDefaultMode() async throws {
        #expect(model.composeFormats.defaultFormat == "text")
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { core.calls("config_set_compose_format").count == 1 })
        #expect(core.calls("config_set_compose_format")[0]["format"] as? String == "html")
        #expect(await eventually { model.composeFormats.defaultFormat == "html" })
        // Back to text only: written too.
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { core.calls("config_set_compose_format").count == 2 })
        #expect(core.calls("config_set_compose_format")[1]["format"] as? String == "text")
        #expect(await eventually { model.composeFormats.defaultFormat == "text" })
    }

    /// The warning of lost formatting writes nothing; nor does a switch to
    /// the mode that is already the default.
    @Test func onlyAConversionWritesTheDefault() async {
        core.handler = { method, params in
            method == "html_to_text" ? ["text": "Bold", "formatted": true] : Fixture.answer(method, params)
        }
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { core.calls("config_set_compose_format").count == 1 })
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { model.flash == L("The formatting will be lost · %@ again to convert", "⇧⌘T") })
        #expect(core.calls("config_set_compose_format").count == 1, "the warning writes nothing")
        // The default is already html: a draft switched to html again
        // writes nothing.
        await model.rememberComposeFormat(.html)
        #expect(core.calls("config_set_compose_format").count == 1)
    }

    /// `config.toml` refused as it is: the draft changes mode anyway, and
    /// the status bar says the default was not written.
    @Test func aDefaultNotWrittenIsSaid() async {
        core.handler = { method, params in
            if method == "config_set_compose_format" {
                return CoreClient.RPCError(code: -32602, message: "config.toml was not changed: refused",
                                           data: ["reason": "config_not_written", "detail": "refused"])
            }
            return Fixture.answer(method, params)
        }
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { model.composer?.format == .html })
        let said = L("The next mails keep their mode: %@", L("config.toml was not changed: %@", "refused"))
        #expect(await eventually { model.flash == said })
        #expect(model.composeFormats.defaultFormat == "text")
    }

    /// Formatting would be lost: the first ⇧⌘T says so, the second converts.
    @Test func losingTheFormattingIsConfirmed() async {
        core.handler = { method, params in
            method == "html_to_text" ? ["text": "Bold", "formatted": true] : Fixture.answer(method, params)
        }
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { model.composer?.format == .html })
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { model.flash == L("The formatting will be lost · %@ again to convert", "⇧⌘T") })
        #expect(editor.modes.count == 1)
        controller.handle(Self.key("T", [.command, .shift]))
        #expect(await eventually { editor.modes.count == 2 })
        #expect(editor.modes.last?.content == "Bold")
    }

    /// A change of the AI the core applied goes to the editor as one range,
    /// so that ⌘Z there gives the words back.
    @Test func theChangedRangeOfATextIsItsWholeWords() {
        // The whole word: the cursor goes after it.
        let r = Compose.changedRange(old: "Merci beaucop.\n> Hi", new: "Merci beaucoup.\n> Hi")
        #expect(r.start == 6 && r.end == 13 && r.text == "beaucoup")
        let w = Compose.changedRange(old: "je vien jeudi", new: "je vien vendredi")
        #expect(w.start == 8 && w.end == 13 && w.text == "vendredi")
        let all = Compose.changedRange(old: "abc", new: "xyz")
        #expect(all.start == 0 && all.end == 3 && all.text == "xyz")
        // Never inside an emoji (two UTF-16 units).
        let emoji = Compose.changedRange(old: "a 😀 b", new: "a 😃 b")
        #expect(emoji.start == 2 && emoji.end == 4 && emoji.text == "😃")
        let same = Compose.changedRange(old: "x", new: "x")
        #expect(same.start == 1 && same.end == 1 && same.text == "")
    }
}
