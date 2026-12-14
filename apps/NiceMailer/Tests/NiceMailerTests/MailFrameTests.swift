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
        // Rules that swap a logo, or keep the white cards white: no dark mode.
        func own(_ rules: String) -> Bool {
            MailFrame.hasOwnDarkMode("<style>.b{background:#000}@media (prefers-color-scheme: dark){\(rules)}.c{color:#fff}</style><p>x</p>")
        }
        #expect(!own(".logo{display:none !important}"))
        #expect(!own(".card{background-color:#fdfdfd !important;background-image:linear-gradient(#fdfdfd,#fdfdfd) !important}"))
        #expect(!own(".a{color:#111;background:transparent}"))
        #expect(own(".card{background-color:#121212 !important}"))
        #expect(own(".logo{display:none}.a{color:rgb(240, 240, 240)}"))
        // A colour the app cannot read: the mail is trusted.
        #expect(own(".a{background:var(--night)}"))
    }

    @Test func eachMessageIsInAShadowRoot() {
        let frame = MailFrame.wrap("<p>x</p>", base: "p{}", sheet: true)
        #expect(frame == "<div class=\"nm-msg paper\"><template shadowrootmode=\"open\"><style>p{}</style><div class=\"nm-body\" style=\"\(MailFrame.bodyStyle)\"><p>x</p></div></template></div>")
        let own = MailFrame.wrap("<style>@media (prefers-color-scheme:dark){p{color:#fff}}</style><p>x</p>", base: "", sheet: true)
        #expect(own.hasPrefix("<div class=\"nm-msg nm-own\"><template"))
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

    /// The core's judgement of the quotes (`quoted.rs`): what it keeps is
    /// shown with all it holds, in the marks of each mail app; a quote the
    /// conversation lacks is hidden under a "···" line, gone with `T`.
    @Test func keptQuotesShowAndMissingOnesAreSaid() async throws {
        let mails = [
            "<div>A</div><blockquote type=\"cite\" data-nm-keep>B<div class=\"moz-cite-prefix\">C</div><blockquote data-nm-keep type=\"cite\">D</blockquote><div class=\"gmail_signature\">E</div></blockquote><div class=\"gmail_signature\">no</div>",
            "<div>A</div><div data-nm-keep class=\"gmail_quote\"><div class=\"gmail_attr\">B</div>C</div>",
            "<div>A</div><div class=\"moz-cite-prefix\">B</div><blockquote data-nm-keep type=\"cite\">C</blockquote>",
            "<div>A</div><div data-nm-keep id=\"nm-appendonsend\"></div><hr><div data-nm-keep id=\"nm-divRplyFwdMsg\">B</div><div>C</div>",
            "<div>A</div><a data-nm-gap href=\"nm://reveal/1/html\"></a><blockquote type=\"cite\">no</blockquote>",
            "<div>A</div><a data-nm-gap href=\"nm://reveal/1/html\"></a><hr><div id=\"nm-divRplyFwdMsg\">no</div><div>no</div>",
        ]
        let page = "<html><body>" + (mails.map { MailFrame.wrap($0, base: MailFrame.baseStyle(hiding: MailFrame.quoteHiding)) }
            + [MailFrame.wrap(mails[4], base: MailFrame.baseStyle(hiding: ""))]).joined() + "</body></html>"
        let view = try await load(page)
        let text = "[...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot.querySelector('.nm-body').innerText.replace(/\\s+/g, '')).join('|')"
        #expect(try await view.evaluateJavaScript(text) as? String == "ABCDE|ABC|ABC|ABC|A|A|Ano")
        // The line: its words, and whether it takes room.
        let gaps = "[...document.querySelectorAll('.nm-msg')].map(h => h.shadowRoot.querySelector('[data-nm-gap]')).filter(a => a).map(a => (a.getBoundingClientRect().height > 0) + getComputedStyle(a, '::before').content.slice(1, 4)).join('|')"
        #expect(try await view.evaluateJavaScript(gaps) as? String == "true···|true···|falseone")
    }

    @Test func cssStringsAreEscaped() {
        #expect(MailFrame.cssString("a \"b\" \\ </style>\nc") == "\"a \\\"b\\\" \\\\ \\3C /style> c\"")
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

    /// Pure geometry of `MailFrame.fit`: fluid mails stay in the theme's
    /// column, wider mails expand centered into the pane, and mails wider than
    /// the whole pane expand first and then shrink-to-fit.
    @Test func frameFitGeometryCoversColumnExpansionAndShrinkToFit() {
        // Fits inside clean's 560 px column: untouched.
        #expect(MailFrame.fit(innerContentWidth: 480, columnWidth: 560, availableWidth: 876)
            == MailFrame.Fit(width: nil, offsetX: 0, scale: 1))
        #expect(MailFrame.fit(innerContentWidth: 560, columnWidth: 560, availableWidth: 876)
            == MailFrame.Fit(width: nil, offsetX: 0, scale: 1))
        // 640 px newsletter in clean's 560 px column on a wide pane: expands
        // to 640 px, shifted 40 px left so it stays centered, unscaled.
        #expect(MailFrame.fit(innerContentWidth: 640, columnWidth: 560, availableWidth: 876)
            == MailFrame.Fit(width: 640, offsetX: -40, scale: 1))
        // 800 px newsletter in clean's 560 px column on a 676 px available
        // pane: expands to 676 px first, then scales down by 676 / 800.
        let both = MailFrame.fit(innerContentWidth: 800, columnWidth: 560, availableWidth: 676)
        #expect(both.width == 676)
        #expect(both.offsetX == -58)
        #expect(abs(both.scale - 676.0 / 800.0) < 0.0001)
        // A letter holding a 640 px element: its text stays in the column,
        // and the frame grows to the right.
        #expect(MailFrame.fit(innerContentWidth: 640, columnWidth: 560, availableWidth: 876, letter: true)
            == MailFrame.Fit(width: 640, offsetX: 0, scale: 1))
        // 800 px, when the right side holds 718 ((876 + 560) / 2): it moves
        // left by the 82 px missing, and no more.
        #expect(MailFrame.fit(innerContentWidth: 800, columnWidth: 560, availableWidth: 876, letter: true)
            == MailFrame.Fit(width: 800, offsetX: -82, scale: 1))
        // As wide as the pane: a letter and a newsletter are placed alike.
        #expect(MailFrame.fit(innerContentWidth: 876, columnWidth: 560, availableWidth: 876, letter: true)
            == MailFrame.fit(innerContentWidth: 876, columnWidth: 560, availableWidth: 876))
        // Unbounded theme (geek/regular, column == available): no width
        // override needed, shrinks cleanly to fit.
        let unbounded = MailFrame.fit(innerContentWidth: 800, columnWidth: 600, availableWidth: 600)
        #expect(unbounded.width == nil && unbounded.offsetX == 0)
        #expect(abs(unbounded.scale - 0.75) < 0.0001)
        // White sheet padding (`.paper`, 8 px each side): included in frame
        // width and reserved inside the available width when scaling.
        let paperExpand = MailFrame.fit(innerContentWidth: 600, columnWidth: 560, availableWidth: 876, padX: 16)
        #expect(paperExpand == MailFrame.Fit(width: 616, offsetX: -28, scale: 1))
        let paperShrink = MailFrame.fit(innerContentWidth: 700, columnWidth: 500, availableWidth: 500, padX: 16)
        #expect(abs(paperShrink.scale - 484.0 / 700.0) < 0.0001)
        // Pathological width: clamped at `minScale`.
        #expect(MailFrame.fit(innerContentWidth: 10_000, columnWidth: 560, availableWidth: 600).scale == MailFrame.minScale)
        // Degenerate viewport: safe no-op.
        #expect(MailFrame.fit(innerContentWidth: 640, columnWidth: 0, availableWidth: 0)
            == MailFrame.Fit(width: nil, offsetX: 0, scale: 1))
    }

    /// Real WebKit check of `MailFrame.fitUserScript()`:
    /// - a fluid HTML mail stays inside `clean`'s 560 px column;
    /// - a 640 px newsletter expands centered on a 900 px pane with zero
    ///   horizontal overflow and keeps `document.body` at 560 px;
    /// - a 700 px newsletter on a 500 px pane shrinks to fit with trimmed
    ///   frame height and no right-edge or bottom clipping;
    /// - unfolding a folded `<details>` fits its wide frame on open.
    @Test func wideHTMLMailExpandsCenteredAndShrinksWhenPaneIsNarrower() async throws {
        let base = MailFrame.baseStyle(hiding: "")
        let columnCSS = Look.readerColumnCSS(maxWidth: 560, vertical: 16)
        let fluid = "<div dir=\"ltr\"><p>Un simple mail fluide qui tient dans la colonne du thème.</p></div>"
        let wide640 = "<table width=\"640\" cellpadding=\"0\" cellspacing=\"0\" style=\"border-collapse:collapse\"><tr><td style=\"width:640px;height:200px;text-align:right\"><span class=\"probe-right\">Bord droit</span></td></tr></table>"
        let pageWide = """
        <html><head><style>\(columnCSS)</style></head><body>
        <details open><summary>Fluid</summary>\(MailFrame.wrap(fluid, base: base))</details>
        <details open><summary>Wide</summary>\(MailFrame.wrap(wide640, base: base))</details>
        <details id="folded"><summary>Folded</summary>\(MailFrame.wrap(wide640, base: base))</details>
        </body></html>
        """
        let view900 = try await load(pageWide, width: 900, height: 600, fit: true)
        let probeWide = """
        (() => {
          const hosts = [...document.querySelectorAll('.nm-msg')];
          const fluidR = hosts[0].getBoundingClientRect();
          const wideR = hosts[1].getBoundingClientRect();
          const rightEl = hosts[1].shadowRoot.querySelector('.probe-right').getBoundingClientRect();
          const bodyR = document.body.getBoundingClientRect();
          const bodyCS = getComputedStyle(document.body);
          const bodyCol = Math.round(bodyR.width - parseFloat(bodyCS.paddingLeft) - parseFloat(bodyCS.paddingRight));
          const docOverflow = document.documentElement.scrollWidth > document.documentElement.clientWidth + 1;
          const wideOverflow = hosts[1].scrollWidth > hosts[1].clientWidth + 1;
          return JSON.stringify({
            fluidW: Math.round(fluidR.width),
            wideW: Math.round(wideR.width),
            wideLeft: Math.round(wideR.left),
            wideRight: Math.round(900 - wideR.right),
            rightInside: rightEl.right <= wideR.right + 1,
            bodyCol,
            docOverflow,
            wideOverflow,
            wideScaled: hosts[1].classList.contains('nm-scaled')
          });
        })()
        """
        let rawWide = try #require(try await view900.evaluateJavaScript(probeWide) as? String)
        let wideObj = try #require(try JSONSerialization.jsonObject(with: Data(rawWide.utf8)) as? [String: Any])
        #expect(wideObj["fluidW"] as? Int == 560)
        #expect(wideObj["wideW"] as? Int == 640)
        // Centered in 900 px: 130 px on the left and 130 px on the right.
        #expect(wideObj["wideLeft"] as? Int == 130)
        #expect(wideObj["wideRight"] as? Int == 130)
        #expect(wideObj["rightInside"] as? Bool == true)
        #expect(wideObj["bodyCol"] as? Int == 560)
        #expect(wideObj["docOverflow"] as? Bool == false)
        #expect(wideObj["wideOverflow"] as? Bool == false)
        #expect(wideObj["wideScaled"] as? Bool == false)

        // Unfolding the folded `<details>` fits its 640 px frame on open.
        _ = try await view900.evaluateJavaScript("document.getElementById('folded').open = true")
        try await Task.sleep(for: .milliseconds(50))
        let unfoldedW = try await view900.evaluateJavaScript("Math.round(document.querySelectorAll('.nm-msg')[2].getBoundingClientRect().width)") as? Int
        #expect(unfoldedW == 640)

        // Now a 700 x 400 newsletter in a 500 px pane (available = 476 px):
        // shrinks to fit without clipping right edge or bottom edge.
        let wide700 = "<table width=\"700\" cellpadding=\"0\" cellspacing=\"0\" style=\"border-collapse:collapse\"><tr><td style=\"width:700px;height:400px;vertical-align:bottom;text-align:right\"><span class=\"probe-right probe-end\">Fin</span></td></tr></table>"
        let pageNarrow = "<html><head><style>\(columnCSS)</style></head><body><details open><summary>Narrow</summary>\(MailFrame.wrap(wide700, base: base))</details></body></html>"
        let view500 = try await load(pageNarrow, width: 500, height: 600, fit: true)
        let probeNarrow = """
        (() => {
          const host = document.querySelector('.nm-msg');
          const body = host.shadowRoot.querySelector('.nm-body');
          const hostR = host.getBoundingClientRect();
          const endR = host.shadowRoot.querySelector('.probe-end').getBoundingClientRect();
          const m = getComputedStyle(body).transform.match(/^matrix\\(([^,]+)/);
          const scale = m ? Number(m[1]) : 1;
          return JSON.stringify({
            hostW: Math.round(hostR.width),
            hostH: Math.round(hostR.height),
            scale: Math.round(scale * 100),
            scaled: host.classList.contains('nm-scaled'),
            rightInside: endR.right <= hostR.right + 1,
            bottomInside: endR.bottom <= hostR.bottom + 1,
            docOverflow: document.documentElement.scrollWidth > document.documentElement.clientWidth + 1
          });
        })()
        """
        let rawNarrow = try #require(try await view500.evaluateJavaScript(probeNarrow) as? String)
        let narrowObj = try #require(try JSONSerialization.jsonObject(with: Data(rawNarrow.utf8)) as? [String: Any])
        #expect(narrowObj["hostW"] as? Int == 476)
        // 476 / 700 = 0.68 -> scaled height ~272 px (trimmed from 400 px).
        #expect(narrowObj["scale"] as? Int == 68)
        let hostH = try #require(narrowObj["hostH"] as? Int)
        #expect(hostH >= 270 && hostH <= 280)
        #expect(narrowObj["scaled"] as? Bool == true)
        #expect(narrowObj["rightInside"] as? Bool == true)
        #expect(narrowObj["bottomInside"] as? Bool == true)
        #expect(narrowObj["docOverflow"] as? Bool == false)
    }

    /// Letters in clean's 560 px column, on a 900 px pane: a long address
    /// breaks instead of widening the mail; a wide signature widens the
    /// frame to the right, and the text stays in the column, under the
    /// subject. A newsletter under a centered "view online" line is still
    /// centered.
    @Test func theTextOfALetterStaysInTheColumn() async throws {
        let base = MailFrame.baseStyle(hiding: "")
        let text = "<p class=\"first\">Bonjour, voici les documents demandés pour la réunion de jeudi prochain, avec le plan et la liste des participants.</p>"
        let address = "<div><a href=\"https://example.org/\">https://example.org/\(String(repeating: "a1b2c3d4", count: 30))</a></div>"
        let table = "<table style=\"width:640px\"><tr><td style=\"width:640px\">Signature</td></tr></table>"
        let mails = [text + address, text + table, "<div class=\"first\" style=\"text-align:center\">Voir en ligne</div>" + table]
        let page = "<html><head><style>\(Look.readerColumnCSS(maxWidth: 560, vertical: 16))</style></head><body>"
            + mails.map { MailFrame.wrap($0, base: base) }.joined() + "</body></html>"
        let view = try await load(page, width: 900, height: 600, fit: true)
        let js = """
        [...document.querySelectorAll('.nm-msg')].map(h => {
          const f = h.getBoundingClientRect(), t = h.shadowRoot.querySelector('.first').getBoundingClientRect();
          return [f.left, f.width, t.left, t.width, h.scrollWidth > h.clientWidth + 1 ? 1 : 0].map(Math.round).join(',');
        }).join('|')
        """
        // The column starts at (900 - 560) / 2 = 170.
        let result = try await view.evaluateJavaScript(js) as? String
        #expect(result == "170,560,170,560,0|170,640,170,560,0|130,640,130,640,0")
    }

    /// Real WebKit check for newsletters using the Cerberus/Mailchimp reset
    /// `html, body { margin: 0 auto !important; padding: 0 !important;
    /// height: 100% !important; width: 100% !important; }` (rewritten `:host,
    /// .nm-body` by the core). Because `!important` rules on `:host` inside a
    /// shadow root override light-DOM inline styles, `fitUserScript` must size
    /// the frame through `:host(.nm-msg.nm-fitted)` inside the shadow tree:
    /// - wide pane: expands centered to 640 px with zero horizontal overflow;
    /// - intermediate pane (between 560 and 640 px): widens to the available
    ///   pane width and scales down without right-edge clipping;
    /// - white sheet (`.paper`): keeps its 8 px padding despite `:host { padding: 0 !important }`.
    @Test func hostImportantResetDoesNotBlockFrameExpansionOrScaling() async throws {
        let base = MailFrame.baseStyle(hiding: "")
        let columnCSS = Look.readerColumnCSS(maxWidth: 560, vertical: 16)
        let resetMail = """
        <style>:host, .nm-body { margin: 0 auto !important; padding: 0 !important; height: 100% !important; width: 100% !important; }</style>
        <table width="640" cellpadding="0" cellspacing="0" style="width:640px;margin:auto;border-collapse:collapse">
        <tr><td style="width:640px;height:300px;vertical-align:bottom;text-align:right"><span class="probe-right probe-end">Bord droit</span></td></tr>
        </table>
        """
        let page = "<html><head><style>\(columnCSS)</style></head><body><details open><summary>Reset</summary>\(MailFrame.wrap(resetMail, base: base))</details></body></html>"

        let probe = """
        (() => {
          const host = document.querySelector('.nm-msg');
          const body = host.shadowRoot.querySelector('.nm-body');
          const hostR = host.getBoundingClientRect();
          const endR = host.shadowRoot.querySelector('.probe-end').getBoundingClientRect();
          const m = getComputedStyle(body).transform.match(/^matrix\\(([^,]+)/);
          const scale = m ? Number(m[1]) : 1;
          const cs = getComputedStyle(host);
          return JSON.stringify({
            hostW: Math.round(hostR.width),
            hostLeft: Math.round(hostR.left),
            hostRight: Math.round(window.innerWidth - hostR.right),
            padL: parseFloat(cs.paddingLeft) || 0,
            padR: parseFloat(cs.paddingRight) || 0,
            overflowX: cs.overflowX,
            scale: Math.round(scale * 100),
            scaled: host.classList.contains('nm-scaled'),
            rightInside: endR.right <= hostR.right + 1,
            bottomInside: endR.bottom <= hostR.bottom + 1,
            hostOverflow: host.scrollWidth > host.clientWidth + 1,
            docOverflow: document.documentElement.scrollWidth > document.documentElement.clientWidth + 1
          });
        })()
        """

        // 1. Wide pane (900 px): expands centered to 640 px, unscaled, no overflow.
        let view900 = try await load(page, width: 900, height: 600, fit: true)
        let rawWide = try #require(try await view900.evaluateJavaScript(probe) as? String)
        let wideObj = try #require(try JSONSerialization.jsonObject(with: Data(rawWide.utf8)) as? [String: Any])
        #expect(wideObj["hostW"] as? Int == 640)
        #expect(wideObj["hostLeft"] as? Int == 130)
        #expect(wideObj["hostRight"] as? Int == 130)
        #expect(wideObj["scale"] as? Int == 100)
        #expect(wideObj["scaled"] as? Bool == false)
        #expect(wideObj["rightInside"] as? Bool == true)
        #expect(wideObj["hostOverflow"] as? Bool == false)
        #expect(wideObj["docOverflow"] as? Bool == false)

        // 2. Intermediate pane (624 px -> available 600 px, between clean's 560
        //    column and the 640 px table): expands to 600 px and scales by 600/640.
        let view624 = try await load(page, width: 624, height: 600, fit: true)
        let rawMid = try #require(try await view624.evaluateJavaScript(probe) as? String)
        let midObj = try #require(try JSONSerialization.jsonObject(with: Data(rawMid.utf8)) as? [String: Any])
        #expect(midObj["hostW"] as? Int == 600)
        #expect(midObj["scale"] as? Int == 94)
        #expect(midObj["scaled"] as? Bool == true)
        #expect(midObj["overflowX"] as? String == "hidden")
        #expect(midObj["rightInside"] as? Bool == true)
        #expect(midObj["bottomInside"] as? Bool == true)
        #expect(midObj["docOverflow"] as? Bool == false)

        // 3. White sheet (`.paper`): keeps its 8 px horizontal padding and
        //    expands to 656 px (640 + 16) with zero overflow.
        let paperPage = "<html><head><style>\(columnCSS)</style></head><body><details open><summary>Paper</summary>\(MailFrame.wrap(resetMail, base: base, sheet: true))</details></body></html>"
        let viewPaper = try await load(paperPage, width: 900, height: 600, fit: true)
        let rawPaper = try #require(try await viewPaper.evaluateJavaScript(probe) as? String)
        let paperObj = try #require(try JSONSerialization.jsonObject(with: Data(rawPaper.utf8)) as? [String: Any])
        #expect(paperObj["padL"] as? Double == 8)
        #expect(paperObj["padR"] as? Double == 8)
        #expect(paperObj["hostW"] as? Int == 656)
        #expect(paperObj["scale"] as? Int == 100)
        #expect(paperObj["rightInside"] as? Bool == true)
        #expect(paperObj["hostOverflow"] as? Bool == false)
        #expect(paperObj["docOverflow"] as? Bool == false)
    }

    /// Loads `html` in a web view with JavaScript off, as the reader does.
    /// `fit`: install `MailFrame.fitUserScript()` in its content world, as
    /// `HTMLReader` does.
    private func load(_ html: String, width: CGFloat = 600, height: CGFloat = 400, fit: Bool = false) async throws -> WKWebView {
        let config = WKWebViewConfiguration()
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.websiteDataStore = .nonPersistent()
        if fit {
            config.userContentController.addUserScript(MailFrame.fitUserScript())
        }
        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: width, height: height), configuration: config)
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
