import Foundation
import Testing
import WebKit
@testable import NiceMailer

/// The paper of a mail made transparent (`MailBackground`): which colours
/// are paper, and, in a web view configured like the reader's, which
/// elements lose their background and which keep it.
@MainActor
@Suite(.serialized)
struct MailBackgroundTests {
    static let clear = "rgba(0, 0, 0, 0)"

    @Test func paperIsPaleAndAlmostGrey() {
        #expect(MailBackground.isPaper(255, 255, 255))
        #expect(MailBackground.isPaper(238, 238, 238))
        #expect(MailBackground.isPaper(250, 248, 245))
        // A mid grey, a brand green, a highlighter yellow, black.
        #expect(!MailBackground.isPaper(170, 170, 170))
        #expect(!MailBackground.isPaper(4, 94, 88))
        #expect(!MailBackground.isPaper(255, 255, 0))
        #expect(!MailBackground.isPaper(0, 0, 0))
        // With a dark mode of its own, the other way round.
        #expect(MailBackground.isPaper(18, 18, 18, dark: true))
        #expect(!MailBackground.isPaper(255, 255, 255, dark: true))
    }

    /// Sheets go, whichever way they are written; what carries light text,
    /// or gives a shape, stays.
    static let newsletter = """
    <style>:host{background-color:#eeeeee !important} .card{background:#ffffff !important}</style>
    <table id="sheet" bgcolor="#EEEEEE" width="400"><tr><td id="cell" style="background-color:#faf8f5 !important">
    <div id="card" class="card">Texte</div>
    <div id="gradient" style="background-image:linear-gradient(#fdfdfd,#fdfdfd)">Texte</div>
    <div id="picture" style="background:#ffffff url(data:image/gif;base64,R0lGODlhAQABAAAAACwAAAAAAQABAAA=)">Texte</div>
    <div id="banner" style="background-color:#045e58;color:#ffffff">Titre<div id="inner" style="background-color:#ffffff;color:#1b1b1b">Carte</div></div>
    <a id="button" href="https://example.org" style="display:inline-block;background-color:#eeeeee;padding:8px">Lire</a>
    <span id="mark" style="background-color:#eeeeee">surligné</span>
    <div id="around" style="background-color:#ffffff"><div id="line" style="height:1px;background-color:#dddddd"></div></div>
    </td></tr></table>
    <table width="400"><tr id="row" bgcolor="#000000"><td id="gutter" bgcolor="#EEEEEE">&nbsp;</td><td id="dark" style="color:#ffffff">Pied</td></tr></table>
    """

    @Test func onlyThePaperOfAMailGoes() async throws {
        let view = try await load(Self.newsletter, dark: false)
        let c = try await backgrounds(view)
        for id in ["host", "sheet", "cell", "card", "gradient", "around", "row", "gutter"] {
            #expect(c[id] == Self.clear, "\(id)")
        }
        #expect(c["gradient-image"] == "none")
        #expect(c["picture"] == "rgb(255, 255, 255)")
        #expect(c["banner"] == "rgb(4, 94, 88)")
        // Dark text on the banner would be unreadable: the card stays.
        #expect(c["inner"] == "rgb(255, 255, 255)")
        #expect(c["button"] == "rgb(238, 238, 238)")
        #expect(c["mark"] == "rgb(238, 238, 238)")
        #expect(c["line"] == "rgb(221, 221, 221)")
        // The row gave its colour to the cell that had none.
        #expect(c["dark"] == "rgb(0, 0, 0)")
    }

    /// In the dark theme, over Dark Reader; then back to the light one, in
    /// the same page: the colours kept are the mail's own again.
    @Test func itWorksWithDarkReaderAndFollowsTheAppearance() async throws {
        let view = try await load(Self.newsletter, dark: true, darkReader: true)
        try await Task.sleep(for: .milliseconds(400))
        let dark = try await backgrounds(view)
        for id in ["host", "sheet", "cell", "card", "gradient", "row", "gutter"] {
            #expect(dark[id] == Self.clear, "\(id)")
        }
        #expect(dark["banner"] != Self.clear)
        // Adapted by Dark Reader, so no longer white.
        #expect(dark["inner"] != Self.clear && dark["inner"] != "rgb(255, 255, 255)")
        view.appearance = NSAppearance(named: .aqua)
        try await Task.sleep(for: .milliseconds(600))
        let light = try await backgrounds(view)
        #expect(light["card"] == Self.clear)
        #expect(light["banner"] == "rgb(4, 94, 88)")
        #expect(light["inner"] == "rgb(255, 255, 255)")
        #expect(light["dark"] == "rgb(0, 0, 0)")
    }

    /// A mail with its own dark mode: its dark sheet is paper in the dark
    /// theme, its white one in the light theme.
    @Test func aMailWithItsOwnDarkModeLosesItsSheetInBoth() async throws {
        let mail = """
        <style>#nm-card{background:#ffffff;color:#111111}
        @media (prefers-color-scheme: dark){#nm-card{background:#121212 !important;color:#eeeeee !important}}</style>
        <div id="nm-card">Texte<div id="nm-tile" style="background:#f16e00">Tuile</div></div>
        """
        let view = try await load(mail, dark: true)
        #expect(try await backgrounds(view)["nm-card"] == Self.clear)
        #expect(try await backgrounds(view)["nm-tile"] == "rgb(241, 110, 0)")
        view.appearance = NSAppearance(named: .aqua)
        try await Task.sleep(for: .milliseconds(300))
        #expect(try await backgrounds(view)["nm-card"] == Self.clear)
    }

    /// Without Dark Reader, the white sheet put under a mail in its place
    /// must stay: the text is dark.
    @Test func theWhiteSheetOfAMissingDarkReaderStays() async throws {
        let view = try await load("<div id=\"card\" style=\"background:#ffffff\">Texte</div>", dark: true, sheet: true)
        let c = try await backgrounds(view)
        #expect(c["host"] == "rgb(255, 255, 255)" && c["card"] == "rgb(255, 255, 255)")
    }

    /// The background of the frame (`host`) and of each element with an id.
    private func backgrounds(_ view: WKWebView) async throws -> [String: String] {
        let js = """
        (() => { const h = document.querySelector('.nm-msg'), out = { host: getComputedStyle(h).backgroundColor };
          for (const e of h.shadowRoot.querySelectorAll('[id]')) out[e.id] = getComputedStyle(e).backgroundColor;
          const g = h.shadowRoot.getElementById('gradient');
          if (g) out['gradient-image'] = getComputedStyle(g).backgroundImage;
          return JSON.stringify(out); })()
        """
        let json = try #require(try await view.evaluateJavaScript(js) as? String)
        return try JSONDecoder().decode([String: String].self, from: Data(json.utf8))
    }

    private func load(_ mail: String, dark: Bool, darkReader: Bool = false, sheet: Bool = false) async throws -> WKWebView {
        let page = """
        <html><head><meta charset="utf-8"><style>:root { color-scheme: light dark; }</style></head><body>
        \(MailFrame.wrap(mail, base: MailFrame.baseStyle(hiding: ""), sheet: sheet))
        </body></html>
        """
        let config = WKWebViewConfiguration()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.websiteDataStore = .nonPersistent()
        config.userContentController.addUserScript(MailBackground.userScript())
        if darkReader { config.userContentController.addUserScript(try #require(DarkMode.userScript())) }
        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 600, height: 400), configuration: config)
        view.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        let waiter = BackgroundWaiter()
        view.navigationDelegate = waiter
        await withCheckedContinuation { continuation in
            waiter.done = { continuation.resume() }
            view.loadHTMLString(page, baseURL: nil)
        }
        return view
    }
}

private final class BackgroundWaiter: NSObject, WKNavigationDelegate {
    var done: (() -> Void)?
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        done?()
        done = nil
    }
}
