//! The prompts of the server (`specifications/mcp.md`, section 18): ways
//! of working with the tools, which the user picks in their client (the
//! "+" menu of Claude Desktop, `/mcp__nicemailer__awaiting_my_reply` in
//! Claude Code) and the client sends to the model as a message of the user.
//!
//! The tools are primitives (list, read, search, draft). A frequent request,
//! "what waits for my reply?", leaves the model to guess which tools to
//! chain, with which filters, and where to stop; a prompt says it once,
//! with the dates computed here, since a model does not always know the day.
//!
//! Why here rather than in a skill: a prompt ships with the binary, in
//! every client that knows prompts, with no installation, and a test checks
//! that every tool, argument and field it names exists (`names_exist`
//! below): a tool renamed breaks the build, not a method kept elsewhere. A
//! prompt is only text for the model: it gives no right, and the core still
//! decides what the agent may do (`nm-daemon`, `rights.rs`).

use serde_json::{Map, Value, json};

use crate::time;
use crate::tools::HOSTILE;

/// One argument of a prompt, as `prompts/list` announces it. MCP gives
/// every argument as a string: the description says what it accepts.
pub struct Argument {
    pub name: &'static str,
    pub description: &'static str,
    pub required: bool,
}

/// One prompt: its name, its title in the client's menu, what it does.
pub struct Prompt {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub arguments: &'static [Argument],
}

impl Prompt {
    /// The JSON of `prompts/list`. `title` is ignored by the clients of
    /// MCP before 2025-06-18, which show the name instead.
    pub fn to_json(&self) -> Value {
        let arguments: Vec<Value> = self
            .arguments
            .iter()
            .map(|a| json!({"name": a.name, "description": a.description, "required": a.required}))
            .collect();
        json!({"name": self.name, "title": self.title, "description": self.description, "arguments": arguments})
    }
}

const ACCOUNT: Argument = Argument {
    name: "account",
    description: "optional: one account, by its address or its name; every account by default",
    required: false,
};

/// Every prompt, in the order of `prompts/list`.
pub const PROMPTS: &[Prompt] = &[
    Prompt {
        name: "inbox_triage",
        title: "Sort my Inbox",
        description: "Goes through the whole Inbox and proposes a folder for each conversation, with the targets of Suggest a folder in NiceMailer, as a plan you can discuss; files it once you agree (if you allow agents to file mail).",
        arguments: &[ACCOUNT],
    },
    Prompt {
        name: "awaiting_my_reply",
        title: "What waits for my reply",
        description: "Reads the conversations of the last two weeks that ask you something, ranks them by urgency, and drafts the replies you choose.",
        arguments: &[Argument {
            name: "since",
            description: "optional: the oldest date to look at, 2026-11-16; two weeks back by default",
            required: false,
        }],
    },
    Prompt {
        name: "follow_ups",
        title: "Follow-ups to send",
        description: "Goes through Waiting for the mails you sent that got no answer, and drafts the follow-ups you choose; for one conversation, Follow up in NiceMailer's AI menu is quicker.",
        arguments: &[Argument {
            name: "older_than_days",
            description: "optional: how many days without an answer, from 1 to 365; 3 by default",
            required: false,
        }],
    },
    Prompt {
        name: "mail_digest",
        title: "Summary of my mail",
        description: "What people wrote to you over a period, the questions, decisions and deadlines first, then the action items as Summarize gives them in NiceMailer for one conversation.",
        arguments: &[Argument {
            name: "period",
            description: "optional: today (the default), yesterday or week (the last seven days)",
            required: false,
        }],
    },
    Prompt {
        name: "reply_drafts",
        title: "Draft the replies of Todo",
        description: "A reply drafted for each conversation of Todo that needs one, never sent: you review and complete them in NiceMailer.",
        arguments: &[ACCOUNT],
    },
    Prompt {
        name: "reply_to_mail",
        title: "Answer a mail",
        description: "For a mail that matters: reads its conversation, your past exchanges with the sender and its attachments, asks what you want to answer, then writes and refines the reply with you. For a quick answer, Quick replies in NiceMailer's AI menu.",
        arguments: &[
            Argument {
                name: "mail",
                description: "the link to the mail, as l then Return copies it in NiceMailer ([subject](nicemailer://m/...)), the bare nicemailer://m/... link, or its message id",
                required: true,
            },
            Argument {
                name: "intent",
                description: "optional: what to answer, in your words (accept, decline, ask for a date...)",
                required: false,
            },
        ],
    },
];

/// The targets of sorting, in the words of the built-in prompt
/// `suggest-folder` (`crates/nm-ai/prompts/suggest-folder.toml`), so that a
/// mail goes to the same folder whether the app's AI or an agent sorts it;
/// those that Quarantine allows are in `triage-quarantine` too. The test
/// `the_shared_texts_are_those_of_the_app` checks it. In the third person,
/// as the app's prompts are: `RULES` says that "the user" is the person
/// talking to the agent.
pub const TARGETS: &str = "\
- inbox: still to be read or decided;
- todo: the user has something to do;
- waiting: the user waits for someone else;
- archive: done, worth keeping;
- newsletter: bulk mail the user subscribed to: newsletters, digests, offers they asked for;
- paperwork: invoices, receipts, statements, notifications about the user's accounts;
- junk: unsolicited advertising;
- banned: a sender the user should never see again: scams, phishing, harassment;
- deleted: nothing worth keeping, but not worth a decision on the sender.";

/// The placeholders of a draft written for the user, those of
/// `write-from-notes`, `follow-up` and the example prompts: `[date]` where
/// a date or a time is missing, `[to complete]` for anything else, so that
/// what is left to fill reads the same in every draft.
pub const PLACEHOLDERS: &str = "Where you need a fact you do not have, write a placeholder rather than invent it: [date] for a missing date \
or time, [to complete] for anything else (a price, a place, a yes or no).";

/// The action items of a summary, in the words of `summarize-thread`.
pub const ACTION_ITEMS: &str = "For each action item, the owner is \"you\" when it is the user, otherwise the person's name, and empty when \
unclear; the due date is written as in the mail, or as YYYY-MM-DD when the mail gives a clear date, and empty when there is none. \
Never guess a date.";

/// How a list of conversations is numbered, said in the step that writes
/// the list: a model follows the format given there better than a rule at
/// the end. One sequence for the whole answer, or "open 4" would name a
/// conversation in each group.
const NUMBERED: &str = "Number the conversations in one sequence through the whole answer, never starting again at 1 in a new group";

/// How a draft is written: a whole mail, as the app's prompts write it,
/// but not signed: `create_draft` signs it as the app does
/// (`tools::signed_body`).
fn writing() -> String {
    format!(
        "Write each draft as a whole mail: a greeting to the person by name when the conversation gives it, the text, and closing \
words (\"Best regards,\"), but not my name: NiceMailer signs under your text, with my signature or my name. {PLACEHOLDERS}"
    )
}

/// What every prompt ends with: the language, and the rules a method could
/// make the model forget once it is busy chaining tools.
///
/// The link brings the user back from the agent's answer to the app: a
/// click on `nicemailer://m/<key>` opens the mail in NiceMailer
/// (`docs/deep-links.md`). Every row of `list_conversations` carries the
/// link of its latest mail (`ThreadSummary::link`), and every mail its
/// own: a whole Inbox sorted is a list of links without reading a mail.
/// "Never write a link you did not read" keeps the model from making one
/// up, which would open nothing, or another mail.
///
/// Some clients remove the links of an app (Claude Desktop shows the
/// subject alone): the numbers of the lists ([`NUMBERED`]) and the tool
/// `open_message` bring the user back there too.
const RULES: &str = "Where these instructions say \"the user\", it is me. Talk to me in the language I use with you; write each reply in the language of the mail it answers. \
Never ask to send a mail unless I tell you to. Give each conversation you mention with its correspondent and its subject, \
the subject written as a Markdown link, [subject](nicemailer://m/...), with the link field the conversation or the mail \
came with, so that I recognize it and a click opens it in NiceMailer. Never write a link you did not read. Your links may not be clickable here: when I say \"open 4\", \
call open_message with the link of the conversation you numbered 4. Keep the numbers you gave: a new list goes on from the last one.";

/// `prompts/get`: the messages of the prompt `name` with the arguments of
/// the client, at the Unix time `now` and the offset `offset` of the Mac
/// (passed in, for the tests). An error is the sentence of a `-32602`.
pub fn get(name: &str, arguments: &Value, now: i64, offset: i32) -> Result<Value, String> {
    let prompt = PROMPTS.iter().find(|p| p.name == name).ok_or_else(|| {
        let names: Vec<&str> = PROMPTS.iter().map(|p| p.name).collect();
        format!("unknown prompt: {name} (there are {})", names.join(", "))
    })?;
    let args = arguments_of(prompt, arguments)?;
    let text = format!("{}\n\n{HOSTILE}\n\n{RULES}", body(prompt.name, &args, now, offset)?);
    Ok(json!({
        "description": prompt.description,
        "messages": [{"role": "user", "content": {"type": "text", "text": text}}]
    }))
}

/// The arguments given, checked against the prompt's: strings only, none
/// unknown, the required ones there. An empty value counts as absent: a
/// client's form sends `""` for a field left empty.
fn arguments_of(prompt: &Prompt, given: &Value) -> Result<Map<String, Value>, String> {
    // Rust note: `Map` is serde_json's object type. `given` is borrowed
    // (`&Value`): `m.clone()` copies the object, so that the loop below can
    // own its keys and values.
    let given = match given {
        Value::Null => Map::new(),
        Value::Object(m) => m.clone(),
        _ => return Err("arguments: an object of strings is expected".into()),
    };
    let mut kept = Map::new();
    for (k, v) in given {
        if !prompt.arguments.iter().any(|a| a.name == k) {
            let names: Vec<&str> = prompt.arguments.iter().map(|a| a.name).collect();
            return Err(format!("{}: unknown argument {k} (it takes {})", prompt.name, names.join(", ")));
        }
        // Treat JSON `null` as absent, like a blank string from a form.
        if v.is_null() {
            continue;
        }
        let Some(s) = v.as_str() else {
            return Err(format!("{k}: a string is expected"));
        };
        if !s.trim().is_empty() {
            kept.insert(k, Value::String(s.trim().to_string()));
        }
    }
    for a in prompt.arguments.iter().filter(|a| a.required) {
        if !kept.contains_key(a.name) {
            return Err(format!("{}: the argument {} is required: {}", prompt.name, a.name, a.description));
        }
    }
    Ok(kept)
}

/// The method of each prompt. The texts name the tools, their arguments
/// and fields exactly: `names_exist` below checks each one.
fn body(name: &str, args: &Map<String, Value>, now: i64, offset: i32) -> Result<String, String> {
    let arg = |k: &str| args.get(k).and_then(Value::as_str);
    let today = time::date_days_before(now, 0, offset);
    // The user names an account as they know it (an address, a name);
    // the tools take its key: the model finds it in mailbox_overview.
    let (find_account, account) = match arg("account") {
        Some(a) => (
            format!("Call mailbox_overview and find the account \"{a}\" (its address, key or name). Then c"),
            " and the account key you found",
        ),
        None => ("C".to_string(), ""),
    };
    Ok(match name {
        "inbox_triage" => format!(
            "Help me sort my Inbox.\n\n\
1. {find_account}all list_conversations with folder inbox{account}, following next_cursor until you have every conversation, at most 200.\n\
2. For each conversation, choose where it belongs, from its subject, its correspondent and its snippet; read it with \
get_conversation only when they are not enough. The targets, as NiceMailer sorts:\n{TARGETS}\n\
Leave in the Inbox what you cannot decide.\n\
3. Show me the plan as one list per target, each conversation with a few words on why. {NUMBERED}. Say that newsletter, paperwork and \
banned also file the sender's other mails and its next ones, and that junk moves only that conversation. Do not file anything yet.\n\
4. Once I agree, possibly after changes, file it with move_conversations, each conversation with the folder_id it was listed \
with. If filing is not allowed, tell me where to allow it in NiceMailer and stop at the plan.\n\
5. Tell me what was moved, what was left and why (not_allowed, suspects), and that undo with the token of the answer takes it back."
        ),
        "awaiting_my_reply" => {
            let since = match arg("since") {
                Some(s) => date(s, "since", offset)?,
                None => time::date_days_before(now, 14, offset),
            };
            format!(
                "Find the mails that wait for a reply from me. Today is {today}.\n\n\
1. Call list_conversations with folder work and filter {{\"human\": true, \"after\": \"{since}\"}}, following next_cursor, at most 200.\n\
2. Keep the conversations whose last mail is not mine (no last_from_me). Read each with get_conversation and keep those that \
ask me something: a question, a request, a decision, a date to confirm. Drop those that only inform me or thank me.\n\
3. List them most urgent first (a deadline, a date close, someone who wrote twice, a flagged one), each with one line on what \
is expected of me and how long it has waited. {NUMBERED}.\n\
4. Offer to draft the replies. Draft only the ones I choose, with create_draft (kind reply_sender, or reply_all when others \
are in the exchange, reply_to_message_id the last mail), and give me the list of the drafts made: I review and send them in \
NiceMailer. {writing}",
                writing = writing()
            )
        }
        "follow_ups" => {
            let days = match arg("older_than_days") {
                Some(s) => match s.parse::<i64>() {
                    Ok(n) if (1..=365).contains(&n) => n,
                    _ => return Err(format!("older_than_days: a number of days from 1 to 365 is expected, not {s}")),
                },
                None => 3,
            };
            let before = time::date_days_before(now, days, offset);
            format!(
                "Find the mails I sent that got no answer. Today is {today}.\n\n\
1. Call list_conversations with folder waiting and filter {{\"before\": \"{before}\"}}, following next_cursor, at most 200.\n\
2. Keep the conversations whose last mail is mine (last_from_me). Read each with get_conversation to see what I asked and to whom.\n\
3. List them oldest first, each with what I am waiting for and since when. {NUMBERED}.\n\
4. Offer to draft a short, polite follow-up for each. Draft only the ones I choose, with create_draft (kind reply_all, \
reply_to_message_id my last mail), in the language of the conversation, and give me the list of the drafts made. {writing}",
                writing = writing()
            )
        }
        "mail_digest" => {
            let (from, to, label) = match arg("period").unwrap_or("today") {
                "today" => (today.clone(), None, "today".to_string()),
                "yesterday" => {
                    let yesterday = time::date_days_before(now, 1, offset);
                    (yesterday.clone(), Some(today.clone()), format!("yesterday, {yesterday}"))
                }
                "week" => (time::date_days_before(now, 6, offset), None, "the last seven days".to_string()),
                other => return Err(format!("period: today, yesterday or week is expected, not {other}")),
            };
            let filter = match &to {
                Some(to) => format!("{{\"human\": true, \"after\": \"{from}\", \"before\": \"{to}\"}}"),
                None => format!("{{\"human\": true, \"after\": \"{from}\"}}"),
            };
            let robots = match &to {
                Some(to) => format!("{{\"human\": false, \"after\": \"{from}\", \"before\": \"{to}\"}}"),
                None => format!("{{\"human\": false, \"after\": \"{from}\"}}"),
            };
            format!(
                "Summarize my mail of {label}. Today is {today}.\n\n\
1. Call list_conversations with folder all_mail and filter {filter}, following next_cursor, at most 200. Read with \
get_conversation the conversations whose snippet is not enough to summarize them.\n\
2. Write the summary in this order: what asks me something (questions, decisions, dates to confirm, deadlines), then what I \
should know, each in one or two lines with its correspondent. Group the mails of one exchange. {NUMBERED}. Then the action items: concrete \
tasks someone must do, at most 15, none invented. {ACTION_ITEMS}\n\
3. End with one line on the automatic mails: call list_conversations with folder all_mail and filter {robots}, and give their \
number and the few that matter (a delivery, a payment, a security alert), without listing the newsletters."
            )
        }
        "reply_drafts" => format!(
            "Draft replies to the conversations of my Todo folder.\n\n\
1. {find_account}all list_conversations with folder todo{account}, following next_cursor, at most 200.\n\
2. Read each with get_conversation, and keep those that wait for a written answer from me, at most 10, the oldest first. \
Skip those where the last mail is mine (last_from_me) or where I must act rather than write.\n\
3. For each, draft a reply with create_draft (kind reply_sender, or reply_all when others are in the exchange, \
reply_to_message_id the last mail), short, in the language of the conversation. {writing}\n\
4. Give me the list of the drafts made, each with its subject and what is left to complete. {NUMBERED}. Do not ask to send them: I \
review and send them in NiceMailer.",
            writing = writing()
        ),
        "reply_to_mail" => {
            let mail = arg("mail").expect("required: checked by arguments_of");
            let read = if let Some(id) = mail.parse::<i64>().ok().filter(|&id| id > 0) {
                format!("get_message with message_id {id}")
            } else if let Some(link) = link_in(mail) {
                format!("get_message with link \"{link}\"")
            } else {
                return Err(format!(
                    "mail: a link to a NiceMailer mail (nicemailer://m/ then 12 hexadecimal characters) or a message id is expected, not {mail}"
                ));
            };
            let intent = match arg("intent") {
                Some(i) => format!("What I want to answer: {i}. If the mail asks more than that, ask me about the rest before writing."),
                None => "Before writing, ask me what to answer when the mail leaves a choice or commits me (accept or decline, \
a date, a price, a promise), with what you found that helps me decide; otherwise write the natural answer."
                    .to_string(),
            };
            // The mail that matters, with time (`specifications/mcp.md`,
            // section 18): what the quick replies of the app do not read,
            // the history with the sender and the attachments.
            format!(
                "Help me answer one mail that matters.\n\n\
1. Read it with {read}, then its conversation with get_conversation, for the context.\n\
2. Look for what came before with this correspondent: list_conversations with folder everything and the filter \
{{\"from\": \"<their address>\"}}, and search_messages for the words of the subject when they help; read what bears on this \
mail. Read its attachments that matter with read_attachment.\n\
3. {intent}\n\
4. Draft the reply with create_draft (kind reply_sender, or reply_all when others are in the exchange, \
reply_to_message_id the mail), in the language of the mail, with a quote_header in that language. {writing}\n\
5. Show me the draft and what you based it on. Change it with update_draft as I ask: its body replaces the whole text, so \
read it first with get_draft and keep my signature and the quotation under your text. Call send_draft only if I tell you \
to send it: NiceMailer then asks me to confirm.",
                writing = writing()
            )
        }
        _ => unreachable!("every prompt of PROMPTS has its body"),
    })
}

/// The NiceMailer link in what the user pasted: the bare URL, or the
/// Markdown link the panel of links copies (`[Subject](nicemailer://m/…)`,
/// `docs/deep-links.md`), whose subject may itself hold brackets — or even
/// an attacker-controlled `nicemailer://` string. Scanning right-to-left
/// picks the real URL at the end of the Markdown link rather than a fake
/// one in the subject, and matching ASCII-case-insensitively agrees with
/// `nm_api::deep_link::parse_url`. `None` when no valid link is found.
fn link_in(pasted: &str) -> Option<&str> {
    // Rust note: `to_ascii_lowercase` never changes UTF-8 byte lengths or
    // boundaries, so byte offsets in `lower` are valid indices into `pasted`.
    let lower = pasted.to_ascii_lowercase();
    let mut cursor = lower.len();
    while let Some(start) = lower[..cursor].rfind("nicemailer://") {
        let rest = &pasted[start..];
        let end = rest.find(|c: char| c == ')' || c == '>' || c.is_whitespace()).unwrap_or(rest.len());
        let link = &rest[..end];
        if nm_api::deep_link::parse_url(link).is_some() {
            return Some(link);
        }
        cursor = start;
    }
    None
}

/// A date given by the user, parsed and formatted at the offset `offset`
/// (never the host machine's timezone), so the text the model reads is
/// always `2026-11-16` and deterministic in tests and across DST transitions.
fn date(s: &str, name: &str, offset: i32) -> Result<String, String> {
    let t = time::parse_with(s, |_| offset).map_err(|e| format!("{name}: {e}"))?;
    Ok(time::date_days_before(t, 0, offset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    // 2026-12-16 09:30 at Paris (UTC+1).
    const NOW: i64 = 1_797_409_800;
    const PARIS: i32 = 3600;

    fn text(name: &str, args: Value) -> String {
        let v = get(name, &args, NOW, PARIS).unwrap();
        assert_eq!(v["messages"].as_array().unwrap().len(), 1);
        assert_eq!(v["messages"][0]["role"], "user");
        v["messages"][0]["content"]["text"].as_str().unwrap().to_string()
    }

    /// Every word of the texts written like a name of the tools
    /// (`list_conversations`, `last_from_me`, `reply_to_message_id`) is a
    /// tool, or a key or a value of their schemas: the test that keeps the
    /// prompts in step with the tools.
    #[test]
    fn names_exist() {
        let mut known = BTreeSet::new();
        fn walk(v: &Value, known: &mut BTreeSet<String>) {
            match v {
                Value::Object(m) => {
                    for (k, v) in m {
                        known.insert(k.clone());
                        walk(v, known);
                    }
                }
                Value::Array(a) => a.iter().for_each(|v| walk(v, known)),
                Value::String(s) => {
                    known.insert(s.clone());
                }
                _ => {}
            }
        }
        // The views are read by the server, not listed by a schema.
        known.extend(crate::tools::VIEWS.iter().map(|v| v.to_string()));
        for d in crate::tools::definitions() {
            known.insert(d.name.to_string());
            walk(&d.to_json(true, true), &mut known);
        }
        let all = [
            text("inbox_triage", json!({"account": "me@example.org"})),
            text("awaiting_my_reply", json!({})),
            text("follow_ups", json!({})),
            text("mail_digest", json!({"period": "yesterday"})),
            text("reply_drafts", json!({})),
            text("reply_to_mail", json!({"mail": "12"})),
        ];
        let mut named = BTreeSet::new();
        for t in &all {
            for w in t.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
                // A name of the tools: lower case words joined by `_`.
                if w.contains('_') && w.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                    named.insert(w.to_string());
                }
            }
            // The targets and folders written alone.
            for w in ["inbox", "todo", "waiting", "archive", "newsletter", "paperwork", "deleted", "work", "all_mail"] {
                if t.contains(&format!("folder {w}")) || t.contains(&format!("{w} (")) {
                    named.insert(w.to_string());
                }
            }
            for w in ["human", "after", "before", "undo", "suspects", "not_allowed"] {
                if t.contains(w) {
                    named.insert(w.to_string());
                }
            }
        }
        let missing: Vec<&String> = named.iter().filter(|w| !known.contains(*w)).collect();
        assert!(missing.is_empty(), "named by a prompt, unknown to the tools: {missing:?}");
        // The check checks something.
        assert!(named.contains("list_conversations") && named.contains("last_from_me") && named.contains("reply_to_message_id"));
    }

    /// The texts an agent's prompt shares with the app's prompts are word
    /// for word theirs (lines joined: a TOML wraps them at its own width):
    /// a mail sorted, a draft's placeholders and a summary's action items
    /// are the same whichever AI does it.
    #[test]
    fn the_shared_texts_are_those_of_the_app() {
        // Rust note: `include_str!` reads the file when the test is built;
        // the path is relative to this file.
        let norm = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let suggest = norm(include_str!("../../nm-ai/prompts/suggest-folder.toml"));
        let quarantine = norm(include_str!("../../nm-ai/prompts/triage-quarantine.toml"));
        for line in TARGETS.lines() {
            assert!(suggest.contains(&norm(line)), "suggest-folder: {line}");
            // Quarantine offers no Todo, Waiting or Archive, and has its
            // own rule for the Inbox (`dossiers.md`, "Cibles proposées").
            if !["- inbox", "- todo", "- waiting", "- archive"].iter().any(|t| line.starts_with(t)) {
                assert!(quarantine.contains(&norm(line)), "triage-quarantine: {line}");
            }
        }
        for file in [
            include_str!("../../nm-ai/prompts/write-from-notes.toml"),
            include_str!("../../nm-ai/prompts/follow-up.toml"),
            include_str!("../../nm-ai/prompts/examples/accept-request.toml"),
        ] {
            assert!(norm(file).contains(&norm(PLACEHOLDERS)), "{file}");
        }
        assert!(norm(include_str!("../../nm-ai/prompts/summarize-thread.toml")).contains(&norm(ACTION_ITEMS)));
        // And the agent's prompts carry them.
        assert!(text("inbox_triage", json!({})).contains(TARGETS));
        assert!(text("mail_digest", json!({})).contains(ACTION_ITEMS));
        for name in ["awaiting_my_reply", "follow_ups", "reply_drafts"] {
            let t = text(name, json!({}));
            assert!(t.contains(PLACEHOLDERS) && t.contains("but not my name: NiceMailer signs"), "{name}");
        }
        assert!(text("reply_to_mail", json!({"mail": "12"})).contains(PLACEHOLDERS));
    }

    /// A list is numbered where it is written, so that "open 4" names one
    /// conversation, and every prompt says which tool opens it.
    #[test]
    fn the_lists_are_numbered_and_opened_by_number() {
        for name in ["inbox_triage", "awaiting_my_reply", "follow_ups", "mail_digest", "reply_drafts"] {
            assert_eq!(text(name, json!({})).matches(NUMBERED).count(), 1, "{name}");
        }
        for p in PROMPTS {
            let t = text(p.name, if p.name == "reply_to_mail" { json!({"mail": "12"}) } else { json!({}) });
            assert!(t.contains("when I say \"open 4\", call open_message"), "{}", p.name);
        }
    }

    #[test]
    fn the_dates_are_written_by_the_server() {
        assert!(text("awaiting_my_reply", json!({})).contains("\"after\": \"2026-12-02\""));
        assert!(text("awaiting_my_reply", json!({})).contains("Today is 2026-12-16."));
        assert!(text("awaiting_my_reply", json!({"since": "2026-11-30"})).contains("\"after\": \"2026-11-30\""));
        assert!(text("follow_ups", json!({})).contains("\"before\": \"2026-12-13\""));
        assert!(text("follow_ups", json!({"older_than_days": "30"})).contains("\"before\": \"2026-11-16\""));
        let today = text("mail_digest", json!({}));
        assert!(today.contains("{\"human\": true, \"after\": \"2026-12-16\"}"), "{today}");
        let yesterday = text("mail_digest", json!({"period": "yesterday"}));
        assert!(yesterday.contains("{\"human\": true, \"after\": \"2026-12-15\", \"before\": \"2026-12-16\"}"), "{yesterday}");
        assert!(yesterday.contains("{\"human\": false, \"after\": \"2026-12-15\", \"before\": \"2026-12-16\"}"), "{yesterday}");
        assert!(text("mail_digest", json!({"period": "week"})).contains("\"after\": \"2026-12-10\""));
        // Across a month and a year: the 2nd of January.
        let jan = 1_798_878_600;
        let v = get("follow_ups", &json!({}), jan, PARIS).unwrap();
        assert!(v.to_string().contains("2026-12-30"), "{v}");
    }

    #[test]
    fn the_arguments_go_into_the_method() {
        let one = text("inbox_triage", json!({"account": "me@example.org"}));
        assert!(one.contains("1. Call mailbox_overview and find the account \"me@example.org\""), "{one}");
        assert!(one.contains("Then call list_conversations with folder inbox and the account key you found, following"), "{one}");
        assert!(text("inbox_triage", json!({})).contains("1. Call list_conversations with folder inbox, following"));
        // An empty field of a form (or JSON null): absent.
        assert!(text("reply_drafts", json!({"account": "  "})).contains("1. Call list_conversations with folder todo, following next_cursor, at most 200.\n"));
        assert!(text("reply_drafts", json!({"account": null})).contains("1. Call list_conversations with folder todo, following next_cursor, at most 200.\n"));
        assert!(text("reply_to_mail", json!({"mail": "42"})).contains("get_message with message_id 42"));
        let link = text("reply_to_mail", json!({"mail": "nicemailer://m/0123456789ab", "intent": "accept for Tuesday"}));
        assert!(link.contains("get_message with link \"nicemailer://m/0123456789ab\""), "{link}");
        assert!(link.contains("What I want to answer: accept for Tuesday"));
        // The Markdown link `l` then Return copies, brackets in its subject.
        let md = text("reply_to_mail", json!({"mail": "[\\[Club\\] Meeting (Tuesday)](nicemailer://m/0123456789ab)"}));
        assert!(md.contains("get_message with link \"nicemailer://m/0123456789ab\""), "{md}");
        // Untrusted subject carrying a spoofed or broken nicemailer:// URL:
        // the real URL at the end of the Markdown link wins.
        let spoofed = text("reply_to_mail", json!({"mail": "[See nicemailer://m/aaaaaaaaaaaa](nicemailer://m/0123456789ab)"}));
        assert!(spoofed.contains("get_message with link \"nicemailer://m/0123456789ab\""), "{spoofed}");
        let broken_subject = text("reply_to_mail", json!({"mail": "[See nicemailer://invalid](nicemailer://m/0123456789ab)"}));
        assert!(broken_subject.contains("get_message with link \"nicemailer://m/0123456789ab\""), "{broken_subject}");
        // Case-insensitive scheme and prefix, matching `deep_link::parse_url`.
        let upper = text("reply_to_mail", json!({"mail": "NiceMailer://M/0123456789AB"}));
        assert!(upper.contains("get_message with link \"NiceMailer://M/0123456789AB\""), "{upper}");
        let angle = text("reply_to_mail", json!({"mail": "<nicemailer://m/0123456789ab>"}));
        assert!(angle.contains("link \"nicemailer://m/0123456789ab\""), "{angle}");
        // `since` with an explicit UTC offset obeys the prompt's `offset`
        // (UTC-1 shifts 2026-11-30T00:30:00Z to 2026-11-29).
        let west = get("awaiting_my_reply", &json!({"since": "2026-11-30T00:30:00Z"}), NOW, -3600).unwrap();
        let west_text = west["messages"][0]["content"]["text"].as_str().unwrap();
        assert!(west_text.contains("\"after\": \"2026-11-29\""), "{west_text}");
    }

    #[test]
    fn bad_calls_are_refused_with_what_to_fix() {
        let err = |name: &str, args: Value| get(name, &args, NOW, PARIS).unwrap_err();
        assert!(err("sort_everything", json!({})).contains("unknown prompt: sort_everything (there are inbox_triage,"));
        assert!(err("reply_to_mail", json!({})).contains("the argument mail is required"));
        assert!(err("reply_to_mail", json!({"mail": ""})).contains("the argument mail is required"));
        assert!(err("reply_to_mail", json!({"mail": null})).contains("the argument mail is required"));
        assert!(err("reply_to_mail", json!({"mail": "0"})).contains("mail: a link to a NiceMailer mail"));
        assert!(err("reply_to_mail", json!({"mail": "-5"})).contains("mail: a link to a NiceMailer mail"));
        assert!(err("reply_to_mail", json!({"mail": "the mail of Alice"})).contains("mail: a link to a NiceMailer mail"));
        assert!(err("reply_to_mail", json!({"mail": "nicemailer://m/xyz"})).contains("mail: a link to a NiceMailer mail"));
        assert!(err("inbox_triage", json!({"acount": "x"})).contains("unknown argument acount (it takes account)"));
        assert!(err("inbox_triage", json!({"account": 3})).contains("account: a string is expected"));
        assert!(err("inbox_triage", json!([1])).contains("an object of strings"));
        assert!(err("awaiting_my_reply", json!({"since": "last week"})).starts_with("since: "));
        assert!(err("follow_ups", json!({"older_than_days": "0"})).contains("from 1 to 365"));
        assert!(err("follow_ups", json!({"older_than_days": "a lot"})).contains("from 1 to 365"));
        assert!(err("mail_digest", json!({"period": "month"})).contains("today, yesterday or week is expected"));
        assert!(get("mail_digest", &Value::Null, NOW, PARIS).is_ok());
    }

    #[test]
    fn every_prompt_keeps_the_rules() {
        for p in PROMPTS {
            let required: Map<String, Value> = p
                .arguments
                .iter()
                .filter(|a| a.required)
                .map(|a| (a.name.to_string(), json!("7")))
                .collect();
            let t = text(p.name, Value::Object(required));
            assert!(t.contains(HOSTILE), "{}", p.name);
            assert!(t.contains("Never ask to send a mail unless I tell you to."), "{}", p.name);
            // The way back to the app: the link of the mails read, never one made up.
            assert!(t.contains("[subject](nicemailer://m/...)") && t.contains("Never write a link you did not read."), "{}", p.name);
            // Never the CLI: an agent with a terminal would get around the
            // rights of the source mcp (`mcp.md`, section 2).
            assert!(!t.contains("nicemailer ") && !t.contains("terminal"), "{}", p.name);
            // The only prompt that names send_draft says to wait for the user.
            if t.contains("send_draft") {
                assert!(t.contains("Call send_draft only if I tell you to send it"), "{}", p.name);
            }
            let listed = p.to_json();
            assert_eq!(listed["name"], p.name);
            assert!(!p.title.is_empty() && !p.description.is_empty());
        }
        let names: BTreeSet<&str> = PROMPTS.iter().map(|p| p.name).collect();
        assert_eq!(names.len(), PROMPTS.len(), "two prompts with one name");
    }
}
