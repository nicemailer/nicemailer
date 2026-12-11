//! The tree of a thread: which mail answers which, and the order a reader
//! should follow (`docs/thread-display.md`, "Order and missing mails"); and
//! the conversations a list thread splits into when people answer in
//! private ([`split_by_list`], `docs/thread-display.md`, "Private replies to
//! a list").
//!
//! Sorted by date alone, a reply copied to Sent late (a copy retried after
//! a failed attempt) showed below the answer to it, and nothing said that
//! a mail answered one that is not in NiceMailer.
//!
//! Everything here is a pure function of headers already in the database
//! (`message.message_id_hdr`, `message.in_reply_to`, `message_reference`,
//! `message.sender_signals`, `message_address`). For a thread of `n`
//! messages it costs `O(n log n)`, a few microseconds for a usual thread.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap};

/// What the tree needs to know of a message.
#[derive(Debug, Clone, Default)]
pub struct Headers {
    /// `message.id`.
    pub id: i64,
    /// Its `Message-ID`, without angle brackets. Several rows may share
    /// one: the copy of a sent mail in Sent and the one the list sent
    /// back, the same mail in two folders. They are one mail for the
    /// tree.
    pub msgid: Option<String>,
    /// Its `In-Reply-To`: the mail it answers.
    pub in_reply_to: Option<String>,
    /// Its `References`, oldest first: the chain that leads to it.
    pub references: Vec<String>,
    /// When it was written, for the order: the earlier of `Date:` and
    /// the date the server received it (`date_received`). A sent mail is
    /// often copied to Sent later than it left (a copy retried after a
    /// failure): its `date_received` would put it after the answer to
    /// it. A received mail whose `Date:` claims the future still sorts
    /// by its reception.
    pub date: i64,
}

/// The tree of a thread. Indexes are those of the slice given to
/// [`build`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    /// The reading order: dates, a mail always after the one it answers,
    /// the copies of a mail together.
    pub order: Vec<usize>,
    /// The mail each one answers, when the thread holds it.
    pub parent: Vec<Option<usize>>,
    /// The mail it answers directly is not in the thread (`parent` then
    /// names the nearest mail of its `References` the thread holds).
    pub parent_missing: Vec<bool>,
    /// The row that stands for each mail: the first row of its
    /// `Message-ID` (itself for a mail without one).
    pub canon: Vec<usize>,
}

/// Builds the tree of a thread.
///
/// 1. The mails: rows sharing a `Message-ID` are one mail, whose headers
///    are those of its first row (`headers` comes in date order).
/// 2. The parent of a mail: its `In-Reply-To` when the thread holds it,
///    else the latest of its `References` the thread holds, as the
///    threading of JWZ does. When the mail it names as its parent (its
///    `In-Reply-To`, else the last of its `References`) is absent, it is
///    `parent_missing`, and keeps the nearest one present.
/// 3. Cycles (two mails citing each other, a forged or broken header)
///    are cut: the earliest mail of a cycle loses its parent.
/// 4. The order: the mails whose parent is already placed, earliest
///    first (a topological sort, Kahn's algorithm, with a heap on the
///    dates). A reply dated before the mail it answers (a wrong clock)
///    comes after it all the same.
pub fn build(headers: &[Headers]) -> Tree {
    let n = headers.len();
    // 1. The first row of each Message-ID stands for the mail.
    //
    // Rust note: `entry(k).or_insert(v)` returns the value already there,
    // or inserts `v`; `*` copies the index out of the reference it gives.
    let mut by_msgid: HashMap<&str, usize> = HashMap::with_capacity(n);
    let mut canon = vec![0usize; n];
    for (i, h) in headers.iter().enumerate() {
        canon[i] = match h.msgid.as_deref() {
            Some(m) => *by_msgid.entry(m).or_insert(i),
            None => i,
        };
    }
    // The rows of each mail, its first one first.
    let mut copies: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..n {
        copies[canon[i]].push(i);
    }

    // 2. Parents, for the first row of each mail.
    let mut parent: Vec<Option<usize>> = vec![None; n];
    let mut parent_missing = vec![false; n];
    for i in (0..n).filter(|&i| canon[i] == i) {
        let h = &headers[i];
        let found = |id: &str| by_msgid.get(id).copied().filter(|&p| p != i);
        // The mail it says it answers: `In-Reply-To`, else the end of
        // the chain. Some clients write only `References`.
        let claimed = h.in_reply_to.as_deref().or(h.references.last().map(String::as_str));
        parent_missing[i] = claimed.is_some_and(|c| !by_msgid.contains_key(c));
        parent[i] = h
            .in_reply_to
            .as_deref()
            .and_then(found)
            .or_else(|| h.references.iter().rev().find_map(|r| found(r)));
    }

    // 3. Cut the cycles: walk up from each mail; coming back on a mail of
    //    the current walk means a cycle, whose earliest mail is made a
    //    root. `state`: 0 not seen, 1 on the current walk, 2 done.
    let mut state = vec![0u8; n];
    for start in (0..n).filter(|&i| canon[i] == i) {
        let mut walk: Vec<usize> = Vec::new();
        let mut at = Some(start);
        while let Some(i) = at {
            match state[i] {
                2 => break,
                1 => {
                    // The cycle is the part of the walk from `i` on.
                    let pos = walk.iter().position(|&w| w == i).unwrap_or(0);
                    let cut = walk[pos..]
                        .iter()
                        .copied()
                        .min_by_key(|&w| (headers[w].date, headers[w].id))
                        .unwrap_or(i);
                    parent[cut] = None;
                    break;
                }
                _ => {
                    state[i] = 1;
                    walk.push(i);
                    at = parent[i];
                }
            }
        }
        for w in walk {
            state[w] = 2;
        }
    }

    // The copies of a mail share its place in the tree.
    for i in 0..n {
        if canon[i] != i {
            parent[i] = parent[canon[i]];
            parent_missing[i] = parent_missing[canon[i]];
        }
    }

    // 4. The order. The children of each mail, then a heap of the mails
    //    ready to be placed, earliest first.
    //
    // Rust note: `BinaryHeap` pops its largest element; wrapping the key
    // in `Reverse` makes it pop the smallest, the earliest date.
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut ready = BinaryHeap::new();
    for i in (0..n).filter(|&i| canon[i] == i) {
        match parent[i] {
            Some(p) => children[p].push(i),
            None => ready.push(Reverse((headers[i].date, headers[i].id, i))),
        }
    }
    let mut order = Vec::with_capacity(n);
    while let Some(Reverse((_, _, i))) = ready.pop() {
        order.extend(copies[i].iter().copied());
        for &c in &children[i] {
            ready.push(Reverse((headers[c].date, headers[c].id, c)));
        }
    }
    Tree { order, parent, parent_missing, canon }
}

/// What [`split_by_list`] needs to know of a message, beside its
/// [`Headers`].
#[derive(Debug, Clone, Default)]
pub struct Audience {
    /// It came through a discussion list: `List-Post`, `X-BeenThere`, a
    /// Google Group (`sender_kind::DISCUSSION` in `message.sender_signals`).
    pub discussion: bool,
    /// The address of that list, when its headers give it
    /// (`message.list_addr`, `sender_kind::list_address`), lowercase.
    pub list: Option<String>,
    /// Its sender, lowercase.
    pub from: Option<String>,
    /// Its To and Cc, lowercase.
    pub recipients: Vec<String>,
}

/// The conversations a thread splits into when people answer a list in
/// private (`modele de donnees.md`, `thread`, "Réponses privées à une
/// liste"; `docs/thread-display.md`, "Private replies to a list"): for
/// each message, the number of its conversation, 0 for the one of the
/// list, then 1, 2… in the order of their first mail.
///
/// The case: a mail sent to a list, then answers to the user alone, each
/// an exchange of its own. Threading joins whatever cites what, so they
/// were one conversation, the exchanges interleaved, filed together.
///
/// 1. The lists: the addresses the list mails of the thread give
///    (`List-Post`…). Without one, nothing is split: a mail without the
///    list's address could not be told from a reply to all that came
///    straight to the user (a reply to the list and to the user reaches
///    the user once, often without the list's headers).
/// 2. A mail is on the list when it came through it (or one of its copies
///    did: the user's own mail in Sent is the one the list sent back), or
///    when the list's address is in its To or Cc.
/// 3. A mail that is not on the list and answers one that is leaves the
///    list: it starts a conversation of its own, and every mail that
///    answers it, down its tree, follows it, even one that puts the list
///    back in copy.
/// 4. Two exchanges that leave the list with the same people (the sender
///    and recipients of their first mail, less the user and the list) are
///    one: a server that rewrites the `Message-ID` of the mails it sends
///    (Exchange does) leaves the answer to the user's private reply citing
///    an id the database does not know, so it seems to answer the list's
///    mail itself; and someone who answers the list's mail twice in
///    private is still one exchange.
///
/// Only a list makes a split. A mail to several people answered by one of
/// them alone stays in its conversation: in a small group, an answer to
/// the user alone is often part of the same discussion. And while the
/// mail of the list is absent (the replies came first), nothing tells the
/// replies apart: they stay together until it arrives.
pub fn split_by_list(headers: &[Headers], audience: &[Audience], own: &BTreeSet<String>) -> Vec<usize> {
    let n = headers.len();
    // 1. The addresses of the lists.
    let lists: BTreeSet<&str> = audience.iter().filter_map(|a| a.list.as_deref()).filter(|l| !l.is_empty()).collect();
    if lists.is_empty() {
        // No list known: nothing to split (the usual case, at once).
        return vec![0; n];
    }
    let tree = build(headers);
    // 2. The mails on the list, by the row that stands for them.
    let mut on_list = vec![false; n];
    for i in 0..n {
        let a = &audience[i];
        if a.discussion || a.recipients.iter().any(|r| lists.contains(r.as_str())) {
            on_list[tree.canon[i]] = true;
        }
    }
    // 3. In reading order, a parent is placed before its children.
    let mut part = vec![0usize; n];
    let mut next = 1;
    for &i in &tree.order {
        let mail = tree.canon[i];
        if mail != i {
            part[i] = part[mail];
            continue;
        }
        part[i] = match tree.parent[i] {
            // It leaves the list: a conversation of its own.
            Some(p) if on_list[p] && !on_list[i] => {
                let new = next;
                next += 1;
                new
            }
            Some(p) => part[p],
            None => 0,
        };
    }
    // 4. The people of each exchange, from its first mail (reading order).
    let mut first: Vec<Option<usize>> = vec![None; next];
    for &i in &tree.order {
        first[part[i]].get_or_insert(i);
    }
    let mut by_people: HashMap<BTreeSet<&str>, usize> = HashMap::new();
    // `same[p]`: the exchange `p` is one with; then numbered again in the
    // order of their first mail.
    let mut same: Vec<usize> = (0..next).collect();
    for p in 1..next {
        let Some(i) = first[p] else { continue };
        let a = &audience[i];
        let people: BTreeSet<&str> = a
            .from
            .iter()
            .chain(&a.recipients)
            .map(String::as_str)
            .filter(|x| !own.contains(*x) && !lists.contains(x))
            .collect();
        if !people.is_empty() {
            same[p] = *by_people.entry(people).or_insert(p);
        }
    }
    let mut number: Vec<Option<usize>> = vec![None; next];
    let mut count = 0;
    for &i in &tree.order {
        let p = same[part[i]];
        if number[p].is_none() {
            number[p] = Some(count);
            count += 1;
        }
    }
    part.iter().map(|&p| number[same[p]].unwrap_or(0)).collect()
}

/// Adds to `headers` (messages of the thread `thread_id`) their
/// `References`, in one query, in header order (the primary key of
/// `message_reference`).
pub(crate) fn add_references(conn: &rusqlite::Connection, thread_id: i64, headers: &mut [Headers]) -> crate::Result<()> {
    let at: HashMap<i64, usize> = headers.iter().enumerate().map(|(i, h)| (h.id, i)).collect();
    let mut stmt = conn.prepare_cached(
        "SELECT r.message_id, r.ref_msgid
           FROM message m
           JOIN message_reference r ON r.message_id = m.id
          WHERE m.thread_id = ?1
          ORDER BY r.message_id, r.position",
    )?;
    let mut rows = stmt.query([thread_id])?;
    while let Some(r) = rows.next()? {
        if let Some(&i) = at.get(&r.get::<_, i64>(0)?) {
            headers[i].references.push(r.get(1)?);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mail: id, Message-ID, In-Reply-To, References, date.
    fn h(id: i64, msgid: &str, irt: Option<&str>, refs: &[&str], date: i64) -> Headers {
        Headers {
            id,
            msgid: (!msgid.is_empty()).then(|| msgid.to_string()),
            in_reply_to: irt.map(str::to_string),
            references: refs.iter().map(|r| r.to_string()).collect(),
            date,
        }
    }

    /// The ids, in reading order.
    fn ids(hs: &[Headers], t: &Tree) -> Vec<i64> {
        t.order.iter().map(|&i| hs[i].id).collect()
    }

    #[test]
    fn a_reply_comes_after_the_mail_it_answers_and_knows_it() {
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "b1", Some("root"), &["root"], 120),
            h(4, "a2", Some("a1"), &["root", "a1"], 130),
        ];
        let t = build(&hs);
        assert_eq!(ids(&hs, &t), vec![1, 2, 3, 4]);
        assert_eq!(t.parent, vec![None, Some(0), Some(0), Some(1)]);
        assert!(t.parent_missing.iter().all(|m| !m));
    }

    #[test]
    fn copies_of_a_mail_share_its_place() {
        // The user's mail in Sent, and the copy the list sent back.
        let hs = vec![h(1, "root", None, &[], 100), h(2, "root", None, &[], 101), h(3, "a1", Some("root"), &["root"], 110)];
        let t = build(&hs);
        assert_eq!(t.canon, vec![0, 0, 2]);
        assert_eq!(t.parent[1], None);
        assert_eq!(ids(&hs, &t), vec![1, 2, 3]);
    }

    #[test]
    fn a_reply_to_a_mail_absent_from_the_thread_is_said_and_hangs_on_the_nearest() {
        // The user's answer to a1 never reached the database.
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "a2", Some("me-a"), &["root", "a1", "me-a"], 160),
        ];
        let t = build(&hs);
        assert!(t.parent_missing[2]);
        assert_eq!(t.parent[2], Some(1));
    }

    #[test]
    fn a_sent_copy_recorded_late_comes_before_the_answer_to_it() {
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "a2", Some("me-a"), &["root", "a1", "me-a"], 160),
            h(4, "me-a", Some("a1"), &["root", "a1"], 200),
        ];
        let t = build(&hs);
        assert_eq!(ids(&hs, &t), vec![1, 2, 4, 3]);
    }

    #[test]
    fn a_reply_that_only_writes_references_finds_its_parent() {
        let hs = vec![h(1, "root", None, &[], 100), h(2, "a1", None, &["root"], 110)];
        let t = build(&hs);
        assert_eq!(t.parent[1], Some(0));
        assert!(!t.parent_missing[1]);
    }

    #[test]
    fn a_cycle_is_cut_and_every_mail_is_placed() {
        let hs = vec![h(1, "x", Some("y"), &["y"], 100), h(2, "y", Some("x"), &["x"], 110)];
        let t = build(&hs);
        assert_eq!(ids(&hs, &t), vec![1, 2]);
        assert_eq!(t.parent[0], None);
        assert_eq!(t.parent[1], Some(0));
    }

    #[test]
    fn a_mail_citing_itself_is_its_own_root() {
        let t = build(&[h(1, "x", Some("x"), &["x"], 100)]);
        assert_eq!(t.parent[0], None);
        assert!(!t.parent_missing[0]);
    }

    #[test]
    fn mails_without_message_id_stay_in_date_order() {
        let hs = vec![h(1, "", None, &[], 120), h(2, "", None, &[], 100)];
        assert_eq!(ids(&hs, &build(&hs)), vec![2, 1]);
    }

    #[test]
    fn an_empty_thread() {
        assert!(build(&[]).order.is_empty());
        assert!(split_by_list(&[], &[], &BTreeSet::new()).is_empty());
    }

    #[test]
    fn a_long_chain_is_fast() {
        // 5,000 mails, each answering the previous one: linear work.
        let hs: Vec<Headers> = (0..5_000)
            .map(|i| {
                let prev = (i > 0).then(|| format!("m{}", i - 1));
                h(i, &format!("m{i}"), prev.as_deref(), &[], 1_000 - i)
            })
            .collect();
        let started = std::time::Instant::now();
        let t = build(&hs);
        assert_eq!(t.order, (0..5_000).collect::<Vec<_>>());
        assert!(started.elapsed().as_millis() < 200);
    }

    // --- split_by_list ---------------------------------------------------

    const ME: &str = "me@x.example";
    const LIST: &str = "club@lists.example";

    fn own() -> BTreeSet<String> {
        [ME.to_string()].into()
    }

    /// Who sent a mail, to whom, and whether it came through the list (its
    /// headers then name the list).
    fn aud(from: &str, to: &[&str], discussion: bool) -> Audience {
        Audience {
            discussion,
            list: discussion.then(|| LIST.to_string()),
            from: Some(from.to_string()),
            recipients: to.iter().map(|r| r.to_string()).collect(),
        }
    }

    /// The case of the function: the user writes to the list (in Sent, and
    /// the copy the list sends back), Alice, Bob and Carol answer the user
    /// alone, the user answers Alice and Bob, Alice and Bob again.
    fn list_and_private_replies() -> (Vec<Headers>, Vec<Audience>) {
        let rows = [
            (h(1, "root", None, &[], 100), aud(ME, &[LIST], false)),
            (h(2, "root", None, &[], 101), aud(ME, &[LIST], true)),
            (h(3, "a1", Some("root"), &["root"], 110), aud("alice@a.example", &[ME], false)),
            (h(4, "b1", Some("root"), &["root"], 120), aud("bob@b.example", &[ME], false)),
            (h(5, "c1", Some("root"), &["root"], 130), aud("carol@c.example", &[ME], false)),
            (h(6, "me-a", Some("a1"), &["root", "a1"], 140), aud(ME, &["alice@a.example"], false)),
            (h(7, "me-b", Some("b1"), &["root", "b1"], 150), aud(ME, &["bob@b.example"], false)),
            (h(8, "a2", Some("me-a"), &["root", "a1", "me-a"], 160), aud("alice@a.example", &[ME], false)),
            (h(9, "b2", Some("me-b"), &["root", "b1", "me-b"], 170), aud("bob@b.example", &[ME], false)),
        ];
        rows.into_iter().unzip()
    }

    #[test]
    fn private_answers_to_a_list_are_conversations_of_their_own() {
        let (hs, aud) = list_and_private_replies();
        // The list's (the user's mail and its copy), Alice's, Bob's,
        // Carol's: numbered in the order of their first mail.
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0, 1, 2, 3, 1, 2, 1, 2]);
    }

    #[test]
    fn the_split_does_not_depend_on_the_order_the_mails_came_in() {
        let (hs, aud) = list_and_private_replies();
        let by_id = |hs: &[Headers], parts: &[usize]| {
            // The conversation of each mail, as the set of ids it holds.
            let mut groups: Vec<Vec<i64>> = Vec::new();
            for p in 0..=*parts.iter().max().unwrap() {
                let mut g: Vec<i64> = hs.iter().zip(parts).filter(|(_, q)| **q == p).map(|(m, _)| m.id).collect();
                g.sort();
                groups.push(g);
            }
            groups.sort();
            groups
        };
        let expected = by_id(&hs, &split_by_list(&hs, &aud, &own()));
        // Reversed, then the copy of the list first: same conversations.
        let (mut rh, mut ra) = (hs.clone(), aud.clone());
        rh.reverse();
        ra.reverse();
        assert_eq!(by_id(&rh, &split_by_list(&rh, &ra, &own())), expected);
        let (mut sh, mut sa) = (hs.clone(), aud.clone());
        sh.swap(0, 1);
        sa.swap(0, 1);
        assert_eq!(by_id(&sh, &split_by_list(&sh, &sa, &own())), expected);
    }

    #[test]
    fn a_discussion_on_the_list_stays_one_conversation() {
        // Everyone answers through the list.
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "b1", Some("a1"), &["root", "a1"], 120),
        ];
        let aud = vec![
            aud("carol@c.example", &[LIST], true),
            aud("alice@a.example", &[LIST], true),
            aud("bob@b.example", &[LIST], true),
        ];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0, 0]);
    }

    #[test]
    fn an_answer_to_the_list_and_the_user_stays_on_the_list() {
        // Reply to all: the list in copy, received through the list or not.
        let hs = vec![h(1, "root", None, &[], 100), h(2, "a1", Some("root"), &["root"], 110)];
        let aud = vec![aud(ME, &[LIST], true), aud("alice@a.example", &[ME, LIST], false)];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0]);
    }

    #[test]
    fn a_mail_to_several_people_answered_by_one_is_not_split() {
        // No list: Alice and Bob in To, Alice answers the user alone.
        let hs = vec![h(1, "root", None, &[], 100), h(2, "a1", Some("root"), &["root"], 110)];
        let aud = vec![aud(ME, &["alice@a.example", "bob@b.example"], false), aud("alice@a.example", &[ME], false)];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0]);
    }

    #[test]
    fn a_private_exchange_that_puts_the_list_back_stays_private() {
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "me-a", Some("a1"), &["root", "a1"], 120),
        ];
        let aud = vec![
            aud("carol@c.example", &[LIST], true),
            aud("alice@a.example", &[ME], false),
            aud(ME, &["alice@a.example", LIST], false),
        ];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 1, 1]);
    }

    #[test]
    fn without_the_mail_of_the_list_the_replies_stay_together() {
        // The first mail has not arrived yet: nothing says the replies
        // left a list.
        let hs = vec![h(3, "a1", Some("root"), &["root"], 110), h(4, "b1", Some("root"), &["root"], 120)];
        let aud = vec![aud("alice@a.example", &[ME], false), aud("bob@b.example", &[ME], false)];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0]);
    }

    #[test]
    fn exchanges_with_the_same_person_are_one() {
        // The user's private reply to Alice went through a server that
        // rewrote its Message-ID: Alice's answer cites an id absent from
        // the database, and hangs on the list's mail. And Bob answers the
        // list's mail twice in private.
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "me-a-sent", Some("a1"), &["root", "a1"], 120),
            h(4, "a2", Some("me-a-rewritten"), &["root", "me-a-rewritten"], 130),
            h(5, "b1", Some("root"), &["root"], 140),
            h(6, "b1bis", Some("root"), &["root"], 150),
        ];
        let aud = vec![
            aud(ME, &[LIST], true),
            aud("alice@a.example", &[ME], false),
            aud(ME, &["alice@a.example"], false),
            aud("alice@a.example", &[ME], false),
            aud("bob@b.example", &[ME], false),
            aud("bob@b.example", &[ME], false),
        ];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 1, 1, 1, 2, 2]);
    }

    #[test]
    fn without_the_lists_address_nothing_is_split() {
        // A list mail whose headers do not give the list's address
        // (`X-BeenThere` alone, empty): a reply to all that reached the
        // user straight could not be told from a private one.
        let hs = vec![h(1, "root", None, &[], 100), h(2, "a1", Some("root"), &["root"], 110)];
        let mut aud = vec![aud("carol@c.example", &[LIST], true), aud("alice@a.example", &[ME], false)];
        aud[0].list = None;
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0]);
    }

    #[test]
    fn the_users_own_mail_to_the_list_is_on_it_without_its_copy() {
        // The list did not send the user's mail back, but someone answered
        // through the list: its To names the list.
        let hs = vec![
            h(1, "root", None, &[], 100),
            h(2, "a1", Some("root"), &["root"], 110),
            h(3, "b1", Some("root"), &["root"], 120),
        ];
        let aud = vec![
            aud(ME, &[LIST], false),
            aud("alice@a.example", &[LIST], true),
            aud("bob@b.example", &[ME], false),
        ];
        assert_eq!(split_by_list(&hs, &aud, &own()), vec![0, 0, 1]);
    }
}
