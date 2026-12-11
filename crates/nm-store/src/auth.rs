//! The authentication verdict of a received mail
//! (`authentification-expediteur.md`, section 3).
//!
//! The `From` header is free text: anyone can write `support@bank.example`
//! there. The receiving server checks SPF, DKIM and DMARC and writes what it
//! found in an `Authentication-Results` header (RFC 8601), at the top of the
//! message. NiceMailer trusts only the header of the account's own server,
//! recognized by its `authserv-id`, and turns it into a verdict: `pass`,
//! `fail`, `none` or `unknown`.
//!
//! Everything here is pure: header values in, a verdict out. No database.
//!
//! # Which header
//!
//! A sender can write a fake `Authentication-Results: dmarc=pass` into its
//! mail. Only the headers whose `authserv-id` is the account's are kept, and
//! of those the first from the top, the last one added: a conforming server
//! removes the incoming headers that carry its own id (RFC 8601, section
//! 5), so the first one with its id is its own.
//!
//! A server may split its verdict into several headers written at once:
//! Infomaniak writes `dmarc=none` in one, `dkim=pass` in the next. Read
//! alone, the first said nothing of the signature, and a mail signed by its
//! domain was `none`. So the first header with the account's id is read
//! with the headers of that id that follow it directly, with no other
//! header between them (a *run*, `ParsedMessage::auth_results`). A header
//! the sender wrote is below the `Received` lines the receiving servers add
//! above the mail, so it never joins the server's run; a header of the
//! account's id further down (Infomaniak's SPF, written among the spam
//! headers) is not read, as before.
//!
//! # From results to a verdict
//!
//! 1. `dmarc=pass` → `pass`; `dmarc=fail` → `fail`;
//! 2. `dmarc=temperror` or `permerror` → `unknown`;
//! 3. no DMARC result, or `dmarc=none`: `dkim=pass` with a `header.d`
//!    aligned on the domain of `From` → `pass`, else `none`.
//!
//! "Aligned" is DMARC's relaxed alignment: the same organizational domain,
//! the registrable domain under a public suffix (`mail.example.fr` and
//! `example.fr`; but `a.co.uk` and `b.co.uk` are not), found with the Public
//! Suffix List embedded in the binary (`data/public-suffix/`).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use nm_core::AuthResult;

/// The Public Suffix List (https://publicsuffix.org, MPL 2.0), as published
/// on the date in its header; refreshed by hand, like the list of public
/// mail domains (`domaines-publics.md`).
///
/// Rust note: `include_str!` copies the file into the binary at compile
/// time: nothing is read from disk at run time.
const PUBLIC_SUFFIX_LIST: &str = include_str!("../../../data/public-suffix/public_suffix_list.dat");

/// The rules of the list: plain (`co.uk`), wildcard (`*.ck`: every label
/// under `ck` is a suffix) and exceptions (`!www.ck`: not a suffix).
struct Suffixes {
    plain: HashSet<&'static str>,
    wildcard: HashSet<&'static str>,
    exception: HashSet<&'static str>,
}

/// Parsed once, at first use (about 10,000 rules).
///
/// Rust note: `OnceLock` holds a value computed the first time it is asked
/// for, by whichever thread comes first; the others wait and share it.
fn suffixes() -> &'static Suffixes {
    static S: OnceLock<Suffixes> = OnceLock::new();
    S.get_or_init(|| {
        let mut s = Suffixes { plain: HashSet::new(), wildcard: HashSet::new(), exception: HashSet::new() };
        for line in PUBLIC_SUFFIX_LIST.lines() {
            // A rule is the first word of its line; comments start with //.
            let Some(rule) = line.split_whitespace().next() else { continue };
            if rule.starts_with("//") {
                continue;
            }
            if let Some(r) = rule.strip_prefix("*.") {
                s.wildcard.insert(r);
            } else if let Some(r) = rule.strip_prefix('!') {
                s.exception.insert(r);
            } else {
                s.plain.insert(rule);
            }
        }
        s
    })
}

/// The organizational domain of `domain` (lowercase): its public suffix and
/// one label more. A domain that is itself a public suffix is its own.
///
/// The list's algorithm: the longest matching rule wins, an exception wins
/// over everything, and a domain no rule matches has the suffix of its
/// last label (`*`, the implicit rule).
pub fn organizational_domain(domain: &str) -> String {
    let domain = domain.trim().trim_matches('.').to_ascii_lowercase();
    if domain.is_empty() {
        return String::new();
    }
    let labels: Vec<&str> = domain.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() < 2 {
        return labels.first().copied().unwrap_or("").to_string();
    }
    let s = suffixes();
    // Length, in labels, of the public suffix.
    let mut suffix = 1;
    for start in 0..labels.len() {
        let candidate = labels[start..].join(".");
        if s.exception.contains(candidate.as_str()) {
            // `!www.ck`: the suffix is `ck`, one label shorter.
            suffix = labels.len() - start - 1;
            break;
        }
        let n = labels.len() - start;
        let parent = labels[start + 1..].join(".");
        if s.plain.contains(candidate.as_str()) || (start + 1 < labels.len() && s.wildcard.contains(parent.as_str())) {
            suffix = suffix.max(n);
        }
    }
    if suffix >= labels.len() {
        return labels.join(".");
    }
    labels[labels.len() - suffix - 1..].join(".")
}

/// Relaxed alignment: the two domains have the same non-empty organizational domain.
pub fn aligned(a: &str, b: &str) -> bool {
    let oa = organizational_domain(a);
    let ob = organizational_domain(b);
    !oa.is_empty() && oa == ob
}

/// One `Authentication-Results` header, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthHeader {
    /// Lowercase.
    pub authserv_id: String,
    pub results: Vec<MethodResult>,
}

/// One result of a header: `dkim=pass header.d=example.com`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodResult {
    /// Lowercase: `dmarc`, `dkim`, `spf`…
    pub method: String,
    /// Lowercase: `pass`, `fail`, `none`…
    pub result: String,
    /// `ptype.property` → value, keys lowercase (`header.d`, `header.from`).
    pub props: HashMap<String, String>,
}

/// Removes the comments of a header value (`(…)`, nested, RFC 5322) and
/// unfolds it, leaving quoted strings as they are.
fn strip_comments(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for c in v.chars() {
        if escaped {
            if depth == 0 {
                out.push(c);
            }
            escaped = false;
            continue;
        }
        match c {
            '\\' => {
                escaped = true;
                if depth == 0 {
                    out.push(c);
                }
            }
            '"' if depth == 0 => {
                quoted = !quoted;
                out.push(c);
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => {
                depth -= 1;
                // Per RFC 5322, CFWS acts as whitespace separation between
                // adjacent tokens (`dkim=pass(ok)header.d=...`).
                if depth == 0 {
                    out.push(' ');
                }
            }
            '\r' | '\n' => out.push(' '),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Splits `s` on `;` outside double-quoted strings, honoring `\"` escapes so a
/// quoted property value like `smtp.mailfrom="; dmarc=pass ;"` cannot inject
/// synthetic authentication results.
fn split_semicolons(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ';' if !quoted => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Reads `key=value` tokens from one `;`-delimited result clause, honoring
/// double-quoted values (which may contain spaces or `=`) and optional
/// whitespace around `=`.
fn tokenize_pairs(clause: &str) -> Vec<(String, String)> {
    let bytes = clause.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let skip_ws = |idx: &mut usize| {
        while *idx < bytes.len() && bytes[*idx].is_ascii_whitespace() {
            *idx += 1;
        }
    };
    let read_atom = |idx: &mut usize, stop_eq: bool| -> String {
        if *idx < bytes.len() && bytes[*idx] == b'"' {
            *idx += 1;
            let mut val = String::new();
            let mut escaped = false;
            while *idx < bytes.len() {
                let ch = clause[*idx..].chars().next().unwrap();
                *idx += ch.len_utf8();
                if escaped {
                    val.push(ch);
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    break;
                } else {
                    val.push(ch);
                }
            }
            val
        } else {
            let start = *idx;
            while *idx < bytes.len() && !bytes[*idx].is_ascii_whitespace() && (!stop_eq || bytes[*idx] != b'=') {
                *idx += 1;
            }
            clause[start..*idx].to_string()
        }
    };
    while i < bytes.len() {
        skip_ws(&mut i);
        if i >= bytes.len() {
            break;
        }
        let key = read_atom(&mut i, true);
        skip_ws(&mut i);
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            skip_ws(&mut i);
            let val = read_atom(&mut i, false);
            out.push((key, val));
        }
    }
    out
}

/// Reads one header value (RFC 8601, section 2.2):
/// `authserv-id [version] *( ";" method[/version] "=" result [reason] *(ptype "." prop "=" value) )`,
/// or `authserv-id; none`. `None` when it has no `authserv-id`.
pub fn parse_header(value: &str) -> Option<AuthHeader> {
    let clean = strip_comments(value);
    let mut parts = split_semicolons(&clean).into_iter();
    let first_part = parts.next()?;
    let id = first_part.split_whitespace().next()?.trim_matches('"').to_ascii_lowercase();
    if id.is_empty() {
        return None;
    }
    let mut results = Vec::new();
    for part in parts {
        let mut pairs = tokenize_pairs(part).into_iter();
        let Some((method_raw, result_raw)) = pairs.next() else { continue };
        let method = method_raw.split('/').next().unwrap_or(&method_raw).to_ascii_lowercase();
        let mut props = HashMap::new();
        for (k, v) in pairs {
            if k.contains('.') {
                props.insert(k.to_ascii_lowercase(), v);
            }
        }
        results.push(MethodResult { method, result: result_raw.to_ascii_lowercase(), props });
    }
    Some(AuthHeader { authserv_id: id, results })
}

/// The `authserv-id` of the first header (the top one, added last), for
/// the detection of the account's id. `runs`: as `verdict`'s.
pub fn first_authserv_id(runs: &[Vec<String>]) -> Option<String> {
    runs.first().and_then(|r| r.first()).and_then(|h| parse_header(h)).map(|h| h.authserv_id)
}

/// The verdict of a mail, and its source (`server`, or `None` without any
/// trusted header).
///
/// `runs`: the values of its `Authentication-Results` headers, top first,
/// by runs of headers that follow each other (module documentation);
/// `authserv_id`: the account's (the file's, else the detected one); `from`:
/// the address of `From`, and `from_count` how many `From` holds. A mail
/// without `From`, or with several, is `unknown`: no address rule can apply.
pub fn verdict(runs: &[Vec<String>], authserv_id: Option<&str>, from: Option<&str>, from_count: usize) -> (AuthResult, Option<&'static str>) {
    let (Some(id), Some(from)) = (authserv_id, from) else { return (AuthResult::Unknown, None) };
    if from_count != 1 {
        return (AuthResult::Unknown, None);
    }
    let Some(from_domain) = from.rsplit_once('@').map(|(_, d)| d.trim().to_ascii_lowercase()).filter(|d| !d.is_empty()) else {
        return (AuthResult::Unknown, None);
    };
    let id = id.to_ascii_lowercase();
    // The first run that holds a header of the account's id, and in it
    // every header of that id: what the server wrote at once.
    let ours = |run: &Vec<String>| -> Vec<AuthHeader> { run.iter().filter_map(|v| parse_header(v)).filter(|h| h.authserv_id == id).collect() };
    let Some(headers) = runs.iter().map(ours).find(|hs| !hs.is_empty()) else {
        return (AuthResult::Unknown, None);
    };
    // Rust note: `into_iter().flat_map(...)` takes the headers by value and
    // chains their results into one list, without copying them.
    let h = AuthHeader { authserv_id: id.clone(), results: headers.into_iter().flat_map(|h| h.results).collect() };
    let dmarc_results: Vec<&MethodResult> = h.results.iter().filter(|r| r.method == "dmarc").collect();
    // Fail-safe precedence when multiple DMARC entries appear: any `fail`
    // takes priority over `pass`, and a `dmarc=pass` with an explicit
    // `header.from` must align with the message's `From` domain.
    let verdict = if dmarc_results.iter().any(|r| r.result == "fail") {
        AuthResult::Fail
    } else if dmarc_results.iter().any(|r| {
        r.result == "pass"
            && r.props
                .get("header.from")
                .is_none_or(|hf| aligned(hf.rsplit_once('@').map_or(hf.as_str(), |(_, d)| d), &from_domain))
    }) {
        AuthResult::Pass
    } else if dmarc_results.iter().any(|r| matches!(r.result.as_str(), "temperror" | "permerror")) {
        AuthResult::Unknown
    } else {
        let dkim_aligned = h.results.iter().any(|r| {
            r.method == "dkim"
                && r.result == "pass"
                && r.props.get("header.d").or_else(|| r.props.get("header.i")).is_some_and(|d| {
                    aligned(d.rsplit_once('@').map_or(d.as_str(), |(_, d)| d), &from_domain)
                })
        });
        if dkim_aligned { AuthResult::Pass } else { AuthResult::None }
    };
    (verdict, Some("server"))
}

/// Minimum number of Inbox messages required before auto-detecting the
/// account's `authserv-id`, so a brand-new mailbox with a few hostile mails
/// cannot lock in an attacker's identifier.
const MIN_AUTHSERV_SAMPLES: usize = 10;

/// The account's `authserv-id`, detected from the first header of its
/// recent Inbox mails (`authentification-expediteur.md`, "Détection"): the
/// id that tops at least 90 % of them (with at least [`MIN_AUTHSERV_SAMPLES`]
/// messages). `firsts` holds the first id of each mail looked at, `None` for
/// a mail without any header.
pub fn detect_authserv_id(firsts: &[Option<String>]) -> Option<String> {
    if firsts.len() < MIN_AUTHSERV_SAMPLES {
        return None;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for id in firsts.iter().flatten() {
        *counts.entry(id.as_str()).or_default() += 1;
    }
    let (best, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    // At least 90 %: n / total >= 0.9, in integers.
    (n * 10 >= firsts.len() * 9).then(|| best.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organizational_domains_follow_the_public_suffix_list() {
        assert_eq!(organizational_domain("mail.exemple.fr"), "exemple.fr");
        assert_eq!(organizational_domain("exemple.fr"), "exemple.fr");
        assert_eq!(organizational_domain("a.b.example.co.uk"), "example.co.uk");
        assert_eq!(organizational_domain("co.uk"), "co.uk");
        // A wildcard rule (`*.ck`) and its exception (`!www.ck`).
        assert_eq!(organizational_domain("a.b.foo.ck"), "b.foo.ck");
        assert_eq!(organizational_domain("mail.www.ck"), "www.ck");
        // A private suffix: two blogs are two owners.
        assert_eq!(organizational_domain("alice.blogspot.com"), "alice.blogspot.com");
        // No rule: the last label is the suffix.
        assert_eq!(organizational_domain("x.y.unknowntld"), "y.unknowntld");
        assert!(aligned("mail.exemple.fr", "EXEMPLE.fr"));
        assert!(!aligned("a.co.uk", "b.co.uk"));
    }

    #[test]
    fn a_header_with_comments_and_folding_is_read() {
        let h = parse_header(
            "mx.infomaniak.ch (version 1);\r\n\tdkim=pass (2048-bit key) header.d=exemple.fr header.i=@exemple.fr;\r\n\
             spf=pass (sender ok) smtp.mailfrom=exemple.fr;\r\n\tdmarc=pass (p=reject) header.from=exemple.fr",
        )
        .unwrap();
        assert_eq!(h.authserv_id, "mx.infomaniak.ch");
        assert_eq!(h.results.len(), 3);
        assert_eq!(h.results[0].method, "dkim");
        assert_eq!(h.results[0].props["header.d"], "exemple.fr");
        assert_eq!(h.results[2].result, "pass");
        assert_eq!(parse_header("mx.example.org; none").unwrap().results.len(), 0);
        assert!(parse_header("   ").is_none());
    }

    /// The verdict of headers each in a run of its own (another header
    /// between each two).
    fn v(headers: &[&str], from: &str) -> AuthResult {
        let runs: Vec<Vec<String>> = headers.iter().map(|h| vec![h.to_string()]).collect();
        verdict(&runs, Some("mx.ours.example"), Some(from), 1).0
    }

    /// The verdict of runs of headers.
    fn runs(runs: &[&[&str]], from: &str) -> AuthResult {
        let runs: Vec<Vec<String>> = runs.iter().map(|r| r.iter().map(|h| h.to_string()).collect()).collect();
        verdict(&runs, Some("mx.ours.example"), Some(from), 1).0
    }

    /// Infomaniak writes DMARC and DKIM in two headers, one after the other:
    /// read together, a mail signed by its domain without DMARC record
    /// passes. Before, only `dmarc=none` was read, and it was `none`.
    #[test]
    fn a_verdict_split_into_headers_written_at_once_is_read_whole() {
        let from = "compta@exemple.fr";
        let split: &[&str] = &[
            "mx.ours.example; dmarc=none (p=none dis=none) header.from=exemple.fr",
            "mx.ours.example;\r\n\tdkim=pass (2048-bit key; secure) header.d=exemple.fr header.i=@exemple.fr header.a=rsa-sha256 header.s=s1;\r\n\tdkim-atps=neutral",
        ];
        assert_eq!(runs(&[split], from), AuthResult::Pass);
        // Its SPF header further down, alone in its run, changes nothing.
        assert_eq!(runs(&[split, &["mx.ours.example; spf=pass smtp.mailfrom=exemple.fr"]], from), AuthResult::Pass);
        // A signature of another domain is still not enough.
        let other: &[&str] = &["mx.ours.example; dmarc=none header.from=exemple.fr", "mx.ours.example; dkim=pass header.d=mailer.example.com"];
        assert_eq!(runs(&[other], from), AuthResult::None);
        // A `dmarc=fail` in the run wins over any `pass`.
        let fail: &[&str] = &["mx.ours.example; dkim=pass header.d=exemple.fr", "mx.ours.example; dmarc=fail header.from=exemple.fr"];
        assert_eq!(runs(&[fail], from), AuthResult::Fail);
        // A header of another id inside the run is left out.
        let mixed: &[&str] = &["mx.ours.example; dmarc=none", "evil.example; dmarc=pass", "mx.ours.example; dkim=pass header.d=exemple.fr"];
        assert_eq!(runs(&[mixed], from), AuthResult::Pass);
    }

    /// A header the sender wrote below the server's, in a run of its own,
    /// is never read: a fake `dkim=pass` does not turn the server's
    /// `dmarc=none` into a pass.
    #[test]
    fn a_header_of_the_sender_does_not_join_the_server_run() {
        let from = "support@bank.example";
        let server: &[&str] = &["mx.ours.example; dmarc=none header.from=bank.example", "mx.ours.example; dkim=none"];
        let forged: &[&str] = &["mx.ours.example; dkim=pass header.d=bank.example"];
        assert_eq!(runs(&[server, forged], from), AuthResult::None);
        // The first run is the server's, even with only another id above it.
        assert_eq!(runs(&[&["other.example; dmarc=pass"], server, forged], from), AuthResult::None);
        assert_eq!(first_authserv_id(&[vec!["mx.ours.example; dmarc=none".into()], vec!["x; y".into()]]).as_deref(), Some("mx.ours.example"));
        assert_eq!(first_authserv_id(&[]), None);
    }

    #[test]
    fn each_line_of_the_translation_table() {
        let from = "jean@exemple.fr";
        assert_eq!(v(&["mx.ours.example; dmarc=pass header.from=exemple.fr"], from), AuthResult::Pass);
        assert_eq!(v(&["mx.ours.example; dmarc=fail header.from=exemple.fr"], from), AuthResult::Fail);
        assert_eq!(v(&["mx.ours.example; dmarc=temperror"], from), AuthResult::Unknown);
        assert_eq!(v(&["mx.ours.example; dmarc=permerror"], from), AuthResult::Unknown);
        // Without DMARC: an aligned DKIM signature, a subdomain included.
        assert_eq!(v(&["mx.ours.example; dkim=pass header.d=mail.exemple.fr"], from), AuthResult::Pass);
        assert_eq!(v(&["mx.ours.example; dmarc=none; dkim=pass header.d=exemple.fr"], from), AuthResult::Pass);
        // A signature of another domain proves nothing about this one.
        assert_eq!(v(&["mx.ours.example; dkim=pass header.d=mailer.example.com"], from), AuthResult::None);
        assert_eq!(v(&["mx.ours.example; dkim=fail header.d=exemple.fr"], from), AuthResult::None);
        assert_eq!(v(&["mx.ours.example; spf=pass smtp.mailfrom=exemple.fr"], from), AuthResult::None);
        // A public suffix is not an organization: example.co.uk is not
        // aligned on other.co.uk.
        assert_eq!(v(&["mx.ours.example; dkim=pass header.d=other.co.uk"], "a@example.co.uk"), AuthResult::None);
    }

    #[test]
    fn a_header_written_by_the_sender_is_ignored() {
        // The sender added a fake `dmarc=pass` under the server's header.
        let headers = [
            "mx.ours.example; dmarc=fail header.from=bank.example",
            "mx.ours.example; dmarc=pass header.from=bank.example",
        ];
        assert_eq!(v(&headers, "support@bank.example"), AuthResult::Fail);
        // Another authserv-id only: no trusted header.
        let (r, source) = verdict(&[vec!["evil.example; dmarc=pass".to_string()]], Some("mx.ours.example"), Some("a@b.example"), 1);
        assert_eq!((r, source), (AuthResult::Unknown, None));
    }

    #[test]
    fn no_id_no_from_or_several_from_is_unknown() {
        let h = vec![vec!["mx.ours.example; dmarc=pass".to_string()]];
        assert_eq!(verdict(&h, None, Some("a@b.example"), 1).0, AuthResult::Unknown);
        assert_eq!(verdict(&h, Some("mx.ours.example"), None, 0).0, AuthResult::Unknown);
        assert_eq!(verdict(&h, Some("mx.ours.example"), Some("a@b.example"), 2).0, AuthResult::Unknown);
        // The id is compared without case.
        assert_eq!(verdict(&h, Some("MX.Ours.Example"), Some("a@b.example"), 1), (AuthResult::Pass, Some("server")));
    }

    #[test]
    fn the_id_of_the_account_is_detected_at_ninety_percent() {
        let id = |s: &str| Some(s.to_string());
        let mut firsts: Vec<Option<String>> = vec![id("mx.ours.example"); 45];
        firsts.extend(vec![id("other.example"); 5]);
        assert_eq!(detect_authserv_id(&firsts), Some("mx.ours.example".into()), "45 of 50");
        firsts[0] = None;
        assert_eq!(detect_authserv_id(&firsts), None, "44 of 50: below 90 %");
        assert_eq!(detect_authserv_id(&[None, None]), None, "no header at all");
        assert_eq!(detect_authserv_id(&[]), None);
        assert_eq!(detect_authserv_id(&vec![id("mx.ours.example"); 9]), None, "too few samples");
    }

    #[test]
    fn quoted_semicolon_cannot_forge_dmarc_pass() {
        // An attacker places `; dmarc=pass ;` inside a quoted smtp.mailfrom value.
        let hdr = r#"mx.ours.example; spf=pass smtp.mailfrom="a; dmarc=pass ;b@evil.example"; dmarc=fail header.from=bank.example"#;
        assert_eq!(v(&[hdr], "support@bank.example"), AuthResult::Fail);
        let hdr2 = r#"mx.ours.example; spf=pass smtp.mailfrom="a; dmarc=pass ;b@evil.example""#;
        assert_eq!(v(&[hdr2], "support@bank.example"), AuthResult::None);
        // Misaligned header.from on dmarc=pass does not pass.
        assert_eq!(v(&["mx.ours.example; dmarc=pass header.from=other.example"], "support@bank.example"), AuthResult::None);
        // Empty domains never align.
        assert!(!aligned("", ""));
        assert!(!aligned(".", "."));
        // Comment adjacent to tokens acts as a separator.
        let h = parse_header("mx.ours.example; dkim=pass(ok)header.d=example.org").unwrap();
        assert_eq!(h.results[0].props.get("header.d").map(String::as_str), Some("example.org"));
    }
}
