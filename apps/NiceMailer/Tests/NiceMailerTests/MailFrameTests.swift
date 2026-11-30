import Foundation
import Testing
import WebKit
@testable import NiceMailer

/// The frame of an HTML message (`MailFrame`): which mails keep their own
/// colours, and, in a web view, that the CSS of a mail stays in its frame.
@MainActor
@Suite(.serialized)
struct MailFrameTests {
    @Test func aMailHasItsOwnDarkModeOnlyThroughItsStyles() {
        let dark = "<style>.a{color:#000}@media (prefers-color-scheme:dark){.a{color:#fff}}</style><p class=\"a\">x</p>"
        #expect(MailFrame.hasOwnDarkMode(dark))
        #expect(MailFrame.colours(dark) == .own)
        // Without styles, or with the words in the text only: a mail for a
        // white page.
        #expect(!MailFrame.hasOwnDarkMode("<p>prefers-color-scheme</p>"))
        #expect(!MailFrame.hasOwnDarkMode("<style>.a{color:#000}</style><p>prefers-color-scheme</p>"))
        #expect(MailFrame.colours("<p>x</p>") == .paper)
    }

    @Test func eachMessageIsInAShadowRoot() {
        let frame = MailFrame.wrap("<p>x</p>", base: "p{}", sheet: true)
        #expect(frame == "<div class=\"nm-msg paper\"><template shadowrootmode=\"open\"><style>p{}</style><div class=\"nm-body\" style=\"\(MailFrame.bodyStyle)\"><p>x</p></div></template></div>")
        let own = MailFrame.wrap("<style>@media (prefers-color-scheme:dark){p{}}</style><p>x</p>", base: "", sheet: true)
        #expect(own.hasPrefix("<div class=\"nm-msg\"><template"))
        // With Dark Reader, no white sheet.
        #expect(MailFrame.wrap("<p>x</p>", base: "").hasPrefix("<div class=\"nm-msg\"><template"))
    }

    @Test func theStylesOfAMailStayInItsFrame() async throws {
        let base = MailFrame.baseStyle(hiding: ".gmail_quote { display: none; }")
        let page = """
        <html><head><style>p { letter-spacing: 3px; } .att { color: rgb(0, 0, 255); }</style></head><body>
        \(MailFrame.wrap("<style>p{color:rgb(255,0,0)} .att{color:rgb(255,0,0)} :host{margin-left:7px}</style><p id=\"a\">A</p><div class=\"gmail_quote\">old</div>", base: base))
        \(MailFrame.wrap("<p id=\"b\">B</p>", base: base))
        <div class="att" id="tile">tile</div>
        </body></html>
        """
        let view = try await load(page)
        let js = """
        (() => {
        const [a, b] = [...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot);
        const p = (r, id) => getComputedStyle(r.getElementById(id));
        return [p(a, 'a').color, p(b, 'b').color, getComputedStyle(document.getElementById('tile')).color,
                p(a, 'a').letterSpacing, getComputedStyle(a.querySelector('.gmail_quote')).display,
                getComputedStyle(a.host).marginLeft].join('|');
        })()
        """
        let result = try await view.evaluateJavaScript(js) as? String
        // A's rule colours A only; it reaches neither B nor the app's tile;
        // the page's rule does not enter the frames; the hiding rules do;
        // `:host` (the mail's `:root`) styles A's frame.
        #expect(result == "rgb(255, 0, 0)|rgb(0, 0, 0)|rgb(0, 0, 255)|normal|none|7px")
    }

    /// What `MailFrame.quoteHiding` hides, on the three forms of one real
    /// thread: a mail written in Gmail from an old one (its whole text in a
    /// `gmail_quote` `<div>` without attribution, between empty quote
    /// blockquotes), a Gmail reply (attribution and quoted text hidden),
    /// and a reply from another app quoting a Gmail mail in a plain
    /// `<blockquote>` (the Gmail blockquote inside it hidden).
    @Test func gmailQuotesHideOnlyWhatIsQuoted() async throws {
        let base = MailFrame.baseStyle(hiding: MailFrame.quoteHiding)
        let written = """
        <div dir="ltr"><div>Chères toutes,</div></div><div class="gmail_quote gmail_quote_container">\
        <blockquote class="gmail_quote"></blockquote><br><blockquote class="gmail_quote"></blockquote>\
        Vous m’avez donné mandat.<br><blockquote class="gmail_quote"></blockquote>Il se porte acquéreur.</div>
        """
        let reply = """
        <div>Bravo.</div><div class="gmail_quote gmail_quote_container"><div dir="ltr" class="gmail_attr">\
        Le mar. 10 mars, P a écrit :<br></div><blockquote class="gmail_quote"><div>Ancien texte cité.</div></blockquote></div>
        """
        let other = """
        <div>Merci.</div><blockquote>Le jeu. 23 juil., P a écrit :<blockquote class="gmail_quote">\
        <div>Autre texte cité.</div></blockquote></blockquote>
        """
        let page = "<html><body>" + [written, reply, other].map { MailFrame.wrap($0, base: base) }.joined() + "</body></html>"
        let view = try await load(page)
        let js = "[...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot.querySelector('.nm-body').innerText.replace(/\\s+/g, ' ').trim()).join('|')"
        let result = try await view.evaluateJavaScript(js) as? String
        #expect(result == "Chères toutes, Vous m’avez donné mandat. Il se porte acquéreur.|Bravo.|Merci. Le jeu. 23 juil., P a écrit :")
        // Without the rules (`T`), everything shows.
        let all = try await load("<html><body>" + MailFrame.wrap(reply, base: MailFrame.baseStyle(hiding: "")) + "</body></html>")
        let shown = try await all.evaluateJavaScript("document.querySelector('.nm-msg').shadowRoot.querySelector('.nm-body').innerText") as? String
        #expect(shown?.contains("Ancien texte cité.") == true)
    }

    /// The core's marker (`html_tail.rs`) on a HEY reply: the element that
    /// opens the history is hidden, and everything after it, at its level
    /// and at the level of each element that holds it; what comes before
    /// stays. `T` shows it all.
    @Test func theCoresTailMarkerHidesTheRestOfTheMessage() async throws {
        let body = """
        <div class="trix-content"><div>Super bravo !<br>Merci</div>\
        <section><div data-nm-tail>On July 23, P wrote:</div><blockquote>Coucou</blockquote>\
        <div><table><tr><td>Signature de P</td></tr></table></div></section>\
        <blockquote>Le jeu. 23 juil., P a écrit :<blockquote>Plus ancien</blockquote></blockquote></div>
        """
        let page = "<html><body>" + MailFrame.wrap(body, base: MailFrame.baseStyle(hiding: MailFrame.quoteHiding))
            + MailFrame.wrap(body, base: MailFrame.baseStyle(hiding: "")) + "</body></html>"
        let view = try await load(page)
        let js = "[...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot.querySelector('.nm-body').innerText.replace(/\\s+/g, ' ').trim()).join('|')"
        let result = try await view.evaluateJavaScript(js) as? String
        #expect(result == "Super bravo ! Merci|Super bravo ! Merci On July 23, P wrote: Coucou Signature de P Le jeu. 23 juil., P a écrit : Plus ancien")
    }

    /// A mail written for a page of its own sets `body { height: 100% }`
    /// (Mailchimp templates, rewritten `.nm-body` by the core). The reader's
    /// page has no doctype: in quirks mode a percentage height whose parent
    /// is `auto` resolves against the window, and the frame (which clips
    /// what overflows it) cut the mail at the window's height. The whole
    /// mail must show, however its CSS sets the body's height.
    @Test func aMailIsNeverCutAtTheHeightOfTheWindow() async throws {
        let base = MailFrame.baseStyle(hiding: "")
        let tall = "<div style=\"height:2000px\">tall</div>"
        let page = """
        <html><head></head><body>
        \(MailFrame.wrap("<style>.nm-body,#nm-bodyTable{height:100%;margin:0}</style><table id=\"nm-bodyTable\"><tr><td>\(tall)</td></tr></table>", base: base))
        \(MailFrame.wrap("<style>:host .nm-body{height:100% !important;max-height:50% !important}</style>\(tall)", base: base))
        \(MailFrame.wrap("<style>:host,.nm-body{height:100%}</style>\(tall)", base: base))
        \(MailFrame.wrap("<style>:host{height:100% !important;max-height:50% !important}</style>\(tall)", base: base))
        </body></html>
        """
        let view = try await load(page)
        let js = "[...document.querySelectorAll('.nm-msg')].map(h => h.getBoundingClientRect().height >= 2000).join('|')"
        let result = try await view.evaluateJavaScript(js) as? String
        // The mail's `html` and `:root` are `:host` (the frame itself).
        #expect(result == "true|true|true|true")
    }

    /// Loads `html` in a web view with JavaScript off, as the reader does.
    private func load(_ html: String) async throws -> WKWebView {
        let config = WKWebViewConfiguration()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.websiteDataStore = .nonPersistent()
        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 600, height: 400), configuration: config)
        // Light: the colours compared are those of a light page.
        view.appearance = NSAppearance(named: .aqua)
        let waiter = FrameWaiter()
        view.navigationDelegate = waiter
        await withCheckedContinuation { continuation in
            waiter.done = { continuation.resume() }
            view.loadHTMLString(html, baseURL: nil)
        }
        return view
    }
}

private final class FrameWaiter: NSObject, WKNavigationDelegate {
    var done: (() -> Void)?
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        done?()
        done = nil
    }
}
