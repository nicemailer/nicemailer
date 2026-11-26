# To do

Work identified but left for later, one section per ticket. A ticket says what is missing, why it matters and where to start. Remove it in the change that does it.

## Workflow consistency check (`nicemailer db verify`)

**What.** A core function, exposed as `nicemailer db verify`, that walks the database and reports every place where the workflow's invariants do not hold, without changing anything:

- a mail outside the folder its sender's decision asks for, in a folder the decision files from (`ScreeningTarget::filing_sources`), when its verdict is accepted: a filing that was missed;
- a conversation spread over several work or filing folders (Inbox, Todo, Waiting, Archive, Newsletter, Paperwork) without a new mail explaining it (`dossiers.md`, "Une conversation, pas un mail");
- a mail back in Quarantine after it left it (an earlier `move` line in `audit_log` from Quarantine);
- a `$NmWasTodo` / `$NmWasWaiting` keyword on a mail outside the Inbox;
- denormalized counters (`folder.total_count`, `unread_count`, `thread`) different from what `message` gives.

**Why.** Many code paths move mail (moves, filings, undo, and later the IMAP sync, returns from Todo/Waiting, replies). A bug in one of them leaves the mailbox inconsistent without any error. `specifications/analyse-critique.md` asks for the same command, run by the tests after each scenario.

**Where to start.** A `verify.rs` module in `nm-store` returning a list of findings (kind, entity, ids); the `nm-store` integration tests call it after each test of `screening.rs` and `store.rs`.

## Repair (`nicemailer db verify --fix`)

**What.** Correct what `db verify` finds when the right state is certain: recompute the counters, remove stray return keywords, run the missed filings (with source `core` and their `audit_log` lines). Report without fixing what needs a decision of the user (a conversation spread over folders).

**Why.** A user should not need to recreate a database because a counter drifted.

**Depends on** the ticket above.

## Stricter validation in the commands

Done in the folder workflow change: a suspect sender is never banned and needs a confirmation for a favorable decision; Quarantine is never a target. Still to check in the commands, once the features exist:

- a decision on an address of the account itself (its identities from `accounts.toml`, not only `account.address`): refuse rather than ignore;
- a move from a folder without a role (the user's own folders): today allowed to any command target, the spec says nothing;
- a decision whose domain has the opposite decision (address `inbox`, domain `banned`): allowed, the address wins, but the app could say so.

## Undo: what it does not restore yet

- The return marks (`$NmWasTodo`, `$NmWasWaiting`) a move removes are not journaled, so undo cannot put them back.
- The undo stack of the app lives for the session; the tokens stay valid in the core, but a restarted app forgets them.
- Undo covers moves, decisions and authentication policies; not read/unread, flags or tags.

## Settings: what phase 1 left out

- **The app shows nothing of `config.toml` and `accounts.toml` yet**: no banner for `ConfigError` pointing at the file and line (`configuration.md`, section 4), no list of accounts. The core gives everything needed: `config_status`, `list_accounts`, the events `ConfigError`, `ConfigChanged`, `AccountChanged`, `AccountError`.
- **`set_config`, `nicemailer account rename` and `account remove`** (`configuration.md`, sections 5 and 9): writing the file with `toml_edit`, keeping comments; renaming a key in the file and the database together. The plan puts the writing with `add_account` (phase 7).
- **Settings read at start only** (`events.*`) are accepted while the core runs and apply at the next start; the others are validated but not used yet (table in `docs/configuration.md`).
- **The Keychain item of an account** is not deleted or renamed yet: it should be by `account remove` and `account rename`.
- **Edits made while the core was stopped** are not in `audit_log`: the first reading has nothing to compare with. Storing the keys applied last would allow it.

## Several senders in a conversation

The user chose to decide on the sender of the latest received mail (`dossiers.md`, "Décision sur l'expéditeur"). If a colleague in copy is ever banned this way, revisit: the earlier spec asked the user which senders the decision concerns.

## Replying: what v1 leaves out

`specifications/reponse.md` (section 2) delivers the reply to all, plain text, sent through SMTP with an undo delay. Left for later, each its own change:

- **Drafts changed on another device** (`brouillons.md`, section 6): the adoption of a version changed on the phone (today its copy disappearing is seen as a deletion, or written over by a version changed here), conflicts kept as two drafts with a warning, a draft open while changed elsewhere. Drafts are checked at each pass of Drafts, not at the opening of a draft.
- **Resuming a draft written on the phone**: shown in Drafts, read-only; resuming it means reading its MIME into a `draft` row, with editable recipients.
- **Signatures.**
- **`z` after ⌘⌫ restores the text only**: the app keeps the abandoned body and recreates the draft from the mail answered, so edited recipients, the subject and the attachments are lost. Restoring them means keeping the whole `DraftView` (and the files, which the garbage collector may have taken) or abandoning drafts lazily.
- **Streaming the mail to SMTP and IMAP**: a mail with files is built in memory (100 MB of files at most); writing it to the server from its file would remove that bound.
- **Attachments of a draft written on the phone**: `brouillons.md`, section 7, "Brouillon créé ailleurs".
- **Suggestions from the Mac's Contacts**: `suggest_recipients` knows the addresses of the mailbox only. The app's `AddressBook` can only look cards up by address; a search by name (`CNContact.predicateForContacts(matchingName:)`) would add the people never written to.
- **A reply sent from another account in its conversation**: a reply to a mail of an archive account (or of an account without `[smtp]`) sent from another account is kept in the Sent folder of the account that sent it, so in a conversation of that account; the conversation answered, in the other account, does not show it. Showing it there means a local copy in the archive account (for an IMAP account, a copy in its Sent on the server, or the view of all accounts joining conversations across accounts) (`reponse.md`, section 4 ter).
- **The trial option "leave it where it is"** of `⇧⌘↩` (`reponse.md`, section 8): to keep, drop, or write into `dossiers.md` once tried.
- **Never twice, fully**: a crash between the SMTP server's acceptance and `send_accepted` sends again where the provider does not copy to Sent (`brouillons.md`, "Double envoi"). A test of the restart after `data_sent` against the test servers is missing too.
- **`nicemailer reply`**: a CLI bench of the contract, for agents later.

## Resizing the list from the keyboard

**What.** A resize mode for the width of the list column, shared by the app and the terminal interface (`specifications/tui.md`, section 7.1). `v w` (a new action, `view.resize_list`, in `menu.view`) enters it: `h` / `l` or `left` / `right` make the list one character column narrower or wider, `H` / `L` five columns; `enter` or `esc` leaves. The status bar shows `RESIZE` and the current width. The list keeps at least 20 columns and the reader at least 30. The width is remembered per list layout (one line or three per mail), as when the separator is dragged in the app; `v r` (`view.reset_columns_width`) still gives back the standard width.

**Why.** The terminal interface has no mouse, so v1 always shows the standard width: a narrow terminal, or long sender names, cannot be accommodated. In the app, it gives a keyboard alternative to dragging the separator.

**Where to start.** A new context for the mode in `specifications/raccourcis.md` (sections 5.1 and 6.1), the action in the keymap catalogue of the core, then `ListLayout` in the app and the layout state of `nm-tui`. Fix first the standard widths, which disagree: `raccourcis.md` (`menu.view`, line `r`) says a third on three lines and half on one line, `docs/geek-ui.md` a third in columns and a quarter on three lines.

## MCP server: what phases 1 and 2 leave out

`specifications/mcp.md` (section 10) has four phases; reading and drafts are done (`docs/mcp.md`). Left, each its own change:

- **Checking the signature of clients** (`architecture.md`, section 9; `mcp.md`, section 4). Today a client says which source it is in `hello` and the core believes it: a local program declaring `app` gets every right. Nothing the agent can do yet needs more than that (drafts stay drafts), but it must be done **before phase 3**, since `confirm_send` is what a hostile program would call. Start in `nm-daemon` at the `hello` handler: read the peer's pid from the socket (`LOCAL_PEERPID`), check its code signature against the requirement of the bundle (`eu.nicemailer.NiceMailer`, `eu.nicemailer.cli`, `eu.nicemailer.mcp`) and refuse a source the signature does not allow.
- **Phase 3, confirmed sending** (`mcp.md`, sections 5 and 6): the `send_request` table and the `awaiting_confirmation` state of a draft, `list_pending_confirmations`, `confirm_send` (app only), `get_send_request`, the event `SendConfirmationResolved`, the confirmation window in the app (with the original path of each attachment and the recipients never written to), the tools `send_draft` and `send_status`, the settings `mcp.confirm_timeout_minutes` and `mcp.send_wait_seconds`, and the rate limits with `RATE_LIMITED` (section 4).
- **Phase 4, filing** (`mcp.md`, section 5, "Rangement"): needs the protected settings of `configuration.md` (section 7), which do not exist yet, for `mcp.allow_filing`; then the tools `move_conversations`, `mark_conversations`, `tag_conversation` and `undo`, and the methods they call opened to `mcp` in `crates/nm-daemon/src/rights.rs`.
- **The agent's drafts are not journaled.** `create_draft`, `update_draft` and `discard_draft` from `mcp` write no `audit_log` line, so `agent_history` is always empty (`mcp.md`, section 14). Section 12 asks for a line for every change made by the agent; at the latest with phase 4, when the history becomes the way to undo what the agent did.
- **A settings section "AI Agents" in the app** (`mcp.md`, section 9): the three actions are in the app menu for now, because the app has no settings window. The section would show the state of each integration (configured, to repair) and link to the history filtered on the agent.
- **Open questions** of `mcp.md`, section 13, still to decide: images of attachments returned as MCP image content, accepting a sender into the Inbox on the agent's request, direct screening decisions, reading Quarantine, Junk and Banned, notifying new mails, a `.mcpb` package for Claude Desktop, telling several agents apart.
