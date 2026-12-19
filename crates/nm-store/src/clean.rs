//! Simplified display of a thread: what each message brings, without the
//! history it repeats (`ui.md`, "Affichage d'une conversation").
//!
//! Two steps:
//! 1. [`split`] cuts the text of one message into typed segments: new text,
//!    interleaved quotes, the final quoted history, signature, repeated
//!    mentions ("Sent from my iPhone", confidentiality notices), forwarded
//!    content. Pure, per message.
//! 2. [`clean_thread`] looks at the whole thread: a segment that copies an
//!    earlier message is hidden, a signature repeated by a sender is hidden,
//!    and a message that brings nothing new is flagged.
//!
//! Nothing is lost: hidden segments are returned with `hidden = true`, and
//! the app shows them on demand. What other mail clients do, and why these
//! rules, is in `docs/thread-display.md`.
//!
//! Computed by the core when a thread is opened (`get_thread`), so every
//! client (app, CLI, future TUI) gets the same simplified view without
//! reimplementing it. Not stored: splitting a message takes microseconds,
//! and the rules can change without a reindex.

/// Kind of a segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentKind {
    /// What the sender wrote.
    Text,
    /// Quoted lines interleaved with the sender's answers (point-by-point
    /// reply): kept, as they give the context of the answers.
    Quote,
    /// The quoted history at the end of the message, with its attribution
    /// line ("On … wrote:") or its Outlook header block.
    QuoteTail,
    /// Signature: after the `-- ` delimiter, or the closing lines a sender
    /// repeats in every message.
    Signature,
    /// Repeated mentions: "Sent from my iPhone", confidentiality notices.
    Boilerplate,
    /// A forwarded message: new content for the thread, never hidden.
    Forward,
    /// New-looking text that copies an earlier message of the thread.
    Copy,
}

impl SegmentKind {
    /// Name used in the contract (`SegmentView.kind`).
    pub fn as_str(self) -> &'static str {
        match self {
            SegmentKind::Text => "text",
            SegmentKind::Quote => "quote",
            SegmentKind::QuoteTail => "quote_tail",
            SegmentKind::Signature => "signature",
            SegmentKind::Boilerplate => "boilerplate",
            SegmentKind::Forward => "forward",
            SegmentKind::Copy => "copy",
        }
    }
}

/// A piece of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub kind: SegmentKind,
    /// The text, quote markers (`>`) removed for quotes.
    pub text: String,
    /// Quote depth (number of `>`), 0 for other kinds.
    pub depth: u8,
}

/// Number of `>` at the start of a line (spaces between them allowed), and
/// the rest of the line.
fn quote_depth(line: &str) -> (u8, &str) {
    let mut depth = 0u8;
    let mut rest = line;
    loop {
        let t = rest.trim_start_matches(' ');
        if let Some(r) = t.strip_prefix('>') {
            depth = depth.saturating_add(1);
            rest = r;
        } else {
            break;
        }
    }
    if depth == 0 { (0, line) } else { (depth, rest.strip_prefix(' ').unwrap_or(rest)) }
}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

/// How a mail client words the line that introduces a quote, in one
/// language: the line starts with `start` (empty: anywhere), holds `word`,
/// and ends with `:` after it. Gathered from Apple Mail, Gmail, Outlook and
/// Thunderbird (`specifications/localisation.md`, section 3.3), lower case.
struct Wording {
    start: &'static str,
    word: &'static str,
}

/// The wordings known, by language.
const WORDINGS: &[Wording] = &[
    // English: "On Tue, 3 Nov 2026 at 10:52, Alice <a@x.org> wrote:".
    Wording { start: "on ", word: "wrote" },
    // French: "Le 3 nov. 2026 à 10:52, Alice <a@x.org> a écrit :".
    Wording { start: "le ", word: "a écrit" },
    // German: "Am 03.11.2026 um 10:52 schrieb Alice <a@x.org>:" (Apple
    // Mail, Gmail), "Am 03.11.26 um 10:52 schrieb Alice:" (Thunderbird).
    Wording { start: "am ", word: "schrieb" },
    // Spanish: "El mar, 3 nov 2026 a las 10:52, Alice (<a@x.org>) escribió:".
    Wording { start: "el ", word: "escribió" },
    // Italian: "Il giorno mar 3 nov 2026 alle ore 10:52 Alice <a@x.org> ha scritto:".
    Wording { start: "il ", word: "ha scritto" },
    // Portuguese: "Em ter., 3 de nov. de 2026 às 10:52, Alice <a@x.org> escreveu:".
    Wording { start: "em ", word: "escreveu" },
    // Dutch: "Op di 3 nov 2026 om 10:52 schreef Alice <a@x.org>:" (Gmail),
    // "Op 3 nov. 2026 om 10:52 heeft Alice <a@x.org> het volgende geschreven:" (Apple Mail).
    Wording { start: "op ", word: "schreef" },
    Wording { start: "op ", word: "het volgende geschreven" },
    // Swedish and Danish: "Den tis 3 nov. 2026 kl 10:52 skrev Alice <a@x.org>:".
    Wording { start: "den ", word: "skrev" },
    // Norwegian: "tir. 3. nov. 2026 kl. 10:52 skrev Alice <a@x.org>:".
    Wording { start: "", word: " skrev " },
    // Polish: "wt., 3 lis 2026 o 10:52 Alice <a@x.org> napisał(a):" (Gmail),
    // "W dniu 3.11.2026 o 10:52, Alice pisze:" (Thunderbird).
    Wording { start: "", word: "napisał(a)" },
    Wording { start: "w dniu ", word: "pisze" },
    // Russian (Thunderbird): "03.11.2026 10:52, Alice пишет:". Ukrainian:
    // "3 лист. 2026 р. о 10:52 Alice <a@x.org> пише:" ("пишет" holds it too).
    Wording { start: "", word: "пише" },
    // Finnish: "ti 3.11.2026 klo 10.52 Alice <a@x.org> kirjoitti:".
    Wording { start: "", word: "kirjoitti" },
    // Japanese (Apple Mail): "2026/11/03 10:52、Alice <a@x.org>のメール:".
    Wording { start: "", word: "のメール" },
    // Korean (Gmail): "2026년 11월 3일 (화) 오전 10:52, Alice <a@x.org>님이 작성:".
    Wording { start: "", word: "님이 작성" },
    // Chinese, simplified and traditional: "Alice <a@x.org> 于2026年11月3日周二 10:52写道：".
    Wording { start: "", word: "写道" },
    Wording { start: "", word: "寫道" },
];

/// Whether `l` (lower case, trimmed) ends with a colon, full-width
/// included (Chinese and Japanese clients write `：`).
fn ends_with_colon(l: &str) -> bool {
    l.ends_with(':') || l.ends_with('：')
}

/// One line that introduces a quote: a known wording, or, for the clients
/// that put no word at all (Gmail in Japanese, "2026年11月3日(火) 10:52 Alice
/// <a@x.org>:", or in Russian), a line ending with a colon that holds an
/// address and a figure. Only ever asked of the line right above the
/// quoted history (`split`), so a sentence of the user's ending with a
/// colon, which rarely holds an address, is not mistaken for one.
fn attribution_line(line: &str) -> bool {
    worded_attribution(line) || {
        let l = lower(line);
        ends_with_colon(&l) && l.contains('@') && l.chars().any(|c| c.is_ascii_digit()) && (l.contains('>') || l.contains(')'))
    }
}

/// An attribution line in one of the known wordings (`WORDINGS`), without
/// the bare form of `attribution_line`.
fn worded_attribution(line: &str) -> bool {
    let l = lower(line);
    if !ends_with_colon(&l) {
        return false;
    }
    let body = l.trim_end_matches([':', '：', ' ']);
    WORDINGS.iter().any(|w| l.starts_with(w.start) && (body.ends_with(w.word.trim()) || body.contains(w.word)))
}

/// Whether a line ends as an attribution in one of the known wordings,
/// whatever it starts with: "Alice wrote:", "At 16:15, Alice wrote:". Too
/// loose to find a quote in a text; only asked of the line right above a
/// block known to be one (`quoted.rs`).
pub(crate) fn says_wrote(line: &str) -> bool {
    let l = lower(line);
    attribution_line(line)
        || (ends_with_colon(&l) && WORDINGS.iter().any(|w| l.trim_end_matches([':', '：', ' ']).ends_with(w.word.trim())))
}

/// Attribution line(s) introducing a quote (`WORDINGS`). Some clients wrap
/// it over two lines. Returns the number of lines it takes (0 if `line` is
/// not one).
pub(crate) fn attribution(line: &str, next: Option<&str>) -> usize {
    if attribution_line(line) {
        return 1;
    }
    if let Some(n) = next {
        if n.trim().is_empty() || ends_with_colon(&lower(line)) {
            return 0;
        }
        let joined = format!("{} {}", line.trim(), n.trim());
        if attribution_line(&joined) {
            return 2;
        }
    }
    0
}

/// Separator lines that start a quoted history in Outlook and similar
/// clients.
pub(crate) fn history_separator(line: &str) -> bool {
    let l = lower(line);
    let core = l.trim_matches(|c: char| c == '-' || c == ' ' || c == '_');
    (l.starts_with("---") || l.starts_with("___"))
        && (core.is_empty()
            || core == "original message"
            || core == "message d'origine"
            || core == "message original"
            || core == "ursprüngliche nachricht"
            || core == "originalnachricht"
            || core == "mensaje original"
            || core == "messaggio originale"
            || core == "mensagem original"
            || core == "oorspronkelijk bericht"
            || core == "ursprungligt meddelande")
}

/// Lines that start a forwarded message.
pub(crate) fn forward_marker(line: &str) -> bool {
    let l = lower(line);
    let core = l.trim_matches(|c: char| c == '-' || c == ' ');
    [
        "forwarded message",
        "message transféré",
        "weitergeleitete nachricht",
        "mensaje reenviado",
        "messaggio inoltrato",
        "mensagem encaminhada",
        "mensagem reencaminhada",
        "doorgestuurd bericht",
        "vidarebefordrat meddelande",
        "videresendt meddelelse",
        "videresendt melding",
        "välitetty viesti",
        "przekazana wiadomość",
        "wiadomość przekazana dalej",
        "пересылаемое сообщение",
        "переслане повідомлення",
        "転送メッセージ",
        "전달된 메시지",
        "转发的邮件",
        "轉寄的郵件",
    ]
    .contains(&core)
        || [
            "begin forwarded message",
            "début du message réexpédié",
            "début du message transféré",
            "anfang der weitergeleiteten nachricht",
            "comienzo del mensaje reenviado",
            "inizio messaggio inoltrato",
            "início da mensagem encaminhada",
            "início da mensagem reencaminhada",
            "begin doorgestuurd bericht",
        ]
        .iter()
        .any(|p| l.starts_with(p))
}

/// Whether an Outlook-style header block ("From: … Sent: … To: …
/// Subject: …") starts at `i`: the reply history follows it, unquoted.
pub(crate) fn header_block(lines: &[&str], i: usize) -> bool {
    let starts = |l: &str, keys: &[&str]| {
        let l = lower(l).trim_start_matches('*').to_string();
        keys.iter().any(|k| l.starts_with(k))
    };
    // English, French, German, Spanish and Portuguese (`de:`), Italian
    // (`da:`), Dutch, Swedish.
    if !starts(lines[i], &["from:", "de :", "de:", "von:", "expéditeur :", "da:", "van:", "från:"]) {
        return false;
    }
    let window = &lines[i + 1..lines.len().min(i + 6)];
    let date = window.iter().any(|l| {
        starts(l, &[
            "sent:", "envoyé :", "envoyé:", "date:", "date :", "gesendet:", "datum:", "enviado:", "enviada:", "fecha:",
            "data:", "inviato:", "verzonden:", "skickat:",
        ])
    });
    let to = window.iter().any(|l| {
        starts(l, &[
            "to:", "à :", "à:", "a :", "a:", "subject:", "objet :", "objet:", "an:", "betreff:", "para:", "asunto:",
            "assunto:", "oggetto:", "aan:", "onderwerp:", "till:", "ämne:",
        ])
    });
    date && to
}

/// Mentions added by mail apps under a message.
fn mention(line: &str) -> bool {
    let l = lower(line);
    [
        "envoyé de mon ",
        "envoyé depuis mon ",
        "sent from my ",
        "sent from mail for",
        "sent from outlook",
        "sent from yahoo mail",
        "sent with proton mail",
        "get outlook for",
        "obtenir outlook pour",
        "téléchargez outlook pour",
        "envoyé à partir de outlook",
        "envoyé à partir de mon",
        "von meinem iphone gesendet",
        "gesendet von meinem ",
        "enviado desde mi ",
        "enviado do meu ",
        "inviato da ",
        "verzonden vanaf mijn ",
        "skickat från min ",
        "sendt fra min ",
        "wysłane z mojego ",
    ]
    .iter()
    .any(|p| l.starts_with(p))
}

/// Confidentiality notices, appended by mail servers of companies.
fn disclaimer(paragraph: &str) -> bool {
    let l = paragraph.to_lowercase();
    (l.contains("confidential") || l.contains("confidentiel"))
        && (l.contains("intended") || l.contains("recipient") || l.contains("destinataire") || l.contains("destiné"))
}

/// A closing written under the signature: a paragraph of at most three
/// short lines ("Bien à vous,", "Best,\nAnna"). Outlook puts the signature
/// where the cursor is, and some write their closing after it, between
/// the signature and the quoted history (nicemailer://m/58ad3199f83a).
fn closing(paragraph: &str) -> bool {
    let lines: Vec<&str> = paragraph.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    !lines.is_empty() && lines.len() <= 3 && lines.iter().all(|l| l.chars().count() <= 40)
}

/// The words that open a greeting, lower case, in the languages of
/// `WORDINGS`.
const GREETINGS: &[&str] = &[
    "bonjour", "bonsoir", "salut", "cher", "chère", "chers", "chères", "madame", "monsieur", "hello", "hi", "hey",
    "dear", "greetings", "hallo", "guten tag", "liebe", "lieber", "sehr geehrte", "hola", "estimado", "estimada",
    "buongiorno", "buonasera", "ciao", "gentile", "caro", "cara", "olá", "prezado", "prezada", "beste", "hoi", "hej",
    "dzień dobry", "здравствуйте", "добрый день",
];

/// Words that also serve as signature closings when standing alone ("Ciao,",
/// "Greetings,", "Salut,"): they only count as a greeting when followed by a
/// recipient name ("Ciao Marco,", "Salut Jean,").
const CLOSING_TOO: &[&str] = &["ciao", "greetings", "salut"];

/// A greeting line: "Bonjour Jean,", "Hi jdupont,", "Dear customer:",
/// "¡Hola Ana!", "Bonjour" alone. A greeting word at the start, followed by
/// whitespace or punctuation (not `-` or `@`, so "Hi-Fi Audio!" and
/// "hello@example.com," are not greetings), ending with `,`, `!`, `:` or
/// nothing else; at most 60 characters. The punctuation is required after a
/// name, so that a title in a signature ("Madame Claire Dupont") is not one.
fn greeting(line: &str) -> bool {
    let l = lower(line);
    let l = l.trim_start_matches('¡');
    if l.chars().count() > 60 {
        return false;
    }
    GREETINGS.iter().any(|g| {
        let Some(rest) = l.strip_prefix(g) else { return false };
        // Must end the word cleanly: whitespace or greeting punctuation, not
        // `-` ("Hi-Fi Paris!") or `@` ("hello@example.com,").
        if let Some(next) = rest.chars().next()
            && !next.is_whitespace()
            && !matches!(next, ',' | '!' | ':')
        {
            return false;
        }
        let end = rest.trim_end();
        let punctuated = end.is_empty() || end.ends_with(',') || end.ends_with('!') || end.ends_with(':');
        if !punctuated {
            return false;
        }
        if CLOSING_TOO.contains(g) && end.trim_end_matches([',', '!', ':']).trim().is_empty() {
            return false;
        }
        true
    })
}

/// The start of a quoted history written without `>`, above `tail` (the
/// history found so far, `lines.len()` if none): the first attribution line
/// (`unquoted_attribution`, one or two lines) that holds an address,
/// outside a quote and above any forwarded message, with text written above
/// it, unquoted text under it, and no quoted line between it and `tail`.
///
/// - **The address** (`@`) is what makes it safe: "Le 3 nov. 2026 à 10:52,
///   Alice <a@x.org> a écrit :" is written by a mail app, not by a person,
///   who would write "Alice wrote:" at most. A wording without an address
///   stays text.
/// - **No quoted line before `tail`**: an attribution followed by quotes
///   and answers is a point-by-point reply, whose answers must stay shown;
///   the rule only takes an attribution whose text is not quoted at all.
///
/// The cost: a sender who pastes an app's attribution line in their own
/// text, then writes under it, has that text hidden; a click or `T` shows
/// it. Outlook's header block, also followed by unquoted history, is taken
/// on the same terms (`header_block`).
fn unquoted_history(lines: &[&str], tail: usize, first_forward: Option<usize>) -> Option<usize> {
    let limit = first_forward.map_or(tail, |f| f.min(tail));
    (0..limit).find(|&i| {
        if quote_depth(lines[i]).0 > 0 {
            return false;
        }
        let k = unquoted_attribution(lines[i], lines.get(i + 1).copied());
        if k == 0 || i + k > tail {
            return false;
        }
        let holds_address = lines[i..i + k].iter().any(|l| l.contains('@'));
        // Something written above: a mail that starts with the attribution
        // is the earlier mail passed on as it is, and that is its content.
        let written_above = lines[..i].iter().any(|l| !l.trim().is_empty());
        // Rust note: `[a..b]` is a slice, a view of part of the vector
        // without copying it; `iter().all(...)` stops at the first `false`.
        let below = &lines[i + k..tail];
        holds_address
            && written_above
            && below.iter().all(|l| quote_depth(l).0 == 0)
            && below.iter().any(|l| !l.trim().is_empty())
    })
}

/// `attribution`, stricter for `unquoted_history`, where nothing quoted
/// confirms the line. Only the known wordings count (`worded_attribution`):
/// the bare form (an address, a figure and `>` or `)`) also matches
/// notifications ("Alice (@alice94) replied to you:") and a line that only
/// happens to hold them (a password with a `>`). And the two-line form
/// counts only when the second line is not an attribution on its own:
/// otherwise it takes a line of the sender's written right above the
/// attribution ("merci" then "Le … a écrit :").
fn unquoted_attribution(line: &str, next: Option<&str>) -> usize {
    if worded_attribution(line) {
        return 1;
    }
    match next {
        Some(n) if attribution(line, next) == 2 && !attribution_line(n) && worded_attribution(&format!("{} {}", line.trim(), n.trim())) => 2,
        _ => 0,
    }
}

/// Cuts the text of a message into segments, in order. See the module
/// documentation.
pub fn split(text: &str) -> Vec<Segment> {
    let text = text.replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let n = lines.len();
    let first_forward = lines.iter().position(|l| forward_marker(l));

    // 1. Start of the final quoted history.
    let mut tail = n;
    // Outlook: a header block (or a separator line) followed by the
    // history, unquoted. Ignored inside a forwarded message, whose header
    // looks the same.
    for i in 0..n {
        if first_forward.is_some_and(|f| f <= i) {
            break;
        }
        if history_separator(lines[i]) && (i + 1 < n && (header_block(&lines, i + 1) || lower(lines[i]).contains("message"))) {
            tail = i;
            break;
        }
        if header_block(&lines, i) {
            tail = i;
            break;
        }
    }
    // Quoted lines at the end, after the last line of new text, with the
    // attribution line just before them.
    if tail == n {
        let mut end = n;
        while end > 0 && lines[end - 1].trim().is_empty() {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && (quote_depth(lines[start - 1]).0 > 0 || lines[start - 1].trim().is_empty()) {
            start -= 1;
        }
        let has_quote = (start..end).any(|i| quote_depth(lines[i]).0 > 0);
        if has_quote && first_forward.is_none_or(|f| f > start) {
            // Skip blank lines back to a possible attribution.
            let mut a = start;
            while a > 0 && lines[a - 1].trim().is_empty() {
                a -= 1;
            }
            if a >= 2 && attribution(lines[a - 2], Some(lines[a - 1])) == 2 {
                start = a - 2;
            } else if a >= 1 && attribution(lines[a - 1], None) == 1 {
                start = a - 1;
            }
            tail = start;
        } else if let Some(i) = (0..n).find(|&i| {
            // An attribution (before any forward marker) followed only by
            // quotes and blank lines is also a tail, even if it spans two lines
            // (`k == 2`).
            if first_forward.is_some_and(|f| f <= i) {
                return false;
            }
            let k = attribution(lines[i], lines.get(i + 1).copied());
            k > 0
                && i + k < n
                && lines[i + k..].iter().all(|l| l.trim().is_empty() || quote_depth(l).0 > 0)
                && lines[i + k..].iter().any(|l| quote_depth(l).0 > 0)
        }) {
            tail = i;
        }
    }
    // An attribution that holds an address, followed by unquoted text: the
    // earlier mail copied as it was, without `>`. Mail on iOS writes its
    // text part this way when the mail it answers was HTML (the HTML part
    // has the quote, in a `<blockquote type="cite">`). It is the history
    // from the attribution down, even when quotes or an Outlook header
    // block come further down (the history of that earlier mail): `tail`
    // moves up to it.
    if let Some(i) = unquoted_history(&lines, tail, first_forward) {
        tail = i;
    }

    // 2. Signature, mentions and notices, before the history.
    let body = &lines[..tail];
    let mut end = body.len();
    let mut trailing: Vec<Segment> = Vec::new();
    // Signature delimiter "-- " (RFC 3676), the last one.
    if let Some(s) = body.iter().rposition(|l| l.trim_end() == "--")
        && first_forward.is_none_or(|f| f > s)
    {
        trailing.push(Segment { kind: SegmentKind::Signature, text: join(&body[s..end]), depth: 0 });
        end = s;
    }
    // Mentions on their own line and confidentiality paragraphs at the end.
    // A short closing under a confidentiality paragraph (`closing`) goes
    // with it, once: the signature and its notice are then found even when
    // the sender wrote "Bien à vous," below them.
    let mut closing_taken = false;
    loop {
        let mut e = end;
        while e > 0 && body[e - 1].trim().is_empty() {
            e -= 1;
        }
        if e == 0 {
            break;
        }
        if mention(body[e - 1]) {
            trailing.push(Segment { kind: SegmentKind::Boilerplate, text: body[e - 1].trim().to_string(), depth: 0 });
            end = e - 1;
            continue;
        }
        // The last paragraph.
        let mut p = e;
        while p > 0 && !body[p - 1].trim().is_empty() {
            p -= 1;
        }
        let paragraph = join(&body[p..e]);
        if p > 0 && disclaimer(&paragraph) {
            trailing.push(Segment { kind: SegmentKind::Boilerplate, text: paragraph, depth: 0 });
            end = p;
            continue;
        }
        if !closing_taken && closing(&paragraph) {
            // The paragraph above the closing, blank lines skipped.
            let mut e2 = p;
            while e2 > 0 && body[e2 - 1].trim().is_empty() {
                e2 -= 1;
            }
            let mut p2 = e2;
            while p2 > 0 && !body[p2 - 1].trim().is_empty() {
                p2 -= 1;
            }
            if p2 > 0 && e2 > p2 && disclaimer(&join(&body[p2..e2])) {
                // The notice and the closing, as written, in one segment.
                trailing.push(Segment { kind: SegmentKind::Boilerplate, text: join(&body[p2..e]), depth: 0 });
                end = p2;
                closing_taken = true;
                continue;
            }
        }
        break;
    }

    // 3. The rest: runs of text and of quotes, and the forwarded part.
    let mut segments: Vec<Segment> = Vec::new();
    let forward_at = first_forward.filter(|&f| f < end);
    let main_end = forward_at.unwrap_or(end);
    let mut i = 0;
    while i < main_end {
        let (d, _) = quote_depth(body[i]);
        let mut j = i;
        let mut text_lines: Vec<&str> = Vec::new();
        if d > 0 {
            // Consecutive quoted lines (blank lines between them included).
            let mut max_depth = d;
            while j < main_end {
                let (dj, rest) = quote_depth(body[j]);
                if dj > 0 {
                    max_depth = max_depth.max(dj);
                    text_lines.push(rest);
                } else if body[j].trim().is_empty() && j + 1 < main_end && quote_depth(body[j + 1]).0 > 0 {
                    text_lines.push("");
                } else {
                    break;
                }
                j += 1;
            }
            push(&mut segments, SegmentKind::Quote, &text_lines, max_depth);
        } else {
            while j < main_end && quote_depth(body[j]).0 == 0 {
                text_lines.push(body[j]);
                j += 1;
            }
            push(&mut segments, SegmentKind::Text, &text_lines, 0);
        }
        i = j;
    }
    if let Some(f) = forward_at {
        push(&mut segments, SegmentKind::Forward, &body[f..end], 0);
    }
    // `trailing` collected the signature first and earlier boilerplate blocks
    // afterwards (walking backwards), so reversing restores document order in O(n).
    trailing.reverse();
    segments.extend(trailing.into_iter().filter(|s| !s.text.trim().is_empty()));
    if tail < n {
        let tail_lines: Vec<&str> = lines[tail..].iter().map(|l| quote_depth(l).1).collect();
        push(&mut segments, SegmentKind::QuoteTail, &tail_lines, 1);
    }
    segments
}

fn join(lines: &[&str]) -> String {
    lines.join("\n").trim_matches('\n').to_string()
}

/// Adds a segment, tidied: blank lines at both ends removed, runs of blank
/// lines reduced to one. Empty segments are dropped.
fn push(segments: &mut Vec<Segment>, kind: SegmentKind, lines: &[&str], depth: u8) {
    let mut out: Vec<&str> = Vec::new();
    for l in lines {
        let l = l.trim_end();
        if l.is_empty() && out.last().is_none_or(|p| p.is_empty()) {
            continue;
        }
        out.push(l);
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }
    if out.is_empty() {
        return;
    }
    segments.push(Segment { kind, text: out.join("\n"), depth });
}

/// Text reduced to lowercase letters and digits, to compare contents
/// whatever their wrapping, quote markers and punctuation.
pub fn normalize(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A segment as displayed: whether it is hidden by default, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanSegment {
    pub segment: Segment,
    pub hidden: bool,
    /// For a hidden quote tail: whether its content is in an earlier
    /// message of the thread (if not, the thread lacks that history).
    pub in_thread: bool,
}

/// The cleaned messages of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanMessage {
    pub segments: Vec<CleanSegment>,
    /// No visible new content: the message only quotes earlier ones.
    pub only_quotes: bool,
    /// Nothing written and nothing quoted: an empty body, blank lines, a
    /// signature alone, files without a word. Never true with
    /// `only_quotes`: the two say different things about the message.
    pub no_text: bool,
}

/// Minimum normalized length for a text to count as a copy of an earlier
/// message: short sentences ("Thanks!", "OK pour moi") repeat naturally.
const MIN_COPY: usize = 40;

/// Cleans a thread. `messages` are (sender address, text) in chronological
/// order; the result is in the same order.
pub fn clean_thread(messages: &[(Option<&str>, &str)]) -> Vec<CleanMessage> {
    clean_thread_with(messages, &[], &[])
}

/// [`clean_thread`], with mails of the same senders from outside the
/// conversation: `elsewhere` is (sender address, text). A sender's closing
/// lines repeated there are a signature here too (`split_repeated_signature`):
/// a person who writes once in a conversation still signs every mail the
/// same way. The core gives a few recent mails of each sender (`get_thread`).
///
/// `robots`: whether a robot wrote each message (missing: no). The lines a
/// robot repeats are never taken for a signature: its mails come from one
/// template, and two of them often share most of their content. Two transfer
/// notices of a bank differ by the amount and the payer alone, and all that
/// follows was hidden (nicemailer://m/a06b3e9b2e17). Measured on 13,000
/// mails of robots (December 2026): the rule hid something in 47 % of them,
/// and more than half of the text in 10 %. The cost: the footer a robot
/// repeats stays in sight. A signature under `-- ` and the notices `split`
/// knows are hidden as before.
pub fn clean_thread_with(messages: &[(Option<&str>, &str)], elsewhere: &[(&str, &str)], robots: &[bool]) -> Vec<CleanMessage> {
    let mut seen = String::new();
    // New content of each earlier message, normalized.
    let mut earlier: Vec<String> = Vec::new();
    let mut out = Vec::with_capacity(messages.len());
    let split_all: Vec<Vec<Segment>> = messages.iter().map(|(_, t)| split(t)).collect();
    // The last text the sender wrote in each mail from elsewhere, split once.
    let elsewhere: Vec<(&str, String)> = elsewhere
        .iter()
        .filter_map(|(sender, text)| {
            let last = split(text).into_iter().rev().find(|s| s.kind == SegmentKind::Text)?;
            Some((*sender, last.text))
        })
        .collect();
    for (i, segments) in split_all.iter().enumerate() {
        let mut clean: Vec<CleanSegment> = Vec::new();
        for s in segments {
            let norm = normalize(&s.text);
            let (kind, hidden, in_thread) = match s.kind {
                SegmentKind::QuoteTail => {
                    // In the thread if the beginning of an earlier message is
                    // inside it. (The tail starts with an attribution or an
                    // Outlook header that no earlier message contains, and
                    // senders often cut the oldest history.)
                    let found = earlier.iter().any(|m| {
                        let head: String = m.chars().take(150).collect();
                        head.len() >= 10 && norm.contains(&head)
                    });
                    (SegmentKind::QuoteTail, true, found)
                }
                SegmentKind::Signature | SegmentKind::Boilerplate => (s.kind, true, false),
                SegmentKind::Text if norm.len() >= MIN_COPY && seen.contains(&norm) => (SegmentKind::Copy, true, true),
                k => (k, false, false),
            };
            clean.push(CleanSegment { segment: Segment { kind, ..s.clone() }, hidden, in_thread });
        }
        // Rust note: `get` gives `None` past the end of the slice, where
        // `robots[i]` would panic.
        if !robots.get(i).copied().unwrap_or(false) {
            split_repeated_signature(messages, &split_all, &elsewhere, i, &mut clean);
        }
        fold_last_quote(&mut clean, &seen);
        // "Only quotes earlier messages": nothing written shows, and what
        // the message holds is a quote or a copy of earlier ones. A message
        // with nothing written and nothing quoted (an empty body, a
        // signature alone, files without a word) quotes nothing: the app
        // says it has no text instead, from `no_text`
        // (`docs/thread-display.md`).
        let writes = clean.iter().any(|c| {
            !c.hidden && matches!(c.segment.kind, SegmentKind::Text | SegmentKind::Forward) && !c.segment.text.trim().is_empty()
        });
        let quotes = clean
            .iter()
            .any(|c| matches!(c.segment.kind, SegmentKind::QuoteTail | SegmentKind::Copy | SegmentKind::Quote));
        let only_quotes = !writes && quotes;
        let no_text = !writes && !quotes;
        // What later messages may copy or quote: the content of this one.
        // `earlier` keeps only what the sender wrote (text, forward): a
        // message that starts with an interleaved quote must still be
        // recognized when a later message quotes its answer.
        let mut written = String::new();
        for c in &clean {
            let norm = normalize(&c.segment.text);
            match c.segment.kind {
                SegmentKind::Text | SegmentKind::Forward => {
                    written.push_str(&norm);
                    seen.push_str(&norm);
                }
                // A signature too: a later reply that copies it unquoted
                // (HEY leaves the signature of the mail it quotes outside
                // the quote) shows a copy, not new text.
                SegmentKind::Copy | SegmentKind::Quote | SegmentKind::Signature => seen.push_str(&norm),
                _ => {}
            }
        }
        earlier.push(written);
        out.push(CleanMessage { segments: clean, only_quotes, no_text });
    }
    out
}

/// A quote that ends what a message shows becomes part of its hidden
/// history, with the attribution line above it.
///
/// `split` sees a quote as final only when every line under its
/// attribution is quoted. Some clients break that: HEY quotes the mail it
/// answers in a `<blockquote>` but leaves the signature of that mail (a
/// table, with a logo) outside it, so the text version has unquoted lines
/// between two quotes. `split` then keeps the first quote as an
/// interleaved one, and only the thread (`clean_thread`) finds that the
/// lines under it copy an earlier message. When everything under a visible
/// quote is hidden and quoted history is part of it (a quote tail or a
/// copy), that quote is the final one after all (`docs/thread-display.md`,
/// "Segments"). A signature or a notice of the sender's own, hidden too,
/// stays a segment of its own, ahead of the history.
///
/// `seen`: the content of the earlier messages, to tell whether the quote
/// is in the conversation (`in_thread`).
fn fold_last_quote(clean: &mut Vec<CleanSegment>, seen: &str) {
    let Some(v) = clean.iter().rposition(|c| !c.hidden) else { return };
    if clean[v].segment.kind != SegmentKind::Quote {
        return;
    }
    let quoted = |c: &CleanSegment| matches!(c.segment.kind, SegmentKind::QuoteTail | SegmentKind::Copy);
    if !clean[v + 1..].iter().any(quoted) {
        return;
    }
    let found = seen.contains(&normalize(&clean[v].segment.text));
    // Rust note: `split_off` cuts the vector in two and returns the end,
    // owned: the segments from `v` move out without being copied.
    let after = clean.split_off(v);
    let mut parts: Vec<String> = Vec::new();
    // The attribution line(s) closing the text above, if any: right above
    // the quote, as `split` puts it in a tail.
    let mut attribution_lines: Option<String> = None;
    if let Some(above) = clean.last_mut().filter(|c| c.segment.kind == SegmentKind::Text && !c.hidden) {
        let lines: Vec<&str> = above.segment.text.trim_end().lines().collect();
        let n = lines.len();
        let take = if n >= 2 && !lines[n - 2].trim().is_empty() && attribution(lines[n - 2], Some(lines[n - 1])) == 2 {
            2
        } else if n >= 1 && attribution_line(lines[n - 1]) {
            1
        } else {
            0
        };
        if take > 0 {
            attribution_lines = Some(lines[n - take..].join("\n"));
            above.segment.text = lines[..n - take].join("\n").trim_end().to_string();
            if above.segment.text.trim().is_empty() {
                clean.pop();
            }
        }
    }
    let mut in_thread = found;
    let mut own: Vec<CleanSegment> = Vec::new();
    for c in after {
        if c.segment.kind == SegmentKind::Quote || quoted(&c) {
            in_thread &= c.segment.kind == SegmentKind::Quote || c.in_thread;
            parts.push(c.segment.text);
        } else {
            own.push(c);
        }
    }
    clean.extend(own);
    let history = parts.join("\n\n");
    let text = match attribution_lines {
        Some(a) => format!("{a}\n{history}"),
        None => history,
    };
    clean.push(CleanSegment {
        segment: Segment { kind: SegmentKind::QuoteTail, text, depth: 1 },
        hidden: true,
        in_thread,
    });
}

/// The attribution that opens a quoted history (`QuoteTail` text): its
/// first line, or two when the client wrapped it, or `None` when the
/// history starts otherwise (an Outlook header block). The core looks for
/// it in the HTML of the message to hide the same history there
/// (`html_tail.rs`).
pub fn tail_attribution(tail: &str) -> Option<String> {
    let mut lines = tail.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next()?;
    match attribution(first, lines.next()) {
        0 => None,
        1 => Some(first.trim().to_string()),
        _ => Some(tail.lines().filter(|l| !l.trim().is_empty()).take(2).collect::<Vec<_>>().join(" ")),
    }
}

/// Closing lines a sender repeats in their messages, without the `-- `
/// delimiter (name, title, phone…): the lines at the end of the last text
/// segment that are identical in another message of the same sender (in
/// the conversation, or `elsewhere`) become a hidden signature. At least
/// two lines, and some text must remain.
///
/// Lines are compared by their content (`content`): blank lines, links in
/// angle brackets and `[image: …]` placeholders do not count, since the
/// text a mail app makes from the same signature varies in them from one
/// mail to the next (an extra blank line, a phone number made a link). The
/// signature starts at the first line in common, or above it at the
/// image or link lines that lead to it (a logo).
fn split_repeated_signature(
    messages: &[(Option<&str>, &str)],
    split_all: &[Vec<Segment>],
    elsewhere: &[(&str, String)],
    i: usize,
    clean: &mut Vec<CleanSegment>,
) {
    let Some(sender) = messages[i].0 else { return };
    let Some(pos) = clean.iter().rposition(|c| c.segment.kind == SegmentKind::Text && !c.hidden) else { return };
    let lines: Vec<&str> = clean[pos].segment.text.lines().collect();
    // (line index, content) of the lines that have one.
    let mine: Vec<(usize, String)> =
        lines.iter().enumerate().map(|(n, l)| (n, content(l))).filter(|(_, c)| !c.is_empty()).collect();
    let in_thread = messages
        .iter()
        .enumerate()
        .filter(|(j, (other, _))| *j != i && other.is_some_and(|o| o.eq_ignore_ascii_case(sender)))
        .filter_map(|(j, _)| split_all[j].iter().rev().find(|s| s.kind == SegmentKind::Text).map(|s| s.text.as_str()));
    let outside = elsewhere.iter().filter(|(other, _)| other.eq_ignore_ascii_case(sender)).map(|(_, t)| t.as_str());
    let trimmed: Vec<&str> = lines.iter().map(|l| l.trim()).collect();
    // `best`: content lines in common; `raw`: lines in common as written,
    // blank ones included (the rule before November 2026, which still
    // hides a name alone under a blank line, "\nAlice Martin").
    let (mut best, mut raw) = (0, 0);
    for other in in_thread.chain(outside) {
        let theirs: Vec<String> = other.lines().map(content).filter(|c| !c.is_empty()).collect();
        let common = mine.iter().rev().zip(theirs.iter().rev()).take_while(|((_, a), b)| a == *b).count();
        // A mail that holds all of this one (a copy of it in another
        // account, or a later mail quoting it unquoted) says nothing about
        // where the signature starts: left out, rather than ending the
        // search.
        if common < mine.len() {
            best = best.max(common);
        }
        let as_written = trimmed.iter().rev().zip(other.lines().rev()).take_while(|(a, b)| **a == b.trim()).count();
        if as_written < lines.len() {
            raw = raw.max(as_written);
        }
    }
    let start = if best >= 2 {
        // The first line in common, then up over the lines without
        // content (blank, a logo's `[image: …]`, a bare link) that lead
        // to it.
        let mut start = mine[mine.len() - best].0;
        let above = mine[mine.len() - best - 1].0;
        while start > above + 1 && content(lines[start - 1]).is_empty() {
            start -= 1;
        }
        // Not from a blank line: from the logo, or the first line.
        while lines[start].trim().is_empty() {
            start += 1;
        }
        start
    } else if raw >= 2 && trimmed[..lines.len() - raw].iter().any(|l| !l.is_empty()) {
        lines.len() - raw
    } else {
        return;
    };
    // A signature never greets. Lines in common that do are two copies of
    // one notice, sent for two companies or two items (a bank statement
    // for "SCI LES TILLEULS" and the same for "ATELIER DUPUIS"): what they
    // share is the mail itself, and hiding it as a signature left only the
    // line that differs (nicemailer://m/405fdb8b972d).
    if lines[start..].iter().any(|l| greeting(l)) {
        return;
    }
    // Nor does a signature follow a greeting straight away: with nothing
    // written between them, the lines in common are the mail itself, two
    // copies of one notice sent to two people (a privacy notice sent to each
    // of the user's accounts, "Bonjour Jean," in one and "Bonjour Marie," in
    // the other). The greeting differs, so the check above does not see it,
    // and hiding the rest left only "Bonjour Jean," (nicemailer://m/74ce274196c4).
    // The cost: a mail that says nothing but a greeting above its signature
    // (files sent without a word) shows that signature.
    if lines[..start].iter().rev().find(|l| !content(l).is_empty()).is_some_and(|l| greeting(l)) {
        return;
    }
    let keep = lines[..start].join("\n").trim_end().to_string();
    // The signature as before: from its first line, blank ones above it
    // included (`"\nAlice Martin"`).
    let sig = lines[start..].join("\n");
    clean[pos].segment.text = keep;
    clean.insert(
        pos + 1,
        CleanSegment { segment: Segment { kind: SegmentKind::Signature, text: sig, depth: 0 }, hidden: true, in_thread: false },
    );
}

/// What a line says, to compare signatures: its letters and digits, lower
/// case (`normalize`), without the links in angle brackets
/// (`<https://…>`, `<+33148040643>`) and the `[image: …]` placeholders a
/// mail app writes in the text of an HTML mail. Empty for a line that
/// holds nothing else.
fn content(line: &str) -> String {
    normalize(&strip_links(line))
}

/// `line` without its links in angle brackets and its `[image: …]`
/// placeholders, in a single linear pass over the bytes.
fn strip_links(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let mut kept_from = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => {
                // Advance to the next `>` (or `<` which starts a fresh bracket).
                if let Some(rel) = bytes[i + 1..].iter().position(|&b| b == b'>' || b == b'<') {
                    let close = i + 1 + rel;
                    if bytes[close] == b'>' && looks_like_link(&line[i + 1..close]) {
                        out.push_str(&line[kept_from..i]);
                        i = close + 1;
                        kept_from = i;
                        continue;
                    }
                    i = close;
                    continue;
                }
                break;
            }
            b'[' if bytes[i..].starts_with(b"[image:") => {
                if let Some(rel) = bytes[i + 7..].iter().position(|&b| b == b']') {
                    let close = i + 7 + rel;
                    out.push_str(&line[kept_from..i]);
                    i = close + 1;
                    kept_from = i;
                    continue;
                }
                i += 7;
            }
            _ => i += 1,
        }
    }
    out.push_str(&line[kept_from..]);
    out
}

/// What stands between `<` and `>` is a link a mail app added: an address
/// with a scheme, a `mailto:`, or a phone number.
fn looks_like_link(inner: &str) -> bool {
    inner.contains("://")
        || inner.starts_with("mailto:")
        || inner.starts_with("tel:")
        || (inner.starts_with('+') && inner[1..].chars().all(|c| c.is_ascii_digit() || c == ' '))
}

/// The first words of a hidden signature that are text of the mail (not a
/// link or an image), at least `MIN` letters and digits: what the core
/// looks for in the HTML to hide it there too (`html_tail.rs`). `None` when
/// the signature says too little to be found surely ("Lucille").
///
/// A line that is an image (`image_line`: `[cid:image001.gif@…]`, an
/// Outlook logo written `[signature_791598190]`) is no text of the HTML:
/// starting the anchor with it, the signature was never found there.
pub fn signature_anchor(signature: &str) -> Option<String> {
    const MIN: usize = 15;
    let mut lines: Vec<String> = Vec::new();
    let mut len = 0;
    for line in signature.lines() {
        if image_line(line) {
            continue;
        }
        let text = card_text(line);
        let n = normalize(&text).chars().count();
        if n == 0 {
            continue;
        }
        lines.push(text.trim().to_string());
        len += n;
        if len >= MIN {
            return Some(lines.join("\n"));
        }
    }
    None
}

/// The sender of a message, for the identity block that may end their text
/// ([`fold_identity_block`]).
pub struct Identity<'a> {
    /// The display name of the `From` ("Alice Martin").
    pub name: &'a str,
    /// The address of the `From`.
    pub addr: Option<&'a str>,
    /// The message's HTML, for the clues of a signature that are not text
    /// (images, `tel:` and `mailto:` links).
    pub html: Option<&'a str>,
}

/// The identity block is looked for in the last lines of the sender's
/// text, counted without the blank ones (`ui.md`, "Bloc d'identité en fin
/// de texte"): its anchor stands there, and the block holds that many
/// lines at most.
const IDENTITY_LINES: usize = 20;
/// Most characters of an identity block: a longer end of text is a
/// document (a quote, a schedule), or a signature with a notice the rules
/// of mentions do not know.
const IDENTITY_CHARS: usize = 800;
/// Longest line of an identity block: a longer one is a paragraph.
const IDENTITY_LINE_CHARS: usize = 120;
/// Most words of the line that names the sender ("Alice MARTIN – Notaire"):
/// a sentence that names them ("Alice Martin vous a partagé un fichier")
/// has more.
const IDENTITY_NAME_WORDS: usize = 6;
/// Lines of a single image (a logo) taken with the block, above its name.
const IDENTITY_LOGO_LINES: usize = 2;
/// Words the sender must have written above the block: a mail that is
/// only a signature is never folded whole.
const IDENTITY_WORDS_ABOVE: usize = 3;

/// Addresses of social networks, as a link of a business card holds them.
/// `x.com` with its slashes: "dropbox.com" ends with "x.com" too.
const SOCIAL_SITES: &[&str] = &[
    "linkedin.com", "twitter.com", "://x.com", "://www.x.com", "facebook.com", "instagram.com", "youtube.com",
    "tiktok.com", "xing.com", "viadeo.", "mastodon.", "bsky.app",
];

/// Services that make HTML signatures: their images and links are clues.
const SIGNATURE_GENERATORS: &[&str] = &[
    "wisestamp", "exclaimer", "newoldstamp", "mail-signatures", "mysignature", "email-signature", "si-sigs",
    "letsignit", "codetwo", "bybrand", "signature.email", "htmlsig", "gimmio",
];

/// Folds the **identity block** that ends the sender's text into a hidden
/// signature, when no other rule found one (`ui.md`, "Bloc d'identité en fin
/// de texte"): the sender's name, then their title, company, phones,
/// address, networks, often a logo. The first mail of a correspondent, or
/// a signature that changes from one mail to the next (`cid:` images, a
/// legal notice), escapes the other rules; most of them are such a block.
///
/// The block starts at the last line, among the last [`IDENTITY_LINES`],
/// that is the sender's name (`name_line`), or at the logo just above it,
/// and runs to the end of the sender's text. It is a signature when the
/// sender wrote something above it, it is short, it neither greets nor
/// holds a sentence, and it has a clue of a business card
/// (`business_card`). The caller applies it to the mails of people only:
/// on robots' mails, the same rule finds their content.
///
/// The rule was measured on a real mailbox (December 2026): 2,003 blocks
/// in 10,876 mails of people, about 1,050 of them folded by no other rule.
pub fn fold_identity_block(message: &mut CleanMessage, sender: &Identity<'_>) {
    // Last of the rules: a signature already found stays as it is.
    if message.segments.iter().any(|c| c.segment.kind == SegmentKind::Signature) {
        return;
    }
    // The end of the sender's text: the last segment shown, if it is text
    // (an answer under an interleaved quote is still text).
    let Some(pos) = message.segments.iter().rposition(|c| !c.hidden) else { return };
    if message.segments[pos].segment.kind != SegmentKind::Text {
        return;
    }
    let name = name_words(sender.name);
    if name.is_empty() {
        return;
    }
    let text = &message.segments[pos].segment.text;
    let lines: Vec<&str> = text.lines().collect();
    // Indices of the lines that are not blank: limits count those.
    let filled: Vec<usize> = (0..lines.len()).filter(|&n| !lines[n].trim().is_empty()).collect();
    let Some(from_end) = filled.iter().rev().take(IDENTITY_LINES).position(|&n| name_line(lines[n], &name)) else {
        return;
    };
    let anchor = filled.len() - 1 - from_end;
    // A logo just above the name: lines with nothing but an image or a
    // link (`[image: Logo]`, as Gmail writes it in the text part).
    let mut first = anchor;
    while first > 0 && anchor - first < IDENTITY_LOGO_LINES && image_line(lines[filled[first - 1]]) {
        first -= 1;
    }
    let start = filled[first];
    if !identity_block(&lines[..start], &lines[start..], sender) {
        return;
    }
    let keep = lines[..start].join("\n").trim_end().to_string();
    let sig = lines[start..].join("\n");
    message.segments[pos].segment.text = keep;
    message.segments.insert(
        pos + 1,
        CleanSegment { segment: Segment { kind: SegmentKind::Signature, text: sig, depth: 0 }, hidden: true, in_thread: false },
    );
}

/// Whether `block`, under `above`, is an identity block (`fold_identity_block`).
fn identity_block(above: &[&str], block: &[&str], sender: &Identity<'_>) -> bool {
    let words_above: usize = above.iter().map(|l| l.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2).count()).sum();
    if words_above < IDENTITY_WORDS_ABOVE {
        return false;
    }
    // Its lines of text, without the links and images a mail app writes in
    // the text part: what the HTML shows as text.
    let shown: Vec<String> = block
        .iter()
        .map(|l| card_text(l).trim().to_string())
        .filter(|l| !normalize(l).is_empty())
        .collect();
    // The name alone, under "Cordialement,", stays where it is.
    if shown.len() < 2 || shown.len() > IDENTITY_LINES {
        return false;
    }
    let chars: usize = shown.iter().map(|l| l.chars().count() + 1).sum();
    if chars > IDENTITY_CHARS || shown.iter().any(|l| l.chars().count() > IDENTITY_LINE_CHARS) {
        return false;
    }
    if shown.iter().any(|l| greets(l)) {
        return false;
    }
    // A sentence under the name: an Outlook reaction ("Alice Martin
    // reacted to your message:"), a calendar invitation, a quote's text.
    // An address line ends with a dot too ("12 rue des Lilas."): a line
    // with a phone or an address is never one.
    if shown.iter().any(|l| sentence(l) && !l.contains('@') && crate::phones::find(l).is_empty()) {
        return false;
    }
    business_card(&block.join("\n"), &shown.join("\n"), sender)
}

/// A clue of a business card in the block: a phone, a `mailto:` link, the
/// sender's address, a link to a social network, an image, an image or a
/// link of a signature generator. Read in the text part (`raw`, links and
/// `[image: …]` included), then in the HTML around the block (`shown`, its
/// text, finds it there: `html_tail::around_block`).
fn business_card(raw: &str, shown: &str, sender: &Identity<'_>) -> bool {
    let lower = raw.to_lowercase();
    let in_text = !crate::phones::find(raw).is_empty()
        || lower.contains("mailto:")
        || lower.contains("[image:")
        || lower.contains("[cid:")
        || raw.lines().any(|l| image_line(l) && !l.trim().is_empty())
        || sender.addr.is_some_and(|a| a.contains('@') && lower.contains(&a.to_lowercase()))
        || SOCIAL_SITES.iter().chain(SIGNATURE_GENERATORS).any(|s| lower.contains(s));
    if in_text {
        return true;
    }
    let Some(around) = sender.html.and_then(|h| crate::html_tail::around_block(h, shown)) else { return false };
    let around = around.to_lowercase();
    around.contains("<img")
        || around.contains("href=\"tel:")
        || around.contains("href=\"mailto:")
        || SOCIAL_SITES.iter().any(|s| around.contains(s))
}

/// The words of a display name that identify the sender: 3 letters or
/// more ("Le", "de" say nothing), lower case and without accents.
fn name_words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in folded_words(name) {
        if w.chars().count() >= 3 && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

/// Whether `line` is the sender's name: 1 to [`IDENTITY_NAME_WORDS`] words,
/// two of them words of the name (one when the name has only one), in any
/// order and case ("MARTIN Alice", "Alice Martin – Notaire").
fn name_line(line: &str, name: &[String]) -> bool {
    // An address or a link holds the name too ("Mail : alice.martin@…"):
    // taking it for the name left the lines above it, the rest of the
    // signature, in sight.
    let text = card_text(line);
    if text.contains('@') || text.contains("://") || text.to_lowercase().contains("www.") {
        return false;
    }
    let words = folded_words(&text);
    if words.is_empty() || words.len() > IDENTITY_NAME_WORDS {
        return false;
    }
    let found = name.iter().filter(|n| words.contains(n)).count();
    found >= name.len().min(2)
}

/// A line that is an image and nothing else: a link or a placeholder
/// (`[image: Logo]`, `[cid:…]`), or a name in brackets alone, which is how
/// Outlook writes an image in the text part (`[signature_791598190]`,
/// `[Logo Atelier]`).
fn image_line(line: &str) -> bool {
    let text = card_text(line);
    let t = text.trim();
    normalize(t).is_empty() || (t.starts_with('[') && t.ends_with(']') && !t[1..t.len() - 1].contains([']', '[']))
}

/// A line of a signature as the HTML shows it: without the links in angle
/// brackets and the `[image: …]` placeholders (`strip_links`), nor the
/// `[cid:…]` ones Outlook writes for its images.
fn card_text(line: &str) -> String {
    let mut text = strip_links(line);
    while let Some(at) = text.find("[cid:") {
        let Some(len) = text[at..].find(']') else { break };
        text.replace_range(at..at + len + 1, "");
    }
    text
}

/// The words of `text`, lower case and without accents.
fn folded_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().flat_map(char::to_lowercase).map(unaccent).collect())
        .collect()
}

/// A lowercase letter without its accent, for the names compared here.
fn unaccent(c: char) -> char {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'î' | 'ï' | 'í' | 'ì' => 'i',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' | 'ø' => 'o',
        'ù' | 'û' | 'ü' | 'ú' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        'ÿ' | 'ý' => 'y',
        c => c,
    }
}

/// Whether a line opens with a greeting ("Bonjour Alice,", "Hello team"):
/// `greeting`, or a first word that is one. A signature never greets.
fn greets(line: &str) -> bool {
    greeting(line)
        || line
            .split(|c: char| !c.is_alphanumeric())
            .find(|w| !w.is_empty())
            .is_some_and(|w| GREETINGS.contains(&w.to_lowercase().as_str()))
}

/// Whether a line is a sentence: 4 words or more, ended by `:`, `.`, `!`
/// or `?`.
fn sentence(line: &str) -> bool {
    let line = line.trim();
    line.split_whitespace().count() >= 4 && line.ends_with([':', '.', '!', '?'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<SegmentKind> {
        split(text).into_iter().map(|s| s.kind).collect()
    }

    #[test]
    fn plain_text_is_one_segment_tidied() {
        let s = split("\n\nBonjour,\n\n\n\nMerci.\n\n");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].text, "Bonjour,\n\nMerci.");
    }

    #[test]
    fn final_quote_with_french_attribution_is_a_tail() {
        let s = split("OK pour moi.\n\nLe 3 nov. 2026 à 10:52, Alice <a@x.org> a écrit :\n> Tu es dispo jeudi ?\n> Alice\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert_eq!(s[0].text, "OK pour moi.");
        assert!(s[1].text.starts_with("Le 3 nov."));
        assert!(s[1].text.contains("Tu es dispo jeudi ?"));
        assert!(s[1].text.lines().all(|l| !l.starts_with('>')));
    }

    /// The line that introduces a quote, as the common clients write it in
    /// each language (`WORDINGS`): the quote under it is the history.
    #[test]
    fn attributions_in_many_languages_start_the_history() {
        for line in [
            "On Tue, 3 Nov 2026 at 10:52, Alice <a@x.org> wrote:",
            "Le 3 nov. 2026 à 10:52, Alice <a@x.org> a écrit :",
            "Am 03.11.2026 um 10:52 schrieb Alice <a@x.org>:",
            "Am Di., 3. Nov. 2026 um 10:52 Uhr schrieb Alice Martin <a@x.org>:",
            "Am 03.11.26 um 10:52 schrieb Alice:",
            "El mar, 3 nov 2026 a las 10:52, Alice (<a@x.org>) escribió:",
            "Il giorno mar 3 nov 2026 alle ore 10:52 Alice <a@x.org> ha scritto:",
            "Em ter., 3 de nov. de 2026 às 10:52, Alice <a@x.org> escreveu:",
            "Op di 3 nov 2026 om 10:52 schreef Alice <a@x.org>:",
            "Op 3 nov. 2026 om 10:52 heeft Alice <a@x.org> het volgende geschreven:",
            "Den tis 3 nov. 2026 kl 10:52 skrev Alice <a@x.org>:",
            "tir. 3. nov. 2026 kl. 10:52 skrev Alice <a@x.org>:",
            "wt., 3 lis 2026 o 10:52 Alice <a@x.org> napisał(a):",
            "W dniu 3.11.2026 o 10:52, Alice pisze:",
            "03.11.2026 10:52, Alice пишет:",
            "3 лист. 2026 р. о 10:52 Alice <a@x.org> пише:",
            "ti 3.11.2026 klo 10.52 Alice <a@x.org> kirjoitti:",
            "2026/11/03 10:52、Alice <a@x.org>のメール:",
            "2026년 11월 3일 (화) 오전 10:52, Alice <a@x.org>님이 작성:",
            "Alice <a@x.org> 於 2026年11月3日 週二 10:52 寫道：",
            "вт, 3 нояб. 2026 г. в 10:52, Alice <a@x.org>:",
            "2026年11月3日(火) 10:52 Alice <a@x.org>:",
            "Alice <a@x.org> 于2026年11月3日周二 10:52写道：",
        ] {
            let s = split(&format!("Merci.\n\n{line}\n> Bonjour\n> Alice\n"));
            assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail], "{line}");
            assert_eq!(s[0].text, "Merci.", "{line}");
        }
    }

    /// Mail on iOS, answering an HTML mail, writes the history in the text
    /// part without `>`: the attribution, then the earlier mail as it was,
    /// its own `-- ` footer included. All of it is the history, and the
    /// footer is not taken for the sender's signature.
    #[test]
    fn an_attribution_followed_by_unquoted_text_starts_the_history() {
        let text = "Merci Alice !\n\nAmitiés\nBruno Petit\n06 12 34 56 78\n\n\n\
                    Le 11 déc. 2026 à 10:12, Alice Martin <alice@example.org> a écrit :\n\n\
                    Bonjour à tous,\n\nVoici le programme de samedi.\n\nAlice\n\n\
                    -- \nVous recevez ce message car vous êtes abonné au groupe Exemple.\n";
        let s = split(text);
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert_eq!(s[0].text, "Merci Alice !\n\nAmitiés\nBruno Petit\n06 12 34 56 78");
        assert!(s[1].text.starts_with("Le 11 déc. 2026"));
        assert!(s[1].text.contains("Vous recevez ce message"));
        assert_eq!(tail_attribution(&s[1].text).as_deref(), Some("Le 11 déc. 2026 à 10:12, Alice Martin <alice@example.org> a écrit :"));
    }

    /// The same, wrapped over two lines, in English, and with the earlier
    /// mail's own quoted history under its unquoted text: the history
    /// starts at the first attribution, not at the quotes further down.
    #[test]
    fn unquoted_history_with_quotes_further_down_starts_at_its_attribution() {
        let text = "Sounds good.\n\nOn Tue, Nov 3, 2026 at 10:52 AM Alice Martin\n<alice@example.org> wrote:\n\n\
                    Shall we meet on Thursday?\n\nOn Mon, Nov 2, 2026, Bruno <b@example.org> wrote:\n> Any news?\n";
        let s = split(text);
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert_eq!(s[0].text, "Sounds good.");
        assert!(s[1].text.starts_with("On Tue, Nov 3"));
        assert!(s[1].text.contains("Any news?"));
    }

    /// An attribution above a point-by-point reply is followed by quotes:
    /// the answers between them stay shown, as before.
    #[test]
    fn an_attribution_above_interleaved_answers_is_not_unquoted_history() {
        let text = "Le 3 nov. 2026 à 10:52, Alice <a@x.org> a écrit :\n> Jeudi ?\nOui, jeudi.\n> Quelle heure ?\n10 h.\n";
        let s = split(text);
        assert!(s.iter().any(|s| s.kind == SegmentKind::Text && s.text.contains("Oui, jeudi.")), "{s:?}");
        assert!(s.iter().any(|s| s.kind == SegmentKind::Text && s.text.contains("10 h.")), "{s:?}");
    }

    /// A word of the sender's written right above the attribution, with no
    /// blank line between them, stays the sender's: the two lines are not
    /// one attribution wrapped in two. Nor is a line that only happens to
    /// hold a figure and a `>` (a password) above "<x@y.org> wrote:".
    #[test]
    fn a_line_right_above_an_unquoted_attribution_stays_text() {
        let s = split("merci\nLe 6 sept. 2017 à 14:36, Support <support@example.org> a écrit :\n\nBonjour,\nC'est fait.\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert_eq!(s[0].text, "merci");
        let s = split("le mot de passe est : Wz>7B3\n\"example.org\" <noreply@example.org> wrote:\nBonjour,\nUn oubli.\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
    }

    /// A notification whose first line holds an address and a figure is
    /// not a reply, and a mail that starts with the attribution is the
    /// earlier mail passed on: in both, the text stays shown.
    #[test]
    fn unquoted_text_under_a_notification_or_at_the_start_stays_text() {
        let s = split("Merci.\n\nAlice Martin (@alice94) replied to you:\n\nBravo !\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
        let s = split("Le 16 oct. 2017 à 16:26, Alice <alice@example.org> a écrit :\n\nBonjour,\nPouvez-vous solder le compte ?\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
    }

    /// Without an address, a line that reads like an attribution may be the
    /// sender's own words: the text under it stays shown.
    #[test]
    fn an_attribution_without_address_over_unquoted_text_stays_text() {
        let s = split("Pour mémoire :\n\nLe 3 nov., Alice a écrit :\n\nJe viendrai jeudi.\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
    }

    /// A forwarded message keeps its header and text: an attribution inside
    /// it is part of what is forwarded, never the history.
    #[test]
    fn an_attribution_inside_a_forward_is_not_unquoted_history() {
        let text = "Pour info.\n\n---------- Forwarded message ---------\nFrom: Alice <a@x.org>\nDate: Tue, Nov 3, 2026\n\
                    Subject: Jeudi\n\nOui.\n\nOn Mon, Nov 2, 2026, Bruno <b@x.org> wrote:\n\nJeudi ?\n";
        let s = split(text);
        assert!(s.iter().all(|s| s.kind != SegmentKind::QuoteTail), "{s:?}");
        assert!(s.iter().any(|s| s.kind == SegmentKind::Forward && s.text.contains("Jeudi ?")), "{s:?}");
    }

    /// A sentence of the user's that ends with a colon, above a quote,
    /// stays the user's text: in doubt, a line is shown.
    #[test]
    fn a_sentence_ending_with_a_colon_is_not_an_attribution() {
        for line in ["Voici ce que tu disais :", "On the plan, two points:", "Am Ende bleibt:", "Le devis de 2026 :"] {
            let s = split(&format!("{line}\n> Bonjour\n> Alice\n"));
            assert_eq!(s[0].kind, SegmentKind::Text, "{line}");
            assert_eq!(s[0].text, line, "{line}");
        }
    }

    /// Outlook's header block and the forwarded messages, beyond English
    /// and French.
    #[test]
    fn header_blocks_and_forwards_in_other_languages() {
        let de = "Danke.\n\nVon: Alice <a@x.org>\nGesendet: Dienstag, 3. November 2026 10:52\nAn: Bob\nBetreff: Angebot\n\nalt";
        assert_eq!(kinds(de), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        let it = "Grazie.\n\nDa: Alice <a@x.org>\nInviato: martedì 3 novembre 2026 10:52\nA: Bob\nOggetto: Offerta\n\nvecchio";
        assert_eq!(kinds(it), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        let nl = "Bedankt.\n\nVan: Alice <a@x.org>\nVerzonden: dinsdag 3 november 2026 10:52\nAan: Bob\nOnderwerp: Offerte\n\noud";
        assert_eq!(kinds(nl), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        let es = "Gracias.\n\n-----Mensaje original-----\nDe: Alice\nEnviado: martes\nPara: Bob\nAsunto: Oferta\n\nviejo";
        assert_eq!(kinds(es), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        for marker in [
            "---------- Weitergeleitete Nachricht ---------",
            "---------- Mensaje reenviado ---------",
            "---------- Messaggio inoltrato ---------",
            "Anfang der weitergeleiteten Nachricht:",
            "Inizio messaggio inoltrato:",
            "Begin doorgestuurd bericht:",
        ] {
            assert!(forward_marker(marker), "{marker}");
        }
        for m in ["Von meinem iPhone gesendet", "Enviado desde mi iPhone", "Inviato da iPhone", "Verzonden vanaf mijn iPhone"] {
            assert!(mention(m), "{m}");
        }
    }

    /// The app writes the line above a quote and the forward separator in
    /// the user's language, from its String Catalog. Every language the
    /// catalog holds must write them in a form `split` recognizes, or the
    /// app's own replies would show the whole history (`localisation.md`,
    /// section 3.3). Reading the catalog makes a new language checked as
    /// soon as it is added.
    #[test]
    fn the_apps_own_quote_lines_are_recognized_in_every_language() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/NiceMailer/Sources/NiceMailer/Resources/Localizable.xcstrings");
        let catalog: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let translations = |key: &str| -> Vec<(String, String)> {
            let entry = &catalog["strings"][key];
            let mut all = vec![("en".to_string(), key.to_string())];
            for (lang, l) in entry["localizations"].as_object().unwrap() {
                all.push((lang.clone(), l["stringUnit"]["value"].as_str().unwrap().to_string()));
            }
            all
        };
        let header = translations("On %@, at %@, %@ wrote:");
        assert!(header.len() > 2, "the catalog has languages");
        for (lang, format) in &header {
            // `quoteHeader` passes the date, the time and the author: name
            // and address, the address alone, or the name alone.
            for who in ["Alice Martin <a@x.org>", "a@x.org", "Alice Martin"] {
                let line = format
                    .replacen("%@", "3 Nov 2026", 1)
                    .replacen("%@", "10:52", 1)
                    .replacen("%@", who, 1)
                    .replace("%1$@", "3 Nov 2026")
                    .replace("%2$@", "10:52")
                    .replace("%3$@", who);
                let s = split(&format!("Merci.\n\n{line}\n> Bonjour\n> Alice\n"));
                assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail], "{lang}: {line}");
            }
        }
        for (lang, marker) in translations("---------- Forwarded message ---------") {
            assert!(forward_marker(&marker), "{lang}: {marker}");
        }
    }

    #[test]
    fn english_attribution_wrapped_over_two_lines() {
        let s = split("Sure.\n\nOn Tue, Nov 3, 2026 at 10:52 AM Alice Martin\n<alice@x.org> wrote:\n\n> Lunch?\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert_eq!(s[0].text, "Sure.");
    }

    #[test]
    fn interleaved_quotes_are_kept_as_quotes() {
        let s = split("> Jeudi ?\nOui.\n> Quelle heure ?\n>> (après 14 h)\n10 h.\n");
        assert_eq!(
            s.iter().map(|s| s.kind).collect::<Vec<_>>(),
            vec![SegmentKind::Quote, SegmentKind::Text, SegmentKind::Quote, SegmentKind::Text]
        );
        assert_eq!(s[2].depth, 2);
        assert_eq!(s[2].text, "Quelle heure ?\n(après 14 h)");
    }

    #[test]
    fn outlook_header_block_starts_the_history() {
        let text = "Bien reçu.\n\nCordialement\n\n________________________________\nDe : Alice Martin <a@x.org>\nEnvoyé : mardi 3 novembre 2026 10:52\nÀ : Bob\nObjet : Devis\n\nBonjour Bob,\nvoici le devis.";
        let k = kinds(text);
        assert_eq!(k, vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        assert!(split(text)[1].text.contains("voici le devis"));
        // Without separator line.
        let k2 = kinds("Merci.\n\nFrom: Alice\nSent: Tuesday\nTo: Bob\nSubject: Devis\n\nold text");
        assert_eq!(k2, vec![SegmentKind::Text, SegmentKind::QuoteTail]);
        // "-----Original Message-----".
        let k3 = kinds("Merci.\n\n-----Original Message-----\nFrom: Alice\nSent: Tuesday\nTo: Bob\n\nold");
        assert_eq!(k3, vec![SegmentKind::Text, SegmentKind::QuoteTail]);
    }

    #[test]
    fn signature_delimiter_and_mentions() {
        let s = split("Merci !\n\n-- \nAlice Martin\n06 12 34 56 78\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::Signature]);
        assert!(s[1].text.contains("06 12"));
        let m = split("Je regarde.\n\nEnvoyé de mon iPhone\n");
        assert_eq!(m.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::Boilerplate]);
        let m2 = split("Yes\n\nSent from my iPad\n\nOn Mon, Bob wrote:\n> Hi");
        assert_eq!(
            m2.iter().map(|s| s.kind).collect::<Vec<_>>(),
            vec![SegmentKind::Text, SegmentKind::Boilerplate, SegmentKind::QuoteTail]
        );
    }

    /// Outlook, nicemailer://m/58ad3199f83a: the signature and its notice
    /// in one paragraph, then the closing typed under them, then the
    /// history. The notice is found all the same, with the closing.
    #[test]
    fn a_closing_under_the_notice_goes_with_it() {
        let text = "Bonjour Monsieur,\n\nNous restons disponibles.\n\nIris Montclar / Jade Lunel\n\n\
Iris MONTCLAR\nAssociée / Partner\n75008 PARIS\nAVIS : Ce message est strictement confidentiel et destiné exclusivement au destinataire.\n\n\n\n\
Bien à vous,\n\n\n\nDe : Paul Martin <a@x.org>\nEnvoyé : lundi 26 octobre 2026 10:46\nÀ : Jade <h@x.org>\nObjet : Re: le dossier\n\nBonjour,";
        let s = split(text);
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(),
                   vec![SegmentKind::Text, SegmentKind::Boilerplate, SegmentKind::QuoteTail]);
        assert!(s[0].text.ends_with("Iris Montclar / Jade Lunel"), "{}", s[0].text);
        assert!(s[1].text.starts_with("Iris MONTCLAR") && s[1].text.ends_with("Bien à vous,"), "{}", s[1].text);
    }

    /// Only a short closing, once, and only under a notice: a paragraph of
    /// the sender's own after a notice, or a short line without one above
    /// it, stays text.
    #[test]
    fn only_a_short_closing_under_a_notice_goes_with_it() {
        let notice = "AVIS : Ce message est strictement confidentiel et destiné exclusivement au destinataire.";
        let long = format!("Bonjour,\n\n{notice}\n\nJe reviens vers vous au sujet du devis que nous avons reçu hier soir.");
        assert_eq!(split(&long).iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
        let no_notice = split("Bonjour,\n\nVoici le devis.\n\nBien à vous,");
        assert_eq!(no_notice.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
        let twice = split(&format!("Bonjour,\n\n{notice}\n\nMerci\n\nBien à vous,"));
        assert_eq!(twice.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text]);
        assert!(closing("Bien à vous,") && closing("Best,\nAnna") && !closing(""));
    }

    #[test]
    fn confidentiality_notice_is_boilerplate() {
        let s = split("Voici le contrat.\n\nCe message et ses pièces jointes sont confidentiels et destinés exclusivement à leur destinataire.");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::Text, SegmentKind::Boilerplate]);
    }

    #[test]
    fn forwarded_messages_are_never_a_tail() {
        let text = "Pour info.\n\n---------- Forwarded message ---------\nDe : Alice <a@x.org>\nDate: mar. 3 nov. 2026\nObjet : Devis\nÀ : Bob\n\n> cité dans l'original\nContenu transféré.";
        let k = kinds(text);
        assert_eq!(k, vec![SegmentKind::Text, SegmentKind::Forward]);
        assert!(split(text)[1].text.contains("Contenu transféré."));
    }

    #[test]
    fn crlf_and_only_quotes() {
        let s = split("Le lun. 2 nov. 2026, Bob a écrit :\r\n> Salut\r\n");
        assert_eq!(s.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![SegmentKind::QuoteTail]);
    }

    #[test]
    fn quote_markers_with_spaces_count_as_depth() {
        assert_eq!(quote_depth("> > x"), (2, "x"));
        assert_eq!(quote_depth(">>x"), (2, "x"));
        assert_eq!(quote_depth("x > y"), (0, "x > y"));
    }

    #[test]
    fn normalize_ignores_wrapping_markers_and_case() {
        assert_eq!(normalize("> Hello,\n> World!"), normalize("hello world"));
    }

    // Thread level.

    #[test]
    fn a_tail_found_in_the_thread_is_marked_so() {
        let first = "Tu es dispo jeudi pour la réunion de chantier ?\nAlice";
        let second = "Oui.\n\nLe 3 nov. 2026, Alice a écrit :\n> Tu es dispo jeudi pour la réunion de chantier ?\n> Alice";
        let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), second)]);
        let tail = c[1].segments.iter().find(|s| s.segment.kind == SegmentKind::QuoteTail).unwrap();
        assert!(tail.hidden && tail.in_thread);
        assert!(!c[1].only_quotes);
        // A tail with history absent from the thread is hidden too, but says so.
        let c2 = clean_thread(&[(Some("b@x"), second)]);
        let t2 = c2[0].segments.iter().find(|s| s.segment.kind == SegmentKind::QuoteTail).unwrap();
        assert!(t2.hidden && !t2.in_thread);
    }

    /// A HEY reply (nicemailer://m/22444dae0bd7): the mail it answers is
    /// quoted, but that mail's signature is left unquoted under the quote,
    /// then comes the older history. Everything from the attribution down
    /// is hidden, in one quoted history.
    #[test]
    fn a_quote_followed_only_by_hidden_history_is_the_final_quote() {
        let first = "Coucou Lucille\nBravo pour cette étape et merci beaucoup.\n\nBel été à toi.\n\n\
Tremble\nArchitecte\n12 rue des Tilleuls, Lyon 69003";
        let second = "Super bravo Lucille !\nMerci\n\n\
On July 23, 2026, \"Tremble\" <tremble@example.org> wrote:\n\
> Coucou Lucille\n> Bravo pour cette étape et merci beaucoup.\n>\n> Bel été à toi.\n\n\
Tremble\nArchitecte\n12 rue des Tilleuls, Lyon 69003\n\n\
> Le jeu. 23 juil. 2026 à 16:25, Lucille <p@example.org> a écrit :\n> Voici la promesse de vente signée.";
        let c = clean_thread(&[(Some("tremble@example.org"), first), (Some("me@example.org"), second)]);
        let s = &c[1].segments;
        assert_eq!(s.iter().map(|s| (s.segment.kind, s.hidden)).collect::<Vec<_>>(), vec![
            (SegmentKind::Text, false),
            (SegmentKind::QuoteTail, true)
        ]);
        assert_eq!(s[0].segment.text, "Super bravo Lucille !\nMerci");
        assert!(s[1].segment.text.starts_with("On July 23, 2026, \"Tremble\" <tremble@example.org> wrote:\nCoucou Lucille"), "{:?}", s[1].segment.text);
        assert!(s[1].segment.text.contains("12 rue des Tilleuls") && s[1].segment.text.contains("promesse de vente"));
        // The quote and the signature are in the first message; the older
        // history is not in this conversation.
        assert!(!s[1].in_thread);
        assert_eq!(tail_attribution(&s[1].segment.text).as_deref(), Some("On July 23, 2026, \"Tremble\" <tremble@example.org> wrote:"));
        assert!(!c[1].only_quotes);
    }

    /// A point-by-point answer keeps its quotes: under the last one comes
    /// text of the sender's, not hidden history.
    #[test]
    fn an_interleaved_quote_stays_when_the_sender_answers_under_it() {
        let first = "Peux-tu venir jeudi pour voir le chantier de la toiture avec le couvreur ?";
        let second = "> Peux-tu venir jeudi ?\nOui, à 10 h.\n\n\
Le lun. 2 nov. 2026 à 09:00, Alice <a@example.org> a écrit :\n> Peux-tu venir jeudi pour voir le chantier de la toiture avec le couvreur ?";
        let c = clean_thread(&[(Some("a@example.org"), first), (Some("b@example.org"), second)]);
        let kinds: Vec<_> = c[1].segments.iter().map(|s| (s.segment.kind, s.hidden)).collect();
        assert_eq!(kinds, vec![(SegmentKind::Quote, false), (SegmentKind::Text, false), (SegmentKind::QuoteTail, true)]);
        // A tail that starts with an Outlook header block has no attribution.
        assert_eq!(tail_attribution("From: Alice\nSent: Monday"), None);
        assert_eq!(
            tail_attribution("\nLe mar. 10 mars 2026 à 11:56, Lucille <p@example.org> a\nécrit :\nChères toutes").as_deref(),
            Some("Le mar. 10 mars 2026 à 11:56, Lucille <p@example.org> a écrit :")
        );
    }

    #[test]
    fn a_message_without_text_quotes_nothing() {
        let first = "Tu es dispo jeudi pour la réunion de chantier ?\nAlice";
        // An empty body, blank lines, a signature alone: nothing quoted.
        for body in ["", "\n\n  \n", "-- \nBob Martin\n06 12 34 56 78"] {
            let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), body)]);
            assert!(!c[1].only_quotes, "{body:?}");
            assert!(c[1].no_text, "{body:?}");
        }
        // The first message wrote something.
        let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), "")]);
        assert!(!c[0].no_text);
        // Only the quote of the earlier message: it only quotes.
        let quote = "Le 3 nov. 2026, Alice a écrit :\n> Tu es dispo jeudi pour la réunion de chantier ?\n> Alice";
        let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), quote)]);
        assert!(c[1].only_quotes);
        assert!(!c[1].no_text);
    }

    #[test]
    fn unquoted_copies_of_an_earlier_message_are_hidden() {
        let first = "Voici le compte rendu complet de la réunion de jeudi dernier avec toutes les décisions.";
        let second = format!("Je transmets.\n\n{first}");
        let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), second.as_str())]);
        // "Je transmets." and the copy are one text segment here: the copy
        // is detected when it stands alone.
        let third = first.to_string();
        let c3 = clean_thread(&[(Some("a@x"), first), (Some("b@x"), third.as_str())]);
        assert_eq!(c3[1].segments[0].segment.kind, SegmentKind::Copy);
        assert!(c3[1].segments[0].hidden);
        assert!(c3[1].only_quotes);
        assert!(!c[1].only_quotes);
    }

    #[test]
    fn a_message_that_only_quotes_is_flagged() {
        let c = clean_thread(&[
            (Some("a@x"), "Question ?"),
            (Some("b@x"), "Le 3 nov., Alice a écrit :\n> Question ?"),
        ]);
        assert!(c[1].only_quotes);
        assert!(!c[0].only_quotes);
    }

    #[test]
    fn a_repeated_closing_is_a_signature() {
        let a = "Bonjour,\nvoici le devis.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let b = "Bonjour,\nle devis est signé.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let c = clean_thread(&[(Some("a@x"), a), (Some("b@x"), "Merci"), (Some("a@x"), b)]);
        let kinds: Vec<_> = c[2].segments.iter().map(|s| s.segment.kind).collect();
        assert_eq!(kinds, vec![SegmentKind::Text, SegmentKind::Signature]);
        assert_eq!(c[2].segments[0].segment.text, "Bonjour,\nle devis est signé.");
        assert!(c[2].segments[1].hidden);
        // The other sender's single message is untouched.
        assert_eq!(c[1].segments.len(), 1);
    }

    /// nicemailer://m/b00b99e7351c: Tremble writes once in the
    /// conversation, with the signature of every mail of his (a logo, his
    /// offices, a motto). His mails elsewhere tell it is one; their text
    /// differs from this one in blank lines, the logo's placeholder and a
    /// phone number made a link.
    #[test]
    fn a_signature_repeated_in_other_conversations_is_hidden() {
        let here = "Coucou Lucille\nBravo pour cette étape.\n\nBel été à toi.\n\n\n\n\
[image: https://www.tremble-atelier.example] <https://www.tremble-atelier.example>\n\nTremble\nArchitecte\n\n\n\n\
12 rue des Tilleuls, Lyon 69003\n<https://www.google.fr/maps/place/82>\n\n\
52 rue Bichat, Paris 75010\n<https://maps.google.com/?q=52>  | +331 48\n04 06 43\n\n\n\
Merci de votre confiance.";
        let other = "Bien à vous\n\n\n\n[image: photo] <http://www.tremble-atelier.example/>\n\nTremble\nArchitecte\n\n\n\
12 rue des Tilleuls, Lyon 69003\n<https://www.google.fr/maps/place/82>\n\n\
52 rue Bichat, Paris 75010\n<https://maps.google.com/?q=52>  | +331 48\n04 06 43 <+33148040643>\n\n\n\
Merci de votre confiance.";
        let thread = [(Some("p@example.org"), "Bonjour, voici la promesse."), (Some("tremble@example.org"), here)];
        // Alone in the conversation, nothing tells it is a signature.
        assert_eq!(clean_thread(&thread)[1].segments.len(), 1);
        let c = clean_thread_with(&thread, &[("Tremble@example.org", other)], &[]);
        let s = &c[1].segments;
        assert_eq!(s.iter().map(|s| (s.segment.kind, s.hidden)).collect::<Vec<_>>(), vec![
            (SegmentKind::Text, false),
            (SegmentKind::Signature, true)
        ]);
        assert_eq!(s[0].segment.text, "Coucou Lucille\nBravo pour cette étape.\n\nBel été à toi.");
        // The logo above the first line in common is part of it.
        assert!(s[1].segment.text.starts_with("[image: https://www.tremble-atelier.example]"), "{}", s[1].segment.text);
        assert_eq!(signature_anchor(&s[1].segment.text).as_deref(), Some("Tremble\nArchitecte"));
        // Another sender's mails elsewhere do not count.
        assert_eq!(clean_thread_with(&thread, &[("x@example.org", other)], &[])[1].segments.len(), 1);
        // A copy of this very mail (in another account) does not stop the
        // other mails from telling the signature.
        let c = clean_thread_with(&thread, &[("tremble@example.org", here), ("tremble@example.org", other)], &[]);
        assert_eq!(c[1].segments.len(), 2);
    }

    /// nicemailer://m/405fdb8b972d: a bank sends the same statement notice
    /// for each of the user's companies; the two mails differ only by the
    /// company's name on the first line. All the rest is in common, and
    /// was hidden as a signature: only the name was left.
    #[test]
    fn a_notice_sent_twice_is_not_a_signature() {
        let notice = |company: &str| {
            format!(
                "{company}\n\nVotre relevé de novembre est disponible\n\nBonjour Jean,\n\n\
Le relevé de votre compte pour novembre est prêt à être téléchargé.\n\n\
Télécharger le relevé (PDF)\n\nMerci,\nL'équipe Banque Exemple\n\n\
Banque Exemple SA,\n12 rue des Lilas, 75010 Paris"
            )
        };
        let here = notice("SCI LES TILLEULS");
        let other = notice("ATELIER DUPUIS");
        let c = clean_thread_with(&[(Some("support@banque.example"), &here)], &[("support@banque.example", &other)], &[]);
        assert_eq!(c[0].segments.len(), 1, "{:?}", c[0].segments);
        assert_eq!(c[0].segments[0].segment.text, here.trim());
        // English, a greeting with a name: the same.
        let item = |date: &str| format!("Themes from Market\n\n{date}\n\nHi jdupont,\n\nAn update to your item is ready.\n\nThe Market team\nMarket Pty Ltd");
        let c = clean_thread_with(&[(Some("n@market.example"), &item("2nd December"))], &[(
            "n@market.example",
            &item("1st December"),
        )], &[]);
        assert_eq!(c[0].segments.len(), 1);
        // A greeting above the lines in common leaves the signature as it was.
        let a = "Bonjour Paul,\nvoici le devis.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let b = "Bonjour Marc,\nle devis est signé.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let c = clean_thread_with(&[(Some("a@x"), b)], &[("a@x", a)], &[]);
        assert_eq!(c[0].segments[1].segment.kind, SegmentKind::Signature);
    }

    /// nicemailer://m/a06b3e9b2e17: two transfer notices of a bank differ in
    /// their middle (the amount, the payer), under the greeting: neither
    /// check on greetings sees them, and the end was hidden. A robot's
    /// repeated lines are no signature; a person's still are.
    #[test]
    fn the_lines_a_robot_repeats_are_not_a_signature() {
        let notice = |amount: &str, payer: &str| {
            format!(
                "SCI LES TILLEULS\n\nBonjour Jean,\n\nVous venez de recevoir un virement :\n\n\
Montant : {amount}\nDepuis : {payer}\nCompte : Compte principal\n\n\
Vous pouvez ajouter un justificatif à ce virement.\n\nMerci,\nL'équipe Banque Exemple"
            )
        };
        let here = notice("120,00 EUR", "MME ALICE MARTIN");
        let other = notice("80,00 EUR", "M. PAUL DUPUIS");
        let (from, mails) = ("support@banque.example", [(Some("support@banque.example"), here.as_str())]);
        let c = clean_thread_with(&mails, &[(from, &other)], &[true]);
        assert_eq!(c[0].segments.len(), 1, "{:?}", c[0].segments);
        assert_eq!(c[0].segments[0].segment.text, here);
        // The same in one conversation.
        let both = [(Some(from), other.as_str()), (Some(from), here.as_str())];
        let c = clean_thread_with(&both, &[], &[true, true]);
        assert!(c.iter().all(|m| m.segments.len() == 1));
        // A robot's signature under its delimiter is still one.
        let c = clean_thread_with(&[(Some(from), "Votre code a changé.\n\n-- \nBanque Exemple")], &[], &[true]);
        assert_eq!(c[0].segments[1].segment.kind, SegmentKind::Signature);
        // The rule holds for who is not a robot.
        let signed = |text: &str| format!("{text}\n\nCordialement,\nAlice Martin\nAtelier Dupuis");
        let (a, b) = (signed("Voici le devis."), signed("C'est noté."));
        let c = clean_thread_with(&[(Some("a@x"), &a)], &[("a@x", &b)], &[false]);
        assert_eq!(c[0].segments[1].segment.kind, SegmentKind::Signature);
    }

    /// nicemailer://m/74ce274196c4: a provider sends the same privacy notice
    /// to each of the user's accounts; the two mails differ by the address
    /// above the greeting and the name in it. Everything under the greeting
    /// is in common, and was hidden as a signature: only "Bonjour Jean,"
    /// was left.
    #[test]
    fn a_notice_that_differs_by_its_greeting_is_not_a_signature() {
        let notice = |addr: &str, name: &str| {
            format!(
                "Logo Exemple\n\n{addr}\n\nBonjour {name},\n\n\
Nous mettons à jour nos paramètres de confidentialité.\n\n\
Gérez-les depuis <(https://accounts.example/choose?Email={addr})>Mon activité.\n\n\
© 2026 Exemple SARL, 1 rue de la Paix, 75002 Paris.\n\n\
Cet e-mail vous informe de modifications importantes de votre compte."
            )
        };
        let here = notice("jean@example.org", "Jean");
        let other = notice("marie@example.com", "Marie");
        let c = clean_thread_with(&[(Some("noreply@exemple.example"), &here)], &[("noreply@exemple.example", &other)], &[]);
        assert_eq!(c[0].segments.len(), 1, "{:?}", c[0].segments);
        assert!(c[0].segments[0].segment.text.contains("Nous mettons à jour"));
        // Blank lines between the greeting and the lines in common change
        // nothing: the last line with content above them is the greeting.
        let spaced = here.replace("Bonjour Jean,\n\n", "Bonjour Jean,\n\n\n\n");
        let c = clean_thread_with(&[(Some("noreply@exemple.example"), &spaced)], &[("noreply@exemple.example", &other)], &[]);
        assert_eq!(c[0].segments.len(), 1);
        // One line written under the greeting, and the signature is one again.
        let a = "Bonjour Paul,\nvoici le devis.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let b = "Bonjour Marc,\nci-joint.\n\nCordialement,\nAlice Martin\nAtelier Dupuis";
        let c = clean_thread_with(&[(Some("a@x"), b)], &[("a@x", a)], &[]);
        assert_eq!(c[0].segments[0].segment.text, "Bonjour Marc,\nci-joint.");
        assert_eq!(c[0].segments[1].segment.kind, SegmentKind::Signature);
    }

    #[test]
    fn greetings_are_told_from_signature_lines() {
        for l in [
            "Bonjour Jean,",
            "Bonjour",
            "  Hi jdupont,",
            "Dear customer,",
            "Dear customer:",
            "Estimado cliente:",
            "Hola Ana!",
            "¡Hola Ana!",
            "Salut Jean,",
            "Ciao Marco,",
            "Sehr geehrte Frau Weber,",
        ] {
            assert!(greeting(l), "{l}");
        }
        for l in [
            "Madame Claire Dupont",
            "Hiver 2026",
            "Hi-fi Paris",
            "Hi-Fi Audio, Paris!",
            "hello@example.com,",
            "Ciao,",
            "Greetings,",
            "Salut,",
            "Cher ami, voici ce que je pense de votre projet de rénovation complète",
        ] {
            assert!(!greeting(l), "{l}");
        }
    }

    #[test]
    fn links_and_images_are_not_content() {
        assert_eq!(content("[image: photo] <http://www.x.org/>"), "");
        assert_eq!(content("<https://maps.google.com/?q=52>  | +331 48"), "33148");
        assert_eq!(content("04 06 43 <+33148040643>"), "040643");
        assert_eq!(content("Lucille <p@example.org> <mailto:p@example.org>"), "lucillepexampleorg");
        assert_eq!(signature_anchor("Lucille"), None);
    }

    #[test]
    fn short_repeated_answers_are_not_copies() {
        let c = clean_thread(&[(Some("a@x"), "OK pour moi."), (Some("b@x"), "OK pour moi.")]);
        assert_eq!(c[1].segments[0].segment.kind, SegmentKind::Text);
        assert!(!c[1].only_quotes);
    }

    #[test]
    fn a_quote_of_an_answer_after_an_interleaved_quote_is_in_the_thread() {
        let first = "> Jeudi ?\nParfait, à jeudi. J'apporte les plans imprimés.";
        let second = "Le 30 oct., Alice a écrit :\n> Parfait, à jeudi. J'apporte les plans imprimés.";
        let c = clean_thread(&[(Some("a@x"), first), (Some("b@x"), second)]);
        let tail = &c[1].segments[0];
        assert_eq!(tail.segment.kind, SegmentKind::QuoteTail);
        assert!(tail.in_thread);
    }

    // The identity block at the end of a person's text (`fold_identity_block`,
    // `ui.md`, "Bloc d'identité en fin de texte"). Every name, address and
    // number is invented.

    const ALICE: Identity<'static> = Identity { name: "Alice Martin", addr: Some("alice@example.org"), html: None };

    /// The text shown and the folded signature of `text`, sent by `sender`
    /// alone in its conversation.
    fn identity(text: &str, sender: &Identity<'_>) -> (String, Option<String>) {
        let mut c = clean_thread(&[(sender.addr, text)]).remove(0);
        fold_identity_block(&mut c, sender);
        let shown = c.segments.iter().filter(|s| !s.hidden).map(|s| s.segment.text.as_str()).collect::<Vec<_>>().join("\n");
        let sig = c.segments.iter().find(|s| s.segment.kind == SegmentKind::Signature).map(|s| s.segment.text.clone());
        (shown, sig)
    }

    #[test]
    fn the_identity_block_of_a_first_mail_is_folded() {
        // A signature generator's table, as Gmail writes it in the text
        // part: a logo, the name, the title, links.
        let text = "Bonjour,\n\nVoici le devis signé pour la cuisine.\n\nBien cordialement,\n\n[image: Logo Atelier]\nAlice MARTIN\nArchitecte d'intérieur\n+33 6 12 34 56 78 <tel:+33612345678>\nalice@example.org <mailto:alice@example.org>\n<https://www.linkedin.com/in/alice-martin-example>";
        let (shown, sig) = identity(text, &ALICE);
        assert_eq!(shown, "Bonjour,\n\nVoici le devis signé pour la cuisine.\n\nBien cordialement,");
        assert!(sig.unwrap().starts_with("[image: Logo Atelier]\nAlice MARTIN"));
    }

    #[test]
    fn a_signature_of_lines_under_a_closing_is_folded() {
        // Paragraphs and `<div>`s, the name in another order and case, an
        // accent the display name lacks.
        let text = "Je confirme notre rendez-vous de jeudi.\n\nCordialement,\n\nMARTIN Alice – Notaire\nÉtude Martin & Associés\n12 rue des Lilas, 75011 Paris\n01 23 45 67 89";
        let (shown, sig) = identity(text, &Identity { name: "Alice Martín", ..ALICE });
        assert_eq!(shown, "Je confirme notre rendez-vous de jeudi.\n\nCordialement,");
        assert_eq!(sig.unwrap().lines().next(), Some("MARTIN Alice – Notaire"));
    }

    #[test]
    fn an_address_line_is_not_taken_for_the_name() {
        // "Mail : alice.martin@…" holds both words of the name: the block
        // starts higher, at the name itself.
        let text = "Le dossier est complet.\n\nCordialement,\n\nAlice Martin\nChargée d'affaires\nTél : 01 23 45 67 89\nMail : alice.martin@example.org";
        let (shown, sig) = identity(text, &ALICE);
        assert_eq!(shown, "Le dossier est complet.\n\nCordialement,");
        assert!(sig.unwrap().starts_with("Alice Martin\n"));
    }

    #[test]
    fn an_outlook_logo_above_the_name_is_folded_with_it() {
        let text = "Merci pour votre retour.\n\nBien à vous,\n\n[signature_1234567890]\nAlice Martin\nAtelier Martin\n[cid:image001.png@01DA0000.00000000]";
        let (shown, sig) = identity(text, &ALICE);
        assert_eq!(shown, "Merci pour votre retour.\n\nBien à vous,");
        assert!(sig.unwrap().starts_with("[signature_1234567890]\nAlice Martin"));
    }

    #[test]
    fn a_block_over_a_known_notice_is_judged_alone() {
        // The notice is a mention, hidden on its own: the block above it
        // is short again.
        let text = "Voici le contrat.\n\nCordialement,\n\nAlice Martin\nJuriste\n01 23 45 67 89\n\nCe message et ses pièces jointes sont confidentiels et destinés exclusivement à leur destinataire.";
        let (shown, sig) = identity(text, &ALICE);
        assert_eq!(shown, "Voici le contrat.\n\nCordialement,");
        assert_eq!(sig.as_deref(), Some("Alice Martin\nJuriste\n01 23 45 67 89"));
    }

    #[test]
    fn a_clue_of_a_business_card_may_come_from_the_html() {
        // Apple Mail's text part has no trace of the logo or the links.
        let text = "Les plans sont en pièce jointe.\n\nAlice Martin\nArchitecte";
        assert_eq!(identity(text, &ALICE).1, None);
        let html = "<div>Les plans sont en pièce jointe.</div><div><br></div><table><tr><td><img src=\"cid:logo\"></td><td>Alice Martin<br>Architecte</td></tr></table>";
        let (shown, sig) = identity(text, &Identity { html: Some(html), ..ALICE });
        assert_eq!(shown, "Les plans sont en pièce jointe.");
        assert_eq!(sig.as_deref(), Some("Alice Martin\nArchitecte"));
        // An image of the quoted history, below the block, is no clue.
        let html = "<div>Les plans sont en pièce jointe.</div><div>Alice Martin<br>Architecte</div><blockquote>Un mail plus ancien.<img src=\"cid:photo\"></blockquote>";
        assert_eq!(identity(text, &Identity { html: Some(html), ..ALICE }).1, None);
    }

    #[test]
    fn what_is_not_an_identity_block_stays_in_sight() {
        let phone = "\n01 23 45 67 89";
        // A schedule or a quote at the end: sentences under the name.
        let quote = format!("Voici ma proposition.\n\nAlice Martin\nLa pose comprend la dépose de l'ancien parquet.\nLe chantier dure trois jours ouvrés.{phone}");
        assert_eq!(identity(&quote, &ALICE).1, None);
        // An Outlook reaction: the line that names the sender is a sentence.
        let reaction = format!("Le compte rendu de la réunion est prêt.\n\nAlice Martin reacted to your message:\n👍{phone}");
        assert_eq!(identity(&reaction, &ALICE).1, None);
        // A calendar invitation: a sentence names the sender.
        let invitation = format!("Réunion de chantier\nJeudi 10 h\nAlice Martin vous invite à un événement de son agenda\nRépondre{phone}");
        assert_eq!(identity(&invitation, &ALICE).1, None);
        // A mail that is only a signature.
        assert_eq!(identity(&format!("Merci\nAlice Martin\nArchitecte{phone}"), &ALICE).1, None);
        // The name alone under the closing.
        assert_eq!(identity("Je passe demain matin.\n\nBien à vous,\nAlice Martin", &ALICE).1, None);
        // No clue of a business card.
        assert_eq!(identity("Je passe demain matin.\n\nAlice Martin\nArchitecte", &ALICE).1, None);
        // A greeting in the block.
        let greets = format!("Je passe demain matin avec les plans.\n\nAlice Martin\nBonjour à toute l'équipe{phone}");
        assert_eq!(identity(&greets, &ALICE).1, None);
        // Too long: a notice the rules of mentions do not know.
        let long = format!("Je passe demain matin.\n\nAlice Martin{phone}\n{}", "Mention légale de la société, ".repeat(30));
        assert_eq!(identity(&long, &ALICE).1, None);
        // Another sender's name.
        let other = Identity { name: "Bruno Petit", addr: Some("bruno@example.org"), html: None };
        assert_eq!(identity(&format!("Je passe demain matin.\n\nAlice Martin\nArchitecte{phone}"), &other).1, None);
    }

    #[test]
    fn a_signature_found_otherwise_is_left_as_it_is() {
        let text = "Je passe demain matin.\n\n-- \nAlice Martin\nArchitecte\n01 23 45 67 89";
        let (shown, sig) = identity(text, &ALICE);
        assert_eq!(shown, "Je passe demain matin.");
        // As the `-- ` rule cut it, delimiter included.
        assert_eq!(sig.as_deref(), Some("-- \nAlice Martin\nArchitecte\n01 23 45 67 89"));
    }

    #[test]
    fn the_html_anchor_of_a_signature_skips_its_images() {
        assert_eq!(
            signature_anchor("[cid:image001.gif@01D92CCB.968D82E0]\n[signature_1234567890]\nAlice Martin\nArchitecte").as_deref(),
            Some("Alice Martin\nArchitecte")
        );
    }
}
