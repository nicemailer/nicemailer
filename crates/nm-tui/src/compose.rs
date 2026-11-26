//! The reply screen (section 8.5): its state and the pure rules around it —
//! the fields and their order, the quote header written by the client, the
//! commit of a typed line into addresses (`parse_addresses`), the
//! suggestions, the choice of the filing after sending. Everything that
//! touches the core goes through `Effect::Call` from `state.rs`; the editor
//! and the draft files are the loop's business (`Effect::EditFile`,
//! `Input::EditorDone`).

use nm_api::{AddressView, AfterSend, DraftKind, DraftView, SenderView};

/// The fields of the reply screen, in `tab` order (reponse.md, section 6:
/// From, To, Cc, Cci when shown, Subject, body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeField {
    From,
    To,
    Cc,
    Bcc,
    Subject,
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
            ComposeField::Body => "Body",
        }
    }
    pub fn is_address(self) -> bool {
        matches!(self, ComposeField::To | ComposeField::Cc | ComposeField::Bcc)
    }
    /// The next field, in a loop; Bcc only when it is shown.
    pub fn next(self, show_bcc: bool) -> ComposeField {
        let order = |show_bcc: bool| -> Vec<ComposeField> {
            let mut v = vec![ComposeField::From, ComposeField::To, ComposeField::Cc];
            if show_bcc {
                v.push(ComposeField::Bcc);
            }
            v.push(ComposeField::Subject);
            v.push(ComposeField::Body);
            v
        };
        let v = order(show_bcc);
        let i = v.iter().position(|f| *f == self).unwrap_or(0);
        v[(i + 1) % v.len()]
    }
    pub fn prev(self, show_bcc: bool) -> ComposeField {
        let order = |show_bcc: bool| -> Vec<ComposeField> {
            let mut v = vec![ComposeField::From, ComposeField::To, ComposeField::Cc];
            if show_bcc {
                v.push(ComposeField::Bcc);
            }
            v.push(ComposeField::Subject);
            v.push(ComposeField::Body);
            v
        };
        let v = order(show_bcc);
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
}

impl ComposeState {
    /// From the core's draft: the committed fields, the body, the sender.
    pub fn from_draft(draft: DraftView, kind: DraftKind, reply_to: Option<i64>, quote_header: String, senders: Vec<SenderView>) -> ComposeState {
        let from = draft.from.clone();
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
    pub fn line_mut(&mut self, field: ComposeField) -> (&mut Vec<AddressView>, &mut String) {
        match field {
            ComposeField::To => (&mut self.to, &mut self.to_text),
            ComposeField::Cc => (&mut self.cc, &mut self.cc_text),
            ComposeField::Bcc => (&mut self.bcc, &mut self.bcc_text),
            _ => panic!("not an address field"),
        }
    }

    /// Whether an address is already a recipient in any line ("Une adresse
    /// n'est qu'à un endroit", reponse.md, section 6).
    pub fn is_recipient(&self, addr: &str) -> bool {
        let a = addr.trim().to_lowercase();
        self.to.iter().chain(&self.cc).chain(&self.bcc).any(|r| r.addr.trim().to_lowercase() == a)
    }

    /// Commits the addresses `parse_addresses` understood into the field's
    /// line, skipping the ones already recipients; returns the invalid
    /// pieces, which stay in the line (reponse.md, section 6).
    pub fn commit_addresses(&mut self, field: ComposeField, addresses: Vec<AddressView>, invalid: Vec<String>) -> Vec<String> {
        // The dedup reads every line, so it runs before the line's borrow.
        let already: Vec<String> = addresses.iter().filter(|a| self.is_recipient(&a.addr)).map(|a| a.addr.clone()).collect();
        let (line, text) = self.line_mut(field);
        for a in addresses {
            if !already.contains(&a.addr) {
                line.push(a);
            }
        }
        if !invalid.is_empty() {
            *text = invalid.join(", ");
        } else {
            text.clear();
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

    /// The file the editor edits for this draft, in `tui-drafts/` next to
    /// `tui-state.json` (section 8.5): named by the draft's id, `new` for a
    /// proposal.
    pub fn body_file_path(&self, drafts_dir: &std::path::Path) -> std::path::PathBuf {
        let name = if self.draft.id == 0 { "new".to_string() } else { format!("{}", self.draft.id) };
        drafts_dir.join(format!("{name}.txt"))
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
            || !self.to_text.is_empty()
            || !self.cc_text.is_empty()
            || !self.bcc_text.is_empty()
    }
}

/// The line introducing the quotation, written by the client in its
/// language (CreateDraftParams.quote_header): "On Nov 25, 2026, at 2:00 PM,
/// Bob <bob@x.fr> wrote:". The TUI is English-only in v1.
pub fn quote_header(from_name: Option<&str>, from_addr: Option<&str>, date_sent: Option<i64>) -> String {
    let who = match (from_name, from_addr) {
        (Some(n), Some(a)) => format!("{n} <{a}>"),
        (None, Some(a)) => a.to_string(),
        (Some(n), None) => n.to_string(),
        (None, None) => String::new(),
    };
    let when = date_sent.map(crate::text::format_date_time).unwrap_or_default();
    format!("On {when}, {who} wrote:")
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

impl From<nm_api::FolderRole> for FolderRoleOf {
    fn from(r: nm_api::FolderRole) -> FolderRoleOf {
        match r {
            nm_api::FolderRole::Archive => FolderRoleOf::Archive,
            nm_api::FolderRole::Waiting => FolderRoleOf::Waiting,
            nm_api::FolderRole::Todo => FolderRoleOf::Todo,
            _ => FolderRoleOf::Archive,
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
            to: vec![addr("bob@x.fr")],
            cc: vec![],
            bcc: vec![],
            subject: "Re: Devis".into(),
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
    fn committing_addresses_dedups_and_keeps_invalid_in_the_line() {
        let mut c = compose();
        c.field = ComposeField::To;
        c.to_text = "carol@y.fr, not-an-address".into();
        let invalid = c.commit_addresses(ComposeField::To, vec![addr("carol@y.fr"), addr("bob@x.fr")], vec!["not-an-address".into()]);
        // bob@x.fr is already a recipient: not added twice.
        assert_eq!(c.to.len(), 2);
        assert!(c.to.iter().any(|a| a.addr == "carol@y.fr"));
        // The invalid piece stays in the line.
        assert_eq!(c.to_text, "not-an-address");
        assert_eq!(invalid, vec!["not-an-address".to_string()]);
        assert!(c.is_recipient("BOB@X.FR"));
    }

    #[test]
    fn the_quote_header_is_written_in_english() {
        let h = quote_header(Some("Bob"), Some("bob@x.fr"), Some(1_795_678_245));
        assert!(h.starts_with("On "), "{h}");
        assert!(h.contains("Bob <bob@x.fr> wrote:"), "{h}");
    }

    #[test]
    fn after_send_rows_mark_the_preselection() {
        let rows = after_send_rows(Some(FolderRoleOf::Archive));
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().find(|(a, _, _)| *a == AfterSend::Archive).unwrap().2);
        assert!(!rows.iter().find(|(a, _, _)| *a == AfterSend::Stay).unwrap().2);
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
