//! The reply screen (section 8.5): its state and the pure rules around it —
//! the fields and their order, the quote header written by the client, the
//! commit of a typed line into addresses (`parse_addresses`), the
//! suggestions, the choice of the filing after sending. Everything that
//! touches the core goes through `Effect::Call` from `state`; the editor
//! and the draft files are the loop's business (`Effect::EditFile`,
//! `Input::EditorDone`).

use std::collections::HashSet;

use nm_api::{AddressView, AfterSend, DraftKind, DraftView, SenderView};

/// The fields of the reply screen, in `tab` order (reponse.md, section 6:
/// From, To, Cc, Cci when shown, Subject, body). `After`, the filing after
/// sending, is a field of the terminal: Enter on it chooses the filing,
/// which `alt-shift-enter` does in a terminal with the kitty protocol — in
/// one without, that key arrives as `alt-enter` and sends (section 6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeField {
    From,
    To,
    Cc,
    Bcc,
    Subject,
    After,
    Body,
}

impl ComposeField {
    pub fn label(self) -> &'static str {
        match self {
            ComposeField::From => "From",
            ComposeField::To => "To",
            ComposeField::Cc => "Cc",
            ComposeField::Bcc => "Bcc",
            ComposeField::Subject => "Subject",
            ComposeField::After => "After",
            ComposeField::Body => "Body",
        }
    }
    pub fn is_address(self) -> bool {
        matches!(self, ComposeField::To | ComposeField::Cc | ComposeField::Bcc)
    }
    /// The fields in `tab` order; Bcc only when it is shown.
    fn order(show_bcc: bool) -> Vec<ComposeField> {
        let mut v = vec![ComposeField::From, ComposeField::To, ComposeField::Cc];
        if show_bcc {
            v.push(ComposeField::Bcc);
        }
        v.extend([ComposeField::Subject, ComposeField::After, ComposeField::Body]);
        v
    }

    /// The next field, in a loop.
    pub fn next(self, show_bcc: bool) -> ComposeField {
        let v = Self::order(show_bcc);
        let i = v.iter().position(|f| *f == self).unwrap_or(0);
        v[(i + 1) % v.len()]
    }

    /// The previous field, in a loop.
    pub fn prev(self, show_bcc: bool) -> ComposeField {
        let v = Self::order(show_bcc);
        let i = v.iter().position(|f| *f == self).unwrap_or(0);
        v[(i + v.len() - 1) % v.len()]
    }
}

/// The reply screen: the draft as the core gives it, plus what is being
/// typed in each line (the committed addresses, and the text not yet an
/// address).
#[derive(Debug, Clone, PartialEq)]
pub struct ComposeState {
    pub kind: DraftKind,
    /// The message answered or forwarded (absent for a new mail).
    pub reply_to: Option<i64>,
    /// The proposal (`id` 0) or the draft itself.
    pub draft: DraftView,
    pub field: ComposeField,
    pub to: Vec<AddressView>,
    pub to_text: String,
    pub cc: Vec<AddressView>,
    pub cc_text: String,
    pub bcc: Vec<AddressView>,
    pub bcc_text: String,
    pub show_bcc: bool,
    pub subject: String,
    pub from: AddressView,
    /// The account id paired with `from`, so two accounts sharing one email
    /// address stay distinct.
    pub from_account_id: i64,
    /// The addresses the mail can be sent from, for `alt-f`.
    pub senders: Vec<SenderView>,
    /// The last body known (saved or proposed).
    pub body: String,
    /// The file the editor edits, while the editor runs.
    pub body_file: Option<String>,
    /// The choice of filing after sending, once made with alt-shift-enter.
    pub after_send: Option<AfterSend>,
    /// The suggestions under the active address line.
    pub suggestions: Vec<AddressView>,
    pub sugg_selected: usize,
    pub sugg_field: Option<ComposeField>,
    /// The quote header sent with `prepare_draft` (kept to recreate the
    /// draft after an abandon).
    pub quote_header: String,
    /// The cursor in the line of the active field (the subject, or the text
    /// typed in a recipient line), in characters (`line.rs`).
    pub cursor: usize,
    /// A send is being handed to the core (`send_draft`, or the save or
    /// the address commit before it): the screen's keys wait for the answer
    /// — Esc then would close a draft that is leaving.
    pub sending: bool,
    /// True while a `create_draft` or `update_draft` is in flight so further
    /// writes serialize behind its new `revision` instead of causing false
    /// `REVISION_CONFLICT` errors.
    pub save_in_flight: bool,
    /// Set when headers or body changed while `save_in_flight` was true:
    /// flushed as soon as the in-flight write answers.
    pub pending_save: bool,
    /// Queued send once an in-flight write answers.
    pub pending_send: Option<Option<AfterSend>>,
    /// Queued close once an in-flight write answers.
    pub pending_close: bool,
    /// The core refused a save because the draft changed elsewhere
    /// (`brouillons.md`, section 8): the local file is kept.
    pub conflict: bool,
}

impl ComposeState {
    /// From the core's draft: the committed fields, the body, the sender.
    pub fn from_draft(draft: DraftView, kind: DraftKind, reply_to: Option<i64>, quote_header: String, senders: Vec<SenderView>) -> ComposeState {
        let from = draft.from.clone();
        let from_account_id = draft.send_account_id;
        ComposeState {
            kind,
            reply_to,
            subject: draft.subject.clone(),
            to: draft.to.clone(),
            to_text: String::new(),
            cc: draft.cc.clone(),
            cc_text: String::new(),
            bcc: draft.bcc.clone(),
            bcc_text: String::new(),
            show_bcc: !draft.bcc.is_empty(),
            from,
            from_account_id,
            senders,
            body: draft.body.clone(),
            body_file: None,
            after_send: draft.after_send,
            suggestions: Vec::new(),
            sugg_selected: 0,
            sugg_field: None,
            quote_header,
            draft,
            field: ComposeField::Body,
            cursor: 0,
            sending: false,
            save_in_flight: false,
            pending_save: false,
            pending_send: None,
            pending_close: false,
            conflict: false,
        }
    }

    /// Moves to `field`, the cursor at the end of its line.
    pub fn focus(&mut self, field: ComposeField) {
        self.field = field;
        self.cursor = crate::line::len(self.field_text());
    }

    /// The text of the active line: the subject, or what is typed in a
    /// recipient line (empty for the other fields).
    pub fn field_text(&self) -> &str {
        match self.field {
            ComposeField::Subject => &self.subject,
            f if f.is_address() => self.line(f).1,
            _ => "",
        }
    }

    /// The address line of a field: committed addresses and pending text.
    pub fn line(&self, field: ComposeField) -> (&[AddressView], &str) {
        match field {
            ComposeField::To => (&self.to, &self.to_text),
            ComposeField::Cc => (&self.cc, &self.cc_text),
            ComposeField::Bcc => (&self.bcc, &self.bcc_text),
            _ => (&[], ""),
        }
    }

    pub fn line_mut(&mut self, field: ComposeField) -> Option<(&mut Vec<AddressView>, &mut String)> {
        match field {
            ComposeField::To => Some((&mut self.to, &mut self.to_text)),
            ComposeField::Cc => Some((&mut self.cc, &mut self.cc_text)),
            ComposeField::Bcc => Some((&mut self.bcc, &mut self.bcc_text)),
            _ => None,
        }
    }

    /// Whether an address is already a recipient in any line ("Une adresse
    /// n'est qu'à un endroit", reponse.md, section 6).
    pub fn is_recipient(&self, addr: &str) -> bool {
        let a = addr.trim().to_lowercase();
        self.to.iter().chain(&self.cc).chain(&self.bcc).any(|r| r.addr.trim().to_lowercase() == a)
    }

    /// Commits the addresses `parse_addresses` understood into the field's
    /// line, skipping duplicates both across existing lines and within the
    /// incoming batch; returns the invalid pieces, which stay in the line
    /// (reponse.md, section 6). When `sent_text` is provided and the user has
    /// typed more characters while `parse_addresses` was in flight, only the
    /// sent prefix is replaced so newly typed characters are never erased.
    pub fn commit_addresses(&mut self, field: ComposeField, addresses: Vec<AddressView>, invalid: Vec<String>) -> Vec<String> {
        self.commit_addresses_guarded(field, addresses, invalid, None)
    }

    pub fn commit_addresses_guarded(
        &mut self,
        field: ComposeField,
        addresses: Vec<AddressView>,
        invalid: Vec<String>,
        sent_text: Option<&str>,
    ) -> Vec<String> {
        let mut seen: HashSet<String> = self
            .to
            .iter()
            .chain(&self.cc)
            .chain(&self.bcc)
            .map(|r| r.addr.trim().to_lowercase())
            .collect();
        if let Some((line, text)) = self.line_mut(field) {
            for a in addresses {
                if seen.insert(a.addr.trim().to_lowercase()) {
                    line.push(a);
                }
            }
            let unchanged = sent_text.is_none_or(|s| *text == s);
            if unchanged {
                if !invalid.is_empty() {
                    *text = invalid.join(", ");
                } else {
                    text.clear();
                }
            } else if let Some(sent) = sent_text {
                if let Some(tail) = text.strip_prefix(sent) {
                    let tail = tail.to_string();
                    if invalid.is_empty() {
                        *text = tail;
                    } else {
                        *text = format!("{}{tail}", invalid.join(", "));
                    }
                }
            }
        }
        if self.field == field {
            self.cursor = crate::line::len(self.field_text());
        }
        self.suggestions.clear();
        self.sugg_field = None;
        invalid
    }

    /// The pending text of the active address line, to suggest from.
    pub fn pending_text(&self) -> String {
        match self.field {
            ComposeField::To => self.to_text.clone(),
            ComposeField::Cc => self.cc_text.clone(),
            ComposeField::Bcc => self.bcc_text.clone(),
            _ => String::new(),
        }
    }

    /// The first non-empty uncommitted address line across `To`, `Cc`, `Bcc`
    /// (checking the active field first), so pressing `Tab` then `alt-enter`
    /// or `Esc` never drops an address left unparsed in another line.
    pub fn first_pending_address(&self) -> Option<(ComposeField, String)> {
        let order = match self.field {
            ComposeField::Cc => [ComposeField::Cc, ComposeField::To, ComposeField::Bcc],
            ComposeField::Bcc => [ComposeField::Bcc, ComposeField::To, ComposeField::Cc],
            _ => [ComposeField::To, ComposeField::Cc, ComposeField::Bcc],
        };
        for f in order {
            let t = self.line(f).1;
            if !t.trim().is_empty() {
                return Some((f, t.to_string()));
            }
        }
        None
    }

    /// Builds an `UpdateDraftParams` with every header differing from
    /// `self.draft`, or `None` if all headers already match the core's draft.
    pub fn header_diff(&self, draft_id: i64, revision: i64, base: &DraftView) -> Option<nm_api::UpdateDraftParams> {
        let mut p = nm_api::UpdateDraftParams { id: draft_id, revision, ..Default::default() };
        if self.to != base.to {
            p.to = Some(self.to.clone());
        }
        if self.cc != base.cc {
            p.cc = Some(self.cc.clone());
        }
        if self.bcc != base.bcc {
            p.bcc = Some(self.bcc.clone());
        }
        if self.subject != base.subject {
            p.subject = Some(self.subject.clone());
        }
        if self.from != base.from || self.from_account_id != base.send_account_id {
            let sender = self
                .senders
                .iter()
                .find(|s| s.account_id == self.from_account_id && s.addr == self.from.addr)
                .or_else(|| self.senders.iter().find(|s| s.addr == self.from.addr));
            if let Some(s) = sender {
                p.from = Some(nm_api::DraftSender { account_id: s.account_id, addr: s.addr.clone() });
            } else if self.from_account_id != 0 {
                p.from = Some(nm_api::DraftSender { account_id: self.from_account_id, addr: self.from.addr.clone() });
            }
        }
        if p.to.is_none() && p.cc.is_none() && p.bcc.is_none() && p.subject.is_none() && p.from.is_none() {
            None
        } else {
            Some(p)
        }
    }

    /// The name of the file of this draft, without `.txt`: its id once it
    /// exists; for a proposal (`id` 0), what it answers — `reply_all-1234`,
    /// `forward-1234` — or `new` for a new mail. An unsaved text found at
    /// startup is restored into the same draft or the same proposal, never
    /// into another reply (section 8.5).
    pub fn file_stem(&self) -> String {
        proposal_stem(self.draft.id, self.kind, self.reply_to)
    }

    /// The file the editor edits for this draft, in `tui-drafts/` (0700,
    /// files 0600) inside the data directory (section 8.5).
    pub fn body_file_path(&self, drafts_dir: &std::path::Path) -> std::path::PathBuf {
        drafts_dir.join(format!("{}.txt", self.file_stem()))
    }

    /// Whether anything was written worth keeping: a body different from
    /// the proposal's, recipients, or a subject changed ("Une proposition
    /// quittée sans rien écrire ne laisse rien", reponse.md, section 5).
    pub fn is_dirty(&self) -> bool {
        let d = &self.draft;
        self.body != d.body
            || self.to != d.to
            || self.cc != d.cc
            || self.bcc != d.bcc
            || self.subject != d.subject
            || self.from != d.from
            || self.from_account_id != d.send_account_id
            || !self.to_text.is_empty()
            || !self.cc_text.is_empty()
            || !self.bcc_text.is_empty()
    }
}

/// See [`ComposeState::file_stem`].
pub fn proposal_stem(id: i64, kind: DraftKind, reply_to: Option<i64>) -> String {
    if id != 0 {
        return id.to_string();
    }
    let kind = match kind {
        DraftKind::ReplyAll => "reply_all",
        DraftKind::ReplySender => "reply_sender",
        DraftKind::Forward => "forward",
        DraftKind::New => return "new".to_string(),
    };
    match reply_to {
        Some(m) => format!("{kind}-{m}"),
        None => kind.to_string(),
    }
}

/// The line introducing the quotation, written by the client in its language
/// (`CreateDraftParams.quote_header`): `"On Nov 25, 2026 · 14:00, Bob <bob@example.org> wrote:"`.
/// Sanitizes control characters and handles missing name/date cleanly.
pub fn quote_header(from_name: Option<&str>, from_addr: Option<&str>, date_sent: Option<i64>) -> String {
    let clean_name = from_name
        .map(|s| crate::text::sanitize_inline(s).trim().to_string())
        .filter(|s| !s.is_empty());
    let clean_addr = from_addr
        .map(|s| crate::text::sanitize_inline(s).trim().to_string())
        .filter(|s| !s.is_empty());
    let who = match (clean_name, clean_addr) {
        (Some(n), Some(a)) => format!("{n} <{a}>"),
        (None, Some(a)) => a,
        (Some(n), None) => n,
        (None, None) => "Someone".to_string(),
    };
    match date_sent.map(crate::text::format_date_time) {
        Some(when) => format!("On {when}, {who} wrote:"),
        None => format!("{who} wrote:"),
    }
}

/// The filing choices of alt-shift-enter (reponse.md, section 8), with the
/// preselection of the draft marked.
pub fn after_send_rows(preselected: Option<FolderRoleOf>) -> Vec<(AfterSend, &'static str, bool)> {
    let mut rows = Vec::new();
    for a in AfterSend::ALL {
        let label = match a {
            AfterSend::Archive => "Archive",
            AfterSend::Waiting => "Waiting",
            AfterSend::Todo => "Todo",
            AfterSend::Stay => "Stay",
        };
        rows.push((a, label, preselected == Some(a.into())));
    }
    rows
}

/// Helper to compare a preselection (`after_send_target`, a FolderRole) with
/// an AfterSend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderRoleOf {
    Archive,
    Waiting,
    Todo,
    Stay,
}

impl FolderRoleOf {
    /// Converts a `FolderRole` when it is one of the filing targets; other
    /// roles (e.g. `Inbox`) map to `None` rather than falsely claiming Archive.
    pub fn from_role(r: nm_api::FolderRole) -> Option<FolderRoleOf> {
        match r {
            nm_api::FolderRole::Archive => Some(FolderRoleOf::Archive),
            nm_api::FolderRole::Waiting => Some(FolderRoleOf::Waiting),
            nm_api::FolderRole::Todo => Some(FolderRoleOf::Todo),
            _ => None,
        }
    }
}

impl From<FolderRoleOf> for AfterSend {
    fn from(f: FolderRoleOf) -> AfterSend {
        match f {
            FolderRoleOf::Archive => AfterSend::Archive,
            FolderRoleOf::Waiting => AfterSend::Waiting,
            FolderRoleOf::Todo => AfterSend::Todo,
            FolderRoleOf::Stay => AfterSend::Stay,
        }
    }
}

impl From<AfterSend> for FolderRoleOf {
    fn from(a: AfterSend) -> FolderRoleOf {
        match a {
            AfterSend::Archive => FolderRoleOf::Archive,
            AfterSend::Waiting => FolderRoleOf::Waiting,
            AfterSend::Todo => FolderRoleOf::Todo,
            AfterSend::Stay => FolderRoleOf::Stay,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(a: &str) -> AddressView {
        AddressView { addr: a.into(), name: None }
    }

    fn compose() -> ComposeState {
        let draft = DraftView {
            id: 0,
            account_id: 1,
            send_account_id: 1,
            from: addr("me@example.com"),
            to: vec![addr("bob@example.org")],
            cc: vec![],
            bcc: vec![],
            subject: "Re: Quote".into(),
            body: "> quote\n".into(),
            body_format: "text".into(),
            attachments: vec![],
            revision: 0,
            state: "editing".into(),
            kind: "reply".into(),
            reply_to: Some(5),
            forward_of: None,
            thread_id: Some(9),
            after_send_target: Some(nm_api::FolderRole::Archive),
            after_send: None,
            send_at: None,
        };
        ComposeState::from_draft(draft, DraftKind::ReplyAll, Some(5), "On … wrote:".into(), vec![])
    }

    #[test]
    fn fields_cycle_in_tab_order_with_bcc_only_when_shown() {
        assert_eq!(ComposeField::From.next(false), ComposeField::To);
        assert_eq!(ComposeField::Cc.next(false), ComposeField::Subject);
        assert_eq!(ComposeField::Cc.next(true), ComposeField::Bcc);
        assert_eq!(ComposeField::Body.next(false), ComposeField::From);
        assert_eq!(ComposeField::To.prev(false), ComposeField::From);
        assert_eq!(ComposeField::Subject.prev(true), ComposeField::Bcc);
    }

    #[test]
    fn committing_addresses_dedups_including_within_batch_and_keeps_invalid() {
        let mut c = compose();
        c.field = ComposeField::To;
        c.to_text = "carol@example.org, CAROL@example.org, not-an-address".into();
        let invalid = c.commit_addresses(
            ComposeField::To,
            vec![addr("carol@example.org"), addr("CAROL@example.org"), addr("bob@example.org")],
            vec!["not-an-address".into()],
        );
        // bob@example.org is already a recipient, and CAROL duplicates carol in the same batch.
        assert_eq!(c.to.len(), 2);
        assert!(c.to.iter().any(|a| a.addr == "carol@example.org"));
        // The invalid piece stays in the line and cursor stays in bounds.
        assert_eq!(c.to_text, "not-an-address");
        assert_eq!(c.cursor, "not-an-address".chars().count());
        assert_eq!(invalid, vec!["not-an-address".to_string()]);
        assert!(c.is_recipient("BOB@EXAMPLE.ORG"));
    }

    #[test]
    fn the_quote_header_is_written_in_english_and_handles_missing_fields() {
        let h = quote_header(Some("Bob"), Some("bob@example.org"), Some(1_795_678_245));
        assert!(h.starts_with("On "), "{h}");
        assert!(h.contains("Bob <bob@example.org> wrote:"), "{h}");
        assert_eq!(quote_header(Some(""), Some("bob@example.org"), None), "bob@example.org wrote:");
        assert_eq!(quote_header(None, None, None), "Someone wrote:");
        assert_eq!(quote_header(Some("Bob\x1b[31m\n"), Some("bob@example.org"), None), "Bob[31m <bob@example.org> wrote:");
    }

    #[test]
    fn after_send_rows_mark_the_preselection() {
        let rows = after_send_rows(Some(FolderRoleOf::Archive));
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().find(|(a, _, _)| *a == AfterSend::Archive).unwrap().2);
        assert!(!rows.iter().find(|(a, _, _)| *a == AfterSend::Stay).unwrap().2);
        assert_eq!(FolderRoleOf::from_role(nm_api::FolderRole::Inbox), None);
    }

    #[test]
    fn a_untouched_proposal_is_not_dirty() {
        let c = compose();
        assert!(!c.is_dirty());
        let mut c = compose();
        c.body = "my reply\n".into();
        assert!(c.is_dirty());
    }
}
