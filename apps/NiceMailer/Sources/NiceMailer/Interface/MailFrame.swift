import Foundation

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
    /// Whether the mail brings its own dark mode: its CSS (the `<style>`
    /// the core puts first) has `prefers-color-scheme` rules. Such a mail
    /// is shown with its colours, its dark ones in a dark theme, as its
    /// author designed them.
    static func hasOwnDarkMode(_ body: String) -> Bool {
        guard body.hasPrefix("<style>"), let end = body.range(of: "</style>") else { return false }
        return body[..<end.lowerBound].contains("prefers-color-scheme")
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
    static let quoteHiding = """
        blockquote.gmail_quote, .gmail_quote:has(> .gmail_attr), .gmail_signature,
        [data-nm-tail], [data-nm-tail] ~ *, :has([data-nm-tail]) ~ *,
        .moz-cite-prefix, .moz-signature, blockquote[type=cite],
        #nm-divRplyFwdMsg, #nm-divRplyFwdMsg ~ *, hr:has(+ #nm-divRplyFwdMsg), #nm-appendonsend ~ * { display: none; }
        """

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
        :host { display: block; contain: layout paint; overflow-x: auto; overflow-y: hidden; }
        /* The frame is as tall as the mail, whatever height the mail gives
           its `html` or `:root` (rewritten `:host` by the core): see
           `bodyStyle`. `:host(.nm-msg)` is more specific than the mail's
           `:host`, so it wins even over the mail's `!important`. */
        :host(.nm-msg) { height: auto !important; max-height: none !important; }
        :host(.paper) { color-scheme: light; background: #fff; color: #000; padding: 8px; }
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
    /// Reader is missing, `DarkMode.available`).
    static func wrap(_ body: String, base: String, sheet: Bool = false) -> String {
        let paper = sheet && colours(body) == .paper ? " paper" : ""
        return "<div class=\"nm-msg\(paper)\"><template shadowrootmode=\"open\"><style>\(base)</style>"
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
}
