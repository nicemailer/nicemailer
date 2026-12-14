import Foundation
import WebKit

/// The frame of one HTML message in the reader's page
/// (`docs/thread-display.md`, "HTML of the sender").
///
/// The core keeps the sender's CSS, sanitized (`css.rs`): `style`
/// attributes, and its `<style>` blocks gathered at the start of the body.
/// A page holds the whole thread, and the app's own lines (headers of the
/// messages, attachment tiles): the CSS of one mail must reach neither.
///
/// Each message is therefore put in a **shadow root**, written in the HTML
/// itself (`<template shadowrootmode="open">`, read by WebKit's parser
/// without any script, macOS 14). Styles inside a shadow root apply to it
/// alone, and the page's styles do not enter it, except inherited
/// properties (the text colour and font of the theme, which a mail without
/// its own keeps). The core rewrote the mail's selectors for this frame:
/// `:root` and `html` are `:host`, `body` is `.nm-body`.
///
/// The frame also contains the mail: `contain: layout paint` makes it the
/// box of any positioned element of the mail (no line of the mail can
/// cover the app's lines), and clips what overflows it.
///
/// Pure functions, tested on their own (`MailFrameTests`), and in a web
/// view for what only WebKit can tell (isolation, containment).
enum MailFrame {
    /// Whether the mail brings its own dark mode: the `prefers-color-scheme:
    /// dark` rules of its CSS (the `<style>` the core puts first) give it
    /// dark colours. Such a mail is shown with its colours, its dark ones in
    /// a dark theme, as its author designed them.
    ///
    /// The words alone prove nothing: many newsletters only swap a logo in
    /// these rules, or force their white cards to stay white. Those are made
    /// for a white page as the others (`Colours.paper`).
    static func hasOwnDarkMode(_ body: String) -> Bool {
        guard body.hasPrefix("<style>"), let end = body.range(of: "</style>") else { return false }
        let css = body[..<end.lowerBound]
        // Swift note: `#/…/#` is a regex literal, checked by the compiler;
        // `matches(of:)` gives each match with its captures (`.1`, `.2`).
        return css.matches(of: #/prefers-color-scheme\s*:\s*dark[^{]*\{/#.ignoresCase()).contains { query in
            setsDarkColours(block(css[query.range.upperBound...]))
        }
    }

    /// The rules of an `@media` block, from just after its `{` to the `}`
    /// that closes it.
    private static func block(_ css: Substring) -> Substring {
        var depth = 1
        for i in css.indices {
            if css[i] == "{" { depth += 1 }
            if css[i] == "}" {
                depth -= 1
                if depth == 0 { return css[..<i] }
            }
        }
        return css
    }

    /// Whether rules set a background that is not white paper, or a light
    /// text. A colour this cannot read (`var()`, `hsl()`, a name) counts as
    /// a dark mode: the mail then keeps its own colours.
    private static func setsDarkColours(_ rules: Substring) -> Bool {
        let declaration = #/(?:^|[{;\s])(background|background-color|color)\s*:\s*([^;}]+)/#.ignoresCase()
        return rules.matches(of: declaration).contains { match in
            let value = match.2.lowercased().replacing("!important", with: "").trimmingCharacters(in: .whitespaces)
            if ["inherit", "initial", "unset", "transparent", "none", "currentcolor"].contains(value) { return false }
            guard let c = rgb(value) else { return true }
            return match.1.lowercased() == "color"
                ? MailBackground.luma(c.r, c.g, c.b) > 127
                : !MailBackground.isPaper(c.r, c.g, c.b)
        }
    }

    /// The colour of a CSS value written `#rgb`, `#rrggbb`, `rgb(r, g, b)`,
    /// `white` or `black`; nil for anything else.
    private static func rgb(_ value: String) -> (r: Double, g: Double, b: Double)? {
        if value == "white" { return (255, 255, 255) }
        if value == "black" { return (0, 0, 0) }
        if value.hasPrefix("#") {
            var hex = String(value.dropFirst())
            if hex.count == 3 { hex = hex.map { "\($0)\($0)" }.joined() }
            guard hex.count == 6, let n = Int(hex, radix: 16) else { return nil }
            return (Double(n >> 16), Double(n >> 8 & 255), Double(n & 255))
        }
        guard let m = value.wholeMatch(of: #/rgb\(\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)\s*\)/#),
              let r = Double(m.1), let g = Double(m.2), let b = Double(m.3) else { return nil }
        return (r, g, b)
    }

    /// How the colours of a mail are shown.
    enum Colours: Equatable {
        /// The mail's own colours, light or dark as the theme asks (its
        /// `prefers-color-scheme` rules).
        case own
        /// A mail made for a white page: in the dark theme, Dark Reader
        /// adapts its colours (`DarkMode`); without it, the mail is shown
        /// on a white sheet, as written.
        case paper
    }

    static func colours(_ body: String) -> Colours {
        hasOwnDarkMode(body) ? .own : .paper
    }

    /// The rules that hide quoted history and signatures, on the markers
    /// the core's sanitizer keeps (`ingest.rs`, `sanitize_html`;
    /// `docs/thread-display.md`, "Folding and headers"). `T` shows
    /// everything: the reader then leaves them out (`threadHTML`).
    ///
    /// Gmail marks two things `gmail_quote`: the `<blockquote>` that holds
    /// the quoted text, and the `<div>` around it, whose first child is the
    /// attribution (`<div class="gmail_attr">Le … a écrit :</div>`). Only
    /// that `<div>` with its attribution is hidden as a whole. A sender who
    /// writes a new mail from an old one in Gmail (deleting the
    /// attribution, keeping the quote's frame) types the whole text inside
    /// a `gmail_quote` `<div>` without one: hiding every `.gmail_quote`
    /// left only the first line of such a mail. Its `<blockquote>`s, if
    /// any, still hide what was really quoted.
    ///
    /// The `:has(> …)` selector (WebKit since macOS 13) looks at direct
    /// children only, so that a `<div>` holding the sender's text and,
    /// deeper, a real quote with its attribution is not hidden whole.
    ///
    /// `data-nm-tail` is the core's own marker (`html_tail.rs`): the
    /// element where the quoted history the text view hides begins, found
    /// by its attribution line, for the apps that mark nothing (HEY's bare
    /// `<blockquote>`). That element is hidden, then whatever follows it:
    /// its next siblings (`~ *`), and the next siblings of each element
    /// that holds it (`:has(…) ~ *`), up to the end of the message.
    ///
    /// Mail apps put the same marks on what a sender passes on (a forwarded
    /// mail or newsletter). The core tells the two apart from the rest of
    /// the conversation (`quoted.rs`) and leaves two marks:
    ///
    /// - `data-nm-keep`: this block is content, the rules leave it alone,
    ///   with the signatures and attributions it holds (`:not(… *)`);
    /// - `<a data-nm-gap>`, an empty link before a quote that is hidden
    ///   though the conversation does not hold it: drawn as a "···" line,
    ///   a click shows the whole message (`nm://reveal/<id>/html`).
    ///
    /// The blocks named here are those `quoted.rs` looks for (`blocks`):
    /// keep the two in step.
    static var quoteHiding: String {
        """
        blockquote.gmail_quote:not([data-nm-keep]), .gmail_quote:has(> .gmail_attr):not([data-nm-keep]),
        .gmail_signature:not([data-nm-keep] *), .moz-signature:not([data-nm-keep] *),
        [data-nm-tail], [data-nm-tail] ~ *, :has([data-nm-tail]) ~ *,
        .moz-cite-prefix:not([data-nm-keep] *, :has(+ [data-nm-keep])), blockquote[type=cite]:not([data-nm-keep]),
        #nm-divRplyFwdMsg:not([data-nm-keep]), #nm-divRplyFwdMsg:not([data-nm-keep]) ~ *,
        hr:has(+ #nm-divRplyFwdMsg:not([data-nm-keep])), #nm-appendonsend:not([data-nm-keep]) ~ * { display: none; }
        a[data-nm-gap] { display: block !important; margin: 8px 0 !important; color: #888 !important; font-size: 12px !important; text-decoration: none !important; cursor: pointer; }
        a[data-nm-gap]::before { content: \(cssString(L("··· quoted text, not in this conversation"))); }
        """
    }

    /// A text as a CSS string. The words come from the translations, not
    /// from a mail; escaped all the same, so that none can break the sheet
    /// nor close the `<style>` element around it.
    static func cssString(_ text: String) -> String {
        let escaped = text.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
            .replacingOccurrences(of: "<", with: "\\3C ").replacingOccurrences(of: "\n", with: " ")
        return "\"\(escaped)\""
    }

    /// The styles of the reader inside each frame, before the mail's own
    /// (so that the mail's win where both apply).
    ///
    /// - `hiding`: the rules that hide quoted history and signatures
    ///   (`threadHTML`), which must be inside the frame to reach them.
    ///
    /// Lengths in CSS pixels for a 12 pt text: the web view's zoom grows
    /// them with the text size (`HTMLReader`, `pageZoom`).
    static func baseStyle(hiding: String) -> String {
        """
        :host { display: block; box-sizing: border-box; contain: layout paint; overflow-x: auto; overflow-y: hidden; }
        /* A long address written in full breaks at the edge of the column:
           unbroken, it widened the whole mail. `break-word`, not
           `anywhere`, which would let the columns of a table shrink to a
           letter. Inherited: a mail may still set its own. */
        :host { overflow-wrap: break-word; }
        /* The frame is as tall as the mail, whatever height the mail gives
           its `html` or `:root` (rewritten `:host` by the core): see
           `bodyStyle`. `:host(.nm-msg)` is more specific than the mail's
           `:host`, so it wins even over the mail's `!important`. Locking
           `min-width` and `box-sizing` here keeps a mail's `:host` reset
           from forcing a minimum width or content-box padding overflow. */
        :host(.nm-msg) { height: auto !important; max-height: none !important; min-width: 0 !important; box-sizing: border-box !important; }
        /* When a mail wider than the theme's column expands centered into
           the reader pane (`fitUserScript`), width and horizontal margins
           must be set inside the shadow tree on `:host(.nm-msg.nm-fitted)`
           rather than as inline styles on the host element in the light
           DOM. Under CSS Cascading Level 4 (Encapsulation Contexts), an
           `!important` rule on `:host` inside a shadow root (such as the
           common newsletter reset `html, body { width: 100% !important;
           margin: 0 auto !important; }`) overrides light-DOM inline
           `!important` styles on the host; `:host(.nm-msg.nm-fitted)` lives
           in the same shadow tree with higher specificity, so it wins, and
           inherits the computed lengths through CSS custom properties. */
        :host(.nm-msg.nm-fitted) { width: var(--nm-fit-width) !important; max-width: none !important; margin-left: var(--nm-fit-offset, 0px) !important; margin-right: 0 !important; }
        /* When a mail wider than the reader pane is scaled down to fit
           (`fitUserScript`), `.nm-body` is transformed visually while its
           unscaled layout box stays wide and tall: `--nm-fit-height` trims
           the frame to the scaled height and `overflow-x: hidden` avoids a
           phantom horizontal scrollbar. */
        :host(.nm-msg.nm-scaled) { height: var(--nm-fit-height, auto) !important; overflow-x: hidden !important; }
        :host(.paper) { color-scheme: light; background: #fff; color: #000; padding: 8px; }
        /* Keep the white sheet's inset even if the mail writes
           `html { padding: 0 !important; }` (rewritten `:host`). */
        :host(.nm-msg.paper) { padding: 8px !important; }
        /* The mail's `html` is paper: transparent (`MailBackground`). */
        :host(.nm-msg.nm-clear) { background: transparent !important; }
        /* The page has no doctype ("quirks" mode, as mail apps): a table
           would not inherit the size and font of the text around it. */
        table { font-family: inherit; font-size: inherit; }
        img { max-width: 100%; height: auto; }
        /* Images without a source (tracking pixels removed by the core),
           remote images not loaded, `cid:` images without a part. */
        img:not([src]), img[data-nm-src], img[src^="cid:"] { display: none; }
        \(hiding)
        """
    }

    /// The message `body` (sanitized HTML from the core) in its frame.
    /// `sheet`: a mail made for a white page is shown on a white sheet (Dark
    /// Reader is missing, `DarkMode.available`). The class `nm-own` marks a
    /// mail with its own dark mode, for `MailBackground`.
    static func wrap(_ body: String, base: String, sheet: Bool = false) -> String {
        let kind = colours(body) == .own ? " nm-own" : sheet ? " paper" : ""
        return "<div class=\"nm-msg\(kind)\"><template shadowrootmode=\"open\"><style>\(base)</style>"
            + "<div class=\"nm-body\" style=\"\(bodyStyle)\">\(body)</div></template></div>"
    }

    /// The height of the mail's body is its content's, whatever the mail's
    /// CSS says.
    ///
    /// Mails written for a page of their own set `body { height: 100% }`
    /// (every Mailchimp template), which the core rewrites `.nm-body`, and
    /// often `html` too, rewritten `:host` (handled in `baseStyle`). The
    /// reader's page has no doctype, and in quirks mode a percentage height
    /// whose parent is `auto` resolves against the window: the body was as
    /// tall as the window, and the frame, which clips what overflows it
    /// (`contain: paint`, `overflow-y: hidden`), cut the rest of the mail,
    /// which could not be scrolled to. A `max-height` would cut it the same way.
    ///
    /// The rule is a `style` attribute with `!important`: the only level of
    /// the cascade that the mail's own sheet, even with `!important`,
    /// cannot override. The tables inside it may still ask for
    /// `height: 100%`: for a table that is a minimum, which makes a short
    /// mail as tall as the window but never cuts a long one.
    static let bodyStyle = "height:auto!important;max-height:none!important"

    /// How a message frame fits into the reader pane (`docs/thread-display.md`,
    /// "Width of an HTML mail"):
    ///
    /// 1. When the mail fits inside the theme's column (`layout.reader_max_width`),
    ///    the frame is left untouched (`width == nil`, `scale == 1`): plain-looking
    ///    HTML replies keep the narrow reading column aligned with the subject.
    /// 2. When the mail is wider than the column (for example a 600 px
    ///    newsletter in `clean`'s 560 px column) and the reader pane has room,
    ///    the frame widens up to the mail's width, centered in the pane
    ///    (`offsetX < 0`, `scale == 1`).
    ///    A **letter** (a mail that begins with plain text, not inside its wide
    ///    element: a message whose signature is a 600 px table) keeps its text
    ///    in the column, under the subject: its frame widens to the right, and
    ///    moves left only by what the right side of the pane cannot hold.
    /// 3. When the mail is wider than the whole reader pane (narrow window,
    ///    three columns, or zoomed text), the frame expands to the available
    ///    pane width and scales the mail down (`scale < 1`) so its right edge
    ///    is never clipped and no horizontal scrollbar appears.
    struct Fit: Equatable {
        /// Target border-box width of the frame in CSS pixels, or `nil` to keep
        /// the theme's column untouched.
        let width: Double?
        /// Horizontal margin shift relative to the column's left edge, in CSS
        /// pixels (negative when widened beyond the column so the frame stays
        /// centered in the pane).
        let offsetX: Double
        /// Uniform scale factor applied to `.nm-body` (`1` when unscaled, in
        /// `[minScale, 1)` when shrunk to fit the pane).
        let scale: Double
    }

    /// Floor on shrink-to-fit scaling so a pathological mail cannot shrink to
    /// an invisible sliver.
    static let minScale: Double = 0.25

    /// Pure geometry of `fitUserScript`: computes the frame width, centering
    /// shift and shrink-to-fit scale for a mail whose `.nm-body` needs
    /// `innerContentWidth` CSS pixels inside a frame with `padX` horizontal
    /// padding, a theme column `columnWidth` wide, and `availableWidth` of
    /// usable pane width (viewport minus both side margins). `letter`: the
    /// mail is a letter, whose text stays in the column.
    static func fit(innerContentWidth: Double, columnWidth: Double, availableWidth: Double, padX: Double = 0,
                    letter: Bool = false) -> Fit {
        guard availableWidth > 0, columnWidth > 0 else {
            return Fit(width: nil, offsetX: 0, scale: 1)
        }
        let needed = innerContentWidth + padX
        if needed <= columnWidth + 1 {
            return Fit(width: nil, offsetX: 0, scale: 1)
        }
        let targetWidth = min(needed, availableWidth)
        let widened = targetWidth > columnWidth + 1
        let width: Double? = widened ? targetWidth : nil
        // The column is centered in the pane: from its left edge to the
        // right margin, half of the room left plus the column itself.
        let room = (availableWidth + columnWidth) / 2
        let offsetX = !widened ? 0 : letter ? min(0, room - targetWidth) : (columnWidth - targetWidth) / 2
        if needed <= availableWidth + 1 {
            return Fit(width: width, offsetX: offsetX, scale: 1)
        }
        let innerAvailable = max(1, availableWidth - padX)
        let scale = max(minScale, min(1, innerAvailable / max(innerContentWidth, 1)))
        return Fit(width: width, offsetX: offsetX, scale: scale)
    }

    /// Isolated content world where `fitUserScript` runs (same pattern as
    /// `DarkMode.world`: the page's own JavaScript stays off while the app's
    /// layout helper runs safely in its own world).
    @MainActor static let world = WKContentWorld.world(name: "NiceMailer-FrameFit")

    /// User script that fits every `.nm-msg` frame on load, on window or
    /// column resize, on zoom change, on image load, and when a folded
    /// `<details>` message is opened.
    @MainActor static func fitUserScript() -> WKUserScript {
        WKUserScript(source: fitScript, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world)
    }

    /// JavaScript implementation of `MailFrame.fit`, kept in lockstep with the
    /// Swift pure function above. Uses `setTimeout(..., 0)` rather than
    /// `requestAnimationFrame` because WebKit pauses animation frames in hidden
    /// or off-screen windows (including UI test scenarios).
    private static let fitScript = """
        (() => {
          const MIN_SCALE = \(minScale);
          let fitting = false;

          function metrics() {
            const viewport = document.documentElement.clientWidth;
            const cs = getComputedStyle(document.body);
            const padL = parseFloat(cs.paddingLeft) || 0;
            const padR = parseFloat(cs.paddingRight) || 0;
            // The reader's page has no doctype (quirks mode): in quirks mode
            // `document.body.clientWidth` reports the viewport width, not the
            // body's laid-out box (`max-width`). `getBoundingClientRect().width`
            // always returns the body's real box width.
            const bodyW = document.body.getBoundingClientRect().width;
            const column = bodyW - padL - padR;
            const available = Math.max(0, viewport - padL - padR);
            return { viewport, column, available };
          }

          // The room the card of a message (`layout.message_cards`,
          // `MessageCard`) takes on its two sides; 0 without one.
          function cardRoom(card) {
            if (!card) return 0;
            const cs = getComputedStyle(card);
            return ['paddingLeft', 'paddingRight', 'borderLeftWidth', 'borderRightWidth']
              .reduce((sum, side) => sum + (parseFloat(cs[side]) || 0), 0);
          }

          function resetFrame(host, body) {
            host.classList.remove('nm-fitted', 'nm-scaled');
            host.style.removeProperty('--nm-fit-width');
            host.style.removeProperty('--nm-fit-offset');
            host.style.removeProperty('--nm-fit-height');
            body.style.removeProperty('width');
            body.style.removeProperty('max-width');
            body.style.removeProperty('margin-left');
            body.style.removeProperty('margin-right');
            body.style.removeProperty('transform');
            body.style.removeProperty('transform-origin');
          }

          function measureInnerWidth(host, body, padX) {
            return Math.ceil(Math.max(body.scrollWidth, host.scrollWidth - padX));
          }

          // Whether the mail is a letter: its first visible text is in no
          // element wider than the column, and not centered (the "view
          // online" line above a newsletter is). Asked before widening.
          function isLetter(body, limit) {
            const texts = document.createTreeWalker(body, NodeFilter.SHOW_TEXT);
            while (texts.nextNode()) {
              const node = texts.currentNode;
              if (!node.data.trim()) continue;
              const parent = node.parentElement;
              if (!parent || parent.closest('style')) continue;
              const range = document.createRange();
              range.selectNodeContents(node);
              const box = range.getBoundingClientRect();
              // Not drawn: folded history, the hidden preview text.
              if (box.width <= 1 || box.height <= 1) continue;
              const cs = getComputedStyle(parent);
              if (cs.visibility === 'hidden') continue;
              if (/center|right/.test(cs.textAlign)) return false;
              for (let e = parent; e && e !== body; e = e.parentElement) {
                if (e.getBoundingClientRect().width > limit + 1) return false;
              }
              return true;
            }
            return false;
          }

          // The frame of a widened mail. In a card, the card widens by as
          // much and moves in its place, so that it still surrounds the
          // mail, which starts at its left edge.
          function widen(host, card, m, width, offsetX) {
            host.style.setProperty('--nm-fit-width', width + 'px');
            host.style.setProperty('--nm-fit-offset', (card ? 0 : offsetX) + 'px');
            if (card) {
              card.style.setProperty('width', (width + m.room) + 'px');
              card.style.setProperty('margin-left', offsetX + 'px');
            }
          }

          function fitFrame(host, page) {
            const root = host.shadowRoot;
            if (!root) return;
            const body = root.querySelector('.nm-body');
            if (!body) return;
            const details = host.closest('details');
            const card = details && details.classList.contains('card') ? details : null;
            // Before anything else: a folded card takes back the column.
            if (card) {
              card.style.removeProperty('width');
              card.style.removeProperty('margin-left');
            }
            if (details && !details.open) return;
            const inCard = cardRoom(card);
            const m = { viewport: page.viewport, column: page.column - inCard, available: page.available - inCard, room: inCard };
            if (m.available <= 0 || m.column <= 0) return;

            resetFrame(host, body);
            const hostCS = getComputedStyle(host);
            const padX = (parseFloat(hostCS.paddingLeft) || 0) + (parseFloat(hostCS.paddingRight) || 0);
            const padY = (parseFloat(hostCS.paddingTop) || 0) + (parseFloat(hostCS.paddingBottom) || 0);

            let innerW = measureInnerWidth(host, body, padX);
            let needed = innerW + padX;
            if (needed <= m.column + 1) {
              host.__nmFit = { viewport: m.viewport, column: m.column, naturalW: body.scrollWidth, naturalH: body.scrollHeight };
              return;
            }

            // 1. Elastic expansion: widen centered in the pane up to the mail's
            // intrinsic width, bounded by the available pane width. Applied via
            // custom properties + `.nm-fitted` so `:host(.nm-msg.nm-fitted)`
            // inside the shadow root beats a mail's `:host { width: 100% !important }`.
            const letter = isLetter(body, m.column - padX);
            const room = (m.available + m.column) / 2;
            const shift = w => letter ? Math.min(0, room - w) : (m.column - w) / 2;
            const targetW = Math.min(needed, m.available);
            if (targetW > m.column + 1) {
              const offsetX = shift(targetW);
              // The text of a letter still wraps at the column; only its
              // wide element goes past it, inside the widened frame.
              if (letter) body.style.setProperty('width', (m.column - padX) + 'px', 'important');
              widen(host, card, m, targetW, offsetX);
              host.classList.add('nm-fitted');
              // One extra pass in case widening uncovered right padding or
              // table borders that still overflow slightly inside the pane.
              const afterW = measureInnerWidth(host, body, padX);
              if (afterW > innerW) {
                innerW = afterW;
                needed = innerW + padX;
                const widened = Math.min(needed, m.available);
                if (widened > targetW + 1) {
                  widen(host, card, m, widened, shift(widened));
                }
              }
            }

            // 2. Shrink-to-fit: if the mail is still wider than the available
            // pane (or wider than the host's actual rendered interior, e.g. if
            // a mail puts a border on `:host`), lay `.nm-body` out at its
            // intrinsic width and scale it down uniformly so the right edge
            // fits cleanly without horizontal scroll or clipping.
            const actualInner = host.clientWidth - padX;
            if (needed > m.available + 1 || (actualInner > 0 && innerW > actualInner + 1)) {
              const availInner = Math.max(1, m.available - padX);
              const innerAvail = actualInner > 0 ? Math.min(availInner, actualInner) : availInner;
              const scale = Math.max(MIN_SCALE, Math.min(1, innerAvail / Math.max(innerW, 1)));
              body.style.setProperty('width', innerW + 'px', 'important');
              body.style.setProperty('max-width', 'none', 'important');
              body.style.setProperty('margin-left', '0px', 'important');
              body.style.setProperty('margin-right', '0px', 'important');
              const bodyCS = getComputedStyle(body);
              const marginY = (parseFloat(bodyCS.marginTop) || 0) + (parseFloat(bodyCS.marginBottom) || 0);
              const naturalH = Math.max(body.scrollHeight, body.offsetHeight);
              body.style.setProperty('transform', 'scale(' + scale + ')', 'important');
              body.style.setProperty('transform-origin', 'top left', 'important');
              host.style.setProperty('--nm-fit-height', Math.ceil(naturalH * scale + marginY + padY) + 'px', 'important');
              host.classList.add('nm-scaled');
              host.__nmFit = { viewport: m.viewport, column: m.column, naturalW: innerW, naturalH };
              return;
            }

            host.__nmFit = { viewport: m.viewport, column: m.column, naturalW: body.scrollWidth, naturalH: body.scrollHeight };
          }

          function fitAll() {
            if (fitting) return;
            fitting = true;
            try {
              const m = metrics();
              for (const host of document.querySelectorAll('.nm-msg')) {
                fitFrame(host, m);
              }
            } finally {
              fitting = false;
            }
          }

          let timer = null;
          function scheduleFit() {
            if (timer !== null) clearTimeout(timer);
            timer = setTimeout(() => { timer = null; fitAll(); }, 0);
          }

          fitAll();
          window.addEventListener('resize', fitAll);
          if (typeof ResizeObserver !== 'undefined') {
            let lastViewport = document.documentElement.clientWidth;
            const docRO = new ResizeObserver(() => {
              const w = document.documentElement.clientWidth;
              if (Math.abs(w - lastViewport) > 0.5) {
                lastViewport = w;
                scheduleFit();
              }
            });
            docRO.observe(document.documentElement);

            const bodyRO = new ResizeObserver(entries => {
              if (fitting) return;
              for (const entry of entries) {
                const body = entry.target;
                const root = body.getRootNode();
                const host = root && root.host;
                if (!host) continue;
                const prev = host.__nmFit;
                if (!prev || Math.abs(body.scrollWidth - prev.naturalW) > 1 || Math.abs(body.scrollHeight - prev.naturalH) > 1) {
                  scheduleFit();
                  return;
                }
              }
            });
            for (const host of document.querySelectorAll('.nm-msg')) {
              const root = host.shadowRoot;
              if (!root) continue;
              const body = root.querySelector('.nm-body');
              if (body) bodyRO.observe(body);
              root.addEventListener('load', scheduleFit, true);
            }
          }
          for (const d of document.querySelectorAll('details')) {
            d.addEventListener('toggle', fitAll);
          }
          if (document.fonts && document.fonts.ready) {
            document.fonts.ready.then(scheduleFit);
          }
        })();
        """
}
