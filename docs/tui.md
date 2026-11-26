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

The geek skeleton ([geek-ui.md](geek-ui.md), "Layout"):

- `2` (the default): the list on the left (a third of the width), the reading pane on the right, a vertical filet between them.
- `1`: the list alone; Enter reads the selected mail in the whole window, `j` / `k` go to the next / previous mail, Esc goes back to the list.

The status bar at the bottom shows the folder (`; Inbox`), the messages on the right, and a reminder of `?`. The terminal must be at least 60×15; below that the TUI only says "Terminal too small (60×15 minimum)" and resumes when it grows again.

## Reading

- `j` / `k` (or the arrows) move in the list; the mail under the cursor is read in the reading pane. The list is paginated: the next page is fetched when the selection nears the end of what is loaded.
- Messages of a conversation are folded on one line, except the latest and the unread ones. The quoted text the core hides shows as "… quoted text (12 lines)". A body not downloaded yet shows "Downloading…" until the core announces it. A mail whose sender fails authentication shows a red warning under the header.
- Colors are the terminal's ANSI 16, plus bold, dim and reversed; nothing relies on color alone (the unread dot is `●`, the flag `⚑`). Text is cut with `…` at the exact column, so accents, emoji and CJK never shift the columns.

## Keys in this first version

`j` `k` (or `↑` `↓`): next / previous mail · `1` / `2`: one / two columns · Enter: read the mail (full screen in one column) · Esc: back · `alt-r`: reload the list · `q` or `alt-q`: quit. The full keymap, read from the core's `keymap.toml` like the app's, with the `cmd-` keys translated to `alt-`, comes with the next versions; `nicemailer-tui --keys` prints the keymap the core gives.

On macOS, make sure your terminal sends the Option key as Alt ("Use Option as Meta key" in Terminal.app and iTerm2, the default in Ghostty, WezTerm and kitty), or the `alt-` keys will type special characters.

## Over SSH

The TUI runs on the Mac itself, in Terminal or over SSH to that Mac. Opening a file on the Mac's screen is only done when running locally; over SSH, the TUI says so in the status bar.

## Limits of this first version

Reading and navigating only: filing (the `m` menu, Quarantine), search and filters, attachments, replying, the folder column and the menus come next, in the same order as the app's geek theme. An action of the app that the terminal does not do yet says "Not available in the terminal yet" in the status bar.
