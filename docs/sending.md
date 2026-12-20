# Replying and sending

How a reply is written in the app and sent by the core. The rules are those of `specifications/reponse.md` (v1), which narrows `brouillons.md` and applies `dossiers.md` ("Répondre à une conversation", "Écrire à quelqu'un vaut décision Inbox").

## In the app

| Key | Where | Effect |
| --- | --- | --- |
| `r` | a mail | reply to all to the mail under the reader's cursor (`ctrl-j` / `ctrl-k` move it); if a reply to that mail was started, it is resumed |
| `R` | a mail | reply to the sender only (`Reply-To` or the sender, never a Cc); a reply already started to the mail is resumed |
| `F` | a mail | forward it with its files: no recipient (the keys go to To), `Fwd:`, the block "---------- Forwarded message ---------" in the app's language, then the mail's text as it is; nothing is filed |
| `c` | anywhere in the list | a new mail from the account of the view; left empty, Escape drops it |
| ⌘↩ | the reply | send, after the undo delay (5 s); the status bar says "Sending in 5 s · z to cancel" |
| ⇧⌘↩ | the reply | "Send, then file the conversation in": `a` Archive, `w` Waiting, `t` Todo, `s` leave it where it is (each folder with its key and its name of Settings > Folders; `s` moves to `l` when a folder has it); the key (or a click) sends, Escape goes back to the text. On a new mail, "Send, then file this mail in": the mail written is what is filed, and `s` leaves it in Sent |
| Escape | the reply | back to the mail; the reply goes to Drafts (here and on the server), and `r` on the mail, or in Drafts `r`, Return or a click on the draft shown in the reader, reopens it |
| ⌘⎋ | the reply | abandon the reply; `z` gives it back with its text (⌘⌫ is the Mac's "delete to the start of the line", in the text) |
| ⇧⌘T | the reply | text only ↔ formatted text ([editor.md](editor.md)) |
| ⌃I | the reply | the AI menu ([ai.md](ai.md)); ⌘I is the italic |
| ⇥ ⇧⇥ | the reply | next / previous field: To, Cc, Bcc (when shown), Subject, the text; in the text they indent or outdent a list item, and elsewhere ⇧⇥ goes back to the field before the text (⇥ types a tab in text only) |
| ⌥⌘B | the reply | show the Bcc line and go to it |
| ⌥⌘F | the reply | "Send from": choose the address, and so the account, the mail leaves from (a click on the line "From" too); below |
| ⇧⌘A | the reply | attach files (the open panel); a drop on the reply, or ⌘V of files copied in the Finder, attaches too |
| `z` | after ⌘↩ | during the delay: the mail does not leave, and the reply opens again; once sent: undoes the filing of the conversation (not the sending) |

The reply takes the reader's place (the whole window with one column), with the mode `EDT` in the status bar. Under its subject, a line of its own holds its commands as buttons, each with its key: send, send then…, attach, from, format, keep (Escape), abandon; an empty subject reads "(no subject)", muted. A click does what the key does; the thin frame shows they can be clicked, the pointer over one fills it, and its tooltip says what it does. The keys shown follow `keymap.toml` (`ComposeCommands.swift`); Escape is written "esc", as every key of the app writes it. When the line is too narrow for the words, each button shows an icon of what it does instead (a paper plane to send, a paper clip to attach, a trash can to abandon…), not its key; its tooltip then gives the sentence and the key. Tooltips show after 300 ms in the whole app, rather than AppKit's second and a half (`Tooltips.swift`); `defaults write <bundle id> NSInitialToolTipDelay -int <ms>` sets another delay. From the top: the sending address with the key of the account that sends ("Me <me@x.fr> · perso"), To, Cc and Bcc (Bcc only when it has addresses or when ⌥⌘B or the **Bcc** button at the end of the Cc line opened it, a button framed as the commands, whose tooltip says what a click does; the button hides the line again while it is empty, never when it holds an address), one tag per address, wrapping when long, the subject, the line **Filing** ("Filing   Archive"), then the text. That line says where the conversation goes after sending, in the type of the other lines; it is absent where nothing can be filed (a forward, a conversation already outside the Inbox, Todo and Waiting). For a new mail it reads "stays in Sent" until another folder is chosen. A click on it, `⌥⌘R`, or Return or Space once Tab reached it (Tab goes To, Cc, Bcc, Subject, files, Filing, text; while the line has the keys its value is framed in the accent, with the hint "↩ to change · or the key of a folder") opens the choice of `⇧⌘↩` in its place, but nothing is sent (its tooltip, as the one of the line "From", says a click changes it and gives the key): `a` Archive, `w` Waiting, `t` Todo, `s` stays where it is (the keys and names of Settings > Folders); on the line, these letters also choose at once. Escape keeps the filing. The choice is saved in the draft at once (`after_send` of `update_draft`) and `⌘↩` applies it. The cursor starts at the top, above the line introducing the quotation ("On Nov 7, 2026, at 10:12, Alice <alice@x.fr> wrote:", in the app's language) and the quoted mail.

**The text is a standard Mac text field**: the editor of [editor.md](editor.md) (Tiptap, in a web view). Every key there is the Mac's (the arrows with ⌥ and ⌘, Shift to select, ⌘A ⌘C ⌘X ⌘V, ⌘Z ⇧⌘Z, the Emacs keys), and so are the mouse (a click, a double-click, dragging to select), spelling, dictation, Writing Tools, the Services menu and the apps that work on the selected text (Kerlig). The app takes only its own commands, all with a modifier (the table above): any other key goes to the editor. The editor reports the text after each pause of typing, and the app saves it then; ⌘↩, Escape and ⌘⎋ first ask the editor for the text as it is (`flush`), so the very last key typed is never lost.

**The subject and the address being typed** are one-line fields with the same editing keys as any macOS field (`LineEdit`): ← →, ⌥← ⌥→ by word, ⌘← ⌘→ and Home, End to the ends, ⌫, ⌥⌫ a word, and Shift with any of these moves selects (⇧⌥← the word before the cursor, again the one before it). ⌘A selects the whole line, ⌘C copies the selection, ⌘X cuts it, ⌘V pastes on one line (a pasted list of addresses becomes addresses at once). Typing or pasting replaces the selection, ⌫ removes it, ← and → end it at its start or its end. In the subject, ⌘A selects the subject, not every mail of the list.

## Recipients and subject

The keys go to one field at a time; the label of that field is in the accent colour, and a click on a line gives it the keys. The reply opens with the keys in the text.

In a recipient line, the text typed has the editing keys of a text field. Return, `,` or `;` make an address of it, and so do Tab, a click elsewhere, ⌘↩ and Escape. The core reads it (`parse_addresses`): `alice@x.fr`, `Alice <alice@x.fr>`, `"Dupont, J." <j@x.fr>`, `Alice Martin alice@x.fr`, `mailto:alice@x.fr`, several separated by commas, semicolons or line breaks; ⌘V reads a pasted list at once. What is not an address stays in its line, which takes the keys back, and the status bar says "Not an address: …"; ⌘↩ then sends nothing. An address already in To, Cc or Bcc is not added twice.

**Removing or correcting an address.** ⌫ in an empty line takes its last address back into the line, **selected**, as a macOS field reached with Tab: a second ⌫ wipes it, what is typed replaces it, and ← or → turns it into an ordinary text whose letters can be corrected. It used to come back with the caret at its end, so removing it meant deleting every character. A **click on an address** takes that one back the same way, wherever it sits in the three lines, so the ones after it no longer have to be taken back to reach it; what was being typed in the line becomes an address first, as a click elsewhere does, and nothing typed is lost.

From the first letter typed, up to 8 suggestions show under the line (`suggest_recipients`): addresses whose address, domain, name or a word of the name starts with the text; never a banned sender, an address of an account, or one already a recipient. ↓ ↑ choose, Return or a click takes one, Escape closes the list (a second Escape leaves the reply). The Mac's Contacts are not searched yet.

**In which order** (changed in November 2026, which ranked on the number of mails alone): by how recently the user wrote to the address, then by how often. The addresses written to in the last week come first, then those of the last month, the last quarter, the last year, those written to longer ago, and last those never written to; inside each of those groups, the address written to most often, then the one most heard from. Whom one writes to changes over the years: the address of this morning's correspondent is wanted before that of a heavy exchange long over. Groups rather than a score that fades by the day keep the order predictable — a list answered with ↓ and Return has to be — and hold it until a mail crosses the edge of a group.

The query scans `address` for at most 2,000 candidates, then counts and dates their mails through `idx_message_address_address` and `idx_message_from`. On a generated mailbox of 285,000 mails, one letter takes 61 ms (55 ms when only counting). The mails received are counted but not dated, on purpose: counting reads the index alone, while reading the date of every mail received from every candidate doubled that time, and what is wanted is when the user **wrote**.

The subject is a line of text; Return goes to the text. What changed is saved at the pause of typing, with the text: `update_draft` gets only the parts that changed (the body, a whole recipient list, the subject), in one revision; the core checks each address again (`compose::clean_recipients`: valid, once across the three lists, 500 at most) and refuses the save otherwise.

## Attachments

`⇧⌘A` opens the panel to choose files; files dropped on the reply, or copied in the Finder and pasted with ⌘V in the text, are attached too. A line "Files" lists them under the subject ("devis.pdf (240 KB)"); it is a field like the others (⇧Tab from the text reaches it, a click on a file too): ← → select a file, ⌫ removes it, Return goes back to the text. A folder is refused.

**Who reads the file.** The core runs as a launch agent and reads nothing outside its data directory: macOS protects Desktop, Documents and Downloads, and only the app was given the file. So the app copies it into `<data_dir>/incoming.noindex/` under a UUID (an APFS clone: instant, no space used until one of the two changes), off the main thread, then calls `add_draft_attachment` with that name, the file's name and its MIME type (from its extension). The core (`nm_store::outgoing`) accepts only a plain name (letters, digits, `-`), never a path nor a symbolic link, hashes the file while reading it once, and moves it into `outgoing.noindex/ab/<sha256>` (read-only, kept once whatever the number of drafts). From then on the draft no longer depends on the user's file. A refused file is deleted from `incoming.noindex` by the app.

**Limits.** Past 25 MB once encoded (base64 makes a file a third bigger), the status bar warns that many servers refuse such a mail; past 100 MB of files on a draft, the core refuses (the mail is built in memory).

**The mail.** With files, `build_message` writes a `multipart/mixed` message: the text, then each file in base64 (lines of 76 characters), its name in quotes when it is plain ASCII, else in RFC 2231 (`filename*0*=utf-8''caf%C3%A9…`, in pieces so that no line is long) and as an RFC 2047 word in `name` for older readers. The boundary comes from the `Message-ID`: the same draft gives the same bytes. The `send` action keeps such a message in `outgoing.noindex` and names it in its payload (`mime_blob`, `copy_blob`), so that reading the payloads of `pending_action` stays light.

**Editing a draft from Drafts.** In Drafts, the mail shown on the right is a draft: a click on it reopens it in the editor, as Return or `r` does (November 2026). The text view and the web view of the reader keep their clicks for selecting, so a transparent layer covers the draft there and takes the click instead (`DraftClickLayer`, `InterfaceController.readerEditsDraft`); the pointer is the text cursor over it and the tooltip says "Click to edit the draft". The text of a draft is selected in the editor, once reopened. Tests: `DraftReaderTests`, `drafts.uiscript`.

**Drafts.** Adding or removing a file is a revision: the copy in Drafts carries the files, and is written again only when the draft changed since the last one. The previous copy leaves the raw store with its row of Drafts.

**Clean-up.** `raw_gc` also runs `gc::collect_outgoing`, under the database's lock: rows of `outgoing_blob` that no draft attaches and no queued or running `send` action is made of go, with their files; files without a row older than `raw.gc_grace_secs`; files left in `incoming.noindex` for a day.

**Bcc.** The hidden recipients are in the SMTP envelope, never in the mail given to the server. The copy the user keeps has a `Bcc` header, to know who got it: the raw file, the row and the copy in Sent, the copy in Drafts. The core builds the MIME twice (same `Message-ID`), and the `send` action carries the second one (`mime_copy`) only when there are hidden recipients.

The text is saved by the core after each half-second without typing: a crash loses at most that much.

Then the status bar says what happened: "Sent · filed in Archive · z: undo the filing", "Sent, but the server refused: bad@x.fr (550 …)", or "Not sent: … · r on the mail to reopen the reply" (the draft is editable again, with its text).

## Choosing the filing

`⌘↩` files the conversation as the line "Filing" says: the core's preselection (`dossiers.md`, "Répondre à une conversation"). `⇧⌘↩` asks first, in a small menu shown **in the headers of the mail**, in place of that very line (as "Send from" takes the place of the line "From"), with the preselection marked:

- `a` Archive, `w` Waiting, `t` Todo;
- `s` leave it where it is, a **trial** option shown only in this menu: the mail is sent and its recipients get their decision, but the conversation is not touched at all: nothing moves, and its return mark ("↩ Todo") stays.

The choice is sent as `after_send` and saved in the draft (`draft.after_send`): `z` during the undo delay gives the reply back with it (the line "Filing" says "Waiting", or "stays where it is"), and the next `⌘↩` applies it. It wins over the preselection, which is worked out again when the server accepts the mail; but nothing moves a conversation that is no longer in the Inbox, Todo or Waiting by then. Where the core offers no filing (a conversation in Archive, Newsletter…, or a forward, which files nothing), `⇧⌘↩` says so and sends nothing.

### A new mail files itself

A new mail (`c`) answers no conversation, so there is nothing to file at the moment it is sent — but the mail written is often one to follow: a request whose answer is awaited belongs in Waiting, one to come back to in Todo. So `⇧⌘↩` offers the same menu, titled "Send, then file this mail in", with `s` "leave it in Sent" as the preselection: `⌘↩` alone leaves the mail in Sent, as before.

What moves is **the mail written**: its copy leaves Sent for the folder chosen, here and on the server, exactly as a move given from Sent on a conversation with nothing else does (`folder-workflow.md`). It happens **once the copy in Sent is made** (the end of the `append` phase, in the same transaction as the copy's UID): before that the copy does not exist on the server and its UID is unknown, so the server could not follow the move. The status bar says "Sent · filed in Waiting" as soon as the mail is accepted — the event `DraftSent` carries the folder in `filing` — and the list shows the move a moment later.

`z` after sending undoes the decisions taken on the recipients, **not** that filing: it happens after the undo token of the sending. The status bar does not offer it, and the mail is moved from its list like any other. A send whose copy in Sent never succeeds (a server unreachable to the last attempt, an account without a Sent folder) files nothing.

## Choosing the sender

**The address a reply starts from** (`compose::choose_sender`, `reponse.md`, section 4, "Adresse d'expédition"), the first rule that finds one:

1. a mail of the user (its From is one of the account's addresses): that address, so a reminder leaves from the alias the mail left from;
2. a mail delivered to an alias: the first address the receiving server delivered it to (`message.delivered_to`, the top `X-Original-To` then the top `Delivered-To`, kept since schema version 30) that is an identity, not a main address. The only trace of an alias reached in Bcc, through a list or a redirection;
3. an identity among the recipients, To then Cc, the main address first;
4. a mail delivered to a main address: that account (for a mail of an archive account, below);
5. the main address.

Rule 2 trusts an alias only: Gmail's `Delivered-To` is always the main address, and must not hide an alias written in To. A mail stored before version 30 has no delivery address and follows rules 1, 3 and 5.

Any mail can be sent from any account that can send: an account of `accounts.toml` with `[smtp]`, not read-only (with `NICEMAILER_FAKE_NETWORK`, the accounts the file does not declare too). `⌥⌘F`, or a click on the line "From", opens "Send from": every address of those accounts, each account's main address then its identities, in the order of the accounts, keyed `1` to `9` then by letter, the current one marked. A key (or a click) chooses; Escape goes back to the text. The panel takes **the place of the line "From"**, at the top of the mail, rather than the bottom-right corner the other questions use: as for "Send, then file…", the answer is read where the line it changes is. The status bar says "Sending from Sales <sales@work.fr> · work". With a single address there is nothing to choose, and the status bar says which it is.

The choice is saved with the draft at the next pause, like the other headers (`update_draft` with `from: {account_id, addr}`): the core checks that the account can send and that the address is one of its own, and takes the name `accounts.toml` gives it. Escape then `r` gives the reply back from the address chosen.

**A mail of an account that cannot send.** `r`, `R` and `F` on a mail of an archive account (an mbox import), of an IMAP account without `[smtp]`, or of a read-only one, no longer refuse: the core starts the reply from another account (`compose::choose_sender`), by the rules above across every account that can send: the account of the address the mail was sent from, delivered to or written to (that address), else the first account that can send, from its main address. The status bar says "This account cannot send: from me@work.fr · work · ⌥⌘F to change". Only when no account at all can send is the reply refused, with the reason. `c` in the view of such an account writes from the first account that can send.

**Where everything goes.** The draft stays in the account of the mail answered: its conversation, its row of Drafts and, for an IMAP account, its copy in the Drafts of that server. The account that sends is recorded in `draft.send_account_id` (schema version 7; NULL when it is the draft's own) and shown as `send_account_id` in `DraftView`. At sending, the `send` action is queued on the account that sends: its sender takes it, its SMTP server sends it, the mail becomes a row of its Sent folder and is copied to its Sent folder on the server. The conversation answered is filed in its own account, by the usual rules (an archive account's mail is in Archive: it stays there). The recipients are cleaned of the addresses of both accounts. The `Message-ID` of the draft, made from the address it started from, stays the same when the sender changes: its copies in Drafts are found by it.

**A new mail goes to the account that sends it.** It answers no conversation, and the account it was started from (the view's, when `c` was typed) was only a default: when its sender changes to an address of another account, the draft becomes that account's (`draft.account_id`; `send_account_id` NULL again). Its row of Drafts and its copy on the old server go at once (an action `delete` there), and the next closing writes it in the Drafts of the new account, queued for that server (`Store::edit_draft_changes`). A reply and a forward stay in the account of their mail. The undo of an abandoned new mail (`z`) writes it again from the account chosen.

## Forward and new mail

A forward (`create_draft` with `kind: forward`) is linked to the mail by `draft.forward_of_message_id` (schema version 6): `F` again on the mail reopens it. The core takes the mail's files (not its inline images) from its raw file into `outgoing.noindex`, as if the user had attached them; those it cannot take (a mail whose raw file is not here) are named in `warning`, and the text is forwarded all the same. No `In-Reply-To`: a forward is not a reply and files nothing.

A new mail (`kind: new`) is sent from the main address of the account the app names (the account of the view, or of the selected mail in the view of all accounts) if it can send, else from the first account that can (above). `close_draft` deletes a new mail left blank (no recipient, subject, text nor file) instead of copying it to Drafts.

Escape with a text that is not an address in a recipient line keeps the draft open, to be corrected. Quarantine refuses `R` and `F`, as it refuses `r`.

## The default mail app

NiceMailer can be the Mac's mail app: the one `mailto:` links open, in every app (a web page, a PDF, a note). Its bundle declares the `mailto` scheme next to `nicemailer` (`scripts/make-bundle.sh`), which lists it among the mail apps macOS offers; the choice is the user's:

- in the app's menu, **Make NiceMailer the Default Mail App…** (`DefaultMailApp`): macOS asks to confirm, in a dialog of its own, then the status bar says what was chosen ("NiceMailer is now the default mail app", "…already…", "The default mail app was not changed"). The app can never choose by itself. Under `swift run`, a bare executable macOS cannot register, the item says only the installed app can;
- or in Mail's settings, General › Default email reader.

**A `mailto:` link** (`MailtoLink`, RFC 6068), received from macOS (`onOpenURL`), clicked in a mail, or the address of an unsubscribe by mail, opens a new mail **in this app**: never handed to the system, which would open another app, or come back here. The new mail is the one `c` starts (from the account of the view), proposed by the core with the link's text (`prepare_draft` with `body`), then its To, Cc and Bcc read by the core as if typed (`parse_addresses`: what is not an address stays in its line, to be corrected, and the status bar says so) and its subject. The keys go to the text when the mail has a recipient, else to the To line. An unsubscribe says "Unsubscribe mail ready: send it to unsubscribe".

- **Only the recipients, the subject and the text are taken.** Every other field is left out, and named in the status bar ("Left out of the link: attach"): above all `attach=`, which some mail apps follow, so that a web page could attach a file of the Mac (`~/.ssh/id_ed25519`) to a mail sent without looking; `from`, `in-reply-to` and the like too: the account that sends is the app's choice, never a link's.
- A line break in the subject or an address list is made a space (no header written by a link); the text keeps its lines (CRLF made LF). A "+" stays a "+" (not a space, unlike a web form): `alice+devis@example.org`. Broken escapes are kept as written. The text is cut at 100,000 characters, a subject or an address list at 2,000: a link is written by anyone.
- **One mail at a time**: a link received while a mail is being written does not replace it; the status bar asks to finish or close it first.
- **Received before the core answered** (the link launched the app): kept, and opened once connected, as a deep link.

Tests: `MailtoParsingTests` (addresses, fields, `to=`, case, "+", "=", `attach=` and other fields left out, one line per header, broken escapes, lengths), `MailtoFlowTests` (a new mail filled in, shown on the mail screen; an address that is not one; the keys; a link clicked in a mail written here; one at a time; before the core), `DefaultMailAppTests` (accepted, already, refused, outside the bundle: macOS stood in for), `UnsubscribeTests` (an unsubscribe by mail written here) and `UITests/mailto.uiscript` (`url` and `defaultmail`, the Mac's own setting never read nor changed).

## What the core prepares

`create_draft` builds the reply from the mail answered (`nm_core::compose`, pure functions):

- **From**: the first of the account's addresses (main, then identities) among the mail's To and Cc, else the main address.
- **To / Cc** (reply to all): To is `Reply-To` or the sender, Cc the mail's To and Cc; a reply to one's own mail takes its recipients back. The account's addresses, duplicates and invalid addresses are removed; an empty To takes the first Cc; nobody left: the sender.
- **Subject**: `Re: ` added unless a reply prefix is there (`Re:`, `AW:`, `Sv:`, `Réf. :`, `Re[2]:`…).
- **In-Reply-To / References**: the mail's `Message-ID`, after its references (20 at most, the first kept).
- **Text**: two empty lines, the signature of the address it goes from (below), the line of the client, the mail's text quoted with `> ` (`>>` for a line already quoted), 1,000 lines at most.

## Signatures

Each address of an account may have a signature (`signature` in `accounts.toml`, on the account for its main address and on each identity; Settings > Accounts edits them, [accounts.md](accounts.md), "In the app"). A draft starts with the signature of its sender, written by the core (`nm_core::signature`): under a line `-- ` (two dashes and a space, which mail readers and the AI recognise as a signature), after two empty lines for the cursor, above the quoted mail of a reply or the mail of a forward, at the end of a new mail. A text restored or typed in a proposal is kept as it is.

**Another sender, another signature.** Choosing another address (`⌥⌘F`) saves the draft at once; `update_draft` answers with the change (`signature`: a range of the editor's text and the new block), and the editor applies it as one step of undo, the cursor left where the user writes. The old signature is replaced only where the draft has it as it was written: one the user edited or removed is theirs, and is left alone. An address without a signature removes the old one with its empty line; from an address without one, the new signature is inserted above the quoted mail, unless the text already has a `-- ` of the user's. The change is applied only if the editor still holds the text saved (or has not changed since it opened); typed meanwhile, it is skipped rather than put in the wrong place. In a formatted draft, a signature is replaced or removed, never inserted: the text of its blocks has no `>` to find the quoted mail by.

A new mail holding nothing but its signature is still "left blank": Escape drops it rather than keeping it in Drafts.

Tests: `nm-core` (`signature.rs`: placement in each kind of draft, replacement, removal and back, an edited or typed signature left alone, a quoted one ignored, UTF-16 ranges, blank texts), `nm-store` (`a_draft_starts_with_the_signature_of_its_sender`), `nm-daemon` (`fake_send_rpc.rs`, `drafts_start_with_the_signature_of_their_sender_and_the_change_follows_the_sender`), the editor (`keepCursor`), `ComposeControllerTests.changingTheSenderPutsItsSignatureInTheEditor` and `UITests/signature.uiscript`.

## Drafts

`r`, `R`, `F` and `c` open the screen on a **proposal** (`prepare_draft`): the core computes the draft on a reading connection and writes nothing, so the screen opens at once even while a synchronization or an import keeps the database writing (each of their batches holds the single write lock; during the initial import of two accounts, `r` used to wait ten seconds). The proposal has `id` 0 and `revision` 0; in a forward, the mail's files are listed with negative ids and copied only when the draft is written. The app writes the draft (`create_draft`, with the text typed as `body`) when there is something to keep: the first pause of typing, a file attached or removed, the sending (`AppModel.ensureWritten`, one writing at a time, so a new mail is never written twice). Left as proposed (Escape, ⌘⌫), it leaves nothing, and the status bar says "Nothing written: no draft kept". If another client wrote the reply to the same mail meanwhile, `create_draft` gives it back, and the text typed here replaces it at the next save.

While the reply is open, the draft lives in the `draft` table only: each pause of typing writes there. When it is closed (Escape, or the core starting again after a stop or a crash with a draft changed since its last copy), `close_draft` (`nm-store`, `draft_copies.rs`):

1. writes its MIME message, with `X-NiceMailer-Draft-Revision`, in the raw store;
2. replaces its row of the Drafts folder by a new one, complete, read, flagged `\Draft`, in the conversation of the mail it answers: the app lists it in Drafts at once;
3. on an account with a server, queues an action `append_draft`. The work connection (`nm-engine`, `sync/drafts.rs`) writes the version (`APPEND`, `\Draft \Seen`), records its UID, then removes every other copy of the same `Message-ID` from Drafts: the previous version, or a copy left by a crash. Replayed, the action leaves exactly one copy. Closed twice before the copy is made, the draft is copied once.

Sent or abandoned, the draft leaves Drafts: its row goes, and an action `delete` removes its copies from the server, then is recorded as done (`draft_work_done`). Each kind of work of `sync/drafts.rs` records its own end: up to version 0.3.3, `delete` did not, stayed `running`, was queued again at every start of the core, counted among the changes to send by `sync status`, and was never purged.

A draft's id is never given twice (`draft.id` is `AUTOINCREMENT`, schema version 24): the actions `append_draft`, `send` and `delete` find their draft by the `draft_id` of their payload, and the app keeps the id of the draft it shows. Before, a new draft took the id of the latest one that left, and an action of the old one could act on it.

Changes made elsewhere, the simple cases: a copy deleted (or sent) on the phone takes the draft, if it was not changed here since its copy; changed here, its text is kept, and its next closing looks for the mail in Sent first (sent elsewhere: the draft goes), else writes it back as a new copy. The adoption of a version changed on the phone, and the conflicts kept as two drafts, come later; so does resuming a draft written on the phone (it is shown, read-only).

An account without server (archive, `seed`) keeps its drafts in Drafts locally only.

## Sending

```text
send_draft ─▶ action `send` (phase smtp), due after the undo delay ─▶ SMTP ─▶ accepted ─▶ phase append ─▶ copy in Sent
     │                    ▲
     └── cancel_send ─────┘ (while queued)
```

`send_draft` freezes the draft (`sending`), builds the MIME message (`text/plain; format=flowed`, lines cut at 72 characters for sending only, `quoted-printable` when not ASCII, headers encoded in RFC 2047) and queues an action `send` in `pending_action`, due after `compose.undo_send_seconds`. A formatted draft with some formatting leaves as `multipart/alternative`, its text then its HTML, cleaned and styled by the core ([editor.md](editor.md), "What leaves").

Each account with `[smtp]` has a **sender**, a thread of its worker with its own connections (`nm-engine`, `sync/send.rs`). It sleeps until the next mail is due, or until a mail is queued or cancelled, then:

1. connects to the SMTP server (TLS or STARTTLS, certificates checked by macOS, `ca_file` honoured), logs in (`AUTH PLAIN`, else `LOGIN`, only over TLS), `MAIL FROM`, `RCPT TO` for every recipient, `DATA`;
2. once accepted, in one transaction (`Store::send_accepted`): the mail becomes a row of Sent (its raw file is what was sent), its conversation is filed as preselected, its recipients without decision get `inbox` (and their mails leave Quarantine), the mail answered gets `\Answered` (locally and, through the spool, on the server: other clients show it, and the "answered" attribute sees it; nothing for a forward, a new mail, or a mail of a read-only account) and `\Seen` the same way, when it was unread: answering a mail is reading it, even when `r` came before the app's one second of reading (December 2026; `reply-read.uiscript`), the draft is deleted, a `send` line goes to the history, and `DraftSent` carries the undo token of the filing (a new mail's own filing is only announced here, in `filing`, and carried by the action as `file_after_copy`);
3. copies the mail to the Sent folder of the server (`APPEND`, `\Seen`) and records its UID (`APPENDUID`), then applies a new mail's filing (`Store::send_copied`): the copy, now on the server with its UID, moves to the folder chosen and the spool tells the server. Gmail (capability `X-GM-EXT-1` or `smtp.gmail.com`), Fastmail and Microsoft's Exchange Online (`smtp.office365.com`, `smtp-mail.outlook.com`: Microsoft 365 and Outlook.com) copy sent mail themselves: there the sender only looks for the copy's UID. Exchange Online also gives the mail a Message-ID of its own, in what the recipients get and in its copy, and keeps ours in `X-Microsoft-Original-Message-ID`: the pass of Sent attaches its copy to the row by that header, and the row takes the server's Message-ID and link key, the ones the answers cite. `save_sent = "always" | "never"` overrides the detection. Without a UID the next pass of Sent attaches the row by its `Message-ID` (a row NiceMailer sent less than an hour ago is never taken for an orphan).

| What happened | What follows |
| --- | --- |
| Network, time limit, `4xx` | tried again later: 30 s, doubled, 8 attempts |
| Login refused, `5xx`, larger than `SIZE`, no recipient accepted, no password | the draft is editable again, `SendFailed` |
| Some recipients refused | sent to the others, `SendPartial` |
| The copy in Sent fails | tried again; the mail is sent whatever happens |

**Never twice.** Just before the final `.` of `DATA`, the action records `data_sent`: from then on the server may have the mail even without an answer. An attempt after that point (connection lost, core stopped) first looks for the `Message-ID` in the Sent folder of the server. `cancel_send` is refused then (`SEND_ALREADY_STARTED`). A crash between the server's acceptance and the record can still send twice where the provider does not copy to Sent (`brouillons.md`, "Double envoi").

At start, the core queues the interrupted actions again and makes editable any draft left `sending` without an action.

## Password

The sender uses the SMTP password of the account if one was saved (`nicemailer account password <key> --smtp`, or asked by the app's Preferences when the account is added: [accounts.md](accounts.md), "In the app"; item `smtp:<key>` of the Keychain, bound to the SMTP server), else the IMAP password, **only** when the SMTP server is the IMAP server or of the same organizational domain (`smtp.gmail.com` and `imap.gmail.com`). Otherwise the sending is refused with a message saying to save the SMTP password: an `accounts.toml` changed to point `[smtp]` elsewhere must not receive the IMAP password.

## Who may send

The app, the TUI and the CLI. The web server gets `FORBIDDEN`. An agent (MCP) only asks: its `send_draft` queues nothing, returns a `request_id` and freezes the draft (`awaiting_confirmation`) until the user accepts or refuses in the app ([mcp.md](mcp.md), "Sending").

## Contract

| Method | Parameters | Result |
| --- | --- | --- |
| `prepare_draft` | the same as `create_draft` | `{draft, reused, warning}`, writing nothing and never waiting for a write: the draft already started (`reused`), else the proposal (`id` 0, `revision` 0; a forward's files with negative ids) |
| `create_draft` | `kind?` (`reply_all`, `reply_sender`, `forward`, `new`), `reply_to?`, `account?` (a new mail), `quote_header`, `body?` (the text typed in a proposal, or an abandoned text restored), `body_format?` (`html`: `body` is the editor's HTML) | `{draft, reused, warning}` |
| `compose_formats` | none | `{fonts, sizes, colors, default_format}`: the closed lists of the formatted mode, and `compose.format` |
| `html_to_text` | `html` | `{text, formatted}`: the text a formatted draft becomes in text only, the text part of the mail sent |
| `open_draft`, `close_draft` | `id` | `DraftView`, nothing |
| `update_draft` | `id`, `revision`, and what changed: `body?` with `body_format?` (`text` or `html`), `subject?`, `to?`, `cc?`, `bcc?` (whole lists of `{addr, name}`), `from?` (`{account_id, addr}`, one of `list_senders`) | `{revision}`; `REVISION_CONFLICT` (1012), `DRAFT_SENDING` (1013), `INVALID_PARAMS` for an address that is not one (or not the account's), `CANNOT_SEND` (1015) for an account that cannot send |
| `add_draft_attachment` | `id`, `revision`, `staged`, `filename`, `mime_type?` | `{revision, attachment, warning}`; `INVALID_PARAMS` (not a staged file, beyond 100 MB) |
| `remove_draft_attachment` | `id`, `revision`, `attachment_id` | `{revision}` |
| `parse_addresses` | `text` | `{addresses, invalid}` |
| `suggest_recipients` | `query`, `limit?` (8, at most 50) | `{items}` of `{addr, name}` |
| `list_senders` | none | `{items}` of `{account_id, account, addr, name}`: every address of every account that can send, in the order of the accounts |
| `discard_draft` | `id` | the `DraftView` abandoned |
| `send_draft` | `id`, `revision`, `body`, `body_format?`, `after_send?` (`archive`, `waiting`, `todo`, `stay`; saved in the draft; absent: the one saved, else the preselection) | `{send_at}`; `CANNOT_SEND` (1015), also when the account that sends no longer can (`accounts.toml` changed) |
| `cancel_send` | `id` | `DraftView`, editable; `SEND_ALREADY_STARTED` (1014) |

`prepare_draft` and `create_draft` return `BODY_PENDING` (1016) when the mail's body is not downloaded yet; the core asks for it first. Events: `DraftSent {draft_id, message_id, thread_id, moved_to, filing, undo}` (`filing`: a new mail's own filing, applied once the copy in Sent is made, and not covered by `undo`), `SendFailed {draft_id, reply_to, message, why}` (`why`: `smtp_refused` with the server's answer, `attempts_failed`, or a password refusal; `docs/contract.md`, "Errors"), `SendPartial {draft_id, refused}` (each refused address with the server's answer, cited as it is).

## Settings

| Key | Default | |
| --- | --- | --- |
| `compose.undo_send_seconds` | 5 | 0 to 30; 0 sends at once |
| `compose.format` | `text` | `html`: a new mail, a reply and a forward start formatted; `⇧⌘T` writes the mode it converts a draft to ([editor.md](editor.md)) |
| `accounts.<key>.save_sent` | `auto` | `always`, `never` |
| `accounts.<key>.smtp` | none | without it the account cannot send; its mails are answered from another account |

## Tests

- `nm-core` (`compose.rs`): the account that sends for one that cannot (the one the mail was sent to, else the first), reply to the sender, forward subject and body, attachments in `multipart/mixed` (names in RFC 2231, short lines, the same bytes twice, a text holding the boundary), file names and types cleaned, the address lists typed or pasted, cleaning the edited recipients and subject, `Bcc` only in the copy, recipients, identity, subject, references, quotation, `format=flowed` read back as typed, MIME headers and encodings, header injection, dates, providers.
- `nm-proto` (`smtp.rs`): a scripted server: PLAIN and LOGIN, refused login, no password without TLS, recipients refused in part or all, `SIZE`, `5xx` / `4xx` to the message, hostile addresses, broken servers, dot-stuffing.
- `nm-store` (`tests/drafts.rs`): a reply, a forward (its files listed, not copied) and a new mail proposed on a connection made `query_only` (proof that nothing is written), refused as the draft would be, then written exactly as proposed; the first save writing the text typed; the draft prepared, reused, revisions, the filing chosen (kept after `cancel_send`, winning over the preselection, `stay` touching nothing), recipients and subject edited (one revision, refused addresses), Bcc in the envelope and the copy only (and its decision), suggestions by use, files attached and removed (refusals, sizes), a mail with files sent and its files collected, orphans swept after the grace delay, `R`, a forward with its files (and without raw file), a new mail dropped when blank, a mail of an account that cannot send answered from another (the account the mail was sent to preferred, queued and claimed on the account that sends, kept in its Sent, the conversation filed in its own account), the sender changed (one revision, back to the draft's own account); `outgoing.rs`: a staged file taken once by its content, only a plain name taken, the undo delay and `cancel_send`, `data_sent`, the acceptance in one transaction (Sent row, filing, decisions, undo), replay, the copy's UID and the attachment by the synchronization, a fresh Sent row kept by a pass, failures, partial refusals, restore, repair.
- `nm-daemon` (`tests/send_rpc.rs`, `make imap-test`): the real core against Dovecot and Mailpit: a reply sent, copied to Sent, filed on the server, nothing twice after a pass, undo, on both servers; a mail of an archive account answered from the IMAP account (its From, its SMTP server, its Sent on the server); a send cancelled in time; a refused recipient; a refused login then the SMTP password saved; drafts copied to Drafts, replaced, deleted on the phone, sent (the action `delete` that removes the copy ends `done`, nothing left pending, and the second draft gets a new id); an agent's draft created, its sending held for the user (`awaiting_confirmation`), its own `confirm_send` refused, nothing sent until the app accepts, then sent once.
- `nm-daemon` (`tests/fake_send_rpc.rs`): `prepare_draft` answered while a write holds the lock (`NICEMAILER_TEST_WRITE_DELAY_MS`), nothing written, then `create_draft` with the text typed and `prepare_draft` reusing it, refused to an agent; an archive account refused, then pretending to send with `NICEMAILER_FAKE_NETWORK`; `after_send` through the socket (`stay` saved, `inbox` refused); `parse_addresses`, `suggest_recipients`, headers saved by `update_draft`; a staged file attached and sent; the kinds of draft (`R`, `F`, `c`, a blank new mail dropped at closing); an archive mail answered from an account of `accounts.toml` (`list_senders`, the sender changed, an archive account and a foreign address refused, the `send` queued on the account that sends, a new mail asked from the archive account).
- App: `ComposeTests` (pure rules, among them `createParams` and `Composer.written`, and the keys through `InterfaceController` against `FakeCore` and a fake editor, `FakeEditor`: `r` writes nothing, the first pause writes, Escape on a proposal leaves nothing, ⌘⎋ before the pause discards nothing, a proposal sent is written first, written once when two need it, a refusal leaves the text open, the editing keys left to the editor, ⌘↩ sending the last key typed, ⇧⌘T); the editor's own tests are in [editor.md](editor.md), `UITests/proposal.uiscript`, `UITests/compose.uiscript`, `UITests/recipients.uiscript`, `UITests/attachments.uiscript`, `UITests/writing.uiscript` and `UITests/sender.uiscript`.

## Pretending to send

With `NICEMAILER_FAKE_NETWORK=1` in the core's environment, an account that `accounts.toml` does not declare (the fake mail of `seed`, or an archive account imported from mbox) can reply, from its own address, and its mails "leave" without any network: once the undo delay is over, the core records them as accepted (the mail in Sent, the filing, the decisions on the recipients), exactly as after a real SMTP server. The UI tests use it, and it lets you try replying on a real mailbox imported from mbox:

```sh
NICEMAILER_FAKE_NETWORK=1 NICEMAILER_DATA_DIR="$HOME/Library/Application Support/NiceMailer-archive" make core
```

The accounts declared in `accounts.toml` are not affected: one with `[smtp]` sends for real, and is offered in "Send from" with the others. The changes are real in the database: the reply in Sent, and the decision `inbox` given to recipients without one (`z` undoes the filing and the decisions).
