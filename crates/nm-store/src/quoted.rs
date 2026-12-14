//! Is a quoted block the history of a reply, or something the sender
//! passes on? (`docs/thread-display.md`, "Quotes known from the
//! conversation").
//!
//! Mail apps put the same marks on both: Apple Mail wraps a forwarded mail
//! in the `<blockquote type="cite">` of its replies, Gmail in its
//! `gmail_quote`, Outlook under its `divRplyFwdMsg`. Hiding every marked
//! block hid forwarded newsletters and mails whole, with nothing to say so.
//! The conversation itself tells them apart:
//!
//! 1. the block is **in an earlier message** of the conversation: a quote,
//!    hidden, nothing is lost;
//! 2. it is not, but an **attribution** ("On … wrote:") introduces it: the
//!    answer to a mail that is missing (deleted, never received). Hidden,
//!    and the reader says that something is (`data-nm-gap`);
//! 3. it is not, and nothing introduces it, or a "Forwarded message" line
//!    does: shown, since it appears nowhere else. One exception: nothing
//!    introduces it and the subject says reply (`Re:`). The attribution is
//!    then missing, or worded in a way unknown here: as 2;
//! 4. it is not, under an **Outlook header** (From, Sent, To, Subject),
//!    which replies and forwards share: shown when the subject says forward
//!    (`Fwd:`, `TR:`…), else as 2.
//!
//! [`judge`] holds these rules, for the text view (the final quote of
//! `clean.rs`) and the HTML alike. [`mark_blocks`] applies them to the
//! HTML: it puts `data-nm-keep` on the blocks to show, which the app's
//! hiding rules leave alone (`MailFrame.quoteHiding`), and an empty
//! `<a data-nm-gap>` before those hidden though they are missing, which the
//! app draws as a "···" line. A mail cannot forge them: the sanitizer drops
//! every `data-` attribute.
//!
//! Computed when a thread is opened, like `html_tail.rs`: it depends on
//! the whole conversation, and needs no reindex.

use crate::clean::{self, normalize};
use crate::html_tail::{VOID, tag_end};

/// Pieces compared of a long block: enough to tell, whatever its length,
/// so that a newsletter of 100 kB costs no more than a letter.
const SAMPLES: usize = 24;

/// Length of a piece, in letters and digits: longer than common phrases,
/// short enough that one link or image inside a paragraph spoils few.
const SAMPLE: usize = 24;

/// Length of the beginning of an earlier message looked for in a block,
/// and the shortest that counts. Same length as `clean::clean_thread`.
const HEAD: usize = 150;
const MIN_HEAD: usize = 60;

/// Shortest line of the sender's, in letters and digits, that shows they
/// answered inside a quote.
const MIN_ANSWER: usize = 30;

/// What introduces a quoted block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intro {
    /// "On … wrote:", "Le … a écrit :".
    Attribution,
    /// Outlook's "From: … Sent: … To: …", or "-----Original Message-----".
    Header,
    /// "---------- Forwarded message ---------".
    Forward,
    Nothing,
}

/// What to do of a quoted block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// History that the conversation holds: hidden.
    Known,
    /// History that the conversation lacks: hidden, and said so.
    Missing,
    /// Content of this message: shown.
    Content,
}

/// What the subject of a message says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// `Re:`, `Réf. :`, `AW:`…
    Reply,
    /// `Fwd:`, `TR:`, `WG:`…
    Forward,
    Other,
}

impl Subject {
    pub fn of(subject: &str) -> Subject {
        if nm_core::compose::is_forward_subject(subject) {
            Subject::Forward
        } else if nm_core::compose::is_reply_subject(subject) {
            Subject::Reply
        } else {
            Subject::Other
        }
    }
}

/// The four rules, in the order of the module documentation.
pub fn judge(known: bool, intro: Intro, subject: Subject) -> Verdict {
    match (intro, subject) {
        _ if known => Verdict::Known,
        (Intro::Attribution, _) => Verdict::Missing,
        (Intro::Header, Subject::Forward) => Verdict::Content,
        (Intro::Header, _) => Verdict::Missing,
        (Intro::Nothing, Subject::Reply) => Verdict::Missing,
        (Intro::Forward | Intro::Nothing, _) => Verdict::Content,
    }
}

/// What introduces the quoted text `inside`, and the rest of it. `before`:
/// the text above it, where most apps leave the attribution.
pub fn introduction(before: &str, inside: &str) -> (Intro, String) {
    // "De\u{a0}: Alice": French mail apps put a no-break space before the
    // colon, which the words of `clean.rs` do not have.
    let (before, inside) = (before.replace('\u{a0}', " "), inside.replace('\u{a0}', " "));
    let lines: Vec<&str> = inside.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let above: Vec<&str> = before.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let rest = |n: usize| lines[n.min(lines.len())..].join("\n");
    // The line above comes first: "Alice wrote:" over a forwarded mail
    // quotes it, and the answer is Alice's correspondent's.
    if let Some(&last) = above.last() {
        let two = above.len() >= 2 && clean::attribution(above[above.len() - 2], Some(last)) == 2;
        if two || clean::says_wrote(last) {
            return (Intro::Attribution, rest(0));
        }
    }
    for i in 0..lines.len().min(4) {
        if clean::forward_marker(lines[i]) {
            return (Intro::Forward, rest(i + 1));
        }
        let taken = clean::attribution(lines[i], lines.get(i + 1).copied()).max(usize::from(i == 0 && clean::says_wrote(lines[i])));
        if taken > 0 {
            return (Intro::Attribution, rest(i + taken));
        }
        if clean::history_separator(lines[i]) || clean::header_block(&lines, i) {
            // The header's own lines ("From: …") are in no earlier message.
            let header = |l: &&str| l.chars().take(16).any(|c| c == ':' || c == '：');
            let first = i + usize::from(clean::history_separator(lines[i]));
            let taken = lines[first.min(lines.len())..].iter().take(8).take_while(|l| header(l)).count();
            return (Intro::Header, rest(first + taken));
        }
    }
    if above.last().is_some_and(|l| clean::forward_marker(l)) {
        return (Intro::Forward, rest(0));
    }
    (Intro::Nothing, rest(0))
}

/// A text reduced to what can be compared between two mails: letters and
/// digits (`clean::normalize`), addresses of links left out. A text part
/// writes them after their words ("site <https://…>"), an HTML part does
/// not show them.
pub fn comparable(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        let word = match word.find("://") {
            // The scheme goes too: its letters end at the `://`.
            Some(p) => word[..p].trim_end_matches(|c: char| c.is_ascii_alphabetic()),
            None => word,
        };
        out.push_str(&normalize(word));
    }
    out
}

/// What the earlier messages of a conversation say, to look a quote up.
#[derive(Default)]
pub struct Conversation {
    /// Of each earlier message, as `comparable` texts: its whole body, to
    /// recognize a copy of it, and what it brought, without the history it
    /// repeated.
    earlier: Vec<(String, String)>,
}

impl Conversation {
    pub fn push(&mut self, whole: String, brought: String) {
        self.earlier.push((whole, brought));
    }

    /// Whether the conversation holds `block` (`comparable`), quoted by a
    /// message whose whole body is `own`. An earlier copy of that very message (the
    /// same mail in Sent and from the list) does not count: it would prove
    /// that a forwarded mail is known.
    ///
    /// Mail apps cut, wrap and stack what they quote, so the block is not
    /// looked for whole. It is known when:
    /// - it holds the beginning of an earlier message, long enough not to
    ///   be there by chance: the older history that may follow it in the
    ///   block does not change that;
    /// - or an earlier message, however short, makes at least half of it;
    /// - or half of its pieces, taken evenly, are in earlier messages.
    pub fn holds(&self, block: &str, own: &str) -> bool {
        if block.is_empty() {
            return false;
        }
        let earlier: Vec<&str> =
            self.earlier.iter().filter(|(whole, b)| !b.is_empty() && whole != own).map(|(_, b)| b.as_str()).collect();
        let quoted = earlier.iter().any(|e| {
            let head = clip(e, HEAD);
            (head.len() >= MIN_HEAD && block.contains(head)) || (e.len() * 2 >= block.len() && block.contains(*e))
        });
        if quoted {
            return true;
        }
        let pieces = pieces(block);
        let found = pieces.iter().filter(|p| earlier.iter().any(|e| e.contains(**p))).count();
        found * 2 >= pieces.len() && found > 0
    }
}

/// The first `max` bytes of `text` at most, cut between two characters.
fn clip(text: &str, max: usize) -> &str {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `SAMPLES` pieces of `text` at most, spread evenly; the whole text when
/// it is shorter than one.
fn pieces(text: &str) -> Vec<&str> {
    if text.len() <= SAMPLE {
        return vec![text];
    }
    let count = (text.len() / SAMPLE).min(SAMPLES);
    (0..count)
        .map(|i| {
            let mut from = i * (text.len() - SAMPLE) / count.max(1);
            while !text.is_char_boundary(from) {
                from += 1;
            }
            clip(&text[from..], SAMPLE)
        })
        .collect()
}

/// A block of the HTML that the app hides by the marks of mail apps.
struct Block {
    /// Byte offset of its start tag, and of the end of the tag's name.
    tag_at: usize,
    name_end: usize,
    /// What it hides: to the end of the element, or, for Outlook's marks,
    /// to the end of the element that holds them (their next siblings).
    end: usize,
    /// Outlook's `divRplyFwdMsg` or `appendonsend`.
    outlook: bool,
}

/// The blocks `MailFrame.quoteHiding` hides, in order; keep the two in
/// step. `None` without any, the case of most mails.
fn blocks(html: &str) -> Vec<Block> {
    if !["gmail_quote", "type=\"cite\"", "nm-divRplyFwdMsg", "nm-appendonsend"].iter().any(|m| html.contains(m)) {
        return Vec::new();
    }
    /// An open element: its name, the block it makes, whether that block
    /// counts (a `gmail_quote` element needs its attribution), the Outlook
    /// blocks among its children.
    struct Open {
        name: String,
        block: Option<usize>,
        gmail: bool,
        outlook: Vec<usize>,
    }
    let bytes = html.as_bytes();
    let mut found: Vec<(Block, bool)> = Vec::new();
    let mut stack: Vec<Open> = Vec::new();
    // Closes what is open above `depth`, at the byte `at`; `after`: the
    // end of the closing tag.
    let close = |stack: &mut Vec<Open>, found: &mut Vec<(Block, bool)>, depth: usize, at: usize, after: usize| {
        while stack.len() > depth {
            let Some(open) = stack.pop() else { break };
            if let Some(b) = open.block {
                found[b].0.end = after;
            }
            for b in open.outlook {
                found[b].0.end = at;
            }
        }
    };
    let mut i = 0;
    while let Some(p) = html[i..].find('<') {
        let at = i + p;
        let end = tag_end(bytes, at);
        let tag = html[at + 1..end].trim_end_matches('>');
        i = end;
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            if let Some(depth) = stack.iter().rposition(|o| o.name == name) {
                close(&mut stack, &mut found, depth, at, end);
            }
            continue;
        }
        let name: String = tag.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if name == "style" {
            i = html[end..].find("</style").map_or(html.len(), |p| end + p);
            continue;
        }
        let class = attribute(tag, "class").unwrap_or("");
        let has = |c: &str| class.split_ascii_whitespace().any(|k| k == c);
        let outlook = matches!(attribute(tag, "id"), Some("nm-divRplyFwdMsg" | "nm-appendonsend"));
        let quote = name == "blockquote"
            && (has("gmail_quote") || attribute(tag, "type").is_some_and(|t| t.eq_ignore_ascii_case("cite")));
        let gmail = has("gmail_quote");
        // `.gmail_quote:has(> .gmail_attr)`: the parent counts.
        if has("gmail_attr")
            && let Some(b) = stack.last().filter(|o| o.gmail).and_then(|o| o.block)
        {
            found[b].1 = true;
        }
        let mut block = None;
        if outlook || quote || gmail {
            found.push((Block { tag_at: at, name_end: at + 1 + name.len(), end: html.len(), outlook }, outlook || quote));
            if outlook {
                if let Some(parent) = stack.last_mut() {
                    parent.outlook.push(found.len() - 1);
                }
            } else {
                block = Some(found.len() - 1);
            }
        }
        if !VOID.contains(&name.as_str()) && !tag.ends_with('/') {
            stack.push(Open { name, block, gmail, outlook: Vec::new() });
        }
    }
    found.into_iter().filter(|(_, counts)| *counts).map(|(b, _)| b).collect()
}

/// The value of an attribute in a start tag (without its `<` and `>`), as
/// the sanitizer writes them: lower case, between double quotes.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let key = rest[..eq].rsplit(|c: char| c.is_ascii_whitespace()).next().unwrap_or("");
        let value = &rest[eq + 2..];
        let close = value.find('"')?;
        if key == name {
            return Some(&value[..close]);
        }
        rest = &value[close + 1..];
    }
    None
}

/// What `mark_blocks` needs to know of a message.
pub struct Message<'a> {
    pub id: i64,
    /// `comparable` text of the whole message (`Conversation::holds`).
    pub own: &'a str,
    pub subject: Subject,
    /// What the text view shows of the sender's own text.
    pub visible: &'a [&'a str],
    /// The text view hides a history that the conversation lacks, from the
    /// element marked `data-nm-tail`.
    pub tail_missing: bool,
}

/// The HTML with its quoted blocks judged (`judge`), or `None` when nothing
/// changes. Called after `html_tail::mark_tail`: what follows its mark is
/// hidden whatever the blocks say.
pub fn mark_blocks(html: &str, m: &Message, conversation: &Conversation) -> Option<String> {
    let gap = format!("<a data-nm-gap href=\"nm://reveal/{}/html\"></a>", m.id);
    // What to insert, and where; kept in the order of the text.
    let mut edits: Vec<(usize, &str)> = Vec::new();
    let tail = html.find(" data-nm-tail").and_then(|p| html[..p].rfind('<').map(|at| (at, &html[at + 1..p])));
    let found = blocks(html);
    // The end of the last block judged: those inside it follow its fate.
    let mut done = 0;
    for (i, b) in found.iter().enumerate() {
        if tail.is_some_and(|(at, _)| b.tag_at >= at) {
            break;
        }
        if b.tag_at < done {
            continue;
        }
        done = b.end;
        match verdict(html, b, m, conversation) {
            Verdict::Known => {}
            Verdict::Missing => edits.push((b.tag_at, &gap)),
            Verdict::Content => {
                // A forwarded exchange is content with all its own quotes.
                let inside = found[i..].iter().take_while(|n| n.tag_at < b.end);
                edits.extend(inside.map(|n| (n.name_end, " data-nm-keep")));
            }
        }
    }
    if let Some((at, name)) = tail
        && m.tail_missing
        // Not between the rows or the cells of a table, nor in a list: a
        // link cannot stand there.
        && !matches!(name, "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "li")
    {
        edits.push((at, &gap));
    }
    if edits.is_empty() {
        return None;
    }
    // The mark of the text view may stand inside a block that is shown: its
    // line then comes before quotes marked already.
    edits.sort_by_key(|(at, _)| *at);
    let mut out = String::with_capacity(html.len() + edits.len() * gap.len());
    let mut from = 0;
    for (at, text) in edits {
        out.push_str(&html[from..at]);
        out.push_str(text);
        from = at;
    }
    out.push_str(&html[from..]);
    Some(out)
}

/// How much HTML is read above a block, for its attribution.
const ABOVE: usize = 4000;

fn verdict(html: &str, b: &Block, m: &Message, conversation: &Conversation) -> Verdict {
    let source = &html[b.tag_at..b.end];
    let inside = crate::html_text::html_to_text(source);
    let mut from = b.tag_at.saturating_sub(ABOVE);
    while !html.is_char_boundary(from) {
        from += 1;
    }
    // From a tag on, not from the middle of one.
    let above = &html[from..b.tag_at];
    let above = if from == 0 { above } else { above.find('<').map_or("", |p| &above[p..]) };
    let (intro, content) = introduction(&crate::html_text::html_to_text(above), &inside);
    let block = comparable(&content);
    if block.is_empty() && !source.contains("<img") {
        // An empty quote (Gmail leaves some): nothing to show or to miss.
        return Verdict::Known;
    }
    let verdict = judge(conversation.holds(&block, m.own), intro, m.subject);
    // Answers written between the quoted lines, which the text view shows:
    // the block must show them. Only when they are a part of it: a text
    // part that quotes without any `>` shows the whole history as text,
    // which proves nothing.
    if verdict != Verdict::Content && !b.outlook {
        let mut answers: Vec<String> = m
            .visible
            .iter()
            .flat_map(|t| t.lines())
            .map(comparable)
            .filter(|l| l.len() >= MIN_ANSWER && block.contains(l.as_str()) && !conversation.holds(l, m.own))
            .collect();
        if !answers.is_empty() {
            // Not the sender's signature, which the older history repeats.
            let outside = [&html[..b.tag_at], &html[b.end..]].map(|h| comparable(&crate::html_text::html_to_text(h)));
            answers.retain(|l| !outside.iter().any(|o| o.contains(l.as_str())));
        }
        let answers: usize = answers.iter().map(String::len).sum();
        if answers > 0 && answers * 10 <= block.len() * 6 {
            return Verdict::Content;
        }
    }
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEWS: &str = "<p>Les nouvelles de la semaine à l'atelier du port.</p><p>Le bois de chêne arrive jeudi matin par bateau.</p>";

    fn marked(html: &str, subject: Subject, earlier: &[&str], visible: &[&str]) -> String {
        let mut conversation = Conversation::default();
        for e in earlier {
            conversation.push(comparable(e), comparable(e));
        }
        let m = Message { id: 7, own: "own", subject, visible, tail_missing: false };
        mark_blocks(html, &m, &conversation).unwrap_or_else(|| html.to_string())
    }

    fn shown(html: &str) -> bool {
        html.contains("data-nm-keep") && !html.contains("data-nm-gap")
    }

    fn gap(html: &str) -> bool {
        html.contains("<a data-nm-gap href=\"nm://reveal/7/html\"></a><") && !html.contains("data-nm-keep")
    }

    #[test]
    fn the_four_rules() {
        for intro in [Intro::Attribution, Intro::Header, Intro::Forward, Intro::Nothing] {
            assert_eq!(judge(true, intro, Subject::Forward), Verdict::Known);
        }
        assert_eq!(judge(false, Intro::Attribution, Subject::Forward), Verdict::Missing);
        assert_eq!(judge(false, Intro::Nothing, Subject::Other), Verdict::Content);
        assert_eq!(judge(false, Intro::Forward, Subject::Other), Verdict::Content);
        assert_eq!(judge(false, Intro::Header, Subject::Other), Verdict::Missing);
        assert_eq!(judge(false, Intro::Header, Subject::Forward), Verdict::Content);
        assert_eq!(judge(false, Intro::Nothing, Subject::Reply), Verdict::Missing);
        assert_eq!(judge(false, Intro::Forward, Subject::Reply), Verdict::Content);
    }

    /// A newsletter shared in the quote of a reply, without any line that
    /// introduces it: shown, unless the conversation has it.
    #[test]
    fn a_block_without_introduction_is_shown_when_it_is_nowhere_else() {
        let html = format!("<div>Bonne lecture.</div><blockquote type=\"cite\"><b>Objet :</b> Lettre{NEWS}</blockquote>");
        assert!(shown(&marked(&html, Subject::Other, &[], &[])));
        let earlier = "Les nouvelles de la semaine à l'atelier du port.\n\nLe bois de chêne arrive\njeudi matin par bateau.";
        assert_eq!(marked(&html, Subject::Other, &[earlier], &[]), html);
    }

    #[test]
    fn forwards_of_apple_mail_and_gmail_are_shown() {
        let apple = format!("<div>Pour info</div><blockquote type=\"cite\"><div>Début du message réexpédié :</div><div>De : Alice</div>{NEWS}</blockquote>");
        assert!(shown(&marked(&apple, Subject::Other, &[], &[])));
        let gmail = format!("<div>Pour info</div><div class=\"gmail_quote\"><div class=\"gmail_attr\">---------- Forwarded message ---------<br>De : Alice</div>{NEWS}<blockquote class=\"gmail_quote\">Plus ancien encore</blockquote></div>");
        let m = marked(&gmail, Subject::Other, &[], &[]);
        // With the quotes the forwarded mail holds itself.
        assert!(shown(&m));
        assert_eq!(m.matches("data-nm-keep").count(), 2);
    }

    /// The answer to a mail that is not here: hidden, and said; the
    /// attribution may be inside the block or above it.
    #[test]
    fn a_quote_of_a_missing_mail_is_hidden_and_said() {
        let attribution = "Le 3 nov. 2026 à 10:52, Alice &lt;a@x.org&gt; a écrit :";
        for html in [
            format!("<div>Merci</div><blockquote type=\"cite\"><div>{attribution}</div>{NEWS}</blockquote>"),
            format!("<div>Merci</div><div>{attribution}</div><blockquote type=\"cite\">{NEWS}</blockquote>"),
            format!("<div>Merci</div><div class=\"gmail_quote\"><div class=\"gmail_attr\">{attribution}</div><blockquote class=\"gmail_quote\">{NEWS}</blockquote></div>"),
        ] {
            let m = marked(&html, Subject::Other, &[], &[]);
            assert!(gap(&m), "{m}");
            assert_eq!(m.matches("data-nm-gap").count(), 1);
            // In the conversation: hidden, nothing to say.
            assert_eq!(marked(&html, Subject::Other, &["Les nouvelles de la semaine à l'atelier du port. Le bois de chêne arrive jeudi matin par bateau."], &[]), html);
        }
    }

    /// Outlook: its header alone says nothing; the subject decides.
    #[test]
    fn the_subject_decides_under_an_outlook_header() {
        let html = format!("<div><div>Pour info</div><div id=\"nm-appendonsend\"></div><hr><div id=\"nm-divRplyFwdMsg\"><b>De :</b> Alice<br><b>Envoyé :</b> mardi 3 novembre 2026<br><b>À :</b> Bob<br><b>Objet :</b> Atelier</div>{NEWS}</div>");
        let m = marked(&html, Subject::Forward, &[], &[]);
        assert!(shown(&m), "{m}");
        assert_eq!(m.matches("data-nm-keep").count(), 2);
        assert!(gap(&marked(&html, Subject::Other, &[], &[])));
        let known = "Les nouvelles de la semaine à l'atelier du port. Le bois de chêne arrive jeudi matin par bateau.";
        assert_eq!(marked(&html, Subject::Forward, &[known], &[]), html);
    }

    /// Answers between the quoted lines stay in sight.
    #[test]
    fn a_block_holding_answers_is_shown() {
        let answer = "Jeudi me convient très bien, je serai au port à huit heures.";
        let html = format!("<div>Le 3 nov. 2026 à 10:52, Alice &lt;a@x.org&gt; a écrit :</div><blockquote type=\"cite\">{NEWS}<div>{answer}</div></blockquote>");
        let known = "Les nouvelles de la semaine à l'atelier du port. Le bois de chêne arrive jeudi matin par bateau.";
        assert_eq!(marked(&html, Subject::Other, &[known], &[]), html);
        assert!(shown(&marked(&html, Subject::Other, &[known], &[answer])));
        // A text part without `>`: all of the block is text, not an answer.
        let all = format!("Les nouvelles de la semaine à l'atelier du port.\nLe bois de chêne arrive jeudi matin par bateau.\n{answer}");
        assert!(gap(&marked(&html, Subject::Other, &[], &[&all])));
    }

    #[test]
    fn an_empty_quote_is_left_alone() {
        let html = "<blockquote class=\"gmail_quote\"></blockquote><div class=\"gmail_quote\">Vous m’avez donné mandat.</div>";
        assert_eq!(marked(html, Subject::Other, &[], &[]), html);
    }

    /// Wordings and spaces met in old mails.
    #[test]
    fn introductions() {
        let intro = |above: &str, inside: &str| introduction(above, inside).0;
        assert_eq!(intro("Merci.\nAlice Martin wrote:", "Bonjour"), Intro::Attribution);
        assert_eq!(intro("At 16:15 +0100 5/12/01, Atelier wrote:", "Bonjour"), Intro::Attribution);
        assert_eq!(intro("", "De\u{a0}: Alice\nDate\u{a0}: mardi 4 janvier 2000\nObjet\u{a0}: Atelier\n\nBonjour"), Intro::Header);
        // The quote of a forwarded mail is a quote.
        assert_eq!(intro("Alice a écrit :", "---------- Forwarded message ---------\nDe : Bob"), Intro::Attribution);
        assert_eq!(intro("", "Le 3 nov. 2026 à 10:52, Alice <a@x.org> a écrit :\nDébut du message réexpédié :"), Intro::Attribution);
        assert_eq!(intro("Pour info\nDébut du message réexpédié :", "Bonjour"), Intro::Forward);
        assert_eq!(intro("Voici le programme :", "Bonjour"), Intro::Nothing);
    }

    /// The sender's signature, above the history and again inside it, is
    /// not an answer written in the quote.
    #[test]
    fn a_signature_repeated_in_the_history_is_not_an_answer() {
        let signature = "Atelier Martin, ébénisterie et restauration de meubles";
        let html = format!("<div>Merci</div><div>{signature}</div><blockquote type=\"cite\"><div>Le 3 nov. 2026 à 10:52, Alice &lt;a@x.org&gt; a écrit :</div>{NEWS}<div>{signature}</div></blockquote>");
        assert!(gap(&marked(&html, Subject::Reply, &[], &[&format!("Merci\n{signature}")])));
    }

    /// Quotes are cut, wrapped and stacked; links have their address in a
    /// text part; a short message makes a short quote.
    #[test]
    fn a_quote_is_recognized_whatever_its_form() {
        let mut c = Conversation::default();
        for e in ["Voir notre site <https://example.org/a?b=1> pour les horaires de la saison et les tarifs des groupes.", "Oui, jeudi."] {
            c.push(comparable(e), comparable(e));
        }
        assert!(c.holds(&comparable("Voir notre site pour les\nhoraires de la saison et les tarifs des groupes."), ""));
        assert!(c.holds(&comparable("Oui, jeudi."), ""));
        // A short earlier message inside a long unknown text proves nothing.
        assert!(!c.holds(&comparable(&format!("Oui, jeudi. {}", "Un tout autre sujet, sans rapport. ".repeat(5))), ""));
        // Nor does an earlier copy of the same mail.
        assert!(!c.holds(&comparable("Oui, jeudi."), &comparable("Oui, jeudi.")));
        assert!(!c.holds("", ""));
    }

    /// Cuts fall between characters of several bytes, and broken HTML does
    /// not stop the thread from opening.
    #[test]
    fn accents_and_broken_html_do_not_panic() {
        let text = comparable(&"éàü漢字".repeat(60));
        assert!(!Conversation::default().holds(&text, ""));
        assert!(!pieces(&text).is_empty());
        for html in ["<blockquote type=\"cite\">é", "<blockquote type=\"cite\"><é", "<div class=\"gmail_quote", "</div><div id=\"nm-divRplyFwdMsg\">é"] {
            marked(html, Subject::Forward, &[], &[]);
        }
    }

    /// A block after the history the text view found is hidden with it.
    #[test]
    fn the_tail_of_the_text_view_comes_first() {
        let html = format!("<p>Merci</p><div data-nm-tail>On … wrote:</div><blockquote type=\"cite\">{NEWS}</blockquote>");
        assert_eq!(marked(&html, Subject::Other, &[], &[]), html);
        let m = Message { id: 7, own: "", subject: Subject::Other, visible: &[], tail_missing: true };
        // The mark inside a block that is shown, before a quote of its own.
        let inside = format!("<blockquote type=\"cite\">{NEWS}{NEWS}<p data-nm-tail>On … wrote:</p><blockquote type=\"cite\">x</blockquote></blockquote>");
        let out = mark_blocks(&inside, &m, &Conversation::default()).unwrap();
        assert!(out.starts_with("<blockquote data-nm-keep") && out.contains("</a><p data-nm-tail>") && out.contains("<blockquote data-nm-keep type=\"cite\">x"), "{out}");
        let out = mark_blocks(&html, &m, &Conversation::default()).unwrap();
        assert!(out.contains("<p>Merci</p><a data-nm-gap href=\"nm://reveal/7/html\"></a><div data-nm-tail>"), "{out}");
    }
}
