# Keys: `keymap.toml`

Every key of the geek theme can be changed in `keymap.toml`, a text file next to `config.toml` (`~/.config/nicemailer/keymap.toml`, or the folder of `NICEMAILER_CONFIG`). It can be edited by hand, kept in a dotfiles repository, or changed from the app without opening it: Settings > Shortcuts (see below) and `nicemailer keymap add | remove | reset` write it line by line and keep its comments. NiceMailer never syncs it between Macs. The specification (in French) is `specifications/raccourcis.md`.

The keys named in the other pages of this documentation, and in `ui.md`, are the defaults.

## The file

The core creates the file at its first start, with every default key **commented out**, and never touches it again. To change a key, remove the `# ` in front of its line and change the action; to remove a default key, write `"none"`. A line needs to be there only when it differs from the defaults: a key that is not in the file keeps its default. In a context, a new key for an action is added to its default key, which still works (write `"none"` on it to remove it); the help and the status bar show your key. In a menu, it replaces it (see [Menus](#menus)).

```toml
version = 1

[mail]
e = "mail.archive"        # archive with e, as in Gmail
d = "none"                # d no longer archives
"#" = "mail.delete"
I = "goto.inbox"          # straight to the Inbox, without `;`
space = "menu.mine"       # a menu of your own

[menu.mine]
a = "save.attachments"
p = "save.pdf_open"

[compose]
"cmd-shift-s" = "compose.file_and_send"
```

The core reads the file again as soon as it is saved: the app applies it at once, without a restart.

```sh
nicemailer keymap defaults          # every default key, with what it does
nicemailer keymap check             # validate keymap.toml without applying it (status 1 if refused)
nicemailer keymap check other.toml
nicemailer keymap show              # the keys in effect, by context and by menu
nicemailer keymap show --json
nicemailer keymap add mail mail.archive e        # e archives too, on the mail screen
nicemailer keymap add menu.save save.text x      # x saves as text in the menu s, instead of t
nicemailer keymap remove mail mail.archive d     # d no longer archives
nicemailer keymap reset mail mail.archive        # back to the default keys of the action
nicemailer config path              # config.toml, accounts.toml, keymap.toml
```

`add`, `remove` and `reset` go through the running core, which writes the file and applies it: they follow the rules of Settings > Shortcuts below, and say which action lost a key they took.

## Writing a key

- **Without ctrl, alt nor cmd, a key is the character it types**: `j`, `J` (Shift on `j`), `?`, `*`, `@`, `;`, `é`. `?` is the key that types `?`, wherever your keyboard layout puts it. A key that is not a letter or a digit is written in quotes: `"?" = "help.show"`.
- **Named keys**: `space`, `enter`, `tab`, `esc`, `backspace` (⌫), `del` (⌦), `up`, `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`, `f1` to `f12`.
- **Modifiers**: `ctrl-`, `alt-` (⌥), `shift-`, `cmd-`, in any order: `cmd-shift-a` and `shift-cmd-a` are the same key. With one of them, the key is the letter printed on it (⌥n types `~` on an AZERTY keyboard, but is still written `alt-n`).
- **Shift**: for a letter, `J` and `shift-j` are the same key, and so are `ctrl-C` and `ctrl-shift-c`. For a key that is not a letter, Shift is part of the character: write `?`, not `shift-/` (which is refused: `/` and `?` are not on the same key on every layout). For a named key, Shift is written: `shift-space`, `shift-down`.
- **Reserved**: `esc` and `cmd-q` can be neither bound nor removed. Escape always goes back; ⌘Q always quits.
- There are no free sequences of keys (`g g`): a sequence is a menu (below).

`nicemailer keymap show` prints each key in its one spelling: modifiers in the order `ctrl-cmd-alt-shift-`, a capital for Shift on a letter alone. The app shows keys with the symbols of the Mac: `ctrl-shift-c` is `⌃⇧C`.

## Contexts

Each table is a context: where the key works. A key is looked for in the most precise context active, then in its parents:

| Context | Active | Then |
| --- | --- | --- |
| `everywhere` | always, even while a reply is written or a panel is open | — |
| `normal` | on every screen, no panel open, no reply being written | `everywhere` |
| `mail` | the mail screen (list and reader) | `normal` |
| `screen` | the Contacts, History, Tags, Groups and Files screens | `normal` |
| `contacts`, `tags`, `groups`, `files` | that screen | `screen` |
| `menu_navigation` | a menu is open | `everywhere` |
| `picker` | a picker is open (`@ f / l t g`, a rename) | `line_edit` |
| `contact_filter` | the filter line of Contacts is open | `line_edit` |
| `line_edit` | a line of text has the keys | `everywhere` |
| `choice` | a question waits for its answer | `everywhere` |
| `ai_panel` | the AI panel of a mail or a reply is open | `everywhere` |
| `compose` | a reply is being written | `everywhere` |

While a reply is written, its subject and recipient lines look in `line_edit`, then `compose`, then `everywhere`: ⌘V pastes on one line there, and ⌘↩ still sends.

A `"none"` in a context also hides the key of its parents there: `"?" = "none"` in `[contacts]` makes `?` do nothing on the Contacts screen only.

**Where text is typed** (`everywhere`, `compose`, `line_edit`, `picker`, `contact_filter`), a key that types a character (a letter, a symbol, `space`, `alt-` with a character) is refused: that character could no longer be typed. In `everywhere` and `compose`, the keys the text editor needs are refused too (`enter`, `backspace`, `del`, the arrows, `home`, `end`, `pageup`, `pagedown`, and `tab` in `everywhere`); in a line, ←, →, ⌫ and ⌦.

**Not in the keymap**: the keys of the editor of a reply's text (`editor.md`), the plain ← → ⌫ ⌦ of a line, the behaviour of a reply's fields (Return, `,` and `;` ending an address, ⌫ taking the last address back, the line of files), the letters answering a question, the digits choosing a row in the AI panel, Escape, ⌘Q, and the mouse.

**Shift selects**: in a line, Shift added to a key that moves (`line.start`, `line.end`, `line.word_left`, `line.word_right`) selects instead, without a line of its own: if `ctrl-b` moves a word left, `ctrl-shift-b` selects a word.

## Actions

Each action can be bound in its context and in the contexts under it (`goto.inbox`, of `normal`, also in `mail`); elsewhere it is refused. `nicemailer keymap defaults` lists them all with their default keys; the main ones:

| Context | Actions |
| --- | --- |
| `everywhere` | `window.full_screen`, `text.bigger`, `text.smaller`, `text.reset`, `app.reload` |
| `normal` | `menu.goto`, `help.show`, `undo.last`, `goto.<folder>` (`inbox`, `todo`, `waiting`, `work`, `archive`, `newsletter`, `paperwork`, `sent`, `drafts`, `all_mail`, `quarantine`, `deleted`, `junk`, `banned`, `everything`), `goto.contacts`, `goto.tags`, `goto.groups`, `goto.files`, `goto.history`, `menu.view`, `picker.attributes` (also on Files: `f` in `[files]`, `fichiers.md`, section 2) |
| `mail` | `list.down`, `list.up`, `list.mark_down`, `list.mark_up`, `list.mark_all`, `list.mark_to_first`, `list.mark_to_last`, `list.half_page_down`, `list.half_page_up`, `list.first`, `list.last`, `message.next`, `message.previous`, `mail.open`, `reader.open_or_page_down`, `reader.page_down`, `reader.page_up`, `reader.toggle_all`, `reader.skip_quoted`, `sender.card`, `sender.copy`, `sender.mails`, `mail.archive`, `mail.delete`, `mail.toggle_seen`, `mail.mark_seen`, `mail.toggle_flag`, `mail.rename`, `mail.unsubscribe`, `picker.links`, `picker.tag`, `picker.group`, `picker.search`, `picker.accounts`, `compose.reply_all`, `compose.reply_sender`, `compose.forward`, `compose.new`, `ai.menu`, `menu.move`, `menu.save`, `move.<folder>`, `save.*`, `view.*` |
| `screen` | `screen.down`, `screen.up`, `screen.half_page_down`, `screen.half_page_up`, `screen.first`, `screen.last`, `screen.open`, `label.rename`, `label.delete` (Tags and Groups) |
| `history` | `history.toggle_read`, `history.filter_source` |
| `files` | `files.save`, `files.save_open`, `files.open_mail`, `files.preview`, `files.filter_name`, `files.mark_down`, `files.mark_up`, `files.mark_to_first`, `files.mark_to_last`, `menu.save` (`s`); the sorts `files.sort_date`, `files.sort_name`, `files.sort_sender`, `files.sort_size`, `files.sort_kind` are in the menu `v` (`normal`), and `files.save_all` (`f`) and `files.save_zip` (`z`) in the menu `s` — on Files only |
| `contacts` | `contacts.filter`, `contacts.decide_address`, `contacts.decide_domain`, `contacts.sender_kind` |
| `menu_navigation` | `menu.next`, `menu.previous`, `menu.choose`, `menu.choose_alt` |
| `picker` | `picker.next`, `picker.previous`, `picker.choose`, `picker.choose_alt` |
| `contact_filter` | `contact_filter.close` |
| `line_edit` | `line.start`, `line.end`, `line.word_left`, `line.word_right`, `line.delete_word`, `line.delete_to_start`, `line.select_all`, `line.copy`, `line.cut`, `line.paste` |
| `choice` | `choice.next`, `choice.previous`, `choice.choose` |
| `ai_panel` | `ai.accept`, `ai.refuse`, `ai.copy`, `ai.confirm`, `ai.open`, `ai.next`, `ai.previous` |
| `compose` | `compose.send`, `compose.file_and_send`, `compose.abandon`, `ai.compose_menu`, `compose.toggle_plain`, `compose.attach`, `compose.from`, `compose.filing`, `compose.bcc`, `compose.next_field`, `compose.previous_field`, `compose.paste`, `compose.paste_plain` |

The keys of `compose.abandon` also abandon the draft under the reader's cursor, on the mail screen, unless that screen gives them another action ([thread-display.md](thread-display.md), "Drafts in a conversation").

In Quarantine, the actions that would change a mail other than by moving or flagging it (`mail.toggle_seen`, `mail.mark_seen`, `picker.tag`, `picker.group`, the replies, the forward, `menu.save`) say why they do nothing, whatever their key.

`move.<folder>` and `goto.<folder>` can be bound to a key of their own, outside their menu: a move is made only when the core allows it from the folder of the mail (the menu `m` shows only those), and a folder the current view does not have says so.

## Menus

A table `[menu.<name>]` is a menu: its keys are the second keys, after the key that opens it. The action `menu.<name>` opens it. The app has four:

- `menu.move` (`m`): the move targets, only those allowed from the mail's folder, each with its key of `menu.goto` (see "Folder keys" below);
- `menu.goto` (`;`): the folders of the view, in their blocks, then the screens; the folder column shows the key each folder has here;
- `menu.save` (`s`): `save.text` and `save.text_open` (and the other `save.*` with their `_open` variant) make one row: the variant's key on its right ("T: and open"), and ⌘-Return on the row runs it. On the Files screen, its rows are instead `f` `files.save_all` (all the selected files) and `z` `files.save_zip` (as one zip); the mail's `save.*` rows never show there, and the files' rows never show on the mail list;
- `menu.view` (`v`).

A menu shows each action once, with one key: a key given to an action in a menu **replaces** the default key of that action there, and the row keeps the place of the action, whatever its key (with `c = "goto.deleted"` and `C = "goto.contacts"`, Contacts stays among the screens). With `x = "save.text"` in `[menu.save]`, the menu shows `x` for "As text file" where it showed `t`, and `t` no longer saves as text. A key already in the menu gets the new action (`b = "goto.drafts"` takes the `b` of Banned, which is left without a key), `"none"` removes a row, and an action the menu did not have is added at the end. A menu left without a row is refused.

**Menus of your own**: a table `[menu.<name>]` with another name (`a-z`, `0-9`, `_`) creates a menu, which a key opens with `menu.<name>` from any screen. It shows its rows with the label of each action, has no block in the status bar, and the help lists it under "Your menus". A menu of your own that no key opens is refused. A menu cannot hold another menu.

Taking the key of a built-in menu for something else (`m = "mail.archive"`) without giving `menu.move` another key is only a warning: its block of the status bar still opens it.

### Folder keys

A folder has **one key in the whole app**, the one `[menu.goto]` gives it: `;t` goes to Todo, `mt` moves a mail there, and in Quarantine the targets take the keys of their folders without `m` (`i` moves to the Inbox, `d` to Deleted). Changing the key of a folder in `[menu.goto]` changes it in the three places:

```toml
[menu.goto]
f = "goto.todo"   # ;f goes to Todo, mf moves there
```

- **The move menu** has no table of its own: it lists the folders a mail can be moved to (`move.<folder>`), in the order of `;`, each with its keys there. A folder left without a key in `;` (`"none"`) has no row in `m`.
- **In Quarantine**, the direct moves are the folders the core allows from there (`move_targets`: Inbox, Newsletter, Paperwork, Junk, Banned, Deleted), in the order of the folders (`[folder_order]`, [configuration.md](configuration.md), "Folder order"), as the status bar and the help show them: `i n p d x b` by default. They come before the keys of `[mail]` while a Quarantine folder is listed: by default `d` deletes there instead of archiving, `i` moves to the Inbox instead of showing remote images. A folder key that takes the key of a mail action does the same: give Newsletter `t`, and `t` no longer adds a tag in Quarantine (tags are refused there anyway).
- **Older files**: the tables `[quarantine]` and `[menu.move]` of a file written before December 2026 are ignored, without a warning. The keys they gave no longer apply; write them in `[menu.goto]`.
- `keymap_get` still sends a `quarantine` context, derived by the core: the app looks into it before `mail` while a Quarantine folder is listed. It is not a table of the file.
- `move.<folder>` can still be bound to a key of its own in `[mail]` (`X = "move.todo"`), as `goto.<folder>` in `[normal]`.
- **Settings > Folders** sets the key of each folder and screen in `;` without editing the file, and says at once when a key is taken ([configuration.md](configuration.md), "Settings > Folders"). It writes `[menu.goto]` line by line, keeping the rest of the file and its comments; the direct keys of `[normal]` are left to the file.

## Settings > Shortcuts

The Shortcuts tab of the Settings (⌘,) lists every key in effect, without opening the file. Each row is an action in a context where it has default keys (`menu.save` has a row for the mail screen and one for the Files screen), named by its label, its context and the name the file gives it, with its keys as pastilles in the order of the keymap: the first one is the key the help and the status bar show. A key that is not a default key is in the accent colour. The sections follow the help (Menus of the bar, Navigate, Read…), then the screens, a reply, the AI panel, the menus and pickers, the lines of text, and the four menus.

- **+** waits for a key and adds it: the next key pressed is taken as it is, with its modifiers, and runs nothing (not even ⌘W or ⌘,). Escape stops waiting, and so does a click elsewhere; ⌘Q still quits.
- **A click on a pastille** replaces that key by the next one pressed; **×** removes it. **Reset** (the circular arrow, on a row whose keys differ from the defaults) gives the action its default keys back.
- **A key another action has** in the same context goes to the new one: a line above the list says so ("d no longer does “done (archive)”"), with **Undo**, which puts the file back as it was, to the character, unless it changed since. The line also says when the new key hides a key of a parent context there, when a child context keeps its own action on it, and when a folder of Quarantine takes it first.
- **A key refused** (reserved, typing a character where text is typed, one the editor needs) is not written: the core's reason shows under the row until the next change.
- **Menus**: the key that opens a menu is changed on its row in "Menus of the bar"; the rows of `s` and `v` show the whole sequence (`s` in grey, then `T`) and have one key each. The keys of `;` and `m` are those of the folders: shown here, changed in Settings > Folders ("Change in Folders"). Menus of your own are shown, and changed in the file.
- **A line written by hand** in a context where the action has no default key (`G = "goto.inbox"` in `[mail]`) shows on the action's row with a small mark; it can be removed, not replaced.
- **Search** filters the rows on the label, the action's name, the context, or a key written either way (`cmd-shift-t` or `⇧⌘T`). The keyboard button at its end waits for a key and keeps the rows that use it, in every context: what already uses ⌃D? **Modified only** keeps the rows whose keys differ from the defaults.
- **A refused file**: the keys in effect are shown greyed, under the error and its line, with "Open keymap.toml" and "Show in Finder". The tab can change keys again as soon as the file is fixed.

Each change is written at once, line by line: the comments stay, a new key goes under the commented-out line of the same key, and a key back to its default becomes that commented-out line again.

## Errors

The file is checked whole. A file with a mistake is **refused whole**, and the keys in effect stay (the defaults, at start). The status bar says it in red, with the line, until the file is fixed: "keymap.toml refused, previous keys kept: keymap.toml, line 7: mail.esc: …". `nicemailer keymap check` says the same. A refused `keymap.toml` never affects `config.toml` or `accounts.toml`, nor the reverse.

Refused: a TOML syntax error; a key badly written; two spellings of one key in a table (`J` and `shift-j`); an unknown context or a bad menu name; an action in a context it does not belong to; a reserved key; a key that types a character, or one the editor needs, where text is typed; a menu left empty, or of your own and opened by no key.

A warning only (the line is ignored): an **unknown action**, so that a file written for a newer NiceMailer stays readable by an older one.

## What shows the keys

Everything that shows a key takes it from the keymap in effect: the help (`?`; a line whose actions have no key is left out), the status bar blocks and the targets of Quarantine, the rows of the menus and their "T: and open", the folder column, the items of the View menu of the menu bar (Reload, text size), the hints of the pickers, the screens and the AI panel, the line of keys above a reply, and the messages that name a key ("Text only · ⇧⌘T for formatted text"). A message whose action has no key names the action instead.

## For developers

- **The core** reads the file (`crates/nm-engine/src/keymap/`): `notation.rs` (spelling a key), `catalog.rs` (contexts and actions), `mod.rs` (reading, merging into the defaults, checks, `KeymapFile` followed by the watch of `config.toml`). The defaults are `defaults.toml`, embedded in the core; the template of the created file is made from it. The contract gives the result: `keymap_get` and the event `KeymapChanged` (`contract.md`); a refused file gives `ConfigError` with `file` `keymap.toml`.
- **The app** (`apps/NiceMailer/Sources/NiceMailer/Interface/Keymap.swift`) spells each `NSEvent` as the core spells the keys (`KeyChord`), and looks it up in the contexts of what has the keys (`InterfaceController.keyChain`); `InterfaceController.perform` runs the action. It embeds the defaults as `Resources/keymap-defaults.json`, written by the core: after a change to the catalogue or the defaults, run `nicemailer keymap show --defaults --json > apps/NiceMailer/Sources/NiceMailer/Resources/keymap-defaults.json`. A test of the core fails while the file is stale, and a test of the app checks that the app knows exactly the actions of the core.
- **Adding an action**: a line in `catalog.rs` (with the highest context it belongs to), its default key in `defaults.toml` (every action has one, so the help shows it), a row in `raccourcis.md`, section 6.1 (a test checks it), the case in `KeyAction` with its label, its code in `InterfaceController.perform` (or in the handler of its panel), the JSON regenerated.
- **Changing the file** (`keymap_set`, Settings > Shortcuts and `nicemailer keymap add | remove | reset`): `crates/nm-engine/src/keymap/edit.rs` applies a list of changes to the text of the file, line by line (`toml_lines.rs`, shared with Settings > Folders), checks the result as a file read by hand would be, and answers the keys another action lost and the text to restore for Undo, with the digest of what it wrote. The rules of the tab live there alone: the app shows the core's refusals.
- **The tab** (`apps/NiceMailer/Sources/NiceMailer/Preferences/`): `ShortcutSections.swift` builds its sections and rows from the keymap in effect, its search and its notices (pure functions); `ShortcutsPane.swift` holds `ShortcutsModel` (each gesture one `keymap_set`) and the view; `KeyCapture.swift` takes a key press as such; `ShortcutNames.swift` names the contexts and the actions. A new action needs a label (`KeyAction.label`) and a place in a section of `ShortcutSections.contextSections`: a test fails until it has both.
- **Tests**: `crates/nm-engine/src/keymap/tests.rs` and `edit_tests.rs`, `crates/nm-daemon/tests/keymap_rpc.rs`, `crates/nm-cli/tests/keymap.rs`, `KeymapTests.swift`, `ShortcutSectionsTests.swift`, `ShortcutsModelTests.swift`, and the UI scenarios `keymap.uiscript`, `keymaperror.uiscript`, `keymap-settings.uiscript` and `keymap-settings-refused.uiscript` (a scenario's `fixtures/<scenario>.keymap.toml` is its core's `keymap.toml`).
