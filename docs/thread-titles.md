# Private titles of conversations

A conversation can be given a **private title**: a name of the user's own, shown instead of the subject in the lists of this Mac. The case it is made for: a mail whose subject says nothing ("Re: suite", "Question") holds a task; before filing it in Todo, the user names it ("Pay the March invoice") so that the Todo list reads well. The specification is `specifications/ui.md`, "Titre privé d'une conversation".

## Using it

- `ctrl-r` (`mail.rename`, in the `mail` scope: the list and the reader) opens the panel on the conversation under the cursor, on its title or else its subject, selected: typing replaces it, an arrow keeps it to edit. Return gives the title; Escape changes nothing.
- An empty text, or the subject typed again, takes the title away: the list shows the subject again.
- 200 characters at most (Unicode scalars, as Rust counts `chars`), on one line: the panel says so and Return does nothing; the core refuses it too (`thread_title_invalid`).
- One conversation at a time: with mails marked, `ctrl-r` says to unmark them.
- `z` undoes it, as a move, through the core's token.
- Allowed in Quarantine: a title changes no mail.

## Where it shows, and where it never does

| Shown: the private title | Never: always the subject of the mail |
| --- | --- |
| The rows of every mail list, after a small pencil (the tooltip gives the mail's subject) | The reply, the reply to the sender, the forward (`Re:`, `Fwd:`), and the mail sent |
| The reader, small above the subject (which stays the mail's) | The evidence PDF (`s` `i`) and `message_record` |
| The Subject column of the Files screen | The mails on the IMAP server: no keyword, no spool action |
| The status bar after a move, the Markdown link of a mail (`DeepLink.markdown`) | |
| The MCP tools (`private_title`, described to the agent as never to be written in a draft) | The AI inputs of a draft (`replied_mail`): its answer becomes a mail |
| The AI inputs of a received mail and of a batch (`message.headers`, `selection.items`), with the rule not to write it in a mail | |

The contract keeps the two apart: `ThreadSummary.subject`, `ThreadView.subject`, `SearchHit.subject` and `AttachmentRow.subject` stay the mail's, and `custom_subject` carries the title. A client shows `custom_subject ?? subject`; the code that writes a mail reads the message's own subject (`drafts.rs`, `compose.rs`) and never the thread's columns. `crates/nm-store/tests/thread_title.rs` checks the replies, the forward, the MIME of the mail sent and the evidence record.

## Storage

- `thread.custom_subject`, NULL without a title, and `thread.custom_subject_norm`, the same folded (`nm_api::fold_name`: lowercase, no accents), schema version 20. A partial index, `idx_thread_custom_subject`, holds only the threads that have one.
- `thread.custom_subject_key` and `thread.date_custom_subject_modified` (schema version 25) name and date the title for the configuration sync between Macs, which will share it with the mailbox (`synchronisation-configuration.md`, "Titres de conversation"; the sync itself is not implemented yet). The key is the Message-ID of the first mail of the thread that has one, chosen at the first title and never computed again: a mail older than the first one may arrive later, and the other Macs must keep finding the thread. The date takes `max(now, previous + 1)` at each change, removal included: a removed title keeps its date, a tombstone, so that another Mac cannot bring it back.
- A new mail in the conversation keeps the title. When two conversations merge (JWZ, into the oldest), the **most recent title wins**, with its key and its date, removals included; ties go to the greater title. Unlike "the oldest thread's", this gives the same title on every Mac whatever the order their mails came in.
- The title is lost if the conversation is created again (an account removed and imported again, a database rebuilt): accepted, it is a convenience, not a record.

## Search and filters

`/`, Text… and Subject… keep a conversation when one of its mails holds every word (the full-text index) **or** when its title holds every word (`queries::titled_threads`, a `LIKE` on the folded title through the partial index); an excluded word found in the title leaves the conversation out. Words split between the title and a mail do not match together. The Files screen follows the same rule for the list it comes from. `search` puts first the conversations whose title holds every word (their latest mail, the title as the excerpt), then the full-text hits; every hit carries `custom_subject`.

## Journal and undo

`rename_thread` writes one `audit_log` line, `entity = 'message'` (the thread's first mail), `action = 'rename_thread'`, `detail = {thread_id, before, after, undo_of}`: `audit_log.entity` has no `thread` value, and adding one would rebuild the journal. The History screen shows it as `subject → “title”` and opens the conversation. `undo` gives the previous title back to the thread the message is in now, unless the title changed since.

## Contract and CLI

- `rename_thread {thread_id, title?}` → `WorkflowResult` (its `undo` token; none when nothing changed). Events: `ThreadChanged` for the thread and `FolderChanged` for its folders, announced, so that clients reload that row alone. Refused to the MCP agent (`agent_cannot_file`).
- `nicemailer thread rename <thread_id> <title>`, or `--clear`.

## Tests

- Rust: `crates/nm-store/tests/thread_title.rs` (store), `rename_thread_gives_a_private_title_and_undo_takes_it_back` in `crates/nm-daemon/tests/workflow_rpc.rs` (socket, events, rights), `the_private_title_is_given_with_its_rule` in `nm-ai`.
- Swift: `ThreadTitleTests` (the panel's rules), the `ctrl-r` tests of `InterfaceControllerTests`.
- UI: `apps/NiceMailer/UITests/thread-title.uiscript`.
