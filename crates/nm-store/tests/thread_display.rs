//! Simplified display of a thread through `get_thread` (`clean.rs`): a real
//! conversation imported from an mbox, then read back as a client does.

use std::sync::Mutex;

use nm_core::Source;
use nm_store::Store;
use nm_store::import::{ImportOptions, import_mbox};
use nm_store::raw::RawStore;

const MBOX: &str = "From a Mon Nov  2 10:00:00 2026
From: Alice <alice@x.org>
To: me@x.org
Subject: Chantier
Message-ID: <1@x>

Peux-tu passer jeudi sur le chantier pour valider les plans du rez-de-chaussee ?

--\x20
Alice Martin
Atelier Dupuis

From me Mon Nov  2 11:00:00 2026
From: me@x.org
To: alice@x.org
Cc: bob@x.org
Subject: Re: Chantier
Message-ID: <2@x>
In-Reply-To: <1@x>

Oui, jeudi 10 h.

Envoyé de mon iPhone

Le 2 nov. 2026 a 10:00, Alice <alice@x.org> a ecrit :
> Peux-tu passer jeudi sur le chantier pour valider les plans du rez-de-chaussee ?

From a Mon Nov  2 12:00:00 2026
From: Alice <alice@x.org>
To: me@x.org
Cc: bob@x.org
Subject: Re: Chantier
Message-ID: <3@x>
In-Reply-To: <2@x>

Le 2 nov. 2026 a 11:00, me@x.org a ecrit :
> Oui, jeudi 10 h.
";

fn thread() -> Vec<nm_api::MessageView> {
    thread_of(MBOX)
}

/// The messages of the conversation imported from `mbox`, as `get_thread`
/// returns them, for the user `me@x.org`.
fn thread_of(mbox: &str) -> Vec<nm_api::MessageView> {
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let path = dir.path().join("t.mbox");
    // The attribution lines use "a ecrit" without accent in the fixture, so
    // add the accented form expected by the rules.
    std::fs::write(&path, mbox.replace("a ecrit :", "a écrit :")).unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let opts = ImportOptions {
        path,
        account: "t".into(),
        address: "me@x.org".into(),
        mark_correspondents: false,
        source: Source::Cli,
        batch_size: 10,
        lock_budget: nm_store::import::LOCK_BUDGET,
    };
    import_mbox(&store, &raw, &opts, &mut |_, _, _| {}).unwrap();
    let store = store.into_inner().unwrap();
    let id: i64 = store.conn().query_row("SELECT thread_id FROM message LIMIT 1", [], |r| r.get(0)).unwrap();
    store.get_thread(id, &[]).unwrap().1
}

fn kinds(m: &nm_api::MessageView) -> Vec<(&str, bool)> {
    m.segments.iter().map(|s| (s.kind.as_str(), s.hidden)).collect()
}

#[test]
fn each_message_shows_what_it_brings() {
    let t = thread();
    assert_eq!(t.len(), 3);
    assert_eq!(kinds(&t[0]), vec![("text", false), ("signature", true)]);
    assert_eq!(kinds(&t[1]), vec![("text", false), ("boilerplate", true), ("quote_tail", true)]);
    assert_eq!(t[1].segments[0].text, "Oui, jeudi 10 h.");
    // The quoted history is in the thread (first message).
    assert!(t[1].segments[2].in_thread);
    // The last message only quotes the previous one.
    assert!(t[2].only_quotes);
    assert_eq!(kinds(&t[2]), vec![("quote_tail", true)]);
    // Each message writes or quotes something: none is without text.
    assert!(t.iter().all(|m| !m.no_text));
}

#[test]
fn a_message_without_text_is_flagged_no_text() {
    // A question, then an answer with a signature alone: nothing written,
    // nothing quoted (`docs/thread-display.md`).
    let mbox = "From a Mon Nov  2 10:00:00 2026
From: Alice <alice@x.org>
To: me@x.org
Subject: Plans
Message-ID: <1@x>

Tu as recu les plans du rez-de-chaussee ?

From b Mon Nov  2 11:00:00 2026
From: Bob <bob@x.org>
To: alice@x.org
Subject: Re: Plans
Message-ID: <2@x>
In-Reply-To: <1@x>

--\x20
Bob Martin
";
    let t = thread_of(mbox);
    assert_eq!(t.len(), 2);
    assert!(!t[0].no_text);
    assert!(t[1].no_text && !t[1].only_quotes);
}

#[test]
fn only_the_latest_and_unread_messages_are_unfolded() {
    let t = thread();
    // Imported mail is read: only the latest is open.
    assert_eq!(t.iter().map(|m| m.expanded).collect::<Vec<_>>(), vec![false, false, true]);
}

#[test]
fn recipients_are_shown_only_when_they_change() {
    let t = thread();
    // First: a single recipient; second: recipients changed (Alice + Bob);
    // third: the same recipients as the second... minus Alice, plus me.
    assert!(!t[0].show_recipients);
    assert!(t[1].show_recipients);
    assert!(t[2].show_recipients);
}

#[test]
fn a_mail_alone_always_shows_its_recipients() {
    // A single mail to the user alone: nothing to compare with, the
    // recipients are shown all the same (`ui.md`, "En-têtes allégés").
    let t = thread_of(
        "From a Mon Nov  2 10:00:00 2026
From: Alice <alice@x.org>
To: me@x.org
Subject: Seul
Message-ID: <solo@x>

Un mail seul.
",
    );
    assert_eq!(t.len(), 1);
    assert!(t[0].show_recipients);
    // Without any recipient (a Bcc only), there is nothing to show.
    let t = thread_of(
        "From a Mon Nov  2 10:00:00 2026
From: Alice <alice@x.org>
Subject: Sans destinataire
Message-ID: <none@x>

Personne en To ni en Cc.
",
    );
    assert!(!t[0].show_recipients);
}

/// A HEY reply (nicemailer://m/22444dae0bd7): the mail it answers is quoted
/// in a bare `<blockquote>` under `<div>On … wrote:</div>`, that mail's
/// signature left outside the quote, the older history under it. The text
/// view hides everything from the attribution down; the HTML gets the
/// core's marker on the attribution's `<div>` (`html_tail.rs`), so that the
/// HTML view hides the same.
const HEY: &str = "From p Thu Jul 23 18:00:00 2026
From: Tremble <tremble@x.org>
To: me@x.org
Subject: La Palme
Message-ID: <1@x>
Content-Type: text/plain; charset=utf-8

Coucou Lucille
Bravo pour cette etape et merci beaucoup.

Tremble
Architecte
12 rue des Tilleuls, Lyon 69003

From me Thu Jul 23 19:00:00 2026
From: me@x.org
To: tremble@x.org
Subject: Re: La Palme
Message-ID: <2@x>
In-Reply-To: <1@x>
Content-Type: multipart/alternative; boundary=\"B\"

--B
Content-Type: text/plain; charset=utf-8

Super bravo Lucille !
Merci

On July 23, 2026, \"Tremble\" <tremble@x.org> wrote:
> Coucou Lucille
> Bravo pour cette etape et merci beaucoup.

Tremble
Architecte
12 rue des Tilleuls, Lyon 69003

> Le jeu. 23 juil. 2026 a 16:25, Lucille <p@x.org> a ecrit :
> > Voici la promesse de vente.
--B
Content-Type: text/html; charset=utf-8

<div class=\"trix-content\"><div>Super bravo Lucille !<br>Merci<br><br></div><div>On July 23, 2026, \"Tremble\" &lt;tremble@x.org&gt; wrote:</div><blockquote>Coucou Lucille<br>Bravo pour cette etape et merci beaucoup.</blockquote><div><table><tr><td>Tremble<br>Architecte<br>12 rue des Tilleuls, Lyon 69003</td></tr></table></div><blockquote>Le jeu. 23 juil. 2026 a 16:25, Lucille &lt;p@x.org&gt; a ecrit :<blockquote>Voici la promesse de vente.</blockquote></blockquote></div>
--B--
";

#[test]
fn a_hey_reply_hides_its_history_in_text_and_in_html() {
    let t = thread_of(HEY);
    assert_eq!(t.len(), 2);
    assert_eq!(kinds(&t[1]), vec![("text", false), ("quote_tail", true)]);
    assert_eq!(t[1].segments[0].text, "Super bravo Lucille !\nMerci");
    let html = t[1].body_html.as_deref().unwrap();
    assert!(html.contains("<div data-nm-tail>On July 23, 2026"), "{html}");
    assert_eq!(html.matches("data-nm-tail").count(), 1);
    // The first mail has no history: its HTML is left as it is.
    assert!(t[0].body_html.as_deref().is_none_or(|h| !h.contains("data-nm-tail")));
}

/// Mail on iOS answering an HTML mail sent to a group: its HTML part
/// quotes that mail in a `<blockquote type="cite">`, but its text part
/// copies it under the attribution line without any `>`, the group's `-- `
/// footer included. The text view showed the whole earlier mail as the
/// sender's text, and took the footer for their signature.
const IOS_UNQUOTED: &str = "From a Fri Dec 11 10:12:00 2026
From: Alice Martin <alice@x.org>
To: club@x.org
Subject: Programme de samedi
Message-ID: <1@x>
Content-Type: text/plain; charset=utf-8

Bonjour a tous,

Voici le programme de samedi : depart a 9 h devant la mairie, pique-nique au lac.

Alice

--\x20
Vous recevez ce message car vous etes abonne au groupe Club.

From b Fri Dec 11 10:20:00 2026
From: Bruno Petit <bruno@x.org>
To: alice@x.org
Cc: me@x.org
Subject: Re: Programme de samedi
Message-ID: <2@x>
In-Reply-To: <1@x>
Content-Type: multipart/alternative; boundary=\"B\"

--B
Content-Type: text/plain; charset=utf-8

Merci Alice !

Je serai la.

Amities
Bruno Petit
06 12 34 56 78



Le 11 dec. 2026 a 10:12, Alice Martin <alice@x.org> a ecrit :

Bonjour a tous,

Voici le programme de samedi : depart a 9 h devant la mairie, pique-nique au lac.

Alice

--\x20
Vous recevez ce message car vous etes abonne au groupe Club.
--B
Content-Type: text/html; charset=utf-8

<div>Merci Alice !</div><div><br></div><div>Je serai la.</div><div><br></div><div>Amities<br>Bruno Petit<br>06 12 34 56 78</div><div><br><blockquote type=\"cite\"><div>Le 11 dec. 2026 a 10:12, Alice Martin &lt;alice@x.org&gt; a ecrit :</div><div>Bonjour a tous,</div><div>Voici le programme de samedi : depart a 9 h devant la mairie, pique-nique au lac.</div><div>Alice</div>-- <br>Vous recevez ce message car vous etes abonne au groupe Club.</blockquote></div>
--B--
";

#[test]
fn an_unquoted_history_in_the_text_part_is_hidden() {
    let t = thread_of(IOS_UNQUOTED);
    assert_eq!(t.len(), 2);
    // Bruno's name and phone, under his closing, are his identity block
    // (`clean::fold_identity_block`).
    assert_eq!(kinds(&t[1]), vec![("text", false), ("signature", true), ("quote_tail", true)]);
    assert_eq!(t[1].segments[0].text, "Merci Alice !\n\nJe serai la.\n\nAmities");
    assert_eq!(t[1].segments[1].text, "Bruno Petit\n06 12 34 56 78");
    // The history is the first mail of the conversation.
    assert!(t[1].segments[2].in_thread);
    // The group's footer belongs to the history, not to Bruno.
    assert!(t[1].segments[2].text.contains("abonne au groupe Club"));
    assert!(!t[1].only_quotes);
}

/// nicemailer://m/58ad3199f83a: Outlook puts the signature (with its
/// confidentiality notice, one paragraph) where the cursor is, and the
/// sender typed "Bien à vous," under it, above the history. The signature
/// and the closing are hidden in the text, and from the signature on in
/// the HTML.
const OUTLOOK_CLOSING_UNDER: &str = "From j Mon Oct 26 12:00:00 2026
From: Jade <h@x.org>
To: me@x.org
Subject: RE: le dossier
Message-ID: <30@x>
Content-Type: multipart/alternative; boundary=\"O\"

--O
Content-Type: text/plain; charset=utf-8

Bonjour Monsieur,

Nous restons disponibles pour tout échange.

Iris MONTCLAR
Associée / Partner
75008 PARIS
AVIS : Ce message est strictement confidentiel et destiné exclusivement à l’usage du destinataire.



Bien à vous,



De : Paul Martin <me@x.org>
Envoyé : lundi 26 octobre 2026 10:46
À : Jade <h@x.org>
Objet : Re: le dossier

Bonjour,
--O
Content-Type: text/html; charset=utf-8

<div><p>Bonjour Monsieur,</p><p>Nous restons disponibles pour tout échange.</p><p>Iris MONTCLAR<br>Associée / Partner<br>75008 PARIS</p><p>AVIS : Ce message est strictement confidentiel et destiné exclusivement à l’usage du destinataire.</p><p>Bien à vous,</p><div><p>De : Paul Martin &lt;me@x.org&gt;<br>Envoyé : lundi 26 octobre 2026 10:46<br>À : Jade &lt;h@x.org&gt;<br>Objet : Re: le dossier</p><p>Bonjour,</p></div></div>
--O--
";

#[test]
fn a_closing_under_an_outlook_signature_is_hidden_with_it() {
    let t = thread_of(OUTLOOK_CLOSING_UNDER);
    assert_eq!(kinds(&t[0]), vec![("text", false), ("boilerplate", true), ("quote_tail", true)]);
    assert_eq!(t[0].segments[0].text, "Bonjour Monsieur,\n\nNous restons disponibles pour tout échange.");
    let html = t[0].body_html.as_deref().unwrap();
    assert!(html.contains("<p data-nm-tail>Iris MONTCLAR"), "{html}");
}

/// An entity followed by a curly quote in the reply's HTML ("&nbsp;» n’est",
/// the `’` 10 bytes after the `&`): reading the entity once cut that
/// character, and the whole conversation could not be opened (a thread of
/// 22 mails, November 2026). It opens, its history hidden as above.
#[test]
fn a_reply_with_an_entity_before_a_curly_quote_opens() {
    let mbox = HEY
        .replace("Super bravo Lucille !\n", "Le tableau « plan du rez-de-chaussée » n’est pas exact.\n")
        .replace("<div>Super bravo Lucille !<br>", "<div>Le tableau «&nbsp;plan du rez-de-chaussée&nbsp;» n’est pas exact.<br>");
    let t = thread_of(&mbox);
    assert_eq!(t.len(), 2);
    assert_eq!(t[1].segments[0].text, "Le tableau « plan du rez-de-chaussée » n’est pas exact.\nMerci");
    assert!(t[1].body_html.as_deref().unwrap().contains("<div data-nm-tail>On July 23, 2026"));
}

/// nicemailer://m/b00b99e7351c: Tremble writes once in the conversation,
/// with the signature of all his mails (a logo, his offices). His mail in
/// another conversation tells it is one: hidden in the text, and marked
/// in the HTML, where it is a table without any marker.
const SIGNED: &str = "From p Thu Jul 23 16:00:00 2026
From: Lucille <p@x.org>
To: me@x.org, tremble@x.org
Subject: Promesse
Message-ID: <10@x>
Content-Type: text/plain; charset=utf-8

Voici la promesse de vente signee ce matin.

From tremble Thu Jul 23 17:00:00 2026
From: Tremble <tremble@x.org>
To: p@x.org
Cc: me@x.org
Subject: Re: Promesse
Message-ID: <11@x>
In-Reply-To: <10@x>
Content-Type: multipart/alternative; boundary=\"S\"

--S
Content-Type: text/plain; charset=utf-8

Coucou Lucille
Bravo pour cette etape.



[image: https://www.tremble.example] <https://www.tremble.example>

Tremble
Architecte

12 rue des Tilleuls, Lyon 69003
<https://maps.example/82>

Merci de votre confiance.
--S
Content-Type: text/html; charset=utf-8

<div>Coucou Lucille<br>Bravo pour cette etape.</div><br><table><tr><td><img alt=\"logo\" src=\"cid:logo\"></td><td><p>Tremble<br>Architecte</p><p><a href=\"https://maps.example/82\">12 rue des Tilleuls, Lyon 69003</a></p><p>Merci de votre confiance.</p></td></tr></table>
--S--

From tremble Mon Jun  1 10:00:00 2026
From: Tremble <tremble@x.org>
To: me@x.org
Subject: Plans
Message-ID: <20@x>
Content-Type: text/plain; charset=utf-8

Voici les plans.



[image: photo] <https://www.tremble.example/>

Tremble
Architecte


12 rue des Tilleuls, Lyon 69003
<https://maps.example/82>

Merci de votre confiance.
";

#[test]
fn a_signature_known_from_other_conversations_is_hidden_in_text_and_html() {
    let t = thread_of(SIGNED);
    assert_eq!(t.len(), 2, "the conversation of the first message only");
    assert_eq!(kinds(&t[1]), vec![("text", false), ("signature", true)]);
    assert_eq!(t[1].segments[0].text, "Coucou Lucille\nBravo pour cette etape.");
    let html = t[1].body_html.as_deref().unwrap();
    assert!(html.contains("<br><table data-nm-tail>"), "{html}");
}

/// The same privacy notice sent to two of the user's accounts: the two mails
/// differ by the address above the greeting and the name in it
/// (nicemailer://m/74ce274196c4). What follows the greeting is the mail
/// itself, not a signature: nothing is hidden, in the text and in the HTML.
const NOTICE_PER_ACCOUNT: &str = "From n Mon Nov 30 08:00:00 2026
From: Exemple <noreply@exemple.example>
To: jean@example.org
Subject: Nouveaux parametres de confidentialite
Message-ID: <n1@exemple.example>
Content-Type: multipart/alternative; boundary=\"N\"

--N
Content-Type: text/plain; charset=utf-8

Logo Exemple

jean@example.org

Bonjour Jean,

Nous mettons a jour nos parametres de confidentialite.

Gerez-les depuis <(https://accounts.example/choose?Email=jean@example.org)>Mon activite.

Cet e-mail vous informe de modifications importantes de votre compte.
--N
Content-Type: text/html; charset=utf-8

<div>Logo Exemple</div><div>jean@example.org</div><p>Bonjour Jean,</p><p>Nous mettons a jour nos parametres de confidentialite.</p><p>Gerez-les depuis <a href=\"https://accounts.example/choose?Email=jean@example.org\">Mon activite</a>.</p><p>Cet e-mail vous informe de modifications importantes de votre compte.</p>
--N--

From n Mon Nov 30 07:59:00 2026
From: Exemple <noreply@exemple.example>
To: marie@example.com
Subject: Nouveaux parametres de confidentialite
Message-ID: <n2@exemple.example>
Content-Type: text/plain; charset=utf-8

Logo Exemple

marie@example.com

Bonjour Marie,

Nous mettons a jour nos parametres de confidentialite.

Gerez-les depuis <(https://accounts.example/choose?Email=marie@example.com)>Mon activite.

Cet e-mail vous informe de modifications importantes de votre compte.
";

#[test]
fn a_notice_sent_to_two_accounts_is_shown_whole_in_text_and_html() {
    let t = thread_of(NOTICE_PER_ACCOUNT);
    assert_eq!(t.len(), 1, "two mails, two conversations");
    assert_eq!(kinds(&t[0]), vec![("text", false)]);
    assert!(t[0].segments[0].text.contains("Nous mettons a jour"), "{}", t[0].segments[0].text);
    let html = t[0].body_html.as_deref().unwrap();
    assert!(!html.contains("data-nm-tail"), "{html}");
}

/// Two transfer notices of a bank, the fixture of `notice-robot.uiscript`:
/// they share all that follows the payer, and their HTML begins with a
/// hidden copy of the mail (nicemailer://m/a06b3e9b2e17).
///
/// Rust note: `include_str!` puts the file in the test at compile time.
const NOTICE_ROBOT: &str = include_str!("../../../apps/NiceMailer/UITests/fixtures/notice-robot.mbox");

#[test]
fn the_repeated_lines_of_a_robot_stay_in_sight_in_text_and_html() {
    let t = thread_of(NOTICE_ROBOT);
    assert_eq!(t.len(), 1, "two mails, two conversations");
    assert_eq!(kinds(&t[0]), vec![("text", false)]);
    assert!(t[0].segments[0].text.contains("Compte principal"), "{}", t[0].segments[0].text);
    assert!(!t[0].body_html.as_deref().unwrap().contains("data-nm-tail"));
}

#[test]
fn a_signature_is_hidden_in_the_part_shown_not_in_a_hidden_copy() {
    // The same mails written by a person: the repeated lines are hidden,
    // from the part of the HTML that is shown.
    let person = NOTICE_ROBOT
        .replace("Auto-Submitted: auto-generated\nPrecedence: bulk\n", "X-Mailer: Apple Mail (2.3826.400.131.1.6)\n")
        .replace("support@", "alice@");
    let t = thread_of(&person);
    assert_eq!(kinds(&t[0]), vec![("text", false), ("signature", true)]);
    let html = t[0].body_html.as_deref().unwrap();
    let mark = html.find("data-nm-tail").expect("marked");
    assert!(mark > html.find("<h1").unwrap(), "{html}");
}

#[test]
fn user_sender_kind_override_switches_repeated_line_folding() {
    // Importing `NOTICE_ROBOT` (automatic bank notices): initially classified
    // as robot, so repeated lines stay visible; overriding the address to
    // Person re-enables folding, and overriding back to Robot hides nothing.
    let dir = tempfile::tempdir().unwrap();
    let raw = RawStore::open(dir.path()).unwrap();
    let path = dir.path().join("n.mbox");
    std::fs::write(&path, NOTICE_ROBOT).unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let opts = ImportOptions {
        path,
        account: "a".into(),
        address: "me@example.org".into(),
        mark_correspondents: false,
        source: Source::Cli,
        batch_size: 10,
        lock_budget: nm_store::import::LOCK_BUDGET,
    };
    import_mbox(&store, &raw, &opts, &mut |_, _, _| {}).unwrap();
    let mut store = store.into_inner().unwrap();
    let (tid, addr_id): (i64, i64) = store
        .conn()
        .query_row("SELECT thread_id, from_address_id FROM message ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    let (_, msgs) = store.get_thread(tid, &[]).unwrap();
    assert_eq!(kinds(&msgs[0]), vec![("text", false)]);

    store.set_sender_kind(addr_id, Some(nm_core::SenderKind::Person), Source::App).unwrap();
    let (_, msgs) = store.get_thread(tid, &[]).unwrap();
    assert_eq!(kinds(&msgs[0]), vec![("text", false), ("signature", true)]);

    store.set_sender_kind(addr_id, Some(nm_core::SenderKind::Robot), Source::App).unwrap();
    let (_, msgs) = store.get_thread(tid, &[]).unwrap();
    assert_eq!(kinds(&msgs[0]), vec![("text", false)]);
}

/// The first mail of a correspondent, signed by an identity block that no
/// other rule finds (`clean::fold_identity_block`, `ui.md`, "Bloc
/// d'identité en fin de texte"): the text part, as Apple Mail writes it,
/// has no trace of the logo nor of the phone link; the HTML has both, in a
/// table. `{kind}`: headers that make the sender a person or a robot.
const IDENTITY_BLOCK: &str = "From a Mon Nov  2 10:00:00 2026
From: Alice Martin <alice@example.org>
To: me@x.org
Subject: Plans de la cuisine
Message-ID: <id1@example.org>
{kind}MIME-Version: 1.0
Content-Type: multipart/alternative; boundary=\"B\"

--B
Content-Type: text/plain; charset=utf-8

Bonjour,

Les plans de la cuisine sont en piece jointe.

Bien cordialement,

Alice Martin
Architecte d'interieur
Atelier Martin

--B
Content-Type: text/html; charset=utf-8

<div>Bonjour,</div><div><br></div><div>Les plans de la cuisine sont en piece jointe.</div><div><br></div><div>Bien cordialement,</div><div><br></div><table><tr><td><img src=\"https://example.org/logo.png\" width=\"60\"></td><td><b>Alice Martin</b><br>Architecte d'interieur<br>Atelier Martin<br><a href=\"tel:+33612345678\">06 12 34 56 78</a></td></tr></table>
--B--
";

#[test]
fn the_identity_block_of_a_person_is_hidden_in_text_and_html() {
    let t = thread_of(&IDENTITY_BLOCK.replace("{kind}", "X-Mailer: Apple Mail (2.3826.400.131.1.6)\n"));
    let m = &t[0];
    assert_eq!(kinds(m), vec![("text", false), ("signature", true)]);
    assert_eq!(m.segments[0].text, "Bonjour,\n\nLes plans de la cuisine sont en piece jointe.\n\nBien cordialement,");
    assert!(m.segments[1].text.starts_with("Alice Martin\nArchitecte"));
    // In the HTML, the table that holds it is the tail of the mail: the
    // reader hides it, logo included.
    let html = m.body_html.as_deref().unwrap();
    assert!(html.contains("<table data-nm-tail"), "{html}");
    assert!(!m.only_quotes && !m.no_text);
}

#[test]
fn the_identity_block_of_a_robot_stays_in_sight() {
    // An automatic mail: on robots' mails, the rule finds their content.
    let t = thread_of(&IDENTITY_BLOCK.replace("{kind}", "Auto-Submitted: auto-generated\nPrecedence: bulk\n"));
    assert_eq!(kinds(&t[0]), vec![("text", false)]);
    assert!(!t[0].body_html.as_deref().unwrap().contains("data-nm-tail"));
}

/// One mail of a conversation, in text and HTML, for the tests below.
fn both(id: u8, subject: &str, headers: &str, text: &str, html: &str) -> String {
    format!(
        "From x Sun Nov 29 0{id}:00:00 2026\nFrom: Alice Moreau <alice{id}@example.org>\nTo: bob@example.com\nSubject: {subject}\n\
         Date: Sun, 29 Nov 2026 0{id}:00:00 +0100\nMessage-ID: <quoted{id}@example.org>\n{headers}\
         Content-Type: multipart/alternative; boundary=\"B\"\n\n--B\nContent-Type: text/plain; charset=utf-8\n\n{text}\n\
         --B\nContent-Type: text/html; charset=utf-8\n\n{html}\n--B--\n\n"
    )
}

const PORT: &str = "Le bois de chêne arrive jeudi matin par bateau, et sera rangé dans le grand hangar.";

/// What a sender passes on in the marks of a quote is nowhere else in the
/// conversation: shown, in text and in HTML (`quoted.rs`, rule 3).
#[test]
fn a_quote_that_is_nowhere_else_is_content() {
    let html = format!("<div>Bonne lecture.</div><blockquote type=\"cite\"><p>{PORT}</p></blockquote>");
    let m = &thread_of(&both(1, "Lettre du port", "", &format!("Bonne lecture.\n\n> {PORT}"), &html))[0];
    assert!(m.segments.iter().all(|s| !s.hidden), "{:?}", kinds(m));
    assert_eq!(m.segments.last().unwrap().kind, "forward");
    let html = m.body_html.as_deref().unwrap();
    assert!(html.contains("<blockquote data-nm-keep") && !html.contains("data-nm-tail"), "{html}");
}

/// The same block answers a mail of the conversation: a quote (rule 1).
#[test]
fn a_quote_of_the_conversation_stays_hidden() {
    let first = both(1, "Bois", "", PORT, &format!("<p>{PORT}</p>"));
    let html = format!("<div>Entendu.</div><blockquote type=\"cite\"><p>{PORT}</p></blockquote>");
    let reply = both(2, "Re: Bois", "In-Reply-To: <quoted1@example.org>\n", &format!("Entendu.\n\n> {PORT}"), &html);
    let messages = thread_of(&(first + &reply));
    assert_eq!(messages.len(), 2);
    let tail = messages[1].segments.last().unwrap();
    assert!(tail.hidden && tail.in_thread && tail.kind == "quote_tail", "{:?}", kinds(&messages[1]));
    let html = messages[1].body_html.as_deref().unwrap();
    assert!(!html.contains("data-nm-keep") && !html.contains("data-nm-gap"), "{html}");
}

/// The answer to a mail that is missing: hidden, and the HTML says so once
/// (rule 2).
#[test]
fn a_quote_of_a_missing_mail_leaves_a_line_in_html() {
    let html = format!(
        "<div>Entendu.</div><div>Le 28 nov. 2026 à 10:52, Claire &lt;claire@example.org&gt; a écrit :</div><blockquote type=\"cite\"><p>{PORT}</p></blockquote>"
    );
    let text = format!("Entendu.\n\nLe 28 nov. 2026 à 10:52, Claire <claire@example.org> a écrit :\n\n> {PORT}");
    let m = &thread_of(&both(1, "Re: Bois", "", &text, &html))[0];
    let tail = m.segments.last().unwrap();
    assert!(tail.hidden && !tail.in_thread, "{:?}", kinds(m));
    let html = m.body_html.as_deref().unwrap();
    assert_eq!(html.matches(&format!("<a data-nm-gap href=\"nm://reveal/{}/html\"></a>", m.id)).count(), 1, "{html}");
    assert!(!html.contains("data-nm-keep"));
}

/// Outlook puts one header over replies and forwards: the subject decides
/// (rule 4). With the no-break spaces Outlook writes in French.
#[test]
fn the_subject_tells_an_outlook_forward_from_a_reply() {
    let html = format!(
        "<div><div>Pour info.</div><hr><div id=\"divRplyFwdMsg\"><b>De&nbsp;:</b> Claire &lt;claire@example.org&gt;<br><b>Envoyé&nbsp;:</b> samedi 28 novembre 2026 10:52<br><b>À&nbsp;:</b> Alice<br><b>Objet&nbsp;:</b> Bois</div><div>{PORT}</div></div>"
    );
    let text = format!("Pour info.\n\nDe : Claire <claire@example.org>\nEnvoyé : samedi 28 novembre 2026 10:52\nÀ : Alice\nObjet : Bois\n\n{PORT}");
    let forward = &thread_of(&both(1, "TR: Bois", "", &text, &html))[0];
    assert!(forward.segments.iter().all(|s| !s.hidden), "{:?}", kinds(forward));
    assert!(forward.body_html.as_deref().unwrap().contains("data-nm-keep id=\"nm-divRplyFwdMsg\""));
    let reply = &thread_of(&both(1, "RE: Bois", "", &text, &html))[0];
    assert!(reply.segments.iter().any(|s| s.hidden && s.kind == "quote_tail"), "{:?}", kinds(reply));
    let html = reply.body_html.as_deref().unwrap();
    assert!(html.contains("data-nm-gap") && !html.contains("data-nm-keep"), "{html}");
}

/// A sender cannot write the marks: they would hide text of their choice
/// behind a line of the app, or show what is hidden.
#[test]
fn a_mail_cannot_forge_the_marks_of_quotes() {
    let html = "<div>Bonjour.</div><blockquote type=\"cite\" data-nm-keep></blockquote><a data-nm-gap href=\"nm://reveal/1/html\">x</a>";
    let m = &thread_of(&both(1, "Bonjour", "", "Bonjour.", html))[0];
    let html = m.body_html.as_deref().unwrap();
    assert!(!html.contains("data-nm-") && !html.contains("nm://"), "{html}");
}
