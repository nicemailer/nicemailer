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
    /// The theme's background given to the page (`load`), as computed.
    static let lightPage = "rgb(246, 240, 228)", darkPage = "rgb(34, 30, 24)"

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
        // Dark text on the banner would be unreadable: the card hides it,
        // in the colour of the theme.
        #expect(c["inner"] == Self.lightPage)
        #expect(c["button"] == "rgb(238, 238, 238)")
        #expect(c["mark"] == "rgb(238, 238, 238)")
        #expect(c["line"] == "rgb(221, 221, 221)")
        // The row gave its colour to the cell that had none.
        #expect(c["dark"] == "rgb(0, 0, 0)")
    }

    /// Blocks over a coloured background. `frame`: a table all orange under a
    /// white one, of which only a stripe shows. `rule`: a line drawn by a
    /// background 2 px high, hidden behind a label by the label's white.
    static let nested = """
    <table id="frame" width="400" style="background-color:#fda200"><tr><td style="padding-left:15px">
    <table id="block" width="100%" style="background-color:#ffffff"><tr><td id="deep" style="background-color:#f4f4f4">Texte</td></tr></table></td></tr></table>
    <div id="rule" style="background-image:linear-gradient(#fda200,#fda200);background-size:73% 2px;background-repeat:repeat-x">
    <div id="label" style="display:inline-block;background-color:#ffffff">Lundi</div></div>
    <div id="banner" style="background-color:#045e58;color:#ffffff">Titre
    <div id="logo" style="background-color:#ffffff"><img src="data:image/gif;base64,R0lGODlhAQABAAAAACwAAAAAAQABAAA=" width="20" height="20"></div>
    <div id="veil" style="background-color:rgba(255,255,255,0.9);color:#111111">Voile</div>
    <div id="dot" style="width:10px;height:10px;background-color:#ffffff"></div>
    <div id="line" style="height:1px;background-color:#ffffff"></div>
    <a id="button" href="https://example.org" style="display:block;background-color:#ffffff">Lire<b id="inlink" style="display:block;background-color:#ffffff">ici</b></a>
    <span id="mark" style="background-color:#ffffff;color:#111111">surligné</span>
    <div id="tile" style="background-color:#f16e00"><div id="card" style="background-color:#faf8f5;color:#111111">Carte</div></div></div>
    <table width="400"><tr id="row" bgcolor="#000000"><td id="plain" style="color:#ffffff">Pied<div id="rowcard" style="background-color:#ffffff;color:#111111">Carte</div></td></tr></table>
    """

    @Test func paperOverAColourTakesTheColourOfTheTheme() async throws {
        let c = try await backgrounds(try await load(Self.nested, dark: false))
        for id in ["block", "label", "logo", "card", "rowcard"] {
            #expect(c[id] == Self.lightPage, "\(id)")
        }
        // The theme's colour is already under it.
        #expect(c["deep"] == Self.clear)
        // The colours that make the drawing, and what is not a sheet.
        #expect(c["frame"] == "rgb(253, 162, 0)" && c["banner"] == "rgb(4, 94, 88)")
        #expect(c["tile"] == "rgb(241, 110, 0)" && c["row"] == "rgb(0, 0, 0)")
        #expect(c["veil"] == "rgba(255, 255, 255, 0.9)")
        for id in ["dot", "line", "button", "inlink", "mark"] {
            #expect(c[id] == "rgb(255, 255, 255)", "\(id)")
        }
    }

    /// The same over Dark Reader, whose colours for a pale card are close to
    /// the theme's but not the same; then back to the light theme.
    @Test func paperOverAColourFollowsTheAppearance() async throws {
        let view = try await load(Self.nested, dark: true, darkReader: true)
        try await Task.sleep(for: .milliseconds(400))
        let dark = try await backgrounds(view)
        for id in ["block", "label", "card", "rowcard"] { #expect(dark[id] == Self.darkPage, "\(id)") }
        #expect(dark["frame"] != Self.clear)
        view.appearance = NSAppearance(named: .aqua)
        try await Task.sleep(for: .milliseconds(600))
        let light = try await backgrounds(view)
        for id in ["block", "label", "card", "rowcard"] { #expect(light[id] == Self.lightPage, "\(id)") }
    }

    /// The whole mail on a colour (its `body`), and a theme whose background
    /// has some transparency: the card must still hide the colour.
    @Test func aMailOnAColouredPageAndATranslucentTheme() async throws {
        let mail = "<style>.nm-body{background:#045e58}</style><div id=\"card\" style=\"background:#ffffff\">Texte</div>"
        #expect(try await backgrounds(try await load(mail, dark: false))["card"] == Self.lightPage)
        #expect(MailBackground.pageStyle(light: "#f6f0e480", dark: "#221e18").contains("--nm-page: #f6f0e4;"))
        let host = "<style>:host{background:#045e58 !important}</style><div id=\"card\" style=\"background:#ffffff\">Texte</div>"
        let c = try await backgrounds(try await load(host, dark: false))
        #expect(c["host"] == "rgb(4, 94, 88)" && c["card"] == Self.lightPage)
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
        // The theme's dark background, over Dark Reader's own colours.
        #expect(dark["inner"] == Self.darkPage)
        view.appearance = NSAppearance(named: .aqua)
        try await Task.sleep(for: .milliseconds(600))
        let light = try await backgrounds(view)
        #expect(light["card"] == Self.clear)
        #expect(light["banner"] == "rgb(4, 94, 88)")
        #expect(light["inner"] == Self.lightPage)
        #expect(light["dark"] == "rgb(0, 0, 0)")
    }

    /// A mail with its own dark mode: its dark sheet is paper in the dark
    /// theme, its white one in the light theme.
    @Test func aMailWithItsOwnDarkModeLosesItsSheetInBoth() async throws {
        let mail = """
        <style>#nm-card,#nm-inner{background:#ffffff;color:#111111}
        @media (prefers-color-scheme: dark){#nm-card,#nm-inner{background:#121212 !important;color:#eeeeee !important}}</style>
        <div id="nm-card">Texte<div id="nm-tile" style="background:#f16e00">Tuile<div id="nm-inner">Bloc</div></div></div>
        """
        let view = try await load(mail, dark: true)
        #expect(try await backgrounds(view)["nm-card"] == Self.clear)
        #expect(try await backgrounds(view)["nm-tile"] == "rgb(241, 110, 0)")
        // A dark block on the tile: the theme's dark background.
        #expect(try await backgrounds(view)["nm-inner"] == Self.darkPage)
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

    /// The theme's word for when the sheets go (`reader.transparent_background`):
    /// an unknown word is the default, `always`.
    @Test func theThemeSaysWhenTheSheetsGo() {
        #expect(MailBackground.When.of("dark_only") == .darkOnly)
        #expect(MailBackground.When.of("never") == .never)
        #expect(MailBackground.When.of("sometimes") == .always)
        #expect(MailBackground.When.always.clears(dark: false) && MailBackground.When.always.clears(dark: true))
        #expect(!MailBackground.When.darkOnly.clears(dark: false) && MailBackground.When.darkOnly.clears(dark: true))
        #expect(!MailBackground.When.never.clears(dark: false) && !MailBackground.When.never.clears(dark: true))
        #expect(MailBackground.pageStyle(light: "#f6f0e4", dark: "#221e18", when: .darkOnly).contains("--nm-transparent: dark_only;"))
    }

    /// `dark_only`: the light appearance keeps the mail's white sheet, the
    /// dark one lets the theme show; back to light, the sheet returns.
    @Test func darkOnlyKeepsTheSheetInTheLight() async throws {
        let view = try await load(Self.newsletter, dark: false, when: .darkOnly)
        let light = try await backgrounds(view)
        #expect(light["host"] == "rgb(238, 238, 238)")
        #expect(light["card"] == "rgb(255, 255, 255)")
        #expect(light["inner"] == "rgb(255, 255, 255)")
        view.appearance = NSAppearance(named: .darkAqua)
        try await Task.sleep(for: .milliseconds(300))
        let dark = try await backgrounds(view)
        #expect(dark["host"] == Self.clear && dark["card"] == Self.clear)
        #expect(dark["inner"] == Self.darkPage)
        view.appearance = NSAppearance(named: .aqua)
        try await Task.sleep(for: .milliseconds(300))
        let back = try await backgrounds(view)
        #expect(back["card"] == "rgb(255, 255, 255)" && back["host"] == "rgb(238, 238, 238)")
    }

    /// `never`: the sheets stay, in the light and in the dark appearance.
    @Test func neverKeepsTheSheets() async throws {
        for dark in [false, true] {
            let c = try await backgrounds(try await load(Self.newsletter, dark: dark, when: .never))
            #expect(c["host"] == "rgb(238, 238, 238)", "dark: \(dark)")
            #expect(c["card"] == "rgb(255, 255, 255)", "dark: \(dark)")
            #expect(c["cell"] == "rgb(250, 248, 245)", "dark: \(dark)")
        }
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

    private func load(_ mail: String, dark: Bool, darkReader: Bool = false, sheet: Bool = false,
                      when: MailBackground.When = .always) async throws -> WKWebView {
        let page = """
        <html><head><meta charset="utf-8"><style>:root { color-scheme: light dark; } \(MailBackground.pageStyle(light: "#F6F0E4", dark: "#221E18", when: when))</style></head><body>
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
