//! Marks, in the HTML of a message, where its quoted history begins, so
//! that the reader can hide it as the text view does
//! (`docs/thread-display.md`, "Folding and headers").
//!
//! The HTML view hides quoted history by the markers mail apps put on it
//! (`gmail_quote`, `blockquote type="cite"`…). Some put none: HEY quotes
//! in a bare `<blockquote>` under a `<div>On … wrote:</div>`. The text view
//! still finds that history (`clean.rs`), and its hidden tail starts with
//! the same attribution line. [`mark_tail`] looks for that line in the HTML
//! and puts `data-nm-tail` on the element that begins with it; the app
//! hides that element and everything after it (`MailFrame.quoteHiding`).
//!
//! Done when a thread is opened (`get_thread`), not stored: the tail
//! depends on the whole conversation (a quote counts as history when the
//! lines under it copy an earlier message), and the rules can change
//! without a reindex. The HTML is the core's own sanitized output
//! (ammonia), well formed, without comments or scripts, and with only
//! `&amp;` `&lt;` `&gt;` `&quot;` `&nbsp;` as entities: one pass over its
//! bytes is enough, without building a tree (about a millisecond per
//! megabyte).
//!
//! The parts a mail hides (`display: none` and the like, in a `style`
//! attribute) are not read, as in the text made from the HTML
//! (`html_text.rs`). Some notices begin with a hidden copy of their content:
//! the mark fell in that copy, and hid the whole mail shown under it
//! (nicemailer://m/a06b3e9b2e17).
//!
//! A mail cannot forge the marker: the sanitizer drops every `data-`
//! attribute, and the core adds this one after it.

/// Elements without a closing tag: never on the stack of open elements.
pub(crate) const VOID: [&str; 14] =
    ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];

/// Elements whose content is not text of the mail (CSS, or removed by
/// the sanitizer).
const RAW: [&str; 4] = ["style", "script", "title", "textarea"];

/// Shortest attribution looked for, in letters and digits: a shorter one
/// could be found in the sender's own words.
const MIN_ATTRIBUTION: usize = 15;

/// How much of the end of the visible text must come before the cut.
const VISIBLE_CHECK: usize = 30;

/// A run of text between two tags: where it is in the HTML, and which
/// part of the normalized text it gives.
struct Run {
    /// Byte offsets of the run in the HTML.
    from: usize,
    to: usize,
    /// Byte offsets, in the normalized text, of what it gives.
    text_from: usize,
    text_to: usize,
}

/// An element open at some point of the scan.
struct Open {
    /// Its name, lower case.
    name: String,
    /// Byte offset of its start tag (`<`).
    tag_at: usize,
    /// Length of the normalized text before it.
    text_at: usize,
    /// The mail hides it, or an element around it.
    hidden: bool,
}

/// The HTML with `data-nm-tail` on the element that begins with
/// `attribution`, or `None` when no element does (the line is inside a
/// paragraph that holds other words before it, or the HTML differs from
/// the text).
///
/// `visible`: what the text view shows of the message. Its end must come
/// before the cut, so that nothing the sender wrote is ever hidden; when
/// the attribution is found before it, nothing is marked.
///
/// Texts are compared normalized (`clean::normalize`: letters and digits,
/// lower case), so line wrapping, `&nbsp;` and punctuation do not matter.
pub fn mark_tail(html: &str, attribution: &str, visible: &str) -> Option<String> {
    let target = crate::clean::normalize(attribution);
    if target.chars().count() < MIN_ATTRIBUTION {
        return None;
    }
    // Parse the `<style>` blocks once and share the result across both scans.
    let shown_classes = crate::html_text::shown_classes(html);
    let text = scan(html, &shown_classes, None, None).0;
    // Rust note: `find` on a `String` returns a byte offset; the scan
    // counts bytes of the normalized text the same way, so both agree.
    let at = text.find(&target)?;
    let shown = crate::clean::normalize(visible);
    let check: String = {
        let chars: Vec<char> = shown.chars().collect();
        chars[chars.len().saturating_sub(VISIBLE_CHECK)..].iter().collect()
    };
    if !text[..at].contains(&check) {
        return None;
    }
    let (_, open) = scan(html, &shown_classes, Some(at), None);
    // The outermost open element whose text begins at the attribution:
    // the attribution's own `<div>`, or a `<blockquote>` that starts with
    // it, not a wrapper that holds the sender's words too.
    let element = open?.into_iter().find(|o| o.text_at == at)?;
    let name_end = element.tag_at + 1 + element.name.len();
    let mut out = String::with_capacity(html.len() + 14);
    out.push_str(&html[..name_end]);
    out.push_str(" data-nm-tail");
    out.push_str(&html[name_end..]);
    Some(out)
}

/// The HTML around a block of the sender's text, for the clues of a
/// signature that are not text (`clean::fold_identity_block`): its images,
/// the addresses of its links. From the end of the text above `block` to
/// the start of the text below it, so that a logo just above the name
/// counts, and an image of the quoted history further down does not.
/// `None` when the block is not found in the HTML (a text part that
/// differs from it), or is too short to be found surely.
pub fn around_block<'a>(html: &'a str, block: &str) -> Option<&'a str> {
    let target = crate::clean::normalize(block);
    if target.chars().count() < MIN_ATTRIBUTION {
        return None;
    }
    let shown_classes = crate::html_text::shown_classes(html);
    let mut runs = Vec::new();
    let text = scan(html, &shown_classes, None, Some(&mut runs)).0;
    let at = text.find(&target)?;
    let end = at + target.len();
    // The run that holds the byte `p` of the normalized text.
    let run_of = |p: usize| runs.iter().find(|r| r.text_from <= p && p < r.text_to);
    // After the run of the last character above the block: no tag stands
    // inside a run, so nothing of the block's markup is left out.
    let start = if at == 0 { 0 } else { run_of(at - 1).map_or(0, |r| r.to) };
    // Up to the run of the first character below it, or the end.
    let stop = if end >= text.len() { html.len() } else { run_of(end).map_or(html.len(), |r| r.from) };
    Some(&html[start.min(stop)..stop])
}

/// The normalized text `html` shows (hidden elements left out), and, when `stop` is given, the elements
/// open when that text reaches `stop` bytes, outermost first (`None` if it
/// never does). `runs`, when given, receives the runs of text that give
/// some of it (`around_block`).
fn scan(
    html: &str,
    shown: &std::collections::HashSet<String>,
    stop: Option<usize>,
    mut runs: Option<&mut Vec<Run>>,
) -> (String, Option<Vec<Open>>) {
    let bytes = html.as_bytes();
    let mut text = String::new();
    let mut stack: Vec<Open> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Comments (`<!-- ... -->`, including empty `<!-->` / `<!--->`):
            // handled directly so a `>` inside a comment cannot leak into text.
            if html[i..].starts_with("<!--") {
                let after = &bytes[i + 4..];
                i = if after.starts_with(b">") {
                    i + 5
                } else if after.starts_with(b"->") {
                    i + 6
                } else {
                    html[i + 4..].find("-->").map_or(bytes.len(), |e| i + 4 + e + 3)
                };
                continue;
            }
            let end = tag_end(bytes, i);
            // Only strip the closing `>` when the tag actually ended with one;
            // an unclosed tag ending in a multi-byte UTF-8 character (`"<é"`)
            // would otherwise slice inside the character and panic.
            let inner_end = if end > i + 1 && bytes[end - 1] == b'>' { end - 1 } else { end };
            let tag = &html[i + 1..inner_end];
            if let Some(name) = tag.strip_prefix('/') {
                let name = name.trim().to_ascii_lowercase();
                if let Some(p) = stack.iter().rposition(|o| o.name == name) {
                    stack.truncate(p);
                }
            } else if !tag.starts_with('!') && !tag.starts_with('?') {
                let name: String = tag
                    .chars()
                    .take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>')
                    .collect::<String>()
                    .to_ascii_lowercase();
                if RAW.contains(&name.as_str()) {
                    // Skip past its closing tag case-insensitively: its content is not text.
                    i = crate::html_text::find_closing_tag(bytes, name.as_bytes(), end);
                    continue;
                }
                if !name.is_empty() && !VOID.contains(&name.as_str()) && !tag.ends_with('/') {
                    let hidden = stack.last().is_some_and(|o| o.hidden) || crate::html_text::hides(tag, shown);
                    stack.push(Open { name, tag_at: i, text_at: text.len(), hidden });
                }
            }
            i = end;
            continue;
        }
        // Text up to the next tag.
        let next = html[i..].find('<').map_or(bytes.len(), |p| i + p);
        if stack.last().is_some_and(|o| o.hidden) {
            i = next;
            continue;
        }
        let text_from = text.len();
        for c in decode(&html[i..next]).chars() {
            if !c.is_alphanumeric() {
                continue;
            }
            if stop == Some(text.len()) {
                return (text, Some(stack));
            }
            text.extend(c.to_lowercase());
        }
        // Rust note: `as_deref_mut` borrows the `&mut Vec` inside the
        // `Option` again for this use, without moving it out: the loop
        // needs it at every run.
        if let Some(runs) = runs.as_deref_mut()
            && text.len() > text_from
        {
            runs.push(Run { from: i, to: next, text_from, text_to: text.len() });
        }
        i = next;
    }
    (text, None)
}

/// The byte after the `>` that ends the tag starting at `start`, quoted
/// attribute values skipped (a `>` may stand in one).
pub(crate) fn tag_end(bytes: &[u8], start: usize) -> usize {
    let mut quote: Option<u8> = None;
    let mut i = start + 1;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return i + 1,
            None => {}
        }
        i += 1;
    }
    bytes.len()
}

/// Text with its entities decoded: the five the serializer writes, and
/// numeric ones. An unknown entity is left as written; its letters may
/// then not match, and the tail is simply not marked.
fn decode(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('&') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        // The `;` that closes the entity, within its first 12 bytes. Looked
        // for byte by byte: cutting the text at 12 bytes could fall inside
        // a character of several bytes ("&nbsp;» n’est": the `’` takes
        // bytes 10 to 12), and slicing a `str` there panics. `;` is ASCII,
        // so its position is always a character boundary.
        //
        // Rust note: a `str` is UTF-8; `&s[a..b]` panics unless `a` and `b`
        // fall between two characters, whereas `bytes()` reads the raw
        // bytes, which can be counted freely.
        let Some(semi) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ATTRIBUTION: &str = "On July 23, 2026, \"Tremble\" <tremble@example.org> wrote:";

    /// HEY: the attribution in its own `<div>`, the quote in a bare
    /// `<blockquote>`, the quoted mail's signature outside it.
    #[test]
    fn the_attribution_div_of_a_hey_reply_is_marked() {
        let html = "<style>.a>b{color:red}</style><div class=\"trix-content\"><div>Super bravo Lucille !<br>Merci&nbsp;<br><br></div>\
<div>On July 23, 2026, \"Tremble\" &lt;tremble@example.org&gt; wrote:</div><blockquote>Coucou</blockquote>\
<div><table><tr><td><img src=\"x\" alt=\"a>b\">Tremble</td></tr></table></div></div>";
        let marked = mark_tail(html, ATTRIBUTION, "Super bravo Lucille !\nMerci").unwrap();
        assert_eq!(marked, html.replace("<br><br></div><div>On", "<br><br></div><div data-nm-tail>On"));
    }

    /// The attribution as the first words of a `<blockquote>` (HEY quoting
    /// HEY, Apple Mail): that blockquote is marked.
    #[test]
    fn a_blockquote_that_begins_with_the_attribution_is_marked() {
        let html = "<div>Merci pour tout cela, à bientôt.</div><blockquote>Le jeu. 23 juil. 2026 à 16:25, P &lt;p@example.org&gt; a écrit :<blockquote>Voici</blockquote></blockquote>";
        let marked = mark_tail(html, "Le jeu. 23 juil. 2026 à 16:25, P <p@example.org> a\nécrit :", "Merci pour tout cela, à bientôt.").unwrap();
        assert!(marked.contains("</div><blockquote data-nm-tail>Le jeu."), "{marked}");
    }

    /// Nothing is marked when the attribution shares its element with
    /// words before it, when it is not in the HTML, when it is too short
    /// to be told from the sender's words, or when what the text view
    /// shows would come after the cut.
    #[test]
    fn nothing_is_marked_when_the_cut_is_not_sure() {
        let inline = "<div>Merci<br>On July 23, 2026, \"Tremble\" &lt;tremble@example.org&gt; wrote:</div><blockquote>Coucou</blockquote>";
        assert_eq!(mark_tail(inline, ATTRIBUTION, "Merci"), None);
        assert_eq!(mark_tail("<div>Merci</div><blockquote>Coucou</blockquote>", ATTRIBUTION, "Merci"), None);
        assert_eq!(mark_tail("<div>Merci</div><div>Le 2, P a écrit :</div>", "Le 2, P a écrit :", "Merci"), None);
        let after = "<div>On July 23, 2026, \"Tremble\" &lt;tremble@example.org&gt; wrote:</div><blockquote>Coucou</blockquote><div>Ma vraie réponse est ici, sous la citation.</div>";
        assert_eq!(mark_tail(after, ATTRIBUTION, "Ma vraie réponse est ici, sous la citation."), None);
    }

    /// A mail that begins with a hidden copy of itself: the mark goes in the
    /// part shown, not in the copy, which would hide all that follows.
    #[test]
    fn the_hidden_copy_of_a_mail_is_not_marked() {
        let body = "<div>Super bravo Lucille</div><div>On July 23, 2026, \"Tremble\" &lt;tremble@example.org&gt; wrote:</div>";
        let copy = format!("<table style=\"display:none;max-height:0\"><tr><td>{body}</td></tr></table>");
        let marked = mark_tail(&format!("{copy}<div>{body}</div>"), ATTRIBUTION, "Super bravo Lucille").unwrap();
        assert_eq!(marked, format!("{copy}<div>{}</div>", body.replace("<div>On", "<div data-nm-tail>On")));
        // Nothing but the hidden copy holds it: nothing is marked.
        assert_eq!(mark_tail(&format!("{copy}<div>Super bravo Lucille</div>"), ATTRIBUTION, "Super bravo Lucille"), None);
        // A part the mail's sheet shows again is read.
        let shown = format!("<style>.show{{display:block!important}}</style><div class=\"show\" style=\"display:none\">{body}</div>");
        assert!(mark_tail(&shown, ATTRIBUTION, "Super bravo Lucille").is_some());
        // Other hiding CSS forms (`visibility:hidden`, `opacity:0`, `opacity:0.0`),
        // nested elements, comments containing `>`, and uppercase `<STYLE>` are all skipped.
        let hidden_vis = format!("<div style=\"visibility:hidden\"><span>{body}</span></div>");
        assert_eq!(mark_tail(&format!("{hidden_vis}<div>{body}</div>"), ATTRIBUTION, "Super bravo Lucille"),
            Some(format!("{hidden_vis}<div>{}</div>", body.replace("<div>On", "<div data-nm-tail>On"))));
        let hidden_op = format!("<div style=\"opacity:0.0\">{body}</div>");
        assert_eq!(mark_tail(&format!("{hidden_op}<div>{body}</div>"), ATTRIBUTION, "Super bravo Lucille"),
            Some(format!("{hidden_op}<div>{}</div>", body.replace("<div>On", "<div data-nm-tail>On"))));
        let comment_and_style = format!("<!-- a > b --><STYLE>.x{{color:red}}</STYLE><div>{body}</div>");
        assert!(mark_tail(&comment_and_style, ATTRIBUTION, "Super bravo Lucille").unwrap().contains("<div data-nm-tail>On"));
        // `around_block` also skips hidden copies, returning the visible signature markup.
        let with_hidden_sig = "<div style=\"display:none\">Alice Martin<br>Architecte</div><p>Merci.</p><p><img src=\"cid:logo\">Alice Martin<br>Architecte</p>";
        let around = around_block(with_hidden_sig, "Alice Martin\nArchitecte").unwrap();
        assert!(around.contains("cid:logo") && !around.contains("display:none"), "{around}");
    }

    #[test]
    fn entities_are_decoded() {
        assert_eq!(decode("a&amp;b&lt;&#233;&#xE9;&nbsp;&unknown;&"), "a&b<éé\u{a0}&unknown;&");
    }

    /// An entity followed, within 12 bytes, by a character of several bytes:
    /// the search for its `;` never cuts that character (a reply of
    /// November 2026 whose whole conversation could not be opened).
    #[test]
    fn an_entity_before_a_character_of_several_bytes_is_decoded() {
        assert_eq!(decode("«&nbsp;plan du rez-de-chaussée&nbsp;» n’est pas"), "«\u{a0}plan du rez-de-chaussée\u{a0}» n’est pas");
        // An `&` that opens no entity, a curly quote and an emoji right after.
        assert_eq!(decode("A & l’été"), "A & l’été");
        assert_eq!(decode("&😀😀😀;"), "&😀😀😀;");
        for cut in 0..14 {
            let text = format!("&{}’’’’ fin", "x".repeat(cut));
            assert_eq!(decode(&text), text, "{cut}");
        }
    }

    /// The tail of a mail holding such text is still marked.
    #[test]
    fn a_tail_is_marked_after_an_entity_before_a_curly_quote() {
        let html = "<div>Le tableau «&nbsp;plan du rez-de-chaussée&nbsp;» n’est pas exact.</div>\
<div>On July 23, 2026, \"Tremble\" &lt;tremble@example.org&gt; wrote:</div><blockquote>Coucou</blockquote>";
        let marked = mark_tail(html, ATTRIBUTION, "Le tableau « plan du rez-de-chaussée » n’est pas exact.").unwrap();
        assert!(marked.contains("<div data-nm-tail>On July 23"), "{marked}");
    }

    #[test]
    fn unclosed_tag_ending_in_multibyte_utf8_does_not_panic() {
        assert_eq!(mark_tail("<div>Bonjour</div><é", ATTRIBUTION, "Bonjour"), None);
    }

    #[test]
    fn around_a_block_from_the_text_above_to_the_text_below() {
        let html = "<p>Merci.</p><table><tr><td><img src=\"cid:logo\"></td><td>Alice Martin<br>Architecte</td></tr></table><blockquote>Plus ancien<img src=\"cid:x\"></blockquote>";
        let around = around_block(html, "Alice Martin\nArchitecte").unwrap();
        // The logo above the name is in it; the history below is not.
        assert!(around.contains("cid:logo"));
        assert!(!around.contains("cid:x"));
        assert!(!around.contains("Merci"));
        // Not in the HTML, or too short to be found surely.
        assert_eq!(around_block(html, "Bruno Petit, Architecte"), None);
        assert_eq!(around_block(html, "Alice"), None);
        // At the very end of the HTML: up to its end.
        assert!(around_block("<p>Merci.</p><p>Alice Martin<br>Architecte<img src=\"cid:end\"></p>", "Alice Martin Architecte").unwrap().contains("cid:end"));
    }
}
