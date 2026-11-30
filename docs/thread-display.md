# Simplified thread display

When a thread is opened, the core returns each message cut into typed **segments**, and the app shows only what each message brings. Everything hidden stays one key or one click away. The work is done by the core (`crates/nm-store/src/clean.rs`, called by `get_thread`), so every client gets the same view.

## What other mail clients do

| Client | Practice |
| --- | --- |
| Gmail | Trims the quoted history at the end of a message (and repeated signatures) behind a "···" button; folds read messages of a conversation to one line, keeping the latest and the unread ones open. |
| Outlook | "Clean Up Conversation" removes messages whose whole content is quoted in a later one. |
| Apple Mail | Quote levels shown with colored bars; on iOS the final quote is folded behind "See More". |
| HEY | Clips quoted history so each reply shows what it adds. |
| Thunderbird, Fastmail | Collapse or color quoted text on demand. |
| mutt / neomutt | `T` toggles quoted text, `S` skips the next quoted block. |

Shared rules, kept here: only the **final** quote is trimmed (interleaved quotes give the context of point-by-point answers); content that appears nowhere else is never removed; trimming is visible and reversible.

## Segments

| Kind | What | Default |
| --- | --- | --- |
| `text` | What the sender wrote | shown |
| `quote` | Quoted lines interleaved with answers | shown dimmed, one bar per quote level |
| `quote_tail` | The quoted history at the end, with its attribution ("On … wrote:", "Le … a écrit :", and the forms of Apple Mail, Gmail, Outlook and Thunderbird in German, Spanish, Italian, Portuguese, Dutch, Swedish, Danish, Norwegian, Polish, Russian and Chinese, possibly over two lines; without any word, as Gmail writes it in Japanese or Russian, a line ending with a colon that holds an address and a figure) or its Outlook header block ("From: … Sent: … To: …", "De : … Envoyé : … À : …", "Von: … Gesendet: … An: …", the Italian, Spanish, Portuguese, Dutch and Swedish ones, after `________` or `-----Original Message-----` in those languages) | hidden: "··· N quoted lines", or "··· N quoted lines, not in this conversation" when its content is in no earlier message |
| `signature` | After the `-- ` delimiter, or closing lines a sender repeats in several messages, of the conversation or the sender's three latest mails outside it (at least two lines) | hidden: "··· signature" |
| `boilerplate` | "Sent from my iPhone", "Envoyé de mon iPhone", "Get Outlook for…", confidentiality notices | hidden |
| `forward` | A forwarded message ("Forwarded message", "Message transféré", "Début du message réexpédié") | shown, never treated as history |
| `copy` | Text (40 characters or more, compared ignoring case, punctuation, wrapping and quote markers) found in an earlier message | hidden: "··· copy of an earlier message" |

A quote that ends what a message shows, with only hidden history under it (a quote tail, a copy of an earlier message), is the final quote after all: it joins the quoted history, with the attribution line above it, in one hidden `quote_tail` (`clean.rs`, `fold_last_quote`). HEY needs it: it quotes the mail it answers but leaves that mail's signature outside the quote, so the text has unquoted lines between two quotes, which `split` alone reads as a point-by-point answer. A signature or notice of the sender's own stays a segment of its own. Tests: `clean.rs` (`a_quote_followed_only_by_hidden_history_is_the_final_quote`, `an_interleaved_quote_stays_when_the_sender_answers_under_it`), `tests/thread_display.rs` (`a_hey_reply_hides_its_history_in_text_and_in_html`).

A sender's repeated closing lines are compared by their content: blank lines, links in angle brackets (`<https://…>`, `<+33148040643>`) and `[image: …]` placeholders do not count, since the text a mail app makes from the same HTML signature varies in them from one mail to the next. The signature starts at the first line in common, or above it at the logo's line. The core reads the three latest mails of each sender of the conversation from outside it (`get_thread`, `signatures_elsewhere`), so that a person who writes once in a conversation still has their signature hidden; a copy of the same mail (in another account) is left out of the comparison. The rule before November 2026, lines compared as written, blank ones included, still applies when it finds more: it hides a name alone under a blank line ("Florence Montanari"). Tests: `clean.rs` (`a_signature_repeated_in_other_conversations_is_hidden`, `links_and_images_are_not_content`, `a_repeated_closing_is_a_signature`), `tests/thread_display.rs` (`a_signature_known_from_other_conversations_is_hidden_in_text_and_html`), `signature-elsewhere.uiscript`.

A message that shows nothing written and holds a quote or a copy of earlier messages is flagged `only_quotes`: folded, it shows "only quotes earlier messages" instead of a snippet, and unfolded the same note. A message with nothing written and nothing quoted (an empty body, blank lines, a signature alone, files without a word) is not one: the core flags it `no_text` instead (a field of `MessageView`, false while the body is not downloaded), and the app says "no text", folded and unfolded, in the text reader and in the HTML page. The core decides both flags in one place (`clean_thread`), so that the clients do not compute them again. Before (November 2026), any message without visible text was said to quote, even an empty one. A body not downloaded yet is neither: "(body not downloaded)". Tests: `clean.rs` (`a_message_without_text_quotes_nothing`), `tests/thread_display.rs` (`a_message_without_text_is_flagged_no_text`), `NoTextTests`, `no-text.uiscript`.

## Folding and headers

As in Gmail, the latest message and the unread ones are open (`expanded`); the others are one line: sender, date, beginning of what they bring. A message that only quotes stays folded unless it is the latest.

Headers are light: sender and date ("14:05", "yesterday 14:05", "3 Nov 14:05", "3 Nov 2021"). Recipients are shown only when they differ from the previous message's (`show_recipients`; for the first message of a conversation, when there are several) — **always for a mail alone in its conversation**, which has nothing to be compared with (a mail sent to the user only shows "To: me@…"), and **always for a mail the user wrote**, whose sender says nothing and whose recipients are the whole point (added in November 2026). A mail is the user's own when its sender is one of the mailbox's addresses, or when it sits in Sent or Drafts. The addresses come from `accounts.toml`, which the database does not hold: the daemon passes them to `get_thread`, which adds the archive accounts' own (`account.address`). So a mail sent and then filed in Waiting or Todo (`sending.md`) still shows who it went to.

## In the app (geek theme)

| Action | Effect |
| --- | --- |
| `T` | Shows everything in this thread (all messages open, every hidden segment shown), or goes back to the simplified view. Per thread, for the session. |
| `S` | Scrolls to the text after the next quoted block. |
| `ctrl-k` / `ctrl-j` | Up to the previous message of the conversation / down to the next, one open at a time: the current message folds, the other unfolds and the reader scrolls to its header. It starts from the last unfolded message, or from the last header clicked; it stops at either end, and the status bar says so. With `T`, nothing folds: it only goes from header to header. A single mail has nowhere to go. |
| Click on a header | Folds or unfolds that message. |
| Click on a "···" line | Shows that part only. |

**One line per message** (`ThreadDisplay.blocks`, `senderAlert`): "name · date · address". Unfolded, the sender's address in full ("▾ Alice Martin · 30 oct. 14:00 · alice@atelier-dupuis.fr"), the recipients, when worth showing (To, Cc, by name), on the next line. Folded, the domain only, then the snippet ("▸ Alice Martin · 30 oct. 11:00 · @atelier-dupuis.fr  Peux-tu…"). Without a name, the address is the name and is not repeated. The arrow (▸ folded, ▾ unfolded) only in a conversation, where a click on the line folds or unfolds the message; a single mail has no arrow and no folding: it is always unfolded. The address is in the alert colour when the mail failed its authentication, or when the name shows another address or domain than the real one (`"service@paypal.com" <x7@promo-mail.ru>`, "PayPal.com"); a domain of the name that the real domain ends with does not count ("Le Monde.fr" from `news.lemonde.fr`). A click on the address copies it; ⌘-click filters the list on this sender (a "from:" chip). The same in the HTML view, recipients included: both readers take the line from `ThreadDisplay.recipients`.

In the HTML view, messages are `<details>` elements (they fold without JavaScript). The core's sanitizer keeps the markers mail apps put on quoted history and signatures (Gmail's `gmail_quote` and `gmail_signature`, Thunderbird's `moz-cite-prefix` and `moz-signature`, Apple Mail's `blockquote type="cite"`, Outlook's `divRplyFwdMsg`, prefixed `nm-`), and the app hides them unless `T` shows everything. A Gmail `gmail_quote` `<div>` is hidden only when it begins with its attribution (`gmail_attr`, "Le … a écrit :"); its `<blockquote class="gmail_quote">` always is. A mail written in Gmail from an old one keeps the quote's `<div>` without attribution around the sender's whole text: hiding every `gmail_quote` left only its first line (`MailFrame.quoteHiding`; tests `MailFrameTests.gmailQuotesHideOnlyWhatIsQuoted`, `html-gmail-quote.uiscript`). Messages imported before this change keep their old sanitized HTML (parser version 1) until a reindex. For the apps that put no marker (HEY's bare `<blockquote>` under `<div>On … wrote:</div>`), the core marks the history itself when it opens a thread (`get_thread`, `html_tail.rs`): the text view hides the end of a message, from a signature or a quoted history: the element of the HTML that begins with its first words (at least 15 letters and digits of the signature, links and images left out, or the attribution line of the history) gets `data-nm-tail`, and the app hides it and everything after it in the message. A signature too short to be found that way ("Lucille") stays, and the cut is at the history. The element must begin with the attribution (a line inside a paragraph of other words is left alone), and what the text view shows must come before it, so that nothing the sender wrote is hidden. Not stored: the history depends on the whole conversation, and no reindex is needed. The sanitizer drops every `data-` attribute, so a mail cannot carry the marker itself. Tests: `html_tail.rs`, `MailFrameTests.theCoresTailMarkerHidesTheRestOfTheMessage`, `html-hey-quote.uiscript`.

## HTML of the sender

The HTML view shows the mail as its sender laid it out, CSS included, each message in a frame of its own; nothing it holds is loaded from the network in the html display.

**What the core keeps** (`ingest.rs`, `sanitize_html`; parser version 10):

- The sender's **CSS**, sanitized by `css.rs` with a real CSS tokenizer (`cssparser`, never regular expressions): every `style` attribute, and the `<style>` blocks, gathered in one block at the start of the body. Those inside comments (Outlook's `<!--[if mso]>`) are left out.
  - Every `url()` is rewritten: a remote image to `nm-remote://image?u=…`, a remote font to `nm-remote://font?u=…` (neither is loaded in the html display), a `data:` image or font kept; any other URL drops its declaration. A URL under `:hover`, `:focus`, `:active`… or in a `@media` on the screen's size is dropped too: loading it would tell the sender what the reader does, or which device it uses. `prefers-color-scheme` is allowed.
  - `@import`, `@charset`, `@namespace`, `@keyframes` and the other at-rules go; `@media`, `@supports` and `@font-face` stay.
  - `expression()`, `image-set()`, `behavior`, `-moz-binding`, `position: fixed` and `sticky` go.
  - Selectors are adapted to the frame: `:root` and `html` become `:host`, `body` becomes `.nm-body`, `#x` becomes `#nm-x` (ids are prefixed in the HTML).
  - The result never holds `<`: a block cannot close its `<style>` element. A sheet larger than 256 kB, or a `style` attribute larger than 16 kB, is dropped.
- **Classes and ids** (the CSS selects on them), and the layout and colour attributes of older mails (`LAYOUT_ATTRIBUTES`): table widths and heights, `border`, `cellpadding`, `cellspacing`, `bgcolor`, the alignment of cells and paragraphs, `<font face size color>`, `<tfoot>`, `dir`. `background` (an image URL) is left out.
- The document's `<title>` is removed with its text (it used to show at the top of the mail).

**How the app shows it** (`MailFrame.swift`):

- **Text size**: the page is written for a 12 pt text, and the web view zooms all of it by the text size over 12 (`HTMLReader`, `pageZoom`: × 4/3 at the default 16 pt; ⌘+ ⌘− change it), the sizes the mail writes in `pt` or `px` as the rest. The app's own lengths are given before the zoom; the column of the page (12 pt of margin, `layout.reader_max_width`) is divided by it, so that once zoomed it is the column of the title above. No text is drawn smaller than the theme's `reader.html_min_font_size` (11 pt for a 12 pt text), grown with the zoom; WebKit compares its minimum with the zoomed size, so the app gives it the minimum times the zoom, rounded to a whole point (`Look.htmlMinFontSize`). Tests: `html-text-size.uiscript`, `ReaderColumnTests`, `HTMLMinFontSizeTests`.

- Each HTML message is in its own **shadow root**, written in the page (`<template shadowrootmode="open">`, no script needed). The CSS of a mail applies to it alone: not to the other messages of the thread, nor to the app's lines (headers, attachment tiles), and the app's styles do not enter it, except the inherited text font and colour. `contain: layout paint` makes the frame the box of any positioned element of the mail, and clips what overflows it. The body of the mail always takes the height of its content: a `height` or `max-height` the mail gives its `html` or `body` (`height: 100%` in newsletter templates) is overridden, or, the page having no doctype, it would resolve against the window and the frame would cut the rest of the mail.
- **Colours**: a mail that brings its own dark mode (`prefers-color-scheme` rules in its CSS) is shown with its colours, the dark ones in a dark theme, as its author designed them. Any other mail is made for a white page: in the dark theme, **Dark Reader** adapts it (below); in the light theme it keeps its colours.
- **Dark Reader** (`DarkMode.swift`; `Resources/DarkReader`, the npm package `darkreader` 4.9.134 under the MIT License, unchanged) rewrites each colour of the page for a dark background, keeping its hue: a white background becomes the theme's (`#1B1D23`), dark text becomes light (`#C3C6C1`, the soft white of the theme), an orange button stays orange. It is only added to a page holding a mail without a dark mode of its own.
  - It runs in a content world of its own (`WKContentWorld`), isolated from the page, whose JavaScript stays off.
  - No network: the function it is given to download images and style sheets refuses every request, and its attempt to add a script to the page itself is refused by the Content Security Policy.
  - It follows the app's appearance (`DarkReader.auto`), and works at once (`immediateModify`), without waiting for the page to be visible: no white flash, and the UI scenarios run off screen. `requestAnimationFrame` is replaced, in its world only, by a 16 ms timer, since WebKit stops animation frames in a hidden window.
  - The app's own lines keep their colours (`fixes`).
  - Measured on real newsletters: applied within about 100 ms of the page's load. Its source (360 kB) is read once per launch.
  - In a thread that mixes a mail with its own dark mode and one without, Dark Reader also goes over the first: its dark colours stay dark.
  - Without Dark Reader (its file missing from the app), a mail made for a white page is shown on a white sheet, as written.
- Fonts: a font the mail names is used when the Mac has it (most newsletters fall back on `Helvetica`, `Arial`, `sans-serif`); the theme font otherwise. Web fonts are not loaded.
- **Embedded images** (`cid:`, a logo or a signature carried by the mail) are shown, in the html and images displays alike: nothing is requested from the network. `get_thread` gives each one a source in the app's scheme, `nm-cid://image/<attachment id>` (`attachments.rs`, `resolve_inline_images`; the stored HTML keeps `cid:`), and the app's handler serves the part the core extracts (`get_attachment`; `InlineImages.swift`): images only, SVG excepted, 10 MB at most, and only the ids of the page. A mail that writes an `nm-cid:` source itself loses it in the sanitizer, so it cannot show another mail's attachment.
- The page carries a **Content Security Policy** (`ContentPolicy`): nothing loads but the app's schemes (`nm-remote:`, `nm-cid:`) and `data:`; no script, frame, form or `<base>`. It is a third barrier after the sanitizer and WebKit's block list (`RemoteBlocker`), and stops a remote load on its own (`RemoteBlockerTests`). The remote fonts of a mail are refused by it in every display, for now.

Bodies stored by an older parser are rewritten by the background reindex: the HTML ones read their raw message again, the others are only marked.

## Conversation continued in another account

The core never puts the mails of two accounts in one conversation (`modele de donnees.md`, "Une conversation par compte"). An exchange that moved from one account to another is therefore two conversations, one per account. The usual case is an old mailbox kept as an archive (`import-mbox.md`) while the replies now arrive in the new account. A correspondent who changes address is not one: the threading follows `References`, never the sender.

The reader links the two parts, under the title, one line each:

```
↰ Earlier in hey · 9 mails · 10 Mar – 23 Jul
↳ Continued in bertes · 2 mails · 21 Nov – 27 Nov
```

- A click on the line opens that conversation in its account and folder, on its latest message where it is filed (not a reply in Sent, nor a mail in Deleted), as a deep link does (`deep-links.md`). The tooltip names its subject.
- In the links panel `l`, the same rows follow "Link to this mail". Return opens one, and typing the account's name finds it.
- Not on the Files screen, whose reader shows the mail of a file.

**Which conversations.** `get_thread` gives them in `related` (`RelatedThread`: the thread, its account, subject, count, first and last dates, `position` `earlier` or `later`, and the message and folder to open). They are found by the threading's own links, applied across accounts (`crates/nm-store/src/related.rs`). Let S be the `Message-ID`s of the conversation's messages and every identifier they cite. A conversation of another account is linked when one of its messages has an identifier of S as its `Message-ID`, or cites one. `earlier` means it began before this one.

**Copies left out.** Most linked conversations are copies: the same mail received on two accounts, or a mailbox present both as an IMAP account and as an archive. On a real mailbox (298,000 conversations, 20 accounts), 211,000 conversations had a linked one, and for 198,000 of them every linked one held only mails the conversation already had. So a linked conversation is named only when it holds a mail this one does not. Of linked conversations that are copies of each other, only the largest is named. After that, 13,600 conversations had a line: 12,900 one, 710 two, 17 three.

**Cost.** Computed when a thread is opened, never stored, so nothing has to be kept in step when mails arrive, move or go. Two index lookups per identifier of S (`idx_message_msgid` once per other account, `idx_message_reference_ref`), checked by a query plan test. On the mailbox above: 0.05 ms per thread on average, 2.6 ms at worst. A mailbox of one account costs one query. At most 2,000 identifiers are read (those of the latest messages first) and 10 conversations given.

Tests: `crates/nm-store/tests/related.rs` (the case above with a new address, the same address change within one account, copies, copies of each other, the phantom parent, the message opened, the order), `related.rs` (`plan_tests`), `nm-mcp` (`reduce.rs`), `RelatedThreadsTests`, `InterfaceControllerTests` (a click, the rows of `l`), and `related.uiscript` (both sides, the click, Return in `l`).

## Previews of attachments

In the images mode (`i`, `v` `i`, or the word `images` of the switch), each unfolded mail shows, between its body and its attachment tiles, a preview of its attached images and of the first page of its PDFs (`AttachmentPreviews.swift`; `ui.md`, "Pièces jointes"). The previews are one under the other, as wide as the column at most, never taller than 85% of the window, never stretched; a PDF page on white. A click on one opens the file in Quick Look; Escape closes it.

**What gets a preview** (`AttachmentPreviews.previewable`): PNG, JPEG, GIF (its first frame), HEIC, WebP, TIFF, BMP, and PDF, recognised by the MIME type or the extension, as the tiles are; not SVG (a document, able to hold links), nor the rarer formats ImageIO also reads. Left out: small images (under 20 kB, the Files screen's rule: the core says it with each attachment, `AttachmentView.small`, so the app keeps no threshold of its own), images the HTML already shows (`cid:`, which the core leaves out of the attachments), files over 30 MB. At most 10 previews per mail, then a line "+ N other files below".

**When** (`AttachmentPreviews.shows`): the same rules as remote images, and the same memory. The `images` word appears when the conversation has remote images or files to preview; never in Junk, Quarantine or Banned (decoding a file sent by a stranger is a classic attack path); only unfolded messages; remembered for the sender (`set_body_format`), applied by itself to authenticated mail only, otherwise for the conversation where it is asked (`remoteImagesOnce`). Choosing the mode (`i`, `vi`, a click) unfolds the messages that have remote images or files to preview (`InterfaceController.unfoldImageMessages`): in a conversation, the screenshots are often in its first, folded mails, and the mode would otherwise show nothing. A plain-text mail with files to preview gets a `text | images` switch; in the images mode it is shown by the HTML view, which draws its text as the text view does, then the previews. `i` again goes back to the display the conversation had before (`AppModel.formatBeforeImages`).

**How, light and fast:**

- Nothing new crosses the contract but the `small` flag. The page asks for `nm-preview://file/<attachment id>`; the web view's handler (`InlineImageLoader`, as for `cid:` images) answers only the ids of the page; the app asks the core for the file (`get_attachment`, the cache of extracted files that Quick Look also reads) and draws its preview.
- An image is decoded straight at the size shown (ImageIO's thumbnail, 2,000 pixels at most on its longest side, never enlarged, turned as its EXIF orientation says): a 50-megapixel photo never sits whole in memory. A PDF is opened lazily (CoreGraphics) and only its first page is drawn, on white, its `/Rotate` applied.
- Checked before decoding: the image format is the one ImageIO finds in the bytes, from the allowlist (a "photo.jpg" in another format is refused); an image whose header claims more than 200 million pixels is refused; a PDF must start with `%PDF-`; a PDF locked by a password has no preview.
- The result is a JPEG (quality 0.8), or a PNG when the image has transparency: about 100 to 300 kB for a page. `PreviewRenderer`, an actor, draws one preview at a time off the main thread and keeps them in memory (64 MB at most, emptied by the system under pressure), by the path of the extracted file: the core names it after the raw message's hash and the part, so a path always holds the same content. Not on disk: a preview must not outlive a deleted mail.
- A PDF reserves the room of an A4 page while it is drawn (`aspect-ratio: auto 0.7071`), so the tiles below do not jump; an image takes its room when it arrives.
- The Content Security Policy allows the `nm-preview:` scheme.

Tests: `AttachmentPreviewsTests` (formats by type and extension, small, empty and heavy files, 10 at most, the folders, the memory of the sender, the scheme, the page's HTML; drawing real files made by the test: a photo at the size shown as a JPEG, a small image not enlarged, transparency kept as a PNG, EXIF orientation, a format read from the content not the name, a header claiming 900 million pixels refused, the first page of a PDF on white, a landscape page, a locked PDF, the cache), `InterfaceControllerTests` (`i` on a text mail with a PDF and back, the folded message that holds the file unfolded by `i` and by a click, a remembered authenticated sender, small images, Junk, a click opening Quick Look closed by Escape, the display to go back to), `ReaderTitleActionsTests` (the switch of a text mail with files), `tests/attachments.rs` and `attachments.rs` (the `small` flag), `keymap/tests.rs` (`i`, and `i` in Quarantine), and `previews.uiscript` (a text mail with a PDF, a photo, a logo and a text file: two previews, their sizes, the switch, the help; an HTML mail with twelve PDFs: ten previews and the line for the others; a conversation whose screenshot is in its first mail; Junk).

## Limits

- Messages are not deleted, unlike Outlook's cleanup: redundant content is only hidden.
- An attribution in a language or a form not in `WORDINGS` (`crates/nm-store/src/clean.rs`), without an address, or a client with an unusual header block, leaves the history visible (as text or quote). A sentence of the user's ending with a colon above a quote is not taken for an attribution unless it holds an address.
- The HTML view hides quotes only for the markers above and the core's `data-nm-tail` (a final signature or history whose first words begin an element of their own), and has no per-part "···" lines: `T` shows everything. An interleaved quote without marker stays visible.

## Tests

`crates/nm-store/src/clean.rs` (unit tests of every rule), `crates/nm-store/tests/thread_display.rs` (a conversation imported then read with `get_thread`), `apps/NiceMailer/Tests/NiceMailerTests/ThreadDisplayTests.swift` (blocks of the reader, toggles, `S`, the sender's line, domain and alert), `InterfaceControllerTests` (a click on the address copies it, ⌘-click filters), and the UI scenario `apps/NiceMailer/UITests/thread.uiscript` (the domain, the address, its click and ⌘-click).

HTML of the sender: `css.rs` (declarations, URLs rewritten or refused, escaped `url(`, at-rules, selectors adapted, nothing closing `<style>`, broken CSS, the `<style>` blocks outside comments), `ingest.rs` (attributes, classes and CSS kept, the title removed, a mail's own `nm-cid:` removed), `tests/reindex.rs` (only the HTML bodies are read again), `tests/attachments.rs` (the `nm-cid:` source of an embedded image), `InlineImagesTests` (ids, URLs refused, parts shown, the handler in a web view through the policy), `RemoteBlockerTests` (the policy alone stops a request), `MailFrameTests` (own dark mode, the frame, and in a web view: the CSS of a mail reaches neither another message nor the page, and a body at `height: 100%` is not cut at the window's height), `DarkModeTests` (which pages need Dark Reader; in a web view, a white mail takes the theme's colours in the dark theme, its button its hue, nothing is fetched, and the light theme leaves it as is), `darkmode.uiscript` (the same in the app, and a mail with its own dark mode without Dark Reader), and `images.uiscript` (table width, sender's font, embedded logo drawn, policy present, the column of the CSS, the hidden preview text, the mail's own dark mode in a dark and a light theme).
