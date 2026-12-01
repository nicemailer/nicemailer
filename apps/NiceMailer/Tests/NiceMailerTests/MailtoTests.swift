import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// `mailto:` links read (RFC 6068): a pure function of the URL.
struct MailtoParsingTests {
    func parse(_ s: String) -> MailtoLink? { MailtoLink.parse(URL(string: s)!) }

    @Test func theAddressesTheFieldsAndTheTextAreRead() {
        let link = parse("mailto:alice@example.org,bob@example.org?cc=carol@example.org&bcc=dan@example.org&subject=Devis%20toiture&body=Bonjour%2C%0D%0A%0D%0AMerci")
        #expect(link == MailtoLink(to: "alice@example.org,bob@example.org", cc: "carol@example.org", bcc: "dan@example.org",
                                   subject: "Devis toiture", body: "Bonjour,\n\nMerci"))
    }

    @Test func aBareLinkIsAnEmptyMailAndOtherSchemesAreNotLinks() {
        #expect(parse("mailto:") == MailtoLink())
        #expect(parse("MAILTO:alice@example.org")?.to == "alice@example.org")
        #expect(parse("https://example.org") == nil)
        #expect(parse("nicemailer://m/3f9a0c2b7e41") == nil)
    }

    /// `to=` adds to the addresses before "?"; the names of the fields go
    /// by any case.
    @Test func toFieldsAddToTheAddressesAndNamesIgnoreCase() {
        let link = parse("mailto:alice@example.org?To=bob@example.org&SUBJECT=Hi&to=carol@example.org")
        #expect(link?.to == "alice@example.org, bob@example.org, carol@example.org")
        #expect(link?.subject == "Hi")
        #expect(parse("mailto:?to=bob@example.org")?.to == "bob@example.org")
    }

    /// A "+" is a "+" in a `mailto:` (not a space, as in a web form), and
    /// an "=" in a value is kept.
    @Test func aPlusStaysAPlusAndAValueKeepsItsEqualSigns() {
        let link = parse("mailto:alice+devis@example.org?subject=1+1%3D2&body=a=b")
        #expect(link?.to == "alice+devis@example.org")
        #expect(link?.subject == "1+1=2")
        #expect(link?.body == "a=b")
    }

    /// `attach=` would let a web page attach a file of the Mac to a mail
    /// sent without looking; `from` would choose the account. Left out,
    /// and named once each.
    @Test func attachmentsAndOtherHeadersAreLeftOutAndNamed() {
        let link = parse("mailto:alice@example.org?attach=%2FUsers%2Fx%2F.ssh%2Fid_ed25519&From=boss@example.org&Attach=b&in-reply-to=%3Cx%40y%3E&body=Hi")
        #expect(link?.ignored == ["attach", "from", "in-reply-to"])
        #expect(link?.body == "Hi")
        #expect(link?.to == "alice@example.org")
    }

    /// A line break in a subject or an address list would let a link write
    /// headers of its own: made a space. The text keeps its lines, CRLF
    /// made LF.
    @Test func headersStayOnOneLineAndTheTextKeepsItsLines() {
        let link = parse("mailto:alice@example.org%0D%0ABcc:spy@example.org?subject=Hi%0D%0AX-Evil:%201&body=a%0D%0Ab%0Dc")
        #expect(link?.subject.contains("\n") == false)
        #expect(link?.subject.contains("\r") == false)
        #expect(link?.to.contains("\n") == false)
        #expect(link?.body == "a\nb\nc")
    }

    @Test func brokenEscapesAreKeptAsWrittenAndLongValuesAreCut() {
        #expect(parse("mailto:alice@example.org?subject=100%25%20s%FFr")?.subject == "100%25%20s%FFr")
        let long = String(repeating: "a", count: MailtoLink.maxBody + 50)
        #expect(parse("mailto:?body=\(long)")?.body.count == MailtoLink.maxBody)
        #expect(parse("mailto:?subject=\(long)")?.subject.count == MailtoLink.maxField)
    }
}

/// A `mailto:` link opens a new mail, against the fake core.
@MainActor
struct MailtoFlowTests {
    let core = FakeCore(handler: Fixture.answer)
    let model = AppModel()
    let controller: InterfaceController
    let editor: FakeEditor
    final class Opened { var urls: [URL] = [] }
    let opened = Opened()

    init() async {
        let defaults = TestDefaults.make()
        editor = FakeEditor(model: model)
        controller = InterfaceController(model: model, defaults: defaults, textSize: TextSize())
        let opened = opened
        model.openFile = { opened.urls.append($0) }
        model.addressBook = FixtureAddressBook(cards: [:])
        // A new mail, as the core proposes one: no recipient, no subject,
        // the text given (`body`) or none.
        core.handler = { method, params in
            guard method == "create_draft" || method == "prepare_draft" else { return Fixture.answer(method, params) }
            var d = Fixture.draft(replyTo: 10, body: params["body"] as? String ?? "")
            d["kind"] = "new"
            d["to"] = []
            d["cc"] = []
            d["subject"] = ""
            d["reply_to"] = NSNull()
            d["thread_id"] = NSNull()
            d["after_send_target"] = NSNull()
            return ["draft": Fixture.opened(method, d), "reused": false]
        }
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
    }

    @Test func aLinkFromAnotherAppOpensANewMailFilledIn() async {
        controller.screen = .files
        model.openURL(URL(string: "mailto:alice@example.org?cc=carol@example.org,Bob&bcc=dan@example.org&subject=Devis&body=Bonjour")!)
        // The subject is set last, once the recipients are read.
        #expect(await eventually { model.composer?.headers.subject == "Devis" })
        let c = model.composer
        #expect(c?.headers.to.map(\.addr) == ["alice@example.org"])
        #expect(core.calls("prepare_draft").last?["kind"] as? String == "new")
        #expect(core.calls("prepare_draft").last?["body"] as? String == "Bonjour")
        #expect(c?.headers.cc.map(\.addr) == ["carol@example.org"])
        #expect(c?.headers.bcc.map(\.addr) == ["dan@example.org"])
        #expect(c?.showsBcc == true)
        #expect(c?.headers.subject == "Devis")
        // "Bob" is not an address: it stays in its line, to be corrected.
        #expect(c?.focus == .cc)
        #expect(c?.line.text == "Bob")
        #expect(model.flash == L("Not an address: %@", "Bob"))
        // Shown where `c` shows a new mail.
        #expect(controller.screen == .mail)
    }

    @Test func withARecipientTheKeysGoToTheText() async {
        model.openURL(URL(string: "mailto:alice@example.org")!)
        #expect(await eventually { model.composer?.focus == .body })
        #expect(editor.focusCount >= 1)
        // Saved at the pause, recipients included: closed, nothing is lost.
        #expect(await eventually { !core.calls("create_draft").isEmpty || !core.calls("update_draft").isEmpty })
    }

    @Test func withoutARecipientTheKeysGoToTheToLine() async {
        model.openURL(URL(string: "mailto:?subject=Hello")!)
        #expect(await eventually { model.composer?.headers.subject == "Hello" })
        #expect(model.composer?.focus == .to)
    }

    @Test func aRefusedAttachmentIsSaid() async {
        model.openURL(URL(string: "mailto:alice@example.org?attach=%2Fetc%2Fpasswd")!)
        #expect(await eventually { model.flash == L("Left out of the link: %@", "attach") })
        #expect(model.composer?.attachments.isEmpty == true)
    }

    /// A link clicked in a mail opens the new mail here: handed to the
    /// system, it would open another mail app, or come back to this one.
    @Test func aLinkClickedInAMailIsWrittenHere() async {
        model.openLink(URL(string: "mailto:alice@example.org")!)
        #expect(await eventually { model.composer?.headers.to.map(\.addr) == ["alice@example.org"] })
        #expect(opened.urls.isEmpty)
    }

    /// One mail is written at a time: a link does not replace it.
    @Test func aLinkWhileWritingKeepsTheMailOpen() async {
        model.openURL(URL(string: "mailto:alice@example.org")!)
        #expect(await eventually { model.composer?.focus == .body })
        let first = model.composer?.opened
        model.openURL(URL(string: "mailto:bob@example.org")!)
        #expect(await eventually { model.flash == L("Finish or close the mail being written, then click the link again") })
        #expect(model.composer?.opened == first)
        #expect(model.composer?.headers.to.map(\.addr) == ["alice@example.org"])
    }

    /// A link that launched the app waits for the core.
    @Test func aLinkBeforeTheCoreAnswersWaits() async {
        let cold = AppModel()
        cold.openURL(URL(string: "mailto:alice@example.org")!)
        #expect(cold.pendingMailto?.to == "alice@example.org")
        #expect(cold.composer == nil)
    }

}

/// The menu item that makes NiceMailer the default mail app, against a
/// stand-in for macOS: the Mac's own setting is never read nor changed.
/// Serialized: the stand-in is global (`DefaultMailApp`'s closures), and
/// two tests setting it at once would read each other's.
@MainActor
@Suite(.serialized)
struct DefaultMailAppTests {
    let model = AppModel()

    /// macOS stood in for: what a `mailto:` link opens, and whether the
    /// user accepts in its dialog.
    final class FakeMac {
        var current: String? = "com.apple.mail"
        var accepts = true
        var asked = 0
    }

    func standIn(_ mac: FakeMac, available: Bool = true) {
        DefaultMailApp.available = { available }
        DefaultMailApp.ownIdentifier = { "eu.nicemailer.NiceMailer" }
        DefaultMailApp.current = { mac.current }
        DefaultMailApp.set = {
            mac.asked += 1
            guard mac.accepts else { throw CocoaError(.userCancelled) }
            mac.current = "eu.nicemailer.NiceMailer"
        }
    }

    @Test func theMenuMakesNiceMailerTheDefaultOnceAccepted() async {
        let mac = FakeMac()
        standIn(mac)
        #expect(!DefaultMailApp.isDefault)
        await model.makeDefaultMailApp()
        #expect(mac.asked == 1)
        #expect(DefaultMailApp.isDefault)
        #expect(model.flash == L("NiceMailer is now the default mail app"))
        // Already: macOS is not asked again.
        await model.makeDefaultMailApp()
        #expect(mac.asked == 1)
        #expect(model.flash == L("NiceMailer is already the default mail app"))
    }

    @Test func aRefusalLeavesTheDefaultAsItWas() async {
        let mac = FakeMac()
        mac.accepts = false
        standIn(mac)
        await model.makeDefaultMailApp()
        #expect(mac.current == "com.apple.mail")
        #expect(model.flash == L("The default mail app was not changed"))
    }

    /// Under `swift run`, a bare executable: macOS is not asked.
    @Test func outsideTheBundleNothingIsAsked() async {
        let mac = FakeMac()
        standIn(mac, available: false)
        await model.makeDefaultMailApp()
        #expect(mac.asked == 0)
        #expect(model.flash == L("Only the installed app can be the default mail app"))
    }
}
