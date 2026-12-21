# The core contract

Every client (the Swift app, the `nicemailer` CLI, the MCP server `nicemailer-mcp`, later the TUI and the web) talks to the core through one contract: JSON-RPC 2.0 requests on the core's Unix socket, plus the events it pushes to subscribed clients (`specifications/architecture.md`, "Règles du contrat"). The method names are defined in `crates/nm-api/src/lib.rs` (module `method`), together with their parameter and result types.

This page lists every method, what it does, and the CLI command that uses it, if there is one. In the CLI column, "—" means no dedicated command.

## Keeping this page right

Tests in `crates/nm-cli/src/contract_doc.rs` (run by `make test`) fail as soon as this page and the code disagree:

- the methods in the tables are exactly those of `nm_api::method`, each listed once;
- every command shown here (inline code or a code-block line starting with `nicemailer`) exists, with its subcommands and options, in the clap definition of the CLI;
- the CLI column is right both ways: a method the CLI calls (through a `method::` constant, never a string) is not marked "—", and a method given a command is really called by the CLI;
- every constant of `nm_api::method` has a `///` comment.
- the table of the section "Errors" lists exactly the reasons of `nm_api::reason`, with the values of their sentences, and every reason is given by the code of some crate.

The tests cannot check that a description is still true. A change to what a method or a command does updates its row here in the same change.

When adding a method, declare it in `nm_api::method` with its comment and add its row to the right table, then fill the CLI column if a command calls it. A new CLI source file that calls the core must be added to `CLI_SOURCES` in `contract_doc.rs`.

## What each client may call

The core checks the source of a client before running a method (`crates/nm-daemon/src/rights.rs`). The app, the CLI and the TUI may call every method (sending is reserved to them), except those reserved to the app: the update's (`prepare_update`, `cancel_update`), `set_protected_setting` and `confirm_send`. An AI agent, the source `mcp` (`nicemailer-mcp`, `mcp.md`), gets only an allowlist: the reading methods its tools use, `config_status`, the draft methods, on its own drafts only (`created_by = 'mcp'`), the group methods `list_groups`, `list_group_members`, `create_group`, `update_group` and `set_group_member`, `send_draft` on its own drafts, which only asks the user (the draft waits, frozen, for the app's `confirm_send`; at most 10 requests an hour and 3 waiting at once, `agent_rate_limited` and `agent_sends_waiting`), `get_send_request`, and, while the user allows it in the app (protected setting `mcp.allow_filing`), the filing methods `move_thread`, `move_threads`, `set_thread_seen`, `set_thread_flagged`, `tag_thread` and `undo`. An agent's move never accepts a sender into the Inbox, never confirms a suspected sender, and its `undo` only undoes its own commands; its filing has budgets of its own (`agent_rate_limited`, `docs/mcp.md`); every other method is refused with `FORBIDDEN` (1007), and a method added to the contract stays refused to agents until it is added to that list. The source comes from the client's code signature, checked by the core at the connection (`crates/nm-daemon/src/signing.rs`); only a development build takes the source the client declares in `hello` (`specifications/architecture.md`, section 9).

## Calling any method from the CLI

`nicemailer call` sends any method to the core and prints the JSON result, so every method below can be called from a terminal, even the ones without a dedicated command:

```sh
nicemailer call list_threads '{"folder_id": 1}'
nicemailer call get_thread '{"thread_id": 42}'
nicemailer call ping
```

The CLI makes the `hello` call by itself when it connects. All commands accept `--data-dir <dir>` to target another mailbox folder.

A dedicated command prints readable output, asks for confirmation when needed and often chains several calls (`account add` makes six). `call` only prints raw JSON.

## Session and events

| Method | What it does | CLI |
| --- | --- | --- |
| `hello` | First call of every client: checks the protocol version, gives the core version, names the client (recorded as `modified_by`). In maintenance, refused with `MAINTENANCE` (1003), whose `data` says why ([updates.md](updates.md)), except for the app during an update. | Made automatically on connection; `--wait` waits for the end of an update or a migration. |
| `ping` | Answers `"pong"`: checks the core is alive. | — (`nicemailer call ping`) |
| `subscribe` | Subscribes the connection to the core's events. With `since`, replays the events the client missed, if the core still has them. | `nicemailer watch` prints the events as they happen. |

## Reading mail

| Method | What it does | CLI |
| --- | --- | --- |
| `list_folders` | Every folder of every account, with its role and counts, and whether it waits for its first synchronization (`first_sync_pending`). | `nicemailer folders` prints account, folder, total and unread. |
| `list_threads` | A page of threads (`ThreadSummary`, with the alias its latest mail used, `alias`, whether a mail of it is in Drafts, `has_draft`, whether an AI agent wrote one of those, `draft_by_agent`, and the link to its latest mail that is not a draft, `link`) of a folder, of several folders (unified view) or of "Everything", with filters, sort and an opaque cursor. | — |
| `get_thread` | A whole thread, ready to display (`ThreadView`, `MessageView`; each attachment says whether it is a small image, `small`, which gets no preview; each message whether a person or a robot writes from its sender's address, `from_kind`, and the alias of the user it was sent from or received on, `alias`, and whether the user sent it, whatever its folder, `sent_by_me`, and whether a copy in Drafts is the draft of an AI agent, `draft_by_agent`, `docs/mcp.md`, "Drafts"; quotes judged by the conversation, `docs/thread-display.md`, "Quotes known from the conversation"), with its tags, the person it is with and that person's groups, the same exchange in other accounts (`related`, `docs/thread-display.md`), its tree (each message's `parent_id` and `parent_missing`, messages sorted by date with each after the one it answers), and, for a list's conversation and the private replies taken out of it, each other (`related` with `kind` `list` or `private` and `with`; `docs/thread-display.md`, "Private replies to a list"). | — |
| `search` | Full-text search from plain text typed by the user. | — |
| `locate_message` | The thread and folder of a message, from its id or its link key (`link_key`, the same on every Mac; the latest received copy out of the bins when several rows share it; by key, a message of Sent or Drafts gives the folder its conversation is filed in): what opens a `nicemailer://m/<key>` link, or an old `nicemailer://m/<id>` (`deep-links.md`). | — |
| `message_text` | The text of one message, one line per paragraph, for the clipboard. | — |
| `message_record` | Everything about one message, read from its raw file, for printing it as evidence. | — |
| `export_message` | Writes one message to a file (`.eml`, `.txt`, `.md`). | — |
| `get_attachment` | Extracts an attachment from the raw message on first use and returns its read-only path. | — |
| `list_attachments` | A page of the attachments of the current list (the Files screen, `files-screen.md`): the same perimeter and `filter` as `list_threads`, applied to the message that carries each file, with a `name` filter, `kinds` / `not_kinds` categories, the hidden small images, a `direction` (received or sent by the user), a sort and an opaque cursor. Result: `AttachmentPage` (`AttachmentRow`, which says whether the user sent the file and names its first recipient, `next_cursor`, and `hidden_small_images` with the first page only). Not allowed to the MCP agent. | — (`nicemailer call list_attachments` suffices) |
| `attachment_text` | The text of an attachment (text, HTML, PDF, DOCX, mail attached), one page of characters at a time (`offset`, `limit`, `next_offset`); a file whose text cannot be read gives `unreadable` and its path instead of an error. Used by `read_attachment` of `nicemailer-mcp` (`mcp.md`). | — |
| `set_body_format` | Remembers whether the mails of an address are shown as text or HTML. | — |

## Acting on threads

| Method | What it does | CLI |
| --- | --- | --- |
| `move_thread` | Moves a thread to the folder of a role (archive, todo…), and may take the screening decision on its sender. Returns an undo token. | — |
| `move_threads` | The same for several threads in one request. | — |
| `set_thread_seen` | Marks one or several threads as read or unread. | — |
| `set_thread_flagged` | Flags or unflags one or several threads. | — |
| `rename_thread` | Gives a thread a private title, shown instead of its subject in the lists, or takes it away (no `title`, or an empty one): 200 characters at most, on one line (`thread_title_invalid`). Never written in a mail nor sent to a correspondent; shared with the other Macs using the mailbox when settings sharing is on ([thread-titles.md](thread-titles.md)). Returns an undo token. Not allowed to the MCP agent. | `nicemailer thread rename <thread_id> <title>`, `--clear` to take it away |
| `tag_thread` | Adds or removes a tag on every message of one or several threads. Creates the tag if needed. | — |
| `list_tags` | The tags of an account, or of every account, with their message counts. | — |
| `rename_tag` | Renames a tag in every account that has it. Only the displayed name changes, the IMAP keyword stays. Refuses a name another tag of the account has. | — |
| `delete_tag` | Deletes a tag in every account that has it, except read-only ones: removes it from every message (server included, through the spool), then keeps the tag as a tombstone. | — |
| `unsubscribe` | Unsubscribes from a mailing list: in one click when the core can, otherwise returns the page or `mailto:` to open. | — |
| `list_history` | The audit log, newest first, paginated (`specifications/tracabilite.md`); `since` (Unix time), `sources` (`["mcp"]`: what AI agents did) and `authors` (the changes received from these authors of the shared settings) filter it; a received change has its `author`. | — |
| `list_history_groups` | The audit log as the History screen shows it, newest first and paginated: the consecutive lines of one action make one group, with a stable code for what was done (`kind`) and what it was done with (`value`). Mails marked as read only with `include_read`; `sources` (`["cli", "tui"]`) keeps the actions of who did them, `authors` (`["bob"]`) the changes received from those authors of the shared settings, each group with its `author`; `first_id` and `last_id` give the lines of one group. | — |
| `undo` | Undoes a move, a decision or a private title, from the token it returned. | `nicemailer undo <token>` |

## Screening, senders, groups, contacts

| Method | What it does | CLI |
| --- | --- | --- |
| `set_address_screening` | Takes, changes or removes the screening decision on an address, and files the mails already received from it. | `nicemailer address <addr> <inbox\|newsletter\|paperwork\|banned\|none>`. Prints the undo token. |
| `set_domain_screening` | The same for a domain and its subdomains, for the addresses that have no decision of their own. | `nicemailer domain <domain> <target>` |
| `set_sender_kind` | Forces an address to be a person or a robot, or hands it back to the computed verdict (`senders.md`). | — |
| `list_groups` | The contact groups, with their member count, latest change and mails received from their members. | — |
| `rename_group` | Renames a contact group; its members stay. Refuses the name of another group. | — |
| `delete_group` | Deletes a contact group (a tombstone); no mail changes. Returns how many members it had. | — |
| `set_group_member` | Adds or removes addresses, or the people threads are with, in a group: up to 100 in one transaction, each reported with whether it changed. Creates the group if needed, unless `create: false`. Refuses the user's own addresses. | — |
| `create_group` | Creates a contact group, with an optional colour. Refuses a name taken (`group_exists`, with the id of that group). | — |
| `update_group` | Changes the name, colour and place of a group, by its id, in one transaction; the other groups move to make room. | — |
| `list_group_members` | The members of a group, by address, with their names, in pages. | — |
| `thread_labels` | For up to 1,000 threads: their tags, the person each is with and that person's groups, so that a client can offer to remove them from a selection. | — |
| `list_contacts` | The known addresses, with their decision and groups. | — |

## Import

| Method | What it does | CLI |
| --- | --- | --- |
| `import_mbox` | Starts importing an mbox file into an archive account, in the background. Progress comes through `ImportProgress` and `ImportFinished` events. | `nicemailer import-mbox <file> --account <name> --address <addr> [--no-correspondents]` (`import-mbox.md`) |
| `import_status` | The state of the running import, or of the last one. | `nicemailer import-status` |

## Accounts and settings

| Method | What it does | CLI |
| --- | --- | --- |
| `list_accounts` | Every account (IMAP and archive) with its state, in display order, why it cannot connect (`error`, `why`: a missing or refused credential, or what its worker last announced with `AccountError`, until it connects again), whether it is only looked at (`read_only`), whether it is declared in `accounts.toml` (`in_config`, true even when inactive), whether its Sent correspondents have already been accepted (`correspondents_accepted`), whether it shares its settings with the other Macs (`config_sync`, `config_sync_author`), how the core signs in to it (`auth`: `password` or `oauth2`; absent for an archive or an account no longer in `accounts.toml`), the signature of its main address (`signature`) and its other addresses, each with its name and signature (`identities`). | `nicemailer accounts` |
| `config_status` | The state of `config.toml` and `accounts.toml`: paths, the error that makes the core refuse them, warnings, the settings the clients apply themselves (`ui`, `mcp`, `unsubscribe`, `folder_names`, the names the app shows for the folders and the screens, and `folder_order`, their order), and `protected`, the protected settings, from the database (`{"mcp": {"allow_filing": false}}`; `specifications/configuration.md`, section 7). | `nicemailer config protected` (`nicemailer config check` checks the files itself, without the core.) |
| `set_protected_setting` | Changes a protected setting: `key` (`mcp.allow_filing`, whether an AI agent may file mail) and `value` (`true` or `false`). **NiceMailer.app only**: another client gets `FORBIDDEN` with `protected_by_app`, an agent `agent_cannot_change_rights`. Kept in the table `protected_setting`, not in a file, so that an agent able to write files cannot give itself the right. The change and its history line (entity `config`, `{"key", "before", "after", "protected": true}`) are one transaction; the same value writes nothing. Answers the protected settings as they are; `ConfigChanged` names the key. Refuses a key unknown (`protected_setting_unknown`, with the keys there are) and a value that is not a boolean (`protected_setting_value`). | — (Settings > AI of the app) |
| `keymap_get` | The keys of the app: the defaults with `keymap.toml` applied, by context and by menu, each key in its canonical spelling; the error that makes the core refuse the file (the previous keys then stay), and warnings. `KeymapChanged` says when to read it again (`keymap.md`). | — (`nicemailer keymap check` and `show` read the file themselves, without the core.) |
| `theme_get` | A theme resolved: the one in effect (`ui.theme` of `config.toml`), or the one `name` gives; its file of `themes/` and those it extends laid over a built-in theme. Every key with its value (colors as light/dark pairs or colors of the system) and the theme of the chain that sets it (`origins`), the displayed name, the file and the parent, the chain of inheritance, the error of a refused file (its last valid version then applies), warnings, the pairs of colors under the contrast of WCAG AA (`contrast`), and what to say once (`notices`: a file of a built-in theme migrated at start). `ThemeChanged` says when to read the theme in effect again, `ThemesChanged` the others (`themes.md`). | — (`nicemailer theme show` and `check` read the files themselves, without the core.) |
| `theme_list` | The themes that can be chosen: the four built-in ones, then the files of `themes/`, each with its displayed name, its file, its parent and the error that makes it unusable. | — (`nicemailer theme list` reads the folder itself.) |
| `theme_catalog` | What a theme can set: every key with its type (`choice`, `bool`, `int`, `int_or_zero`, `float`, `color`, `font`, `blocks`, `names`), its bounds or its choices and its role, the colors and fonts of the system a theme may name, and the blocks of the bar. The editor of Settings > Appearance builds a control for each key from it. | — |
| `theme_create` | Creates a theme of the user shown as `display_name` that extends `extends`: its file, named after the displayed name (`sepia-du-soir.toml`, `-2` when taken), lists every key commented out at the parent's value. Answers its name. Refuses a displayed name another theme has, case and accents aside (`theme_name_taken`), one empty or longer than 40 characters (`theme_name_invalid`), and a parent that does not exist (`theme_unknown`). | `nicemailer theme new <display name> [--extends <theme>]` |
| `theme_duplicate` | Copies a theme: from a built-in theme, a theme that extends it; from a theme of the user, its file as it is (comments and unknown keys included) with the same parent, under another displayed name. Answers the name of the copy. | `nicemailer theme duplicate <theme> <display name>` |
| `theme_set` | Gives keys of a theme of the user a value, all or none, in its file, line by line: a value written takes the place of its commented-out line, the rest of the file is kept, comments included. Answers the theme as it now is (`theme_get`); `ThemesChanged` follows, and `ThemeChanged` if it is the theme in effect. Refuses a built-in theme (`theme_builtin_readonly`), a file refused as it is (`theme_file_invalid`), and a value of the wrong type, out of its bounds or its choices (`theme_value_invalid`, with the key). | `nicemailer theme set <theme> <key> <value>` |
| `theme_unset` | Brings keys of a theme of the user back to the value of its parent: their lines are commented out again, at the parent's value. Answers the theme as it now is. | `nicemailer theme unset <theme> <key>…` |
| `theme_set_palette` | Assigns (or clears when both `light` and `dark` are omitted) a color palette on a theme of the user, resetting any manually customized `[colors]` keys so the newly chosen palette applies cleanly. Answers the theme as it now is. Refuses a built-in theme (`theme_builtin_readonly`), an unknown theme (`theme_unknown`), or an unknown palette (`palette_unknown`). | `nicemailer theme set-palette <theme> [<palette>] [--light <p>] [--dark <p>] [--reset]` |
| `theme_rename` | Renames a theme of the user: its displayed name, and its file named after it; the themes that extend it and `ui.theme` follow. Answers the new name. | `nicemailer theme rename <theme> <display name>` |
| `theme_delete` | Puts the file of a theme of the user in the Trash. The theme in effect gives way to its parent first; a theme that others extend is refused (`theme_has_children`, with their names). | `nicemailer theme delete <theme>` |
| `theme_export` | The text of the file of a theme and the name to save it under; with `flatten`, a theme that extends one of the user becomes a file that extends the built-in theme, with every value of the themes between. A built-in theme gives its file of defaults. | `nicemailer theme export <theme> [--flatten] [-o <file>]` |
| `theme_import` | Adds a theme from the text of a file received and its name: checked as a file of `themes/` (`theme_import_invalid`, with its line), its parent must exist (`theme_unknown`); its displayed name is its `name` or the name of the file, made free with « (2) »…; a file of a built-in theme without `extends` extends it. Answers the name given. `reader.images = "all"` becomes `on_demand`: a theme received never loads the remote images of every mail. | `nicemailer theme import <file>` |
| `palette_list` | The color palettes that can be chosen: the built-in palettes followed by user `.toml` files in `palettes/`, each with its displayed name, origin, light and dark preview swatches, and any refusal error. | `nicemailer palette list` |
| `config_set_theme` | Writes `ui.theme` in `config.toml` (and clears any `ui.palette` override), the rest of the file kept as it is, comments included, then applies it; answers the theme now in effect. Refuses a name no theme has (`theme_unknown`) and a `config.toml` refused as it is (`config_not_written`). The Preferences use it. | — |
| `config_set_palette` | Applies a color palette (or resets to theme defaults when both `light` and `dark` are omitted) to the active theme: writes `palette` directly in the active user theme's file (resetting its manual `[colors]` overrides), or stores `ui.palette` in `config.toml` when the active theme is built in. Answers the theme now in effect. Refuses an unknown palette (`palette_unknown`) or a refused file (`config_not_written`). | `nicemailer palette set [<palette>] [--light <p>] [--dark <p>] [--reset]` |
| `folders_set` | Settings > Folders: writes the names of the folders and of the screens (`[folder_names]`) and their order (`[folder_order]`) in `config.toml`, and their keys in `[menu.goto]` of `keymap.toml`, line by line: the rest of both files is kept, comments included, a value written takes the place of its commented-out line, and a value back to its default is removed. Only what differs from the files is written; answers which file changed, then the usual `ConfigChanged` and `KeymapChanged` follow. Refuses (`folders_not_written`) a file refused as it is, a change that would make it invalid (two folders with the same name, an id unknown), a key that is not one character without ctrl, alt or cmd: neither file is changed then. | — |
| `keymap_set` | Settings > Shortcuts: changes `keymap.toml` key by key, in order, all or none (`raccourcis.md`, section 12.9). `add` gives an action one more key in a context of its default keys, `remove` takes a key from an action (in a context, or a row out of `menu.save` and `menu.view`), `set_menu_key` sets the second key of a row of those two menus, `reset` gives an action exactly its default keys back. Written line by line, comments kept: a new line goes under the commented-out line of its key, a line back to its default goes. The file is applied at once: answers the keys in effect (as `keymap_get`), the keys another action lost, and `undo`, which `restore` sends back to write the previous file, refused (`keymap_changed_since`) once the file changed. Refuses, writing nothing, a file refused as it is (`keymap_refused`), a reserved key, a key that types a character or edits the text where text is typed, a key the action has already or does not have, a table where the tab does not change the action (the keys of `;` are `folders_set`'s, the menus of the user the file's), or a change that would make the file invalid (`keymap_not_written`). | `nicemailer keymap add`, `nicemailer keymap remove`, `nicemailer keymap reset` |
| `config_set_compose_format` | Writes `compose.format` (`text` or `html`) in `config.toml`, the rest of the file kept as it is, comments included, then applies it; answers `compose_formats`. ⇧⌘T calls it after converting a draft, so that the next mails start in that mode (`editor.md`). Refuses another mode (`compose_format_unknown`) and a `config.toml` refused as it is (`config_not_written`). | — |
| `discover_account` | Finds the servers of an address before the account exists: provider, IMAP server, SMTP servers to try. | Step 1 of `nicemailer account add`. |
| `test_account` | Tries the IMAP server of an account not created yet: capabilities, folders with proposed roles, message counts and sizes (`STATUS=SIZE`), storage quota (`QUOTA`), the folder each role will get and whether it exists (`roles`), counts for the import. In a mailbox whose settings other Macs share already, what they shared (`shared`: `authors`, `entries`, `newer_format`), read without writing; their roles come first in `roles`. A failure says in `data.reason` whether the password (`imap_auth_refused`) or the server (`imap_unreachable`) is at fault. | Step 2 of `account add`. |
| `count_archive` | Exact count of the mails the initial archiving would move. | Step 3 of `account add` (`--archive-read-before`, `--archive-unread-before`, `--no-archive`). |
| `test_smtp` | Tries SMTP servers in order, until one accepts the login; names the one that refused the password (`refused`) when none did. With `smtp_password`, tries that password instead of the IMAP one, on any server. | Step 4 of `account add` (skipped with `--no-smtp`). |
| `add_account` | Creates an IMAP account: in a mailbox shared already, the shared settings first; folders, roles, initial import, password (and the SMTP server's own, `smtp_password`), `accounts.toml`. Shares the settings with the other Macs with `config_sync`, or when the mailbox shares them already; then `config_sync_author` is required. | Last step of `nicemailer account add [key] --email <addr> [--host …] [--role ROLE=FOLDER] [--read-only] [--share] [--author NAME] [--yes]` (`accounts.md`) |
| `set_folder_roles` | Changes the workflow role of folders of an account. | `nicemailer account roles <key> todo=Todo archive=Archives [--create-missing]` |
| `prepare_activation` | What organizing an account only looked at (`read_only`) would do: the report of `test_account`, with the password of the Keychain; nothing written. | First step of `nicemailer account activate <key>` (`accounts.md`, "Looking first") |
| `activate_account` | Organizes an account only looked at, as if created then: folders, roles, the screening boundary set again, correspondents, archiving, then `read_only` removed from `accounts.toml`. | Last step of `nicemailer account activate <key> [--role ROLE=FOLDER] [--no-archive] [--no-correspondents] [--yes]` |
| `accept_correspondents` | Accepts into the Inbox every recipient of the account's Sent folder without a decision yet (existing decisions and removed decisions are never changed), and marks `account.correspondents_accepted = 1` so Settings hides the one-time button. Works for active IMAP accounts (password or OAuth2) and archive accounts. | `nicemailer account correspondents <key>` |
| `rename_account` | Renames the key of an account, keeping its data. | `nicemailer account rename <from> <to>` |
| `update_account` | Updates an account's display name, key in `accounts.toml`, active state (commenting out or uncommenting its `[accounts.<key>.imap]` and `[accounts.<key>.smtp]` sections), optional color (`color`: `#RRGGBB` or `#RRGGBBAA`, `""` clears it, `account_color_invalid`), whether it shares its settings with the other Macs (`config_sync`, `config_sync_author`), and/or its addresses: the signature of the main address (`signature`, `""` removes it) and the whole list of identities (`identities`, each `email`, `name`, `signature`), checked first (`identity_invalid`, `identity_duplicate`, `signature_too_long`): a refusal writes nothing. | `nicemailer account set <key> [--name <name>] [--rename <key>] [--active] [--inactive] [--share [--author NAME]] [--no-share] [--color HEX] [--no-color]` |
| `remove_account` | Deletes an account, its data in NiceMailer and its password. The mail on the server is not touched. | `nicemailer account remove <key> [--yes]` |
| `set_account_order` | Changes the display order of the accounts. | `nicemailer account order <key>…`: the keys named come first. |
| `set_password` | Saves the IMAP (or SMTP) password of an account in the Keychain. | `nicemailer account password <key> [--smtp]`: asked without echo, or read from stdin. |
| `oauth_begin` | Starts an OAuth2 sign-in: the core listens on the loopback and returns the authorization URL, which the client opens in the browser; the flow ends with the `OAuthFinished` event (`specifications/oauth2.md`, section 8). For an existing account, the event comes once the tokens are stored in the Keychain, with `ok: false` and the `keychain` reason if they could not be. | Step of `nicemailer account add [key] --email <addr> [--no-browser]` when the discovery says `oauth2`, and `nicemailer account login <key> [--no-browser]` |
| `oauth_cancel` | Abandons an OAuth2 flow: closes the listener and forgets the flow. | Ctrl-C during the sign-in, in `nicemailer account add` and `account login` |
| `probe_account` | Connects to the IMAP server of an existing account and reports what it offers, without changing anything. | `nicemailer imap probe <key> [--json]` (`imap.md`) |

## Synchronization and raw store

| Method | What it does | CLI |
| --- | --- | --- |
| `sync_status` | The synchronization state of each IMAP account: connection, last pass, folders (counters and compressed disk usage `disk_bytes`), deduplicated account disk usage (`disk_bytes`), bodies left to download, the limit of logins learnt from a block of the server (`login_limit`). | `nicemailer sync status [key] [--json]` (`sync.md`) |
| `sync_now` | Synchronizes an account, or every account, now: a pass of the mail, and the read and send of the shared settings, whatever their delays. | `nicemailer sync now [key]`, `nicemailer config-sync push [key]` |
| `sync_verify` | Compares server and database folder by folder (UIDs, flags, raw files), and can repair the raw files. | `nicemailer sync verify <key> [--skip-hash] [--repair] [--json]`: exit status 1 if they differ. |
| `config_sync_status` | The settings shared between Macs ([config-sync.md](config-sync.md)), for each account that shares them or for one (`account`): its author name, the folder on the server, whether it was read, its problem (`folder_gone`, `clock_ahead`, `format_newer`, `stock_too_big`), the changes waiting to leave (`outbox`, since `outbox_since`) or for their target (`pending`), and the authors seen (`authors`: `name`, `first_seen`, `refused`). | `nicemailer config-sync status [key] [--json]` |
| `set_sync_author_refused` | Refuses an author's changes on this Mac from the next read (`refused: true`), or accepts them again, which reads the whole folder again (`false`). What they changed stays. `changed` says whether the state moved. Reserved to people. | `nicemailer config-sync refuse <key> <author>`, `nicemailer config-sync accept <key> <author>` |
| `revert_sync_author` | Puts back what an author's changes replaced, entry by entry, unless it changed since; the values put back are this Mac's changes, sent to the others. Gives `reverted`. Reserved to people. | `nicemailer config-sync revert <key> <author> [--yes]` |
| `config_sync_verify` | Reads the folder `nicemailer-sync` on a connection of its own, checks and merges it as a reception does, and compares it with the database both ways. Each difference has a `why`: `outbox`, `refused`, `pending` (explained), `not_sent`, `not_applied` (not: `ok` false). Changes nothing. | `nicemailer config-sync verify <key> [--json]`: exit status 1 on an unexplained difference. |
| `raw_gc` | Runs the garbage collector of the raw store now (the core runs it every hour anyway). | `nicemailer raw gc` |

## Drafts and sending

| Method | What it does | CLI |
| --- | --- | --- |
| `prepare_draft` | What a reply or forward key opens, without writing anything: the draft already started, or the one the core proposes. | — |
| `create_draft` | Writes a draft (reply to all by default) with recipients, subject and quotation prepared by the core, or returns the one already started. | — |
| `open_draft` | The latest version of a draft, marked open. | Used by `nicemailer ai run`. |
| `update_draft` | Saves what was typed: the body, and the recipients, subject, sending address or filing after sending (`after_send`) when they changed. When the sending address changes, `signature` gives the change that puts its signature in place of the old one's (UTF-16 range of the editor's text and new text), for the client to apply in its editor: the core does not save it. | — |
| `add_draft_attachment` | Attaches a file the app put in `incoming.noindex`. | — |
| `remove_draft_attachment` | Removes an attachment from a draft. | — |
| `parse_addresses` | Reads the addresses typed or pasted in a recipient line: the valid ones and the pieces that are not addresses. | — |
| `suggest_recipients` | The addresses to suggest for the text typed in a recipient line, the most written-to first. | — |
| `list_senders` | The addresses a mail can be sent from (accounts with `[smtp]`, not read-only). | — |
| `compose_formats` | The fixed lists of the formatted mode (fonts, sizes, colours) and the mode a new draft starts in (`editor.md`). | — |
| `html_to_text` | The plain text of a formatted draft's HTML, and whether it had any formatting. | — |
| `close_draft` | Tells the core the draft window closed, writes its copy in Drafts and announces it with its conversation (`MessageChanged`). | Used by `nicemailer ai run`. |
| `discard_draft` | Abandons a draft and returns it, so that the client can restore it. | — |
| `delete_draft_copy` | Puts one mail of Drafts in Deleted, alone, here and on the server: a draft written by another client, which `discard_draft` does not know. A mail that is not in Drafts is refused. Returns an undo token. Not allowed to the MCP agent. | — |
| `send_draft` | Queues a draft for sending, after the undo delay (`sending.md`). From an AI agent, queues nothing: the draft waits for the user's confirmation and the result is a `request_id` (`mcp.md`). | — |
| `cancel_send` | Cancels a send during the undo delay: the draft is editable again. People only, never an agent. | — |
| `get_send_request` | Where an AI agent's send request stands: `pending`, `sent` (with `delivered` once the server took it), `refused`, `expired`, `failed` or `cancelled`. | — |
| `list_pending_confirmations` | The send requests of AI agents waiting for the user, each with the draft as it would leave, the sending account and the recipients never written to. | — |
| `confirm_send` | The user's decision on an agent's send request: accepted, the draft is sent after the undo delay; refused, it stays in Drafts. App only. | — |

## AI assistance

| Method | What it does | CLI |
| --- | --- | --- |
| `ai_status` | Whether the AI is on; the provider in use, its access, its route and the model of each level; whether a run can start, or the reason and its code; warnings (an address in clear text, a prompt's `model` ignored); every provider with its settings, whether this version runs each of its accesses, whether it is configured (usable as it is set, were it chosen), and whether a key is saved (never the key); the prompts folder and the problems of the prompt files. | `nicemailer ai status [--check]`: `--check` also tests the active provider (Claude Code version/subscription, API key and models, or Ollama version and installed models; `ai.md`). |
| `config_set_ai` | Writes AI settings in `config.toml`: `enabled`, `provider`, and for a provider `access`, `path`, `url`, `name`, `context`, `models.fast`, `models.default`, `models.high` (`null`: back to the default, the key removed). The rest of the file is kept as it is, comments included; the keys of before December 2026 are replaced by their new form. Refuses any other key, a value the file would refuse, and a `config.toml` refused as it is (`config_not_written`). Answers `ai_status`; `AiStatusChanged` follows. | `nicemailer ai provider set <provider> [--access cli\|api] [--path <binary>] [--url <address>] [--name <name>]`, `nicemailer ai model set <fast\|default\|high> <model> [--provider <provider>]` |
| `set_ai_key` | Saves the API key of a provider (`claude`, `openai`, `gemini`, `mistral`, `openai-compatible`) in the Keychain, item `ai:<provider>`, local to this Mac; `key: null` removes it. The app and the CLI only. Only its form is checked (no space, not empty); the spaces around it are removed. The key is never given back: `ai_status` says only whether one is saved and its last four characters. Answers `ai_status`; `AiStatusChanged` follows. Refuses a provider without a key (`ai_provider_unknown`), a key that is not one (`ai_key_invalid`), an agent (`agent_cannot_set_ai_key`), and a Keychain that refuses (`keychain`). | `nicemailer ai key set <provider>` (read without echo, or from a pipe), `nicemailer ai key remove <provider>` |
| `ai_models` | The models a provider offers (`id`, `name` when it gives one), asked to the provider when it can be (Anthropic, OpenAI, Gemini or Mistral when a key is saved, Ollama, or an OpenAI-compatible server with an address); otherwise, and for a CLI without an API key, its models by default, with `defaults: true`. Sends nothing of the user's. Errors of the provider as those of a run (`ai_key_rejected`, `ai_unreachable`…). | `nicemailer ai models [<provider>]` |
| `ai_prompts_dir` | The user's prompts folder, next to `config.toml`, ready to open: created when missing, and given the example prompts (accept or decline what a mail asks for) the first time, whether it was missing, empty or held the user's files, never over a file; a marker of the core's data makes it once. Answers its path and whether the examples were written now (`examples`). The Settings' "Open the Prompts Folder" calls it. | — (`nicemailer ai prompts examples [--dir …]` writes the examples itself, without the core, never over an existing file.) |
| `ai_list_prompts` | The prompts of one screen's AI menu, in a folder. For the compose screen, `reply: false` leaves out the prompts of a reply (translate it into the language of the mail received); the app passes it for a new mail or a forward. | `nicemailer ai prompts list [--screen compose] [--folder <role>] [--lang en] [--new-mail]` |
| `ai_run` | Starts a run. Answers at once with its id. The text arrives through `AiDelta`, `AiDone` and `AiFailed` events. | `nicemailer ai run <prompt> --draft <id> [--variant <key>] [--lang en] [--apply] [--choice <n>]` streams the proposal as it comes. |
| `ai_get_run` | The state and the proposal of a run. | Used by `ai run` once the run is done. |
| `ai_apply` | Applies the proposal of a finished run to the draft. | `ai run … --apply` |
| `ai_dismiss` | Turns down the proposal of a run, or stops it if it is still running. | `ai run` without `--apply`, or when the run fails. |
| `ai_cancel` | Stops a run. | — |
| `ai_suggestions` | The suggested targets waiting for the user, for the threads shown. | — |
| `ai_dismiss_suggestion` | Sets one suggested target aside. | — |

## Updates of NiceMailer

Reserved to the app, which Sparkle updates ([updates.md](updates.md)); the CLI, the TUI, the web and agents get `FORBIDDEN`.

| Method | What it does | CLI |
| --- | --- | --- |
| `prepare_update` | Called just before the update is installed: the core enters maintenance (every other client gets `MAINTENANCE`, 1003, and is disconnected), stops its IMAP workers, waits for the write in progress, and stays alive until its program is replaced, `cancel_update`, or `core.update_timeout_secs`. Answers the timeout. | — |
| `cancel_update` | The update was abandoned: the core leaves the maintenance and starts its workers again. Answers whether an update was being prepared. | — |

## CLI commands outside the contract

These commands work on files directly and do not go through the core:

- `nicemailer seed`: fills the database with fake mail. The core must be stopped.
- `nicemailer mailbox check | upgrade | backup`: the database of the mailbox in use, or of the folder `--data-dir` names (`migrations.md`, `backup.md`).
- `nicemailer config check | defaults | path`: the settings files (`configuration.md`).
- `nicemailer keymap check | defaults | show`: the keys of the app, `keymap.toml` (`keymap.md`). `keymap add | remove | reset` go through the core (`keymap_set`).
- `nicemailer theme list | check | show | defaults`: the themes of the app, the folder `themes/` (`themes.md`). The commands that change a theme go through the core (above).
- `nicemailer palette check | show`: validates a palette file or prints a palette's colors (`themes.md`). `palette list` and `palette set` go through the core (above).
- `nicemailer ai prompts export | examples | check`: the prompt files (`ai.md`).

## Coverage

Of the 106 methods, 50 are used by a dedicated CLI command. The reading of mail, the actions on threads and the drafts have no dedicated command yet, only `nicemailer call`. The CLI is meant to be the test bench of the contract (`specifications/architecture.md`, step 4), so these are the gaps to fill first.

## Errors

A failed request answers a JSON-RPC error: a `code` (the family, `nm_api::error_code`), a `message`, and `data` with a `reason` and the values of its sentence (`specifications/localisation.md`, section 3.1):

```json
{"code": -32602, "message": "the tag Urgent exists already", "data": {"reason": "tag_exists", "tag": "Urgent"}}
```

- `reason` says why, in a stable word: a client branches on it and writes the sentence in the user's language (the app: `CoreReason.swift`). The core does not know the user's language.
- `message` is the English sentence of the reason, its `{value}` filled in. The CLI prints it, the logs keep it, and AI agents read it.
- A value whose key ends with `_text` was written by someone else (the mail server, the system, the AI provider): it is cited as it is, never translated. `detail` is a technical precision in English, for the generic reasons (`invalid_params`, `not_found`, `internal`…), which are mistakes of a client's program rather than of the user.
- Some codes add to `data` values outside the sentence: the AI's `code` (`ai.md`), the current `revision` of a draft. The `data` of `MAINTENANCE` (1003) is a whole `Maintenance`, whose `reason` is one of the four at the end of the table.

Events and results that say why something failed carry the same object as `why`, beside their English text: `AccountError` and the accounts of `list_accounts` (`error`, `why`), `ActionReverted`, `SendFailed` and `AiFailed` (`message`, `why`). `SendPartial` gives each refused address with the server's answer, cited. Some texts stay technical details in English, cited by the app inside its own sentence: the problems of the settings files (`ConfigProblem`), the error of a core that could not start (`StartupError`), a lookup of MX servers (`mx_error`), a one-click unsubscribe that failed, the CLI's error when it checks a mailbox, and the error of a past AI run read back with `ai_get_run`.

The app, the core, the CLI and the MCP server are shipped and updated together, so no client meets a reason it does not know: the list is not versioned. Tests keep it whole: the reasons below are exactly those of `nm_api::reason`, with the values of their sentences (`crates/nm-cli/src/contract_doc.rs`); each one is used by the code; the app writes each one, or says it is generic (`LocalizationTests`).

| Reason | Values | English message |
| --- | --- | --- |
| `parse_error` | `detail` | not JSON: {detail} |
| `invalid_request` | `detail` | invalid request: {detail} |
| `method_not_found` | `method` | unknown method: {method} |
| `invalid_params` | `detail` | invalid parameters: {detail} |
| `internal` | `detail` | internal error: {detail} |
| `not_found` | `detail` | not found: {detail} |
| `hello_expected` | — | the handshake hello is expected first |
| `protocol_version` | `version`, `expected` | protocol {version} is not supported (expected {expected}) |
| `reserved_to_people` | — | only the app, the TUI and the CLI can do this |
| `reserved_to_app` | `method` | {method} is reserved to NiceMailer.app, which installs the updates |
| `protected_by_app` | — | the protected settings are changed in the Settings of NiceMailer.app only |
| `protected_setting_unknown` | `key`, `keys` | {key} is not a protected setting (they are: {keys}) |
| `protected_setting_value` | `key` | {key} takes true or false |
| `agent_cannot_file` | — | filing by AI agents (move, mark, flag, tag, undo) is off: the user can allow it in NiceMailer, Settings > AI |
| `agent_cannot_unsubscribe` | — | unsubscribing sends a request to an address the sender chose, which confirms the mail was read: only the user can do it, in NiceMailer |
| `agent_cannot_set_password` | — | passwords are given in NiceMailer only |
| `agent_cannot_set_ai_key` | — | API keys are given in NiceMailer only |
| `agent_cannot_change_rights` | — | the rights of AI agents are given by the user, in the Settings of NiceMailer |
| `agent_not_allowed` | `method` | {method} is not available to AI agents |
| `draft_by_user` | `draft` | draft {draft} was written by the user: AI agents may read it, not change it; start a new draft instead |
| `reply_started_by_user` | `draft` | the user has already started a reply to this mail (draft {draft}): AI agents may read it, not change it |
| `account_unknown` | `account` | no account {account} in accounts.toml |
| `account_not_in_database` | `account` | account {account} is not in the database |
| `account_not_synchronized` | `account` | account {account} is not synchronized |
| `no_imap_account` | — | no IMAP account to synchronize |
| `account_exists` | `account` | an account {account} exists already |
| `account_key_taken` | `account`, `kind` | {account} is an {kind} account: choose another key |
| `account_set_up` | `account` | the account {account} is not read-only: it is set up already |
| `account_read_only` | — | this account is read-only (read_only = true in accounts.toml): nothing is changed |
| `account_read_only_send` | — | this account is read-only (read_only = true in accounts.toml): it cannot send |
| `identity_invalid` | `address` | {address} is not an email address |
| `identity_duplicate` | `address`, `account` | {address} is already an address of the account {account} |
| `signature_too_long` | `max` | a signature holds {max} characters at most |
| `account_color_invalid` | `color` | {color} is not a valid hex color (#RRGGBB or #RRGGBBAA) |
| `theme_unknown` | `theme` | no theme {theme}: neither built in nor a file of the folder themes |
| `palette_unknown` | `palette` | no palette {palette}: neither built in nor a file of the folder palettes |
| `theme_builtin_readonly` | `theme` | the theme {theme} is built in: create a theme from it to change it |
| `theme_name_taken` | `name` | a theme is already named {name} |
| `theme_name_invalid` | `name` | {name} cannot name a theme: 1 to 40 characters |
| `theme_file_invalid` | `theme`, `detail` | the file of the theme {theme} is refused: {detail} |
| `theme_value_invalid` | `key`, `detail` | {key}: {detail} |
| `theme_has_children` | `themes` | {themes} extend this theme: it cannot be deleted |
| `theme_import_invalid` | `detail` | the theme cannot be imported: {detail} |
| `theme_not_written` | `detail` | the theme was not changed: {detail} |
| `config_not_written` | `detail` | config.toml was not changed: {detail} |
| `folders_not_written` | `detail` | the folders were not changed: {detail} |
| `keymap_refused` | `detail` | keymap.toml is refused, fix it first: {detail} |
| `key_reserved` | `key` | {key} cannot be changed: Escape always goes back, and ⌘Q always quits |
| `key_types_character` | `key`, `table` | {key} types a character, and text is typed in [{table}]: add ctrl- or cmd-, or use a named key |
| `key_edits_text` | `key`, `table` | {key} edits the text in [{table}]: it cannot be changed there |
| `key_already_bound` | `key`, `action`, `table` | {key} already runs {action} in [{table}] |
| `key_not_bound` | `key`, `action`, `table` | {key} does not run {action} in [{table}] |
| `keymap_not_editable` | `action`, `table` | {action} cannot be changed in [{table}] here: edit keymap.toml |
| `keymap_changed_since` | — | keymap.toml changed since: the change cannot be undone |
| `keymap_not_written` | `detail` | keymap.toml was not changed: {detail} |
| `compose_format_unknown` | `format` | no mode {format}: text or html |
| `password_empty` | — | empty password |
| `config_sync_author_missing` | — | the settings of this mailbox are shared between Macs: give the name the other Macs will see (config_sync_author) |
| `config_sync_author_invalid` | `author` | author name {author}: one line, 64 characters at most |
| `config_sync_read_only` | — | a read-only account does not share its settings |
| `config_sync_off` | `account` | account {account} does not share its settings |
| `config_sync_not_read` | `account` | the shared settings of account {account} were not read yet |
| `sync_author_unknown` | `author` | no author {author} in the shared settings of this account |
| `smtp_password_empty` | — | empty SMTP password |
| `smtp_password_without_server` | — | an SMTP password without an SMTP server |
| `no_smtp_server` | `account` | account {account} has no [smtp] server in accounts.toml: it cannot send |
| `date_invalid` | `date` | date {date}: YYYY-MM-DD expected |
| `read_only_archives_nothing` | — | a read-only account archives nothing on its server |
| `server_folder_missing` | `folder` | the server has no folder {folder}: ask to create it |
| `keychain` | `system_text` | the Keychain refused: {system_text} |
| `password_missing` | `account` | no password saved for this account: nicemailer account password {account} |
| `oauth2_unknown_server` | `host` | the IMAP server {host} is not a known OAuth2 server: no token will be sent to it |
| `oauth2_unsupported_provider` | `email` | the provider of {email} does not accept OAuth2 sign-in |
| `oauth_denied` | — | the authorization was refused |
| `oauth_timeout` | — | the authorization took more than 10 minutes |
| `oauth_cancelled` | — | the authorization was cancelled |
| `oauth_state_mismatch` | — | the authorization response did not match the request |
| `oauth_wrong_account` | `authorized`, `email` | the account authorized is {authorized}, not {email} |
| `oauth_reauth_needed` | `account` | the account must be signed in again: nicemailer account login {account} |
| `oauth_admin_consent_needed` | `system_text` | the organization must approve NiceMailer before it can sign in ({system_text}) |
| `oauth_blocked_by_policy` | `system_text` | the organization's conditional access blocked the sign-in ({system_text}) |
| `oauth_client_rejected` | `system_text` | the provider rejected the application id ({system_text}) |
| `smtp_auth_disabled` | — | SMTP AUTH is disabled for this mailbox: the account can read but not send |
| `imap_disabled_for_mailbox` | — | IMAP is disabled for this mailbox |
| `password_server_changed` | `saved_user`, `saved_host`, `user`, `host`, `account` | the password was saved for {saved_user} on {saved_host}, the file now says {user} on {host}: save the password again to confirm the new server (nicemailer account password {account}) |
| `smtp_password_server_changed` | `saved_user`, `saved_host`, `user`, `host`, `account` | the SMTP password was saved for {saved_user} on {saved_host}, the file now says {user} on {host}: save it again to confirm the new server (nicemailer account password {account} --smtp) |
| `smtp_password_needed` | `smtp_host`, `host`, `account` | the SMTP server {smtp_host} is not of the same provider as the IMAP server {host}: NiceMailer does not send it the IMAP password. Save its own: nicemailer account password {account} --smtp |
| `imap_auth_refused` | `server_text` | the server refused the login: {server_text} |
| `imap_unreachable` | `server_text` | the server could not be reached: {server_text} |
| `imap_failed` | `server_text` | the server failed: {server_text} |
| `imap_logins_held_back` | `limit`, `time` | logins held back after the server refused them: at most {limit} an hour, next attempt at {time} |
| `mail_not_in_account` | — | this mail is not in an account of accounts.toml (an archive account?): it cannot be answered from here |
| `no_account_can_send` | — | no account of accounts.toml can send: add an [smtp] server to one |
| `archive_cannot_send` | — | this mail is in an archive account, which cannot send |
| `no_sender_address` | — | the account has no address to send from |
| `not_own_address` | `address` | {address} is not an address of this account |
| `draft_no_recipient` | — | this draft has no recipient |
| `draft_cannot_be_answered` | — | a draft cannot be answered |
| `draft_cannot_be_forwarded` | — | a draft cannot be forwarded |
| `formatted_text_too_big` | — | the formatted text is too big |
| `revision_conflict` | `revision` | this draft was changed elsewhere (revision {revision}): reload it |
| `draft_sending` | — | this draft is being sent: cancel the sending first |
| `draft_awaiting_confirmation` | — | an AI agent asked to send this draft: it cannot change until the user sends or refuses it in NiceMailer |
| `send_request_closed` | `state` | this request to send was already decided ({state}) |
| `send_started` | — | too late to cancel: the mail is leaving, or has left |
| `draft_copying` | — | this draft is being copied to the server: try again in a moment |
| `body_pending` | — | the body of this mail is not downloaded yet: it is asked for, try again in a moment |
| `raw_damaged` | `hash` | the raw file of this mail is damaged ({hash}): it is set aside and downloaded again from the server if possible |
| `server_refused_change` | `server_text` | the server refused the change: {server_text} |
| `attempts_failed` | `attempts`, `server_text` | {attempts} attempts failed, the last: {server_text} |
| `smtp_refused` | `server_text` | the mail server refused the mail: {server_text} |
| `move_refused` | `target`, `from` | {target} is not a target from {from} |
| `confirmation_required` | `addr`, `verdict` | confirmation required: probable spoofing of {addr} (verdict {verdict}) |
| `tag_name_invalid` | — | a tag name has 1 to 64 characters |
| `thread_title_invalid` | — | a private title has at most 200 characters, on one line |
| `tag_exists` | `tag` | the tag {tag} exists already |
| `group_name_invalid` | — | a group name has 1 to 64 characters |
| `group_exists` | `group` | the group {group} exists already |
| `group_color_invalid` | `color` | a group colour is written #rrggbb: {color} |
| `too_many_members` | `max` | {max} members at most in one call |
| `address_invalid` | `address` | not an address: {address} |
| `domain_invalid` | `domain` | not a domain: {domain} |
| `import_running` | — | an import is already running |
| `path_not_absolute` | `path` | an absolute path is expected: {path} |
| `not_a_file` | `path` | {path} is not a file |
| `folder_missing` | `path` | no folder {path} |
| `file_unreadable` | `path`, `system_text` | {path}: {system_text} |
| `database_not_empty` | — | the database already holds mail |
| `ai_disabled` | — | the AI assistance is off: turn it on in Settings > AI, or set ai.enabled = true in config.toml |
| `ai_provider_missing` | — | the claude binary was not found; install Claude Code or give its path in Settings > AI (ai.claude.path) |
| `ai_not_logged_in` | — | Claude Code is not signed in; run `claude` in a terminal to sign in |
| `ai_provider_unsafe` | `tools`, `mcp_servers` | the claude binary announced tools ({tools}) and MCP servers ({mcp_servers}); nothing was sent to it |
| `ai_provider_unsupported` | `provider` | {provider} is not available in this version of NiceMailer yet: choose another provider or access in Settings > AI (nicemailer ai provider set) |
| `ai_provider_unknown` | `provider` | {provider} is not an AI provider that takes an API key |
| `ai_key_invalid` | `detail` | this is not an API key: {detail} |
| `ai_model_unknown` | `provider` | no model is chosen for {provider}: choose one in Settings > AI (nicemailer ai model set default <model>) |
| `ai_rate_limited` | — | the usage limit of the AI provider is reached |
| `ai_key_missing` | `provider` | no API key is saved for {provider}: give one in Settings > AI (nicemailer ai key set) |
| `ai_key_rejected` | `provider` | {provider} refused the API key: check it, or give another one in Settings > AI |
| `ai_overloaded` | `provider_text` | the AI provider is overloaded or failing, try again later: {provider_text} |
| `ai_unreachable` | `system_text` | the AI provider cannot be reached: {system_text} |
| `ai_model_not_found` | `model` | the AI provider has no model {model}: choose another one in Settings > AI |
| `ai_input_too_long` | `tokens`, `limit` | the text is too long for the model (about {tokens} tokens, {limit} at most): nothing was sent |
| `ai_timeout` | — | the AI did not answer in time |
| `ai_invalid_output` | `detail` | the AI's answer could not be read: {detail} |
| `ai_failed` | `provider_text` | the AI failed: {provider_text} |
| `ai_io` | `system_text` | cannot run the claude binary: {system_text} |
| `ai_prompt_unavailable` | `prompt` | the prompt {prompt} is not available in this version of NiceMailer yet |
| `ai_prompt_not_here` | `prompt` | the prompt {prompt} is not offered in this folder |
| `ai_reply_needed` | — | this prompt works on a reply: the draft replies to no mail whose text is here |
| `ai_selection_needed` | — | select the text to work on first |
| `ai_selection_unwanted` | — | this prompt works on the whole text: send no selection |
| `ai_selection_empty` | — | the selection is empty |
| `ai_text_empty` | — | there is no text of yours to send: write some first |
| `ai_segment_tag` | — | the text contains a <segment> tag, which the AI uses to give the text back; remove it first |
| `ai_mail_downloading` | — | this mail is still downloading: try again in a moment |
| `ai_folder_without_role` | — | this folder has no role: nothing to sort it into |
| `ai_folder_empty` | — | this folder is empty: nothing to sort |
| `ai_mark_to_sort` | — | mark the conversations to sort, or put the cursor on one |
| `ai_draft_unsaved` | — | the draft changed since: save it and run again |
| `ai_cancelled` | — | cancelled |
| `ai_draft_changed` | — | the draft changed since the AI read it: run it again |
| `file_unsupported` | `file` | {file}: this kind of file has no text the AI can read |
| `file_too_large` | `file`, `size_mb` | {file}: the file is too large to read ({size_mb} MB, 50 MB at most) |
| `file_encrypted` | `file` | {file}: the file is protected by a password |
| `file_without_text` | `file` | {file}: no text in this file: a scan or an image? |
| `file_damaged` | `file`, `detail` | {file}: the file cannot be read: {detail} |
| `update` | — | NiceMailer is being updated |
| `migration` | `from`, `to` | the database is being upgraded (version {from} to {to}) |
| `newer_schema` | `from`, `to` | the database was written by a newer NiceMailer (version {from}, this core reads {to}) |
| `migration_failed` | `message` | the upgrade of the database failed: {message} |
| `rate_limited` | — | too many requests: slow down |
| `agent_rate_limited` | `limit`, `retry_after` | AI agents may make at most {limit}: try again in {retry_after} seconds |
| `agent_sends_waiting` | `count` | {count} mails of AI agents already wait for the user's confirmation: wait for the user's decision |
