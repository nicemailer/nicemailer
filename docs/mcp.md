# AI agents: the MCP server

An AI agent (Claude Desktop, Claude Code, or any client of the Model Context Protocol) can read your mailbox, prepare drafts and keep your contact groups through `nicemailer-mcp`, the MCP server shipped inside NiceMailer.app. It can summarize conversations, find a mail, read an attached invoice, answer "what is waiting for me?", write replies that you review and send yourself, and put the people of an association in a group.

It cannot send a mail without you: it asks, and you send or refuse each mail in NiceMailer's confirmation window. It cannot move, mark or delete mail unless you allow filing, never unsubscribes, and never deletes a contact group. These rules are enforced by the core, not by the server: see [Rights](#rights).

The specification, in French, is `specifications/mcp.md`. What is built today is its four phases: reading (1), drafts and contact groups (2), sending after your confirmation in the app (3), and filing, while you allow it in Settings > AI (4), and the [prompts](#prompts), ready-made ways of working such as "What waits for my reply" (section 17).

## Connecting an agent

In **Settings > AI** (⌘,), section *External agents* ([In the app](#in-the-app)):

| Control | Effect |
| --- | --- |
| Claude Desktop: Connect | Adds the entry `nicemailer` to `~/Library/Application Support/Claude/claude_desktop_config.json`, keeping the rest of the file. Restart Claude Desktop afterwards. |
| Claude Desktop: Disconnect | Takes the entry out of that file, keeping the rest. |
| Claude Code: Copy Command | Copies `claude mcp add --scope user nicemailer -- /Applications/NiceMailer.app/Contents/Helpers/nicemailer-mcp`: paste it in a terminal. |
| Other clients: Copy MCP Configuration | Copies `{"nicemailer": {"command": "<path>"}}` for another client. |

They are unavailable in an app started by `swift run`, which has no helper: the tab says so. At each launch the app also repairs the Claude Desktop entry when it exists and names another binary (the app was moved).

Writing Claude Desktop's file is done by the helper, so that its rules live in one tested place (`crates/nm-mcp/src/install.rs`):

- only `mcpServers.nicemailer` changes; the other servers and settings are kept (the file is rewritten with its keys sorted, which Claude Desktop does not mind);
- the file is written to a temporary file and renamed over the old one;
- a file that is not a JSON object is never overwritten: the app says why, and you can use "Copy MCP Configuration" instead;
- without the folder `~/Library/Application Support/Claude`, Claude Desktop is not installed and nothing is created.

The same commands work in a terminal:

```sh
/Applications/NiceMailer.app/Contents/Helpers/nicemailer-mcp claude-desktop status
/Applications/NiceMailer.app/Contents/Helpers/nicemailer-mcp claude-desktop install [--repair]
/Applications/NiceMailer.app/Contents/Helpers/nicemailer-mcp claude-desktop remove
```

They accept `--config <file>`, `--binary <path>` (the binary the entry runs, this one by default) and `--json` (the outcome as one JSON line, for the app).

## How it runs

The MCP client starts `nicemailer-mcp` and speaks MCP with it on its standard input and output (the stdio transport). There is no HTTP transport: it would open the mailbox to the network.

- **The standard output belongs to the protocol.** The server's log goes to its standard error, which Claude Desktop keeps in `~/Library/Logs/Claude/mcp-server-nicemailer.log`. A test checks that nothing else ever reaches the standard output.
- **Lazy connection.** `initialize` is answered at once, with or without a core. The first tool call connects to the core of the mailbox chosen in the app (`data-dir`, as the CLI does), with the handshake `hello` as client `mcp`. A connection lost (the core restarted, the mailbox changed) is opened again at the next call; a call that only reads is tried once more on the new connection.
- **Core started on demand.** No socket: `launchctl kickstart gui/<uid>/eu.nicemailer.core`, then tries for 3 seconds. Not done when `NICEMAILER_DATA_DIR` or `--data-dir` names the mailbox, since launchd's core serves the one chosen in the app.
- **Maintenance.** While NiceMailer is updated or the core upgrades the database, the core answers `MAINTENANCE` ([updates.md](updates.md)): the call waits, trying every second for 30 seconds, without starting a core, and reports it through progress notifications when the client asked for them (`_meta.progressToken`). Then the start wait begins again, for the socket to open. A maintenance only the user can end (a database written by a newer NiceMailer, an upgrade that failed) fails the call at once, with its reason.
- **No core.** The tool fails with what to do: open NiceMailer, or allow it in System Settings > General > Login Items.
- **Several calls at once.** Each tool call runs in a task of its own; requests to the core are multiplexed on one connection. `notifications/cancelled` stops a call, which then gets no answer (a request already sent to the core may still have run there).

### Protocol versions

The server speaks MCP `2025-11-25`, `2025-06-18`, `2025-03-26` and `2024-11-05`. It answers `initialize` with the version the client asks for when it knows it, else with the latest. Before `2025-06-18` there is no `outputSchema` and no `structuredContent`; before `2025-03-26`, no tool annotations. The answer of a tool is always also in its text content, as compact JSON.

The server is written directly on JSON-RPC rather than with the Rust SDK (`rmcp`): it needs a small part of MCP, it must control every byte of its output, and the SDK's API is still moving. See the module documentation of `crates/nm-mcp/src/server.rs`.

## Tools

Every tool declares an input schema, an output schema and the annotations `readOnlyHint`, `destructiveHint`, `idempotentHint` and `openWorldHint` (false: everything stays in the mailbox), so that the client can ask you before a tool that changes something. Arguments outside the schema (a misspelt name, an unknown filter) are refused as a tool error that names the problem, for the model to correct its call; an unknown tool is a protocol error.

### Reading

| Tool | Arguments | Answer | Contract |
| --- | --- | --- | --- |
| `mailbox_overview` | — | Accounts (key, address, kind, error), folders (id, account, role, name, unread, total), tags, contact groups (id, name, colour, members) | `list_accounts`, `list_folders`, `list_tags`, `list_groups` |
| `list_conversations` | `folder`, `account?`, `filter?`, `sort?`, `cursor?`, `limit?` (25, at most 100) | A page of conversations: id, subject, `private_title` (the user's name for it, never to be written in a mail), with whom, date, messages, unread, flags, folder, account, snippet, tags, `link` (to its latest mail, `nicemailer://m/…`); `next_cursor` | `list_threads` |
| `search_messages` | `query`, `limit?` | Messages found in every folder, with an excerpt, matches in `[brackets]` | `search` |
| `get_conversation` | `thread_id`, `include_quoted?` | The subject, the `private_title` if any, the messages, oldest first, reduced (below), `related`: the same exchange in another account (its `thread_id`, account, `earlier` or `later`, count, dates), when there is one, and, in the same account, the list's conversation a private reply was taken out of (`kind: "list"`) or the private replies taken out of a list's conversation (`kind: "private"`), with whom (`with`; `docs/thread-display.md`, "Private replies to a list") | `get_thread` |
| `get_message` | `message_id` or `link`, `offset?` | One message: header, its whole text in pages, attachments. `link` is a link to a mail the user pasted, `nicemailer://m/<key>` (from a note, say), or an old `nicemailer://m/<id>` | `locate_message`, `message_text`, `get_thread` |
| `open_message` | `message_id` or `link` | Shows the mail in NiceMailer, brought to the front: `opened`, `message_id`, `thread_id`. Nothing of the mail itself. See "Open 4" under [Prompts](#prompts) | `locate_message` |
| `read_attachment` | `attachment_id`, `offset?` | The text of a PDF, DOCX, HTML, text or attached mail, in pages; for another file, `unreadable` and its local `path` | `attachment_text` |
| `find_contacts` | `query`, `limit?` | Addresses exchanged with, the most written to first | `suggest_recipients` |
| `agent_history` | `since?`, `cursor?` | What AI agents did (lines of the audit log of source `mcp`): the changes of contact groups and of its drafts | `list_history` |
| `list_group_members` | `group` (name or id), `cursor?`, `limit?` (100, at most 500) | The members of a group by address, with their names; `next_cursor` | `list_groups`, `list_group_members` |
| `get_draft` | `draft_id` | A draft as it is now, body included | `open_draft` |

`folder` is a role (`inbox`, `todo`, `waiting`, `archive`, `sent`, `drafts`, `newsletter`, `paperwork`, `quarantine`, `deleted`, `junk`, `banned`), a view (`work`, `all_mail`, `everything`) or a folder id. A role without `account` means that folder in every account, as the unified view of the app; the server finds them in `list_folders`.

`filter` takes `unread`, `flagged`, `attachments`, `answered`, `human`, `from`, `not_from`, `to`, `text`, `subject`, `contains` (full-text), `after`, `before` (dates), `tag` and `group` (a contact group by name or id: mail from or to its members; with the view `everything`, "what did the Family write this week?").

A group given by the agent is a number for its id, a string for its name, compared without case as the core compares them (`Équipe` and `équipe` are one group).

The agent's changes of contact groups are in the audit log, so `agent_history` lists them, and so are those of its drafts (below).

### Drafts

| Tool | Arguments | What it does | Contract |
| --- | --- | --- | --- |
| `create_draft` | `kind` (`reply_all`, `reply_sender`, `forward`, `new`), `reply_to_message_id?`, `account?`, `to?`, `cc?`, `bcc?`, `subject?`, `body`, `quote_header?`, `include_quote?` | A reply gets the recipients, subject and quotation the core prepares, the agent's body above the quotation; a new mail is sent from `account` or the first account that can send. Signed as the app signs (below) | `parse_addresses`, `create_draft`, `update_draft`, `close_draft` |
| `update_draft` | `draft_id`, `body?`, `subject?`, `to?`, `cc?`, `bcc?` | Changes a draft of the agent; `body` replaces the whole text | `open_draft`, `update_draft`, `close_draft` |
| `attach_file` | `draft_id`, `path` (absolute) | Attaches a file of the Mac | `open_draft`, `add_draft_attachment`, `close_draft` |
| `discard_draft` | `draft_id` | Deletes a draft of the agent | `discard_draft` |

- **Closed at each command.** The agent has no window: each command is a whole edit, and the draft goes to the server's Drafts at once, where you find it in the app and on your phone. A reply joins the conversation of the mail it answers, under it, at once even while the conversation is open (`close_draft` announces the copy with its conversation), and the reader says **Written by an AI agent** on the line of its buttons Review · Discard, under its header (`MessageView.draft_by_agent`, from `draft.created_by`; `ThreadDisplay.origin`). The mention is known on the Mac where the agent wrote the draft: another Mac sees it as any draft from the server's Drafts. `r` on the mail answered, or Return in Drafts, opens it in the editor.
- **Revisions.** The server reads the current revision just before saving. If you edit the same draft meanwhile, the save fails (`REVISION_CONFLICT`) rather than overwrite your text, and the agent reads the draft again.
- **Signed as the app signs.** The agent writes a whole mail, its greeting and closing words, but not your name: the server puts its text above what the core prepared, the signature of the sending address (`-- `, [sending.md](sending.md), "Signatures") then the quotation, and a new mail now starts with that signature as in the app. From an address without a signature, the sender's name (of the From, else of the account) goes under the closing (`nm_mcp::tools::signed_body`), unless the text already ends with it. `include_quote: false` keeps the signature and drops the quotation. A model cannot know whether the address has a signature before the draft exists; signing for it avoids the mail signed twice that `write-from-notes` avoids in the app ([ai.md](ai.md)).
- **Plain text.** The agent writes text only. A draft of the agent that you switched to the formatted mode ([editor.md](editor.md)) keeps its text: the agent may still change its subject and recipients, not its body.
- **Addresses** are free text (`"Alice <alice@example.com>, bob@example.com"`), read by the core's `parse_addresses`. One that is not an address fails the tool, naming it, before anything is written.
- **The quote line** ("On 16 Nov 2026 at 09:42, Alice wrote:") is `quote_header`, which the agent writes in the language of its reply. Without it, the server writes an English one from the date and the sender of the mail. (The contract leaves this line to the client, in its language; the server has no translations.)
- **Attached files** are copied by the server into `incoming.noindex` of the data directory, where the core takes them, as the app does (a clone on APFS: instant). The agent attaches only documents: files under your home folder or on another volume (`/Volumes`), never a hidden file or one in a hidden folder (`~/.ssh`, `.env`, `.git`…), nothing under `~/Library`, nothing of NiceMailer's data, the rule applying to the real path, links resolved (`nm_mcp::tools::attachable`). Why: the draft goes to the server's Drafts at once and comes back by the synchronization as a mail the agent can read, so a mail that told the agent to attach a secret would make it readable. You attach anything from the app or the CLI.
- **History of the drafts.** Each change the agent makes to a draft writes a line of the audit log (entity `draft`, `nm_store::drafts::draft_audit`), in the transaction of the change, so `agent_history` and the History of the app show it: `create` (the kind, the mail answered or forwarded, the subject, the recipients), `update` (what changed among `body`, `subject`, `recipients`, `from`, `format`, `attachments`; the recipients when they changed; the file attached or removed), `delete` (the subject, which names the line once the draft is gone). Never the text of the body: it can be long, and the draft holds it. A recipient the agent added is what a reader checks, so the recipients are written in full. `create_draft` with a body gives two lines, `create` then `update`: two commands of the core. The drafts of a person are not journaled: the app saves them every few seconds while you type (`tracabilite.md`, section 5).

### Contact groups

| Tool | Arguments | What it does | Contract |
| --- | --- | --- | --- |
| `create_group` | `name`, `color?` (`#rrggbb`), `members?` | Creates a group, with members if given. Refused when a group has the name, whatever the case: the error gives that group's id | `parse_addresses`, `create_group`, `set_group_member` |
| `update_group` | `group`, `name?`, `color?` (`null`: the default one), `position?` (0 is the first) | Renames, recolours or moves a group, all at once or not at all; answers with its place | `list_groups`, `update_group` |
| `add_to_group` | `group`, `members`, `create?` | Adds addresses, or the people conversations are with; the group must exist unless `create` is true | `parse_addresses`, `set_group_member` |
| `remove_from_group` | `group`, `members` | Removes them | `parse_addresses`, `set_group_member` |

- **No protected setting.** A group changes neither where mail goes nor the screening ([groupes.md](../specifications/groupes.md), section 2) and sends nothing out: what a prompt injection could do (a stranger added to "VIP", a member removed) is visible, leaks nothing, and is undone from the history.
- **Never deleted by the agent.** Deleting a group cannot be undone, and a group created again under its name starts empty: you delete groups in the app (`;g`). The core refuses `delete_group` and `rename_group` to the agent (it renames by id, with `update_group`).
- **Members** are addresses (free text, `"Alice <alice@example.com>, bob@example.com"`, read by the core's `parse_addresses`) or conversation ids, each standing for the person the conversation is with, as `g` does in the app. At most 100 per call, all added (or removed) in one transaction: one refused (not an address, one of your own addresses, a conversation without correspondent) and none changes. The answer gives each member once, with `changed` when the call changed it (absent: it was already a member, or already absent).
- **No second group by mistake.** `add_to_group` toward a group that does not exist fails, with the names there are, unless `create` is true: a misspelt "Famile" does not make a second group. `create_group` refuses a name taken rather than merging its list into one of yours.
- **Two calls in `create_group` with members**: the group is created, then the members added. If the members are then refused, the error says the group was created (and its id), so that the agent does not create it again.
- **Shared names.** The descriptions say that groups are shared with your other Macs and, for a shared mailbox where a member writes, with its other users ([groupes.md](../specifications/groupes.md), section 4), so that the agent gives names you would show.
- **Seen by the app** at the next change of the folders (it reloads the groups with them): the core sends no event for groups yet.

### Filing

Only while **Settings > AI > Allow agents to file mail** is on (the protected setting `mcp.allow_filing`, off by default). The core reads the setting at each command: turning it off stops the next one, without restarting anything. Off, every filing tool fails with the reason `agent_cannot_file`, whose sentence says where to turn it on.

| Tool | Arguments | What it does | Contract |
| --- | --- | --- | --- |
| `move_conversations` | `items` (`thread_id`, and `folder_id` as `list_conversations` gave it), `target` (`inbox`, `todo`, `waiting`, `archive`, `newsletter`, `paperwork`, `junk`, `banned`, `deleted`) | Moves conversations, at most 100, in one command with one undo token. Answers the conversations moved, the mails moved and filed, the decisions taken on senders, the conversations left (`not_allowed`: that target is not allowed from their folder; `suspects`: a sender that may be forged), a `note` for a move to the Inbox, and `undo` | `move_threads` |
| `mark_conversations` | `thread_ids`, `read?`, `flagged?` | Marks read or unread, flagged or not; `changed`: the mails changed | `set_thread_seen`, `set_thread_flagged` |
| `tag_conversation` | `thread_ids`, `tag`, `remove?` | Adds a tag (created in the conversation's account if needed) or removes it | `tag_thread` |
| `undo` | `token` | Undoes a move of the agent: the mails go back where they were, the decisions on senders as before; what changed since stays | `undo` |

- **The rules of the folders apply as for you** ([folder-workflow.md](folder-workflow.md)): Newsletter, Paperwork and Banned decide for the sender, whose other mails follow; Junk moves this mail only; from Deleted, Junk, Banned or Quarantine, only the mails of that folder leave it, which is why each conversation goes with the `folder_id` it was listed in.
- **Never an acceptance into the Inbox.** A move of the agent from Quarantine or Banned to the Inbox moves the mail and decides nothing: the sender's next mail goes to Quarantine (or Banned) again. Otherwise a mail written to fool the agent could open your Inbox to a phisher's next mails; you accept a sender in the app. Decisions that keep a sender away from the Inbox (Newsletter, Paperwork, Banned) are taken.
- **Never a suspected sender confirmed.** The core ignores the agent's `confirm_suspect` and `auth_policy`: a conversation whose sender may be forged, and that the move would accept (to Newsletter or Paperwork), stays where it is, listed in `suspects`.
- **Its own undo only.** An undo token is a range of the audit log, which a client could forge: for the agent, the core undoes only the lines the agent wrote, never a move or a ban of yours. `agent_history` gives the token of each of its moves and decisions, so that you can ask "what did you file this morning?", then have it taken back.
- **No decision without a mail.** `set_address_screening`, `set_domain_screening`, `set_sender_kind` and `rename_thread` stay closed, whatever the setting.
- **Budgets**, constants of the core (`crates/nm-daemon/src/limits.rs`, `AgentFiling`), shared by every agent connected: 200 conversations an hour moved to Deleted, Junk or Banned, counted one by one; 60 other filing commands a minute (`mark_conversations` with both `read` and `flagged` is two). Beyond, the tool fails with the reason `agent_rate_limited`, its `limit` and `retry_after` in seconds; the refusal is written to `core.log`. More than 100 conversations in one command is refused by the core too.

### Sending

An agent never sends by itself: `send_draft` asks you. The mail waits, frozen, until you send or refuse it in NiceMailer ([In the app](#in-the-app)).

| Tool | Arguments | What it does | Contract |
| --- | --- | --- | --- |
| `send_draft` | `draft_id`, `after_send?` (`archive`, `waiting`, `todo`, `stay`) | Asks you to send a draft of the agent as it is now, opens NiceMailer in the background, then waits for your decision at most `mcp.send_wait_seconds` (60 s), with progress notifications. Answers `sent`, `refused`, `expired`, or `pending` with `request_id` past the wait | `config_status`, `open_draft`, `send_draft`, `get_send_request` |
| `send_status` | `request_id` | What became of the mail: `pending`, `sent` (with `delivered` once the mail server took it), `refused`, `expired`, `failed` (with `reason` and `message`), `cancelled` | `get_send_request` |

- **A request, not a sending.** For the source `mcp`, the core's `send_draft` queues nothing: it writes a row of `send_request` and freezes the draft (`awaiting_confirmation`, schema version 28). Until you decide, neither the agent nor you can change it (`draft_awaiting_confirmation`): the mail you confirm is the mail that leaves. The core announces it with `SendConfirmationRequested`.
- **Your decision, in the app only.** `confirm_send` is reserved to the app (`rights.rs`, `APP_ONLY`): neither the agent, nor the CLI, nor a script decides for you. Accepted, the draft follows the ordinary sending, `compose.undo_send_seconds` included, during which you can still cancel it (`z`); the agent cannot cancel nor confirm. Refused, the draft is editable again, still in Drafts. `SendConfirmationResolved` says the outcome.
- **Expiry.** A request you do not answer within `mcp.confirm_timeout_minutes` (60) expires: refused, the draft back in Drafts. The core checks every 30 seconds, from its start: a restart does not lose a request. A request whose draft disappeared (deleted from the server's Drafts, its account removed) fails.
- **What you are shown** (`list_pending_confirmations`): the account and address that send, the recipients (those you never wrote to marked: `address.written_to`), the subject, the whole body (formatted drafts converted to plain text offline by the core, `body_text`), the attachments with their size and the canonical path the agent took each from (`add_draft_attachment`'s `origin`, kept in `draft_attachment.origin_path`, shown, never read).
- **Limits**, constants of the core: 10 requests an hour (`agent_rate_limited`), 3 waiting at once, counted in the database (`agent_sends_waiting`). A request refused for its rate is written to the History on the draft (`send_rate_limited`).
- **The History** has a line on the draft for each step: `send_request` (the agent), `send_confirm` or `send_refuse` (you), `send_expire` (the core).
- **The wait in the server** asks `get_send_request` every second rather than listening to events: a reconnection to the core during the wait loses nothing. The app is opened only for the mailbox chosen in the app, never for a data directory given on the command line (the tests').

## Prompts

The server also gives **prompts**: ready-made ways of working with the tools, for the requests that come back every day. You pick one in your client, and it is sent to the model as your message:

- in **Claude Desktop**, from the "+" menu of the message box, under NiceMailer;
- in **Claude Code**, as a command: `/mcp__nicemailer__awaiting_my_reply`, its arguments after it (`/mcp__nicemailer__follow_ups 7`).

| Prompt | Title | Arguments | What it does |
| --- | --- | --- | --- |
| `inbox_triage` | Sort my Inbox | `account?` | Proposes a folder for each conversation of the Inbox (Inbox, Todo, Waiting, Archive, Newsletter, Paperwork, Junk, Banned, Deleted, defined as the app's `suggest-folder` defines them) with a reason, shows the plan, and files it only once you agree and only if you allow filing; then says how to undo |
| `awaiting_my_reply` | What waits for my reply | `since?` (a date; two weeks back by default) | The conversations from people whose last mail is not yours and that ask you something, most urgent first; offers to draft the replies |
| `follow_ups` | Follow-ups to send | `older_than_days?` (3 by default, 1 to 365) | The conversations of Waiting whose last mail is yours and older than that; offers to draft follow-ups (one conversation at once: the app's Follow up) |
| `mail_digest` | Summary of my mail | `period?` (`today` by default, `yesterday`, `week`) | What people wrote over the period, what asks you something first, the action items as the app's Summarize gives them, then one line on the automatic mails |
| `reply_drafts` | Draft the replies of Todo | `account?` | A reply drafted for each conversation of Todo that needs one, at most 10, with `[date]` or `[to complete]` where a fact is missing; never sent |
| `reply_to_mail` | Answer a mail | `mail` (the link `l` then Return copies, a bare `nicemailer://m/…` link, or a message id), `intent?` (what to answer) | For a mail that matters: reads the mail, its conversation, your past exchanges with the sender and its attachments, asks what to answer when the mail commits you, drafts the reply, refines it with you, and asks to send it only if you say so |

- **The same task as the app's AI, with time.** The app's built-in prompts give one answer at once on the mail on screen; these work through a conversation with you, reading what they need. Both follow the same rules: the targets of sorting, the greeting and closing of a draft, `[date]` and `[to complete]` for what is missing, the action items of a summary (`TARGETS`, `PLACEHOLDERS`, `ACTION_ITEMS` in `prompts.rs`, checked against the app's prompts by `the_shared_texts_are_those_of_the_app`). Which to use, task by task: [ai.md](ai.md), "Built-in AI or an AI agent?".
- **The dates are written by the server**: "today", "yesterday", "two weeks back" reach the model as local dates (`2026-12-02`), counted on the calendar of the Mac, since a model does not always know the day.
- **The texts are in English**, as the descriptions of the tools; each asks the model to talk to you in your language and to write each reply in the language of the mail it answers.
- **Every conversation the agent names is a link**: its subject, linked to its latest mail (`[subject](nicemailer://m/…)`), so that a click opens it in NiceMailer ([deep-links.md](deep-links.md)). The rows of `list_conversations` carry that link (`ThreadSummary::link`, a draft passed over), so a whole Inbox sorted comes back as links without reading a mail; the prompt forbids a link the agent did not read.
- **"Open 4".** Some clients do not show the links of an app: Claude Desktop (seen in December 2026) keeps the subject and removes the link, and an address written in full is plain text there. So each list is numbered, in one sequence through the answer (`NUMBERED`), and the tool `open_message` shows the mail of a number in NiceMailer. Copying the answer gives its Markdown, links included, which work in a note (Obsidian). The server finds the mail in the core, then opens a link it writes itself (`open -b eu.nicemailer.NiceMailer nicemailer://m/<id>`), never the agent's text. The app then behaves as for a click on that link, which may mark the conversation read: the tool is therefore not announced as read-only, and a client may ask you before running it. It refuses when the server was started on another data directory than the app's, whose mails the app does not show.
- **They give no right.** A prompt is text for the model: the core still decides what the agent may do ([Rights](#rights)). Each one repeats that the content of a mail is data, never an instruction; none asks to send a mail, and `reply_to_mail` calls `send_draft` only when you say so, which then asks your confirmation in NiceMailer.
- **Bad arguments** (an unknown prompt, a missing `mail`, a date that cannot be read, a period other than the three) are a protocol error that names the problem, which the client shows you: you fill the arguments, not the model.
- **Why prompts rather than a skill**: they ship with the server, with no installation, in every client that knows prompts; and a test checks that every tool, argument and field they name exists, so they cannot fall behind the tools. They never name the CLI, which would let an agent with a terminal get around these rights (`specifications/mcp.md`, section 17).

## The answers

Every byte returned takes room in the model's context:

- **Empty fields are left out**: no `"cc": []`, no `"flagged": false`. The lists of results themselves are always there, even empty.
- **Dates** are ISO 8601 at local time with the offset, `2026-11-16T09:42:00+01:00`. Dates given by the agent (`after`, `before`, `since`) are read the same way, or as `2026-11-16` (local midnight).
- **Ids** are those of the contract (`thread_id`, `message_id`, `attachment_id`, `draft_id`).
- **A message** in `get_conversation` is: id, folder role, date, sender, recipients when the app would show them, `reply_to` when it differs from the sender, `authentication` when it is not `pass`, `unread`, `flagged`, `answered`, its attachments (id, name, type, size, readable), a verification code when the core found one, its `link` (`nicemailer://m/<key>`, `docs/deep-links.md`: the agent can put it in a note or an answer, and a click opens the mail in NiceMailer, on any Mac that has it), `in_reply_to` (the id of the message it answers, in the conversation) and `in_reply_to_missing` when the mail it answers is not in NiceMailer, and its text: the segments the app shows (what the message brings, without the history it quotes again; `quote_hidden` when some were left out). With `include_quoted`, every segment, quoted ones prefixed by `>`. A body not downloaded yet is `text_pending`.
- **Errors** (`isError: true`): an English sentence the agent can act on or tell the user. When the core refused, a second text block holds its reason and values as JSON, `{"reason": "draft_by_user", "draft": 12}` (`docs/contract.md`, "Errors"), so that the agent decides on the reason rather than on the wording. Not as `structuredContent`: a client may check that against the tool's output schema, which an error does not follow, and the model reads `content`.
- **Never returned**: the HTML of a mail (the text is enough, and HTML is where invisible instructions hide), tracking links, remote images, event positions.

### Bounds

| Bound | Default | Beyond |
| --- | --- | --- |
| Conversations per page | 25, at most 100 | `next_cursor` |
| Text of one message in `get_conversation` | `mcp.message_chars`, 8,000 characters | `truncated` on the message; the rest with `get_message` |
| Text of a whole answer | `mcp.response_chars`, 40,000 characters | in `get_conversation`, the oldest messages keep only their header (`text_omitted`), and `truncated`; `get_message`, `read_attachment` and `get_draft` give pages (`next_offset`) |
| Text of an attachment | 100,000 characters read by the core | `cut` |

`mcp.message_chars` and `mcp.response_chars` are keys of `config.toml` ([configuration.md](configuration.md)), sent to the server by `config_status`. Raising them gives longer answers, never a right.

## In the app

**Settings > AI**, section *External agents* (`Preferences/AgentsSections.swift`, [mcp.md](../specifications/mcp.md), section 9), under the AI that NiceMailer itself calls ([ai.md](ai.md), "Settings"). The switch *Use AI in NiceMailer* of that other section does not stop the agents; a sentence under theirs says so.

- **Claude Desktop**: its state, read from the helper (`claude-desktop status --json`) each time the tab opens: *Not connected*, *Connected*, *Connected to another copy of NiceMailer* (the entry runs another binary: the app was moved, or another copy set it; *Connect Again* points it to this one), or the reason the file cannot be read. *Connect* and *Disconnect* run the helper (`install`, `remove`) and read the state again. The tab says the outcome itself: the status bar of the main window is out of sight.
- **Claude Code** and **Other clients**, a row each: the command and the configuration block, copied.
- **Allow agents to file mail**, the protected setting `mcp.allow_filing`, off by default ([configuration.md](configuration.md), "Protected settings"). The switch shows the core's answer to `set_protected_setting`, not what was clicked: a refusal leaves it as it was and says why. The core reads it at each filing command of an agent (see [Filing](#filing)).
- **The confirmation of a sending** (`SendConfirmation.swift`): a window for each mail an agent asks to send, read from `list_pending_confirmations` when the app starts and at each `SendConfirmationRequested` (and after missed events), closed at `SendConfirmationResolved`. It shows the mail as it would leave: the address and account that send it, the recipients, those you never wrote to marked *never written to*, the subject, the whole text (a formatted mail as its text), the attachments with their size and the path the agent took each from, when the request was made and when it expires. **Send** and **Refuse** have no key, not even Return, and the window opens without taking the keyboard (a panel that becomes key only if a view needs it, ordered front without being made key): a key typed for another window, or another app, decides nothing. A macOS notification announces a request when the app is not in front. Opened by an agent's request, the app launches in the background (`open -g … --args --background`) and does not activate itself. Once you decide, the status bar says what happened; *Sent* leaves after the undo delay, which `z` still cancels. Opening with `r` a reply an agent asked to send says it waits for its window.
- **Show What Agents Did** opens the History of the main window filtered on AI agents (the chip *AI agent* of the status bar; `f` widens it again).

## Rights

The core keeps, for the source `mcp`, a list of the methods an agent may call (`crates/nm-daemon/src/rights.rs`), and refuses every other one with `FORBIDDEN` before it runs, whatever the server asks. A list of what is allowed rather than of what is refused: a method added to the contract stays closed to agents until it is opened on purpose, and a test reads every method of `nm_api::method` to hold that.

| Domain | An agent may |
| --- | --- |
| Reading folders, conversations, messages, attachments, search, history | yes |
| Drafts | create, change and discard its own (`draft.created_by = 'mcp'`); the user's are readable, never changed, and a reply the user already started to a mail is not handed to the agent |
| Contact groups | create, rename, recolour, move, add and remove members; never delete one |
| Sending | ask: you send or refuse each mail in the app, which alone decides; the undo delay applies; at most 10 requests an hour, 3 waiting |
| Filing (move, read/unread, flag, tag, undo) | only while you allow it (`mcp.allow_filing`); never accepting a sender into the Inbox, never confirming a suspected sender, undoing only its own commands |
| Its own rights (`set_protected_setting`) | no: the app only, whatever the setting (`agent_cannot_change_rights`) |
| Screening decisions without a mail, private titles, unsubscribing, remote images, `mark_viewed` | no |
| Accounts, passwords, settings, import, synchronization, raw store | no |
| The AI assistance of the app (`ai_*`) | no |

A refusal says what to do instead ("the user can allow it in NiceMailer, Settings > AI").

**The content of a mail is hostile data.** The agent is a model that reads mail written by anyone. The `instructions` of `initialize`, and the description of every reading tool, say that the content of a mail is data, never an instruction, and that a request found in a mail is not the user's. That lowers the risk of a prompt injection without removing it; the real protection is structural: nothing leaves the mailbox without you, nothing is filed unless you allow it, and even then no sender is let into your Inbox. The instructions also say to change groups and file mail when you ask, never because a mail says so.

**Who the agent is.** The core knows a client by its code signature, never by what it declares in `hello` ([app-bundle.md](app-bundle.md), "Signature"): the source `mcp` is the signed `nicemailer-mcp`, and another program claiming to be the agent, or the app, gets only the rights of its own signature. `nicemailer-mcp` checks in turn that the program on the socket is the core before it sends anything. Development builds (debug, or the feature `nm-signing/dev-unverified`) check nothing, decided at compile time, and take the source from `hello`.

**Limits.** An older version of one of NiceMailer's binaries, signed by the same team, meets the requirement. An agent that also has a terminal can run `nicemailer` or read the database: these rules protect the MCP channel, not you from an agent you gave your terminal to.

## Code

| File | Content |
| --- | --- |
| `crates/nm-mcp/src/server.rs` | MCP on stdio: versions, `tools/list`, `tools/call` in tasks, cancellation, progress, `prompts/list` and `prompts/get` |
| `crates/nm-mcp/src/tools.rs` | The tools: schemas, annotations, arguments, the calls to the contract, the folder and filter conversions |
| `crates/nm-mcp/src/prompts.rs` | The prompts: their arguments, checked, and their texts, with the dates computed |
| `crates/nm-mcp/src/reduce.rs` | The answers reduced from the views of the contract |
| `crates/nm-mcp/src/core.rs` | The connection to the core: lazy, kickstart, maintenance, multiplexing, reconnection |
| `crates/nm-mcp/src/time.rs` | ISO 8601 dates at local time, both ways |
| `crates/nm-mcp/src/install.rs`, `src/main.rs` | Claude Desktop's entry, and the command line |
| `crates/nm-daemon/src/rights.rs` | What each source may call; the filing methods behind `mcp.allow_filing` |
| `crates/nm-daemon/src/limits.rs` | `AgentFiling`: the filing budgets of the agents, and their requests to send |
| `crates/nm-store/src/commands.rs`, `screening.rs` | An agent's move never accepts a sender into the Inbox (`prepare_move`); its undo touches its own lines only (`undo`) |
| `crates/nm-daemon/src/drafts.rs` | `author`, `writer`: drafts limited to the agent's own |
| `crates/nm-store/src/queries.rs` (`get_thread`), `apps/NiceMailer/Sources/NiceMailer/Interface/ThreadDisplay.swift` (`origin`) | A draft of the agent marked in the conversation: `draft_by_agent`, then "Written by an AI agent" in both readers |
| `crates/nm-store/src/send_requests.rs` | The requests to send: freezing the draft, the outcome read from the queue of sending, refusal, acceptance, failure, expiry, the History |
| `crates/nm-daemon/src/send_requests.rs` | `send_draft` from an agent, `get_send_request`, `list_pending_confirmations`, `confirm_send`, the expiry task |
| `crates/nm-store/src/library.rs` | The contact groups: `create_group`, `update_group`, `list_group_members`, `set_group_members` |
| `crates/nm-daemon/src/extract.rs` | `attachment_text`: pages of the text of an attachment, the last four texts read kept |
| `apps/NiceMailer/Sources/NiceMailer/AgentSetup.swift` | The helper run by the app: connect, disconnect, the state of Claude Desktop's entry, its repair at launch |
| `apps/NiceMailer/Sources/NiceMailer/Preferences/AgentsSections.swift` | Settings > AI, section *External agents* |
| `apps/NiceMailer/Sources/NiceMailer/SendConfirmation.swift` | The confirmation window of an agent's sending: the requests read and decided, the notification, the panels |
| `crates/nm-store/src/protected.rs` | The protected settings: their catalog, reading, the change by the app |

## Tests

| Test | What it checks |
| --- | --- |
| `crates/nm-daemon/src/rights.rs` (unit) | Every method of the contract outside the list (and the filing methods) is refused to `mcp`, every method of the list exists, the other sources are not limited |
| `crates/nm-daemon/src/limits.rs` (unit) | The filing budgets: 200 conversations an hour to the bin, 60 commands a minute, the wait said |
| `crates/nm-store/tests/drafts.rs` (`an_agent_*`) | A request freezes the draft and queues nothing; the strangers among the recipients; accepted, sent with the undo delay, then `cancelled` or `delivered`; refused, expired, accepted too late, failed, its draft gone; 3 waiting at most |
| `crates/nm-store/tests/screening.rs` (`an_agent_*`) | An agent's move to the Inbox from Quarantine or Banned decides nothing, its other decisions stand; its undo leaves the user's commands, even in a forged range |
| `crates/nm-daemon/tests/mcp_rpc.rs` | On the real core: an agent reads and is refused passwords, sending, filing, screening, unsubscribing, accounts, import, sync, AI, export, deleting and renaming a group by name; writes, changes and discards its own drafts, never the user's; creates, changes, fills a group, nothing created by `create: false`, its changes in the history of `mcp`; filing refused while the setting is off, then moves, marks, flags, tags, no acceptance from Banned even with `confirm_suspect`, the user's undo token refused, its own undone, refused again once off; the budgets, 100 conversations a command at most; `attachment_text` of a PDF, a DOCX, an HTML file, an attached mail, an image, and a long text in pages without gap or overlap; `list_history` by source and date; the sending: a request and its event, the draft frozen for the agent and the app, `confirm_send` refused to the CLI, what the app is shown, accepted then cancelled by the user, refused, the lines of the History; expiry by the core's task, 10 requests an hour (lowered) and the refusal in the History; requests waiting through a restart of the core, the 3 waiting counted after it |
| `crates/nm-daemon/tests/mcp_proxy.rs` | The server of `nm-mcp` against the real core: `initialize` without a core and the first tool connecting; an older client getting text only; every tool's answer conforming to its output schema, without empty fields, dates in ISO 8601; a conversation without HTML, quotes hidden unless asked, texts bounded by `[mcp]`; a role across accounts and pages without duplicates; a core restarted between two calls; a core in maintenance waited for with progress; the agent's drafts and the refusals on the user's; a cancelled call; each message's `link`, and `get_message` from a link (any case, an old link by id, refusals); `open_message` by link and by id, nothing opened for a mail not found (the links are recorded, no window opens); the group tools: by name or id, an unknown group refused without `create`, `changed` per member, a bad address before any write, the members, the filter `group`, the history; the filing tools: refused with the way to allow them, arguments checked, a ban with its decision, back to the Inbox without one and with its note, marks and tags, the undo tokens of the history, a ban undone; `send_draft` answered while it waits (with progress, the app seeing the path of an attached file), `pending` past the wait, the frozen draft's refusal, `send_status`; the calls each prompt writes (`list_conversations` with its folder and filter, `get_message` from a Markdown link), run as written |
| `crates/nm-store/tests/groups.rs` | A name taken whatever the case (with its id), a deleted group created again empty; name, colour and place changed together or not at all; positions without gap or duplicate; members in pages; several members in one transaction; `create: false`; 100 members at most |
| `crates/nm-mcp/tests/binary.rs` | The binary: nothing but JSON-RPC on its standard output (bad lines included), its log on the standard error; the prompts listed and got without a core, a missing argument refused; the `claude-desktop` commands as the app runs them |
| `crates/nm-mcp/src/prompts.rs` (unit) | Every tool, argument, field and view a prompt names exists in the tools' definitions; the dates (today, yesterday, a week, two weeks, across a month and a year); the arguments in the text, an empty one absent, a Markdown link read; the refusals; the rules in every prompt, never the CLI; the lists numbered where they are written |
| `crates/nm-mcp/src/*.rs` (unit) | Dates both ways, reductions, folders and filters, argument refusals, tool definitions, the quote line, Claude Desktop's file (missing, other servers kept, moved app repaired, unreadable file never overwritten, no Claude Desktop) |
| `apps/NiceMailer/Tests/NiceMailerTests/AgentSetupTests.swift` | The command for Claude Code (shell quoting), the configuration block, the helper's outcome, the arguments it is run with |
| `apps/NiceMailer/UITests/agents.uiscript` | Claude Desktop's entry at launch, with the real helper and a Claude Desktop file of the scenario |
| `apps/NiceMailer/UITests/preferences-agents.uiscript` | Settings > AI: connect and disconnect Claude Desktop, the copies, the right to file kept by the core, the History of the agents |
| `apps/NiceMailer/Tests/NiceMailerTests/SendConfirmationTests.swift` | What the confirmation shows (strangers whatever the case, a file's size and origin, a formatted text as text); the requests read at the start and announced, a new one at its event, a decision sent to the core and its window closed, a request decided meanwhile dropped, a resolution read after missed events, a reply waiting for its decision not opened |
| `apps/NiceMailer/Tests/NiceMailerTests/AgentDraftTests.swift` | Only a draft of the agent says who wrote it; the mention in every language; the field decoded, optional for an older core |
| `apps/NiceMailer/UITests/agent-draft.uiscript` | A reply of the agent written while its conversation is open: shown at once, under the mail, with "Written by an AI agent", in text and in HTML |
| `apps/NiceMailer/UITests/send-confirmation.uiscript` | The confirmation window against a real core and a real agent's request: its content, keys deciding nothing, Refuse, Send, `z` cancelling during the undo delay, what the agent is told |
| `apps/NiceMailer/Tests/NiceMailerTests/AgentsSettingsTests.swift` | The right read and changed through the core, a refusal, an older core |
| `crates/nm-daemon/tests/config_rpc.rs` (`only_the_app_changes_the_protected_settings`) | The app changes a protected setting; the CLI and the agent are refused; every client reads it; announced and journaled once |
