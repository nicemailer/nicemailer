# The terminal interface: `nicemailer-tui`

`nicemailer-tui` is NiceMailer's third client, after the app and the CLI: a full-screen interface in the terminal, with the same skeleton as the app's geek theme — the mail list, the reading pane, the status bar. It talks to the same core over the same socket; nothing in it is mailbox logic, everything comes from the core's contract ([contract.md](contract.md)).

It is built by `make tui` and delivered by the app bundle; in development it runs unsigned, like `make core`.

## Launching

```sh
nicemailer-tui                 # the mailbox of the app, like the CLI's default
nicemailer-tui --data-dir DIR  # another data directory (NICEMAILER_DATA_DIR too)
nicemailer-tui --start-core    # start the core of the app (launchd) if none answers
nicemailer-tui --keys          # print the keys in effect (the keymap read from the core) and exit
nicemailer-tui --log FILE      # write a journal to FILE; nothing on stderr while full-screen
nicemailer-tui --script FILE   # play a scenario (.tuiscript, testing.md); for the tests, never interactive
```

When no core answers, the TUI says so with the command to start one (`nicemailer core start`, or `make core` in development), retries every second, and `q` quits. While NiceMailer is being updated, it shows "Updating NiceMailer…" and retries every second. A lost connection shows a banner and reconnects on its own; the screen stays readable.

## Layout

The geek skeleton ([geek-ui.md](geek-ui.md), "Layout"), through the `v` (view) menu:

- `v 2` (the default): the list on the left (a third of the width in one line per mail, a quarter in three), the reading pane on the right, a vertical filet between them.
- `v 1`: the list alone; Enter reads the selected mail in the whole window, `j` / `k` go on, Esc goes back to the list.
- `v 3`: the folder column on the left, titled by the current view (`all` or the account's name), with the unread counts.
- `v l`: the list on one line per mail (columns: dot, date, person, paperclip, subject, count, flag) or on three (person and date; subject, folder, count; the beginning of the last message, dimmed).
- `v s`: the status bar at the bottom (the default), on top, or hidden.

The layout choices are remembered in `tui-state.json`, next to the `data-dir` file of the default data directory (written atomically; an unreadable file gives the defaults). The status bar shows the view (`@ all` with several accounts), the folder (`; Inbox`), the messages on the right, and a reminder of `?`. The terminal must be at least 60×15; below that the TUI only says "Terminal too small (60×15 minimum)" and resumes when it grows again.

## Reading

- `j` / `k` (or the arrows), `ctrl-d` / `ctrl-u` (half pages) move in the list; the mail under the cursor is read in the reading pane. The list is paginated: the next page is fetched when the selection nears the end of what is loaded.
- In the reader: `ctrl-f` / `space` and `ctrl-b` scroll by pages, `ctrl-j` / `ctrl-k` move from message to message, Enter unfolds / folds the message under the cursor, `T` unfolds or folds all of them.
- Messages of a conversation are folded on one line, except the latest and the unread ones. The quoted text the core hides shows as "… quoted text (12 lines)". A body not downloaded yet shows "Downloading…" until the core announces it. A mail whose sender fails authentication shows a red warning under the header. `h` opens the mail's HTML in the browser (locally only; over SSH the status bar says so).
- Colors are the terminal's ANSI 16, plus bold, dim and reversed; nothing relies on color alone (the unread dot is `●`, the flag `⚑`). Text is cut with `…` at the exact column, so accents, emoji and CJK never shift the columns.

## Processing

- `m` opens the move menu: only the targets the core allows from the current folder, one key each; a letter chooses, `esc` closes. `d` archives (outside Quarantine); the other direct keys of the keymap work the same.
- In Quarantine, `m` opens nothing: the targets are direct keys (`i` Inbox, `n` Newsletter, `p` Paperwork, `x` Junk, `b` Banned, `d` Deleted), shown at the right end of the status bar. The other actions are refused with a message, and a mail there is never marked read just by viewing it.
- A sender the core suspects of spoofing opens a question (`y` / `n`) before the move; `y` moves anyway (`confirm_suspect`). In a grouped move, the conversations left aside are named in the question.
- `J` / `K` mark the current mail and move down / up; `alt-a` (the app's `cmd-a`) marks every loaded mail, `esc` unmarks. A grouped action (`d`, `u`…) applies to the marks, or to the mail under the cursor when there are none.
- Every move returns an undo token; `z` undoes the last one of the session. The status bar says what happened: "“Devis toiture” moved to Archive", "3 threads moved to Archive".
- `u` / `U` mark unread / read, `I` flags, on the marks or the selected mail.
- Reading rule: a mail you select yourself is marked read after one second on it; a mail selected on its own (opening a list) only when you leave it after one second. When the selected mail leaves the list (moved, or no longer matching a filter), the selection goes to the next one still there, never back to the top.

## Search and filters

- `/` opens the search line; Enter calls `search` and the list shows the hits (subject, correspondent, date; opening one reads its conversation); the status bar shows the query (`/ facture`); `esc` goes back to the folder's list.
- `f` opens the attribute selector: the same attributes as the app (unread/read, flagged, attachments, my reply, conversations, human/robot, From…, To…, Text…, Subject…, conversation and mail dates), typed text ranks the rows as in the app, Enter toggles the highlighted row (the active value is marked `•`, its opposite `−`) and the selector stays open; a value row opens its line — Enter commits it into the `filter` sent to `list_threads` exactly as the app builds it, `-value` excludes (into `not_from` / `not_to`), dates are `after YYYY-MM-DD` / `before YYYY-MM-DD`. "Clear all attributes" empties the filter. The active attributes show as chips in the status bar (`f unread · de: alice`).
- Tags and groups are not selectable in this version (v1 limits).

## Attachments

- An unfolded mail lists its files, one line each (📎 name, size); the list row shows 📎 when the mail has some (on a wide enough list).
- `l` opens the mail's attachment picker. Enter fetches the file (`get_attachment`) and opens it with the default app; `alt-enter` saves it to `~/Downloads`, never overwriting (`devis (2).pdf`), with the path in the status bar. Over SSH, Enter saves instead of opening.
- `ctrl-c` on the reader copies the address of the message under the cursor: `pbcopy` locally, OSC 52 over SSH (when the terminal accepts it).

## Replying

- `r` (to all), `R` (to the sender), `F` (forward), `c` (new mail) call `prepare_draft` — nothing is written — and open the reply screen in place of the reader: From (with the sending account, `alt-f` to choose another), To / Cc / Bcc (`alt-b` shows Bcc), Subject, After (the filing after sending, `alt-shift-enter` to choose), the quoted body, and the command line with the keys in effect. In Drafts, Enter or `r` reopens the draft. A reply opens with the editor at once on the proposed body; a new mail opens on To.
- Fields: `tab` / `shift-tab` cycle. In an address line, `enter`, `,` or `;` makes an address of the typed text (`parse_addresses`; what is not an address stays in the line), ⌫ in an empty line takes the last address back, suggestions (`suggest_recipients`, 8 at most) appear from the first letter — `down` / `up` choose, `enter` takes. An address is only in one line. `e` (or Enter on the body) opens the body in `$VISUAL` / `$EDITOR` (split like a shell, so `code --wait` works); the terminal is rendered around the editor, and the text is saved (`create_draft` the first time, `update_draft` with the revision after) when it changed. A refused revision (changed elsewhere) keeps the local file.
- `alt-enter` sends (`send_draft`); the status bar says « Sending in 5 s · z to cancel » and `z` cancels (`cancel_send`), reopening the reply. `alt-shift-enter` chooses the filing after sending, then sends. A send without recipient is refused and the screen stays open. `esc` keeps the draft (closed into Drafts); `alt-esc` abandons it (`discard_draft`), and `z` restores it during the session, text included. A proposal left without anything written leaves nothing.
- Draft files live in `tui-drafts/` inside the data directory (directory 0700, files 0600), next to `tui-state.json`; a file is deleted only after the core acknowledged its content. At startup (or when its draft reopens), a file newer than the draft is proposed: « Unsaved text from <date> found: y restore · n discard » — nothing is lost if the TUI or the core falls during the editing. A draft written in the app's formatted mode (HTML) is read-only here: « Formatted draft: edit it in the app ».

## Keys

The keys are the app's, read from the core's `keymap.toml` with `keymap_get` (at startup and at each change), in the canonical notation — the same file, the same contexts, the same menus (`;` `v` `@`…), so someone who knows the geek theme uses the TUI without reading help. `nicemailer-tui --keys` prints the keys in effect and exits.

A terminal receives no ⌘: every `cmd-` key is translated to `alt-` (`cmd-enter` → `alt-enter`, `cmd-shift-enter` → `alt-shift-enter`, `cmd-alt-f` → `alt-f`). When the translated key is already bound in the same context, the native binding wins and the translation is dropped (for example `cmd-left` in a text line would be `alt-left`, already "previous word": the line keeps `ctrl-a` and `home`); `--keys` lists the dropped ones. Without the kitty keyboard protocol, a few pairs of keys send the same bytes (`ctrl-i`/Tab, `ctrl-m`/Enter, `ctrl-h`/⌫, `ctrl-shift-c`/`ctrl-c`): the named key wins and the help marks the other `*` ("needs a modern terminal"); with the protocol, the TUI enables it and `esc` answers at once.

`?` opens the help of the current context: the keys in effect with their action, the ambiguous ones marked, and a permanent line about the macOS Option key. On macOS, make sure your terminal sends Option as Alt ("Use Option as Meta key" in Terminal.app and iTerm2; the default in Ghostty, WezTerm and kitty), or the `alt-` keys type special characters.

`esc` goes back (closes a menu, a picker, the help, the full-screen mail). `q` and `alt-q` quit (the new `app.quit` action, `q` in `normal`; in the app, ⌘Q stays the quit key and `q` does nothing).

## Over SSH

The TUI runs on the Mac itself, in Terminal or over SSH to that Mac. Opening a file on the Mac's screen is only done when running locally; over SSH, the TUI says so in the status bar.

## Limits of this version

Reading, navigating, the folder column, the menus, the accounts (`@` with several accounts opens on the unified "all", Inbox), processing (moves, Quarantine, marks, undo, read / flag), search (`/`), attribute filters (`f`), attachments (open, save, copy) and replying (`r` `R` `F` `c`, external editor, send with cancellation, drafts) are in. An action of the app that the terminal does not do yet says "Not available in the terminal yet" in the status bar, and does not appear in the help: attaching files to a send, formatted (HTML) drafts, the AI, tags and groups (shown read-only), the Contacts / History / Tags / Groups screens, remote images, unsubscribe, preferences.
