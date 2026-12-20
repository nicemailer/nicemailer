# Themes: `themes/`

The look of the app comes from a theme: its colors, fonts, proportions and animations, and a few variants of the window (a status bar or a toolbar, the blocks it shows…). Four themes are built in, **geek**, **clean**, **regular** and **minimal**. They are models: you do not change them, you make as many themes of your own as you like from them. A theme only changes the presentation: the keys, the menus and every feature are the same in all of them. The specification is `specifications/themes.md`.

State (December 2026): the core reads, checks and serves the themes, and the app applies every key of them. The themes of the user are made and changed in Settings > Appearance ("Editing themes" below) or from the command line, with a preview drawn in the theme.

**minimal** (November 2026) is clean without anything that moves or waits, in the font of geek: iA Writer Mono V for the interface and the mails, a smaller status bar (`bar_size = "small"`, 30 pt high) that reminds the key of each block, a column of text up to 760 pt wide, no animation of the folder column or the menus, and mails shown as text until you choose HTML for a sender. Everything else (colors, the list on three lines, rounded rows and menus, the buttons in the bar) is clean's.

With `bar_type = "toolbar"` (regular), the status bar becomes a macOS toolbar, always at the top: the folder is its title (a click opens the menu `;`), with the message of the moment or the synchronization under it, as in Mail; the other blocks are buttons, which open the same menus and pickers under them. The keys are those of every theme.

## Choosing a theme

In `config.toml`:

```toml
[ui]
theme = "clean"
```

`clean` is the default ("The default theme" below). The name is that of a built-in theme or of a file of `themes/`. From the keyboard, `v` `t` (Show, theme…) in the main window opens a picker of the themes the core lists (`theme_list`), on the one in effect; Return writes the one chosen in `config.toml` (`config_set_theme`, keeping the rest of the file), and a theme whose file is refused says why instead of being chosen. The last row of the picker, "Edit Themes…", opens Settings > Appearance on the theme in effect. A name that names no theme is not an error of `config.toml` (the accounts stay on): clean is applied, with a warning. The change applies at once, without restarting.

`ui.title_bar` is replaced by `title_bar` in the `[window]` table of the theme: `shown`, `hidden`, or `merged`, the red, yellow and green buttons over the left end of the status bar, which leaves them room. Written in `config.toml`, `ui.title_bar` is still applied, with a warning.

### The default theme

A new install opens on **clean**: `config.toml`, created at the first start, leaves `ui.theme` commented out, and clean is the default (`DEFAULT_THEME`, `crates/nm-engine/src/theme/catalog.rs`). The default is also the parent of a theme without `extends`, and the theme applied in place of one that names nothing or is refused.

An install from before the themes (NiceMailer 0.2 and earlier) keeps **geek**, the only look it had: its user never chose a theme, there was none to choose, and an update should not change the app under them. At the first start of the new version, before it creates `themes/`, the core writes `theme = "geek"` in the `[ui]` table of their `config.toml`, keeping the rest of the file, and says so in its log (`config_write::keep_geek_for_earlier_install`). Such an install is recognized by a `config.toml` without the folder `themes/` next to it: the core creates that folder at every start since the themes came, so the pair is seen at one start only. The line is not written when:

- `ui.theme` is already written, even to geek: it is a choice;
- the core refuses `config.toml`: the file is the user's to fix first;
- `config.toml` is a symbolic link that points nowhere. A link that points to a file has that file written, and stays a link.

A user who wants clean afterwards chooses it with `v` `t`, or removes the line: the core never writes it again.

The app draws geek until the core answers `theme_get`, a moment at launch: its unit tests share one theme store and were written for geek.

## Editing themes

Settings > Appearance (`specifications/themes.md`, section 12) shows the themes on the left, the built-in ones then yours, the one in effect with a check mark and a refused one in red; the values of the theme selected in the middle; on the right, the choice between light, dark and the Mac's appearance for the preview, and the text size, which is the same for every theme.

- **Making a theme.** The + button makes a theme from the one you choose, Duplicate a copy of the one selected with all its values, and the ⋯ menu renames, deletes (the file goes to the Trash; a theme others extend cannot be deleted), shows the file in the Finder, exports and imports. A `.toml` file dropped on the list is imported. A built-in theme is shown but not changed: "Create a Theme from …" makes yours from it. A new theme is selected, not applied: "Use This Theme" applies it.
- **The values.** They are grouped as in the files: fonts, window and bar, list, reader, menus and panels, colors. The tab opens with Fonts alone unfolded, which keeps it quick to open; a click on the title of a section unfolds it, and a search or "Only modified values" unfolds them all. Colors has a visual color palette selector at the top, followed by individual color overrides collapsed by default. Each row shows a dot when the theme writes the value itself, its name, its control, and ↺ to take the parent's (or palette's) value back. Pointing at the name shows what the option does: where it shows in the window, what each of its choices does (by the word its control shows), what its unit adds (a length given for a 12 pt text, a duration that drops to 0 when System Settings reduce motion) and, for a value the theme does not write itself, the theme or palette it comes from ("Value of Clean"). Every tooltip is translated in each language of the app. The search finds a value by its name or its key (`row_height`), and "Only modified values" keeps those the theme writes.
- **The controls.** A switch for on and off; a segmented control for a few choices, or a pop-up menu when its segments do not fit beside the label (long words, a large text); a slider with a field and arrows for a number, in points or milliseconds, and in percent for a ratio (a field brings a value outside the bounds to the nearest one); a switch more for the numbers where 0 means something ("Text height", "Full width", "No minimum"); a font menu with a search and the fonts of the system, a font not installed said; a color swatch with the theme's colors, the colors of macOS, a hexadecimal field and the system color picker, as one color, a color for light and one for dark, or a color of macOS; the blocks of the bar, drawn like the bar on one line (icons alone when the names do not fit), dragged into order with a mark showing where a block will land, added from "Add" and removed by dragging them back there or with their ×; and the title line's controls, checked and ordered.
- **Writing.** Each change is written at once in the theme's file, keeping its comments, and the app applies it when the theme is in effect. A slider writes when released, the color picker after a short pause. ⌘Z and ⇧⌘Z undo and redo the changes of the tab, until Settings close.
- **The preview.** On the right, the main window of NiceMailer and its Move menu, drawn in the theme selected with invented mails, in light, in dark or in the Mac's appearance, at the text size of the app. It follows each change as it is made, a slider while it is dragged, before the value is written. It is the app's own window and menu drawn by a second model on a stand-in core (`ThemePreview.swift`): nothing it shows comes from your mail, and the theme in effect does not change while it draws.
- **Warnings.** A text too pale on its background shows an orange triangle on both rows, with the contrast and the 4.5:1 recommended.

## Color palettes (`palettes/`)

Color palettes decouple colors from a theme's layout, fonts and window chrome, so any theme can pair with any color scheme—including different palettes for Light and Dark appearances.

Thirteen palettes are built in (all verified for WCAG AA ≥ 4.5:1 contrast in both Light and Dark): **macOS**, **Clean**, **Geek**, **GitHub**, **Catppuccin**, **Nord**, **Tokyo Night**, **Solarized**, **Gruvbox**, **One**, **Rosé Pine**, **Dracula**, and **Sepia**.

### Choosing a palette

- **From the Show menu (`v` `p`):** opens a color palette picker with live swatches and instant live preview as you move across rows or filter (pressing `Escape` restores your previous colors without writing anything). Press `Return` to apply a palette to both Light and Dark, or `⌘Return` to apply it to the current appearance only. On a user theme, this writes `palette` directly in the theme's `.toml` file (and resets its custom `[colors]` overrides). On a read-only built-in theme, the choice is stored in `ui.palette` of `config.toml` (cleared automatically when switching to another theme, or by choosing **Theme default**).
- **From Settings > Appearance:** the top of the **Colors** section displays a visual palette grid with a **Light & Dark / Light / Dark** selector. You can still open **Customize individual colors** below to tweak individual keys on that theme without modifying the palette file; picking another palette resets those per-theme color overrides (`⌘Z` undoes both).

### Dynamic reference in a theme file

Themes reference palettes dynamically by name rather than copying color values into the theme file, so editing a palette updates every theme that uses it:

```toml
version = 1
extends = "clean"
name = "Studio"
palette = "catppuccin"
# Or pick separate Light and Dark palettes:
# palette = { light = "github", dark = "dracula" }

[colors]
# Optional per-theme override (takes precedence over the palette):
accent = "#1856D6"
```

### Adding and sharing palettes

Drop any `.toml` palette file into the `palettes/` folder next to `config.toml` (`~/.config/nicemailer/palettes/`, printed by `nicemailer config path`). The core watches the folder live—new and edited palettes appear immediately in `v` `p` and Settings > Appearance without restarting.

A palette file needs `version = 1`, a display `name`, and a `[colors]` table with at least the 6 core keys (`background`, `text`, `muted`, `accent`, `accent_text`, `selection`); omitted secondary keys (`reading_text`, `sidebar`, `list`, `bar`, `popup`, `selection_text`, `virtual_folder`, `marked`, `marked_bar`, `separator`, `unread`, `flag`, `error`) are derived cleanly from the core keys:

```toml
version = 1
name = "Ocean Breeze"

[colors]
background  = { light = "#F4F8FB", dark = "#101923" }
text        = { light = "#14202E", dark = "#E6F0FA" }
muted       = { light = "#4B6175", dark = "#8CA3B8" }
accent      = { light = "#005A9C", dark = "#58A6FF" }
accent_text = { light = "#FFFFFF", dark = "#0A121A" }
selection   = { light = "#D4E7F7", dark = "#1E3A54" }
```

## The files

The themes are in the folder `themes/`, next to `config.toml` (`~/.config/nicemailer/themes/`, or next to the file `NICEMAILER_CONFIG` names). `nicemailer config path` prints it.

The core creates the folder, empty. Every file there is a theme of yours: it says what it extends, its name shown in the app, and holds only what differs:

```toml
version = 1
extends = "clean"
name = "Sepia"

[window]
key_hints = true
blocks = ["account", "folder", "attributes", "->", "move", "save", "help"]

[colors]
background = { light = "#F6F0E4", dark = "#221E18" }
text = { light = "#3B3025", dark = "#E8DFD0" }
```

Without `extends`, the parent is the default theme, clean, with a warning. A theme can extend a theme of yours that extends a built-in one, up to 8 levels; a parent is used as it is, so a theme follows what you change in the theme of yours it extends.

- **`name`** is the name shown in the app, 1 to 40 characters on one line. Two themes cannot have the same name, case and accents aside, nor take the name of a built-in theme (Geek, Clean, Regular, Minimal): the second file, by the name of its file, is refused. Without `name`, the name shown is the name of the file.
- **The name of the file** is that of the theme in `ui.theme` and in `extends`: lowercase letters, digits and hyphens. The core names the file of a theme it creates after its name shown, without accents (« Sépia du soir » gives `sepia-du-soir.toml`, `-2` when taken).
- **A file named like a built-in theme is refused** (`clean.toml`): a built-in theme cannot be changed. Name the file otherwise and give it `extends = "clean"`.
- A theme created by the core lists every key commented out at the value of its parent, after a line that says what it does: remove the `# ` in front of a line to change it. A key left commented follows the parent, even when the parent changes.

**Before December 2026**, the core created `geek.toml`, `clean.toml`, `regular.toml` and `minimal.toml` in the folder, and a file named like a built-in theme modified it. At the first start of the version that made the built-in themes models, each such file is turned into a theme of yours (`theme_edit::migrate_at_start` in the core, `edit::migrate_builtin_files`):

- a file that sets nothing (the one the core created, never touched) goes to the Trash;
- a file that sets values becomes `clean-perso.toml`, shown as « Clean (perso) », which extends clean; the themes that extended clean extend it instead, and if `ui.theme` named clean it names the new theme. Nothing looks different, and the app says once what happened (`notices` of `theme_get`). A file that was refused stays refused under its new name.

A theme holds data only: no code, no image, no font, no address to load. Import a theme received from someone through Preferences (rather than copying it into `themes/` by hand) so that `reader.images = "all"` is reset to `on_demand`.

## Writing a value

- **A color**: `"#RRGGBB"` or `"#RRGGBBAA"` for both appearances of macOS; `{ light = "#FFFFFF", dark = "#1E1E1E" }` for one each; or a color of macOS that follows the appearance and the accent color of System Settings by itself: `"system.accent"`, `label`, `secondary_label`, `tertiary_label`, `separator`, `window_background`, `control_background`, `under_page_background`, `text_background`, `selected_content_background`, `unemphasized_selected_content_background`, `alternating_content_background`, `find_highlight`, `red`, `orange`, `yellow`, `green`, `blue`, `purple`, `gray`.
- **A font**: `"system"` (SF Pro), `"system-mono"` (SF Mono), `"system-serif"` (New York), `"system-rounded"`, or the name of a family installed on the Mac (`"iA Writer Mono V"` comes with the app). A family that is not installed is replaced by the system font, and the status bar says so when the theme is applied. Any font works: in a font of fixed pitch the columns of the list are counted in characters, in a proportional one each column is as wide as the texts it holds (the widest date the list can show, three digits for the count).
- **A length** is in points for a 12 pt text: it grows with `ui.text_size`, which stays in `config.toml`. The text size depends on your eyes, not on the theme.
- **A duration** is in milliseconds.

## The keys

`nicemailer theme defaults geek` prints them all with their role. In short:

| Table | Keys |
| --- | --- |
| `[window]` | `bar_type` (`status_bar` or `toolbar`), `title_bar` (`shown`, `hidden`, `merged`: the red, yellow and green buttons in the bar), `key_hints` (the blocks remind their key; until the user chooses with `v` `?`, Show keys or Hide keys, which then holds in every theme), `block_labels` (the blocks of actions say their name), `bar_height` (of the status bar or the toolbar), `bar_size` (`small`, `medium`, `large`: the icons and texts of the bar, × 0.85, × 1 or × 1.2 of `ui.status_bar_text_size`; its height follows), `block_style` (`plain`, or `pill`: each block in a pill, the account and the folder in bold, the block open highlighted), `bar_line` (a line between the bar and the mails), `blocks`, `default_columns` (1 to 3), `list_layout` (`columns`: one line per mail; `stacked`: three lines, sender and date, subject, the beginning of the mail; until the user chooses with `v` `l`) |
| `[fonts]` | `interface`, `reading`, `reading_scale`, `reading_line_spacing` (points between two lines of the body, whatever the text size), `title_scale` |
| `[layout]` | `row_height`, `row_radius` (also rounds the buttons of the reader's title line, text | html | images and unsubscribe, in proportion to their height), `row_inset`, `zebra`, `menu_row_height` (0: the height of the text), `popup_radius`, `popup_shadow`, `popup_padding` (the margin inside menus, pickers and panels), `menu_keys` (`left`, `right`), `message_cards` (each message of the reader in a rounded frame, in text and in HTML, a single mail too; regular), `avatars` (the initials of the sender in a disc before each message, made from the name, or from the address without one; nothing is downloaded; regular), `attachments` (`tiles`: a grid of tiles with a symbol in the theme's colors, geek; `rows`: a row per file with the icon macOS gives its type, as the Finder does, and its whole name, clean and regular), `reader_max_width` (the widest column of the reader, centered, in text and in HTML alike; the title line is in the same column: the subject starts where the text starts, the controls end where it ends; an HTML mail laid out wider than the column expands its frame centered into the available reader width, and scales down to fit when narrower than the pane, so no horizontal scrollbar appears; 0: the whole width, less 12 pt on each side), `reader_title_padding` (room above and below the subject of the reader, never on its sides, so that the title stays lined up with the text; half of it sets apart the two lines of a title too long for one; 0 in geek and regular, whose line under the title sets it apart), `scrollers` (`none`, `thin`, `standard`), `separators` (`lines`, `space`; with `message_cards`, there is no line under the title of the reader, as the first frame draws its own edge there), `account_colors` (`off`, `unified`, `always`: when each account's color from `accounts.toml` applies in the message list), `account_color_style` (`bar`: thin left vertical bar, `background`: row background tint, `text`: row text color), `show_account_name` (show or hide the account's name on rows in unified views, independent of account colors), `folder_icons` (show SF Symbol icons beside folder names in the folder column, and replace folder names with icons in the list of Everything, with tooltips) |
| `[motion]` | `sidebar_ms`, `popup_ms` (0 when System Settings reduce motion) |
| `[colors]` | `background`, `sidebar`, `list`, `bar`, `text` (the interface), `reading_text` (the body of the mails, read and written, see below), `muted`, `accent`, `accent_text`, `selection`, `selection_text`, `marked`, `marked_bar`, `separator`, `popup`, `unread`, `flag`, `error`, `virtual_folder` |
| `[reader]` | `body_format` (`text`, `html`): how a received mail is shown when nothing is remembered for its sender; text in geek and minimal, HTML in clean and regular. A choice remembered for the sender (`vh`, a click on `text | html | images`) wins in every theme, and a mail without HTML is text. Only the reading: the mode a new mail starts in is `compose.format` of `config.toml` ([editor.md](editor.md)), so that a theme never changes what recipients get. `images` (`on_demand`, `local`, `all`; `on_demand` in the four built-in themes): which images show by themselves when nothing is remembered for the sender. `on_demand`: none, `i` shows them. `local`: the previews of the attached images, PDF, Word and PowerPoint files (thread-display.md, "Previews of attachments"), drawn on the Mac without any request. `all`: the remote images too, of any sender, authenticated or not, which tells each one that the mail was opened, when and from which IP address; the editor says so under the row as long as the value is chosen. Whatever the value: nothing in Junk, Quarantine or Banned, only unfolded messages, and `text` or `html` remembered for the sender wins. A conversation with such images opens in the images mode even in a theme that reads text; with `local`, one that also has remote images opens in HTML with its previews, and `i` loads the remote ones. An imported theme never brings `all`: it goes back to `on_demand` (a file put by hand in `themes/` is taken as it is). Code: `ImagePolicy` and `RemoteImages.display` (`RemoteImages.swift`), `ThemeKeyText.caution`; tests: `RemoteImagesTests`, `theme-images.uiscript`. `html_min_font_size` (0, or 6 to 24; 11 in the four built-in themes): the smallest text of a mail in HTML, in points for a 12 pt text; smaller text, however the mail writes it, is drawn at this size (WebKit's minimum font size), and it grows with the text size as the whole page; 0 turns it off. `transparent_background` (`always`, `dark_only`, `never`; `always` in the four built-in themes): when the white, pale grey or cream sheet of a mail in HTML lets the theme's background show (thread-display.md, "Transparent paper"). `always` in both appearances; `dark_only` in the dark one alone, where Dark Reader would otherwise paint the sheet a dark of its own, while the light one keeps the white page the sender drew; `never` keeps the sheet, white in the light appearance and darkened by Dark Reader in the dark one. Coloured banners, buttons and images keep their colours whatever the value. `title_actions`: the controls of the reader's title line, in order — `folder_name`, `show_all` (the button of `T`: the whole conversation or the simplified one, filled while on, shown for a conversation of two mails or more that `T` has something to show of, or while on, and kept in full while on even when the other buttons are dimmed or hidden), `pixels`, `unsubscribed`, then the actions: a move to each folder of the workflow, `move_inbox`, `move_todo`, `move_waiting`, `move_archive`, `move_newsletter`, `move_paperwork`, `move_quarantine`, `move_deleted`, `move_junk`, `move_banned` (the folder's icon, as in the folder column; a click does what `m` and the folder's key do, on the marked mails or else the one shown), then `reply_all`, `reply_sender`, `forward`, `unsubscribe`, `flag`, `text_or_html`; `"|"` is a gap between two groups, as in the bar, as often as wanted (the editor's "Add a space"); `"->"`, the spring, once at most (the editor's "Add a spring"): what comes before it follows the subject, what comes after goes to the right end, so that `["folder_name", "->", …]` keeps the folder's name next to the subject while the buttons are dimmed or hidden; without it the whole row sits at the right end. One left out is hidden, its key still works; an unknown or repeated name refuses the file; one without an object for the mail shown (no unsubscribe offer, no HTML part, a move the mail's folder refuses, any move on the Files screen) is hidden too, and in Quarantine the reply and forward buttons are hidden; a gap is kept only between two controls shown, never next to the spring. The four built-in themes show Todo, Waiting and Archive, then a gap, before the replies. `title_button_size` (`small`, `medium`, `large`: 85 %, 100 %, 125 %; medium in the four built-in themes): the framed buttons of the title lines, the reader's and a reply's, their icon, words and frame together; what the line says (folder, pixels, `T`) keeps the size of the text. `title_button_visibility` (`always`, `dimmed`, `on_hover`; `always` in the four built-in themes): how the buttons of the reader's title line show while the pointer is away from the title — always, dimmed (just visible, and still clickable), or not at all; over the title they show in full. Their room is kept, so the subject never moves nor changes lines, and what the line says stays, as does "‹" back to the list; a reply's commands always show. `title_text` (`subject`, `private_title`; `subject` in the four built-in themes): which title of a conversation with a private title takes the big line of the reader. With `subject` the mail's subject is large and the private title small above it; with `private_title` the private title is large, after its pencil (so it is not taken for the mail's subject), and the mail's subject small above it. Without a private title the subject is shown alone either way. |

`blocks` lists the blocks of the status bar or the toolbar, in the order they are drawn: `account`, `folder`, `attributes`, `view`, `move`, `save`, `ai`, `help`, with `"|"` for a wide gap and `"->"` to send what follows to the right. A block left out is hidden; its key still works. A gap is drawn only between two blocks shown (`m` and `s` are not in Quarantine, the menus of the mail are not on the contacts screen…), and without `"->"` the messages go to the right end. In the toolbar of **regular** (`ToolbarView`, `ToolbarLayout`), the `;` menu selector sits on the far left in a constant-width slot (sized for the widest `;` menu title, so the buttons next to it never shift when switching folders or screens) — and works as the same clickable menu button with a downward chevron on non-folder panels too (Contacts, Tags, Groups, Files, History, and filtered lists); immediately after it come the navigation controls (`account`, `attributes`, `view`), then any active filter chips; the flexible center carries the messages, synchronization progress and marked count; the right side holds the actions on the current mail (`move`, `save`, `ai` — or, in Quarantine, one pill button with SF Symbol and name for each move target, followed by `ai`) and `?` at the end. Every clickable element of the toolbar highlights on hover and when its menu or picker is open. In bars tall enough to fit two lines (`regular` and `clean`, `Look.twoLineMessages`), a long compound message breaks onto two lines at a `" · "` boundary (`StatusMessageLayout`, e.g., before `"next mails…"`), and simultaneous notices (such as an action message alongside a marked count or modified sort) stack onto two lines to stay readable and leave more horizontal room for the buttons. Meanwhile, an action feedback message (move, send, undo…) temporarily takes the place of background initial-import progress (`StatusMessageLayout.showsSync`), which returns automatically once the message clears. The messages of the app, the progress of the synchronization and its questions are always shown.

## Narrow windows

The status bar never cuts a block while it has room for all of them: each keeps its width, and the room left goes to the messages of the app, which are cut instead. In a window too narrow for the whole bar (Quarantine at 1280 pt, whose move targets take half of it), the bar gives up, in this order, what says the least (`BarFit`, `Interface/InterfaceViews.swift`):

1. **full**: every block whole, the groups set apart by the wide gaps `"|"`;
2. **tight**: the gaps narrowed to the spacing of the bar;
3. **icons**: also the actions (filter, show, move, save, AI) by their icon alone, their name and key in the tooltip, as the buttons of the reader's title line. Only in this last fit may a text be cut: the chips of the attributes and the names of the move targets first, the account and the folder last of all, since they say where the list is.

The bar is drawn in the first fit that holds in the window (SwiftUI's `ViewThatFits`): a wide window is unchanged. A message does not count in that choice, so that a message shown for a few seconds never makes the names of the blocks go. Since the move targets of Quarantine may now shrink, the window can be made as narrow as its minimum width (700 pt) there too. The toolbar of **regular** (`ToolbarView`, `ToolbarFit`) uses its own two-step strategy: **full** (every button whole with icon and label) or **icons** (every button — including Account and the Quarantine targets — drawn as its icon alone with its name and shortcut in the tooltip, never cutting a label to one or two letters beside an icon). `statusbar-narrow.uiscript` plays the status bar in French in clean, at the default text sizes, and `themes-regular.uiscript` checks regular; the UI scripts read the fit drawn as `status_fit`, and `status_folder_whole` says whether the folder's name is cut.

## Errors and warnings

A theme file is read again as soon as it is saved. Like `keymap.toml`, an invalid file is refused whole, and alone: the previous version of that theme stays applied, the other files too. Refused:

- a TOML syntax error, an unknown table, a `version` other than 1;
- a value of the wrong type, outside its range, or not among its choices;
- a color badly written, an unknown color of the system, a pair without `light` or `dark`;
- an unknown block, or one listed twice;
- an `extends` toward a theme that does not exist, a circular inheritance, more than 8 levels;
- a file bigger than 64 KB.

**The text of the mails.** `reading_text` is the color of the body of the mails, apart from `text`, which is the interface around them: a softer one tires the eyes less in the dark appearance (`reading_text = { light = "#1C1E1B", dark = "#B4B4B4" }`). It follows `text` as long as the theme does not set it, so a theme that sets `text` alone has one color for both. In HTML, it is the color of a mail that has none of its own, and the one Dark Reader brings the dark texts of a mail to in the dark appearance; a mail with a dark mode of its own keeps its colors.

Warnings, which do not refuse the file: an unknown key (a theme written for a newer NiceMailer stays readable), a missing `extends`, and a text color below 4.5:1 of contrast on its background (WCAG AA), in either appearance. The colors of the system are not checked: macOS answers for them.

A file whose name cannot name a theme (`My Theme.toml`) is ignored, with a warning. A file named like a built-in theme (`clean.toml`) is refused, and so is a file whose `name` another theme has.

## The command line

These commands read the files themselves, without the core:

```sh
nicemailer theme list                      # the themes and their names shown, * before the one chosen
nicemailer theme check sepia               # or a path: nicemailer theme check ./sepia.toml
nicemailer theme show clean                # every key with its value, inheritance applied
nicemailer theme show clean --json         # as the app receives it
nicemailer theme defaults regular          # the complete file of a built-in theme, to read
```

`check` exits with status 1 when the core would refuse the file.

These ask the core, which writes the files as the editor of the app does, keeping the rest of each file, comments included; the core must be running:

```sh
nicemailer theme new "Sepia" --extends clean          # creates themes/sepia.toml, prints sepia
nicemailer theme duplicate sepia "Sepia night"        # a copy with the same parent
nicemailer theme set sepia layout.row_height 22       # the value as in the file
nicemailer theme set sepia colors.background '{ light = "#F6F0E4", dark = "#221E18" }'
nicemailer theme set sepia fonts.reading Charter      # a bare word is a string
nicemailer theme unset sepia layout.row_height        # back to the parent's value
nicemailer theme set-palette sepia catppuccin         # apply a palette (resets manual [colors])
nicemailer theme set-palette sepia --light github --dark dracula
nicemailer theme set-palette sepia --reset            # inherit parent's colors again
nicemailer theme rename sepia "Amber"                 # renames themes/sepia.toml to amber.toml
nicemailer theme export amber -o ~/Desktop/amber.toml # --flatten for a theme that extends one of yours
nicemailer theme import ~/Downloads/amber.toml        # prints the name given
nicemailer theme delete amber                         # to the Trash
```

And for color palettes directly:

```sh
nicemailer palette list                               # built-in palettes and files in palettes/
nicemailer palette show catppuccin [--json]           # print a palette's colors
nicemailer palette check ./ocean.toml                 # validate a palette file and check contrast
nicemailer palette set catppuccin                     # apply to active theme (Light & Dark)
nicemailer palette set --light github --dark dracula  # apply separate Light and Dark palettes
nicemailer palette set --reset                        # back to the active theme's default colors
```

A value refused (out of its bounds, not among its choices, of the wrong type) changes nothing, and neither does a change to a built-in theme or to a file refused as it is: fix that one by hand first. `delete` refuses a theme that another extends; the theme in effect gives way to its parent. `rename` updates the themes that extend it and `ui.theme`.

## For developers

- **The core** (`crates/nm-engine/src/theme/`): `catalog.rs` lists every key, its type, its bounds and its role; the built-in themes are `geek.toml`, `clean.toml`, `regular.toml` and `minimal.toml`, embedded with `include_str!`, each giving every key a value (a test checks it). `mod.rs` reads a file (`parse`, with `toml_edit` for the line of each problem), resolves the inheritance (`resolve`, which also says which theme of the chain sets each value, `origins`), checks the contrast, builds the view (`view`), writes the commented files (`template`, `new_theme_file`), and follows the folder (`ThemeSet`, which keeps the last valid version of each file, refuses a file named like a built-in theme or a name shown twice, and emits `ThemesChanged` for the themes whose file changed and those that extend them). `edit.rs` changes the files for the editor: line by line (`set_values`, `unset_values`, `set_top`), each change read back and redone through `toml_edit`'s document if it missed, and the operations of the editor on `ThemeSet` (`create`, `duplicate`, `set`, `unset`, `rename`, `delete`, `export`, `import`), then the migration of the files of the built-in themes (`migrate_builtin_files`). A theme deleted goes to `~/.Trash` (`NICEMAILER_TRASH_DIR` in the tests). The daemon's `theme_edit.rs` serves the methods. `config_write::set_theme` writes `ui.theme`, keeping the rest of `config.toml` (`set_compose_format` writes `compose.format` the same way). The app reads `reader.body_format` in `AppModel.bodyFormat` and `reader.title_actions` in `ReaderTitleAction` (Interface/ReaderTitleActions.swift).
- **The daemon** migrates the files of the built-in themes at start, reads the folder, watches it (`watch::watch_dir`), follows `ui.theme` after each change of `config.toml`, and answers `theme_get`, `theme_list`, `theme_catalog`, `config_set_theme` and the methods of the editor ([contract.md](contract.md)). It emits `ThemeChanged` when the theme in effect changes, `ThemesChanged` when themes of the folder change, and `ConfigError` with `file` `themes/<name>.toml` for a refused file.
- **The app** (`ThemeStyle.swift`) embeds the four built-in themes resolved (`Resources/themes-builtin.json`, from `nicemailer theme show --builtins --json`; a Rust test checks it is up to date), its theme until the core answers. `ThemeStore.shared` holds the theme in effect, read with `theme_get` at the start of a session and at each `ThemeChanged`. The colors of `Palette` are dynamic colors that read the theme's when AppKit draws, so the views kept their names; a new theme rebuilds the window (`ThemeStore.revision`, as a new text size does). `Fonts.interface` gives the theme's interface font, and `TextMeasure` measures text in it: the list (`RowLayout`), the key column of the menus, the help (`Help.columnCount`) and the attachment tiles are sized with it, in characters for a font of fixed pitch, as before, and on the measured texts for a proportional one. What a view draws differently from one theme to another is asked of `Look` (`ThemeLook.swift`): the rows (`rowFill`: inset, radius, alternate rows), the panels (`popupChrome`: radius, shadow), the scroll bars, the separators, the side of the keys in a menu (on the right, the unread count of a folder sits in a small pill tinted with the unread color, set apart from the key, in the menu `;` and in the folder column; with a rounded highlight, the text of the folder column keeps room inside it, `sidebarTextInset`), the title of a menu (in a theme of rounded panels, a small grey heading over a line, as a section of a macOS menu) and the room inside its highlighted row, the animations of the folder column and of the menus (none in geek, nor when System Settings reduce motion), the color of what is drawn on a selection of the accent (`Look.ink`: in regular, every text and icon of the selected mail, the current folder or group, the highlighted row of a menu, a picker or a screen (Contacts, History, Tags, Groups), the current word of text | html | images, and in a reply the addresses, the files, the suggestion highlighted, the Bcc button, the text selected and the choices of the AI turn white, as in a macOS list), the width of the reader, the size of its subject and the room around it (`readerTitleInsets`). The HTML reader and the editor take the theme's reading font (`Fonts.css`). The picker `v` `t` (`PickerKind.themes`) is `ThemeChooser` (`Preferences/ThemeChooser.swift`). Tests: `ThemeTests.swift` (with `ThemeChooserTests`), `TextMeasureTests.swift`, `themes.uiscript`, `themes-refused.uiscript`, `themes-clean.uiscript`, `themes-minimal.uiscript`.
- **Tests**: `crates/nm-engine/src/theme/tests.rs` (reading, inheritance, contrast, view, templates, the folder), `crates/nm-engine/tests/watch.rs` (the folder watched), `crates/nm-daemon/tests/theme_rpc.rs` (end to end), `config_write` (writing `ui.theme`).
