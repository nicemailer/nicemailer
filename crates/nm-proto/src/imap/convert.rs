//! From the types of `imap-codec` to ours: the only file, with
//! `session.rs` which calls it, that sees `imap-codec`.
//!
//! `imap-codec` is an alpha (`plan-imap.md`, section 2): if its types change
//! in a later version, this file is what changes, and the rest of the core
//! does not notice.
//!
//! Rust note: the decoded response *borrows* the bytes of the read buffer
//! (the `'a` lifetime of `Response<'a>`): it holds no copy, which is fast,
//! but it cannot outlive the buffer, which the next read overwrites. Each
//! response is therefore converted at once into owned values (`String`,
//! `Vec<u8>`), which can be kept.

use imap_codec::imap_types::core::{IString, NString};
use imap_codec::imap_types::extensions::namespace::Namespace as CodecNamespace;
use imap_codec::imap_types::fetch::{MessageDataItem, Section};
use imap_codec::imap_types::flag::{Flag, FlagFetch, FlagPerm};
use imap_codec::imap_types::mailbox::Mailbox;
use imap_codec::imap_types::response::{Code, Data, Response, Status, StatusBody, StatusKind};
use imap_codec::imap_types::sequence::{SeqOrUid, Sequence, SequenceSet};
use imap_codec::imap_types::status::StatusDataItem;

use super::types::*;

/// A response, owned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Resp {
    /// `+`: the server waits for the rest of the command.
    Continue,
    Tagged { tag: String, status: Done },
    /// Untagged `OK`, `NO` or `BAD`.
    Status(Done),
    Bye(String),
    Data(Data_),
}

/// The status part of a response: `OK [CODE] text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Done {
    pub kind: Kind,
    pub code: Option<RespCode>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Ok,
    No,
    Bad,
}

/// The response codes NiceMailer reads (`[UIDVALIDITY 3]`…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RespCode {
    Alert,
    Capability(Capabilities),
    UidValidity(u32),
    UidNext(u32),
    HighestModSeq(u64),
    NoModSeq,
    PermanentFlags(Vec<String>),
    ReadOnly,
    ReadWrite,
    AppendUid(AppendUid),
    CopyUid(CopyUids),
    Modified(UidSet),
    Closed,
    /// Any other code, as text (`AUTHENTICATIONFAILED`, `OVERQUOTA`…).
    Other(String),
}

/// Untagged data, owned.
///
/// Rust note: the trailing underscore keeps the name apart from `Data` of
/// `imap-codec`, imported above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Data_ {
    Capability(Capabilities),
    List(ListEntry),
    Status(MailboxName, MailboxStatus),
    Search(Vec<u32>),
    Flags(Vec<String>),
    Exists(u32),
    Recent(u32),
    Expunge(u32),
    Fetch(Fetched),
    Enabled(Vec<String>),
    Vanished { earlier: bool, uids: UidSet },
    Namespace(Namespaces),
    /// Storage quota (`QUOTA`, RFC 2087 / 9208).
    Quota(Quota),
    /// Data NiceMailer does not use (ID, LSUB, QUOTAROOT…).
    Other,
}

pub(crate) fn response(r: Response<'_>) -> Resp {
    match r {
        Response::CommandContinuationRequest(_) => Resp::Continue,
        Response::Status(Status::Tagged(t)) => Resp::Tagged { tag: t.tag.as_ref().to_string(), status: done(t.body) },
        Response::Status(Status::Untagged(b)) => Resp::Status(done(b)),
        Response::Status(Status::Bye(b)) => Resp::Bye(b.text.inner().to_string()),
        Response::Data(d) => Resp::Data(data(d)),
    }
}

fn done(b: StatusBody<'_>) -> Done {
    Done {
        kind: match b.kind {
            StatusKind::Ok => Kind::Ok,
            StatusKind::No => Kind::No,
            StatusKind::Bad => Kind::Bad,
        },
        code: b.code.map(code),
        text: b.text.inner().to_string(),
    }
}

pub(crate) fn code(c: Code<'_>) -> RespCode {
    match c {
        Code::Alert => RespCode::Alert,
        Code::Capability(caps) => RespCode::Capability(Capabilities::from_names(caps.as_ref().iter().map(|c| c.to_string()))),
        Code::UidValidity(n) => RespCode::UidValidity(n.get()),
        Code::UidNext(n) => RespCode::UidNext(n.get()),
        Code::HighestModSeq(n) => RespCode::HighestModSeq(n.get()),
        Code::NoModSeq => RespCode::NoModSeq,
        Code::PermanentFlags(flags) => RespCode::PermanentFlags(
            flags
                .iter()
                .map(|f| match f {
                    FlagPerm::Flag(f) => f.to_string(),
                    FlagPerm::Asterisk => "\\*".to_string(),
                })
                .collect(),
        ),
        Code::ReadOnly => RespCode::ReadOnly,
        Code::ReadWrite => RespCode::ReadWrite,
        Code::AppendUid { uid_validity, uid } => RespCode::AppendUid(AppendUid { uid_validity: uid_validity.get(), uid: uid.get() }),
        Code::CopyUid { uid_validity, source, destination } => {
            let src = uid_list(&source.0.as_ref().iter().map(uid_element).collect::<Vec<_>>());
            let dst = uid_list(&destination.0.as_ref().iter().map(uid_element).collect::<Vec<_>>());
            // RFC 4315: the two sets list the UIDs in the same order, and
            // have the same size. If not, the mapping is unknown: better
            // none than a wrong one.
            let pairs = if src.len() == dst.len() { src.into_iter().zip(dst).collect() } else { Vec::new() };
            RespCode::CopyUid(CopyUids { uid_validity: uid_validity.get(), pairs })
        }
        Code::Modified(set) => RespCode::Modified(uid_set(&set)),
        Code::Closed => RespCode::Closed,
        // A code imap-codec does not know (`AUTHENTICATIONFAILED`,
        // `UNAVAILABLE`…): its name, as the server wrote it, upper case.
        // Its Debug form (`Other(CodeOther(b"UNAVAILABLE"))`) was kept
        // until 21 November 2026, which nothing could match.
        Code::Other(o) => RespCode::Other(code_atom(o.inner())),
        // A code imap-codec knows as its own variant (`TryCreate`,
        // `BadCharset`…): turn its variant name into the upper-case IMAP
        // atom rather than keeping Rust's Debug formatting (`BadCharset { … }`).
        other => RespCode::Other(debug_code_atom(&other)),
    }
}

/// The name of a response code: its first word, upper case (a code may
/// carry arguments after a space).
fn code_atom(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(raw);
    text.split_whitespace().next().unwrap_or("").to_ascii_uppercase()
}

/// Turns a `Code` variant's `Debug` representation (`TryCreate`,
/// `BadCharset { allowed: … }`) into its upper-case IMAP atom (`TRYCREATE`,
/// `BADCHARSET`).
fn debug_code_atom(c: &impl std::fmt::Debug) -> String {
    let s = format!("{c:?}");
    let end = s.find(|ch: char| !ch.is_ascii_alphanumeric()).unwrap_or(s.len());
    s[..end].to_ascii_uppercase()
}

/// A `UidElement` as a range.
fn uid_element(e: &imap_codec::imap_types::extensions::uidplus::UidElement) -> (u32, u32) {
    use imap_codec::imap_types::extensions::uidplus::UidElement;
    match e {
        UidElement::Single(n) => (n.get(), n.get()),
        UidElement::Range(a, b) => (a.get(), b.get()),
    }
}

/// Largest number of UID pairs accepted in one `COPYUID` response.
const MAX_COPY_UIDS: usize = 1_000_000;

/// The UIDs of `COPYUID` in the order given (not sorted: the order is what
/// pairs a source with its destination). `3:1` counts down, as RFC 3501
/// allows ranges in either direction. At most [`MAX_COPY_UIDS`]: the total
/// size is checked *before* allocating, so a hostile or broken range such
/// as `1:4294967295` cannot exhaust memory.
fn uid_list(ranges: &[(u32, u32)]) -> Vec<u32> {
    let mut total: u64 = 0;
    for &(a, b) in ranges {
        let count = u64::from(a.abs_diff(b)) + 1;
        total = total.saturating_add(count);
        if total > MAX_COPY_UIDS as u64 {
            return Vec::new();
        }
    }
    let mut out = Vec::with_capacity(total as usize);
    for &(a, b) in ranges {
        if a <= b {
            out.extend(a..=b);
        } else {
            out.extend((b..=a).rev());
        }
    }
    out
}

/// A sequence set of UIDs (`VANISHED`, `MODIFIED`). `*` cannot appear in a
/// server's answer; if it does, it is read as the largest UID.
fn uid_set(set: &SequenceSet) -> UidSet {
    let v = |s: &SeqOrUid| match s {
        SeqOrUid::Value(n) => n.get(),
        SeqOrUid::Asterisk => u32::MAX,
    };
    UidSet::from_ranges(set.0.as_ref().iter().map(|s| match s {
        Sequence::Single(a) => (v(a), v(a)),
        Sequence::Range(a, b) => (v(a), v(b)),
    }))
}

fn data(d: Data<'_>) -> Data_ {
    match d {
        Data::Capability(caps) => Data_::Capability(Capabilities::from_names(caps.as_ref().iter().map(|c| c.to_string()))),
        Data::List { items, delimiter, mailbox } => Data_::List(ListEntry {
            name: mailbox_name(&mailbox),
            delimiter: delimiter.map(|d| d.inner()),
            attributes: items.iter().map(|a| a.to_string()).collect(),
        }),
        Data::Status { mailbox, items } => {
            let mut s = MailboxStatus::default();
            for item in items.iter() {
                match item {
                    StatusDataItem::Messages(n) => s.messages = Some(*n),
                    StatusDataItem::UidNext(n) => s.uid_next = Some(n.get()),
                    StatusDataItem::UidValidity(n) => s.uid_validity = Some(n.get()),
                    StatusDataItem::Unseen(n) => s.unseen = Some(*n),
                    StatusDataItem::HighestModSeq(n) => s.highest_modseq = Some(*n),
                    StatusDataItem::Size(n) => s.size = Some(*n),
                    _ => {}
                }
            }
            Data_::Status(mailbox_name(&mailbox), s)
        }
        Data::Search(ids, _) => Data_::Search(ids.iter().map(|n| n.get()).collect()),
        Data::Flags(flags) => Data_::Flags(flags.iter().map(Flag::to_string).collect()),
        Data::Exists(n) => Data_::Exists(n),
        Data::Recent(n) => Data_::Recent(n),
        Data::Expunge(n) => Data_::Expunge(n.get()),
        Data::Fetch { seq, items } => Data_::Fetch(fetched(seq.get(), items.into_inner())),
        Data::Enabled { capabilities } => Data_::Enabled(capabilities.iter().map(|c| c.to_string().to_ascii_uppercase()).collect()),
        Data::Vanished { earlier, known_uids } => Data_::Vanished { earlier, uids: uid_set(&known_uids) },
        Data::Namespace { personal, other, shared } => Data_::Namespace(Namespaces {
            personal: personal.iter().map(namespace).collect(),
            other: other.iter().map(namespace).collect(),
            shared: shared.iter().map(namespace).collect(),
        }),
        Data::Quota { quotas, .. } => quotas
            .as_ref()
            .iter()
            .find(|q| matches!(q.resource, imap_codec::imap_types::extensions::quota::Resource::Storage))
            .map(|q| {
                // RFC 2087 / 9208: STORAGE usage and limit are in units of 1024 octets (KiB).
                Data_::Quota(Quota {
                    used_bytes: q.usage.saturating_mul(1024),
                    limit_bytes: (q.limit > 0).then(|| q.limit.saturating_mul(1024)),
                })
            })
            .unwrap_or(Data_::Other),
        _ => Data_::Other,
    }
}

fn namespace(n: &CodecNamespace<'_>) -> Namespace {
    let raw = n.prefix.as_ref();
    let prefix = super::utf7::decode(raw).unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned());
    Namespace { prefix, delimiter: n.delimiter.map(|d| d.inner()) }
}

pub(crate) fn mailbox_name(m: &Mailbox<'_>) -> MailboxName {
    match m {
        Mailbox::Inbox => MailboxName::inbox(),
        Mailbox::Other(o) => MailboxName::from_wire(o.as_ref().to_vec()),
    }
}

fn fetched(seq: u32, items: Vec<MessageDataItem<'_>>) -> Fetched {
    let mut f = Fetched { seq, ..Fetched::default() };
    for item in items {
        match item {
            MessageDataItem::Uid(n) => f.uid = Some(n.get()),
            MessageDataItem::Flags(flags) => {
                f.flags = Some(
                    flags
                        .iter()
                        .filter_map(|fl| match fl {
                            FlagFetch::Flag(fl) => Some(fl.to_string()),
                            // \Recent is a property of the session, not of
                            // the message, and cannot be stored.
                            FlagFetch::Recent => None,
                        })
                        .collect(),
                )
            }
            MessageDataItem::InternalDate(d) => f.internal_date = Some(d.as_ref().timestamp()),
            MessageDataItem::Rfc822Size(n) => f.size = Some(n),
            MessageDataItem::ModSeq(n) => f.modseq = Some(n.get()),
            MessageDataItem::BodyExt { section, data, .. } => {
                let bytes = nstring(data);
                match section {
                    // BODY[HEADER]
                    Some(Section::Header(None)) => f.header = bytes,
                    // BODY[] or BODY[]<origin>
                    None => f.body = bytes,
                    _ => {}
                }
            }
            MessageDataItem::Rfc822Header(data) => f.header = nstring(data),
            MessageDataItem::Rfc822(data) => f.body = nstring(data),
            _ => {}
        }
    }
    f
}

/// The bytes of an `nstring`; `NIL` is `None`, distinct from an empty
/// string (`""` / `{0}`) which is `Some(Vec::new())`. Telling them apart
/// lets [`super::Session::fetch_body`] notice a message that became
/// unavailable (`NIL`) instead of treating it as a normal end of body.
fn nstring(n: NString<'_>) -> Option<Vec<u8>> {
    match n.0 {
        Some(IString::Literal(l)) => Some(l.into_inner().into_owned()),
        Some(IString::Quoted(q)) => Some(q.into_inner().into_owned().into_bytes()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_list_handles_direction_and_refuses_huge_ranges_before_allocating() {
        assert_eq!(uid_list(&[(1, 3), (7, 5)]), vec![1, 2, 3, 7, 6, 5]);
        assert_eq!(uid_list(&[(1, u32::MAX)]), Vec::<u32>::new());
        assert_eq!(uid_list(&[(1, 600_000), (1, 600_000)]), Vec::<u32>::new());
    }

    #[test]
    fn debug_code_atom_normalizes_known_variants() {
        #[derive(Debug)]
        enum Sample {
            TryCreate,
            BadCharset { _allowed: &'static str },
        }
        assert_eq!(debug_code_atom(&Sample::TryCreate), "TRYCREATE");
        assert_eq!(debug_code_atom(&Sample::BadCharset { _allowed: "UTF-8" }), "BADCHARSET");
    }
}

