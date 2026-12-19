//! What a theme can set (`specifications/themes.md`, section 6): every key,
//! its type, its bounds or choices, and the line of comment that explains
//! it in the files the core writes.
//!
//! The catalog is the single list the rest of the module works from: the
//! reading of a file checks against it, the templates are written from it,
//! the view sent to the app is filled from it, and a test checks that each
//! built-in theme gives every key a value.

/// The type of a key, with its bounds or its choices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// A string among these.
    Choice(&'static [&'static str]),
    Bool,
    /// An integer within the bounds, both included.
    Int(i64, i64),
    /// 0, or an integer within the bounds: a length that 0 turns off
    /// (`layout.reader_max_width`).
    IntOrZero(i64, i64),
    /// A number within the bounds; an integer is accepted (`1` for `1.0`).
    Float(f64, f64),
    /// A color: `"#RRGGBB"`, `"#RRGGBBAA"`, `{ light = …, dark = … }` or
    /// `"system.<name>"` (section 5.1).
    Color,
    /// A font: `"system"`, `"system-mono"`, `"system-serif"`,
    /// `"system-rounded"`, or the name of a family (section 5.2).
    Font,
    /// The blocks of the status bar or the toolbar, in order (section 6.1).
    Blocks,
    /// A list of these names, in order, each at most once
    /// (`reader.title_actions`, section 6.6).
    Names(&'static [&'static str]),
}

/// One key of a theme.
#[derive(Debug, Clone, Copy)]
pub struct Key {
    /// Its table: `window`, `fonts`, `layout`, `motion`, `colors`, `reader`.
    pub table: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    /// What it does, in the comment of the files the core writes.
    pub role: &'static str,
}

impl Key {
    /// `colors.background`: how problems and the CLI name it.
    pub fn dotted(&self) -> String {
        format!("{}.{}", self.table, self.name)
    }
}

/// The tables of a theme, in the order of the files.
pub const TABLES: &[&str] = &["window", "fonts", "layout", "motion", "colors", "reader"];

/// Blocks of the status bar or the toolbar (section 6.1).
pub const BLOCKS: &[&str] = &["account", "folder", "attributes", "view", "move", "save", "ai", "help"];

/// The controls of the reader's title line, in the order they are shown
/// (section 6.6): first what the line says (`folder_name`, then
/// `show_all`, the button of `T`, which also says when everything is
/// shown, `pixels`, `unsubscribed`), then what can be done: a move to each
/// folder of the workflow (`move_inbox` … `move_banned`, as `m i` …
/// `m b`), `reply_all`, `reply_sender`, `forward`, `unsubscribe`, `flag`,
/// `text_or_html`. The gap `|` (`BLOCK_GAP`) may come between them, as
/// often as wanted, and the spring `->` (`BLOCK_SPRING`) once: what comes
/// before it follows the subject, what comes after goes to the right end.
pub const READER_ACTIONS: &[&str] = &[
    "folder_name",
    "show_all",
    "pixels",
    "unsubscribed",
    "move_inbox",
    "move_todo",
    "move_waiting",
    "move_archive",
    "move_newsletter",
    "move_paperwork",
    "move_quarantine",
    "move_deleted",
    "move_junk",
    "move_banned",
    "reply_all",
    "reply_sender",
    "forward",
    "unsubscribe",
    "flag",
    "text_or_html",
];
/// A wide gap between two groups of blocks.
pub const BLOCK_GAP: &str = "|";
/// All the room left: what follows goes to the right edge.
pub const BLOCK_SPRING: &str = "->";

/// The colors of macOS a theme may name (`"system.accent"`), and the
/// AppKit color each one is (section 5.1). The app translates the names;
/// they follow the appearance, the increased contrast and the accent color
/// chosen in System Settings by themselves.
pub const SYSTEM_COLORS: &[&str] = &[
    "accent",
    "label",
    "secondary_label",
    "tertiary_label",
    "separator",
    "window_background",
    "control_background",
    "under_page_background",
    "text_background",
    "selected_content_background",
    "unemphasized_selected_content_background",
    "alternating_content_background",
    "find_highlight",
    "red",
    "orange",
    "yellow",
    "green",
    "blue",
    "purple",
    "gray",
];

/// The fonts of the system a theme may name instead of a family, offered
/// by the font menu of the editor (`theme_catalog`).
pub const SYSTEM_FONTS: &[&str] = &["system", "system-mono", "system-serif", "system-rounded"];

const fn k(table: &'static str, name: &'static str, kind: Kind, role: &'static str) -> Key {
    Key { table, name, kind, role }
}

/// Every key, in the order of the files.
pub const KEYS: &[Key] = &[
    // [window]: the window and its command (section 6.1).
    k("window", "bar_type", Kind::Choice(&["status_bar", "toolbar"]),
      "command of the window: a compact status bar, or a macOS toolbar whose buttons are the blocks"),
    k("window", "title_bar", Kind::Choice(&["shown", "hidden", "merged"]),
      "merged: the red, yellow and green buttons in the status bar or the toolbar"),
    k("window", "key_hints", Kind::Bool, "the blocks remind their key; the keys work either way"),
    k("window", "block_labels", Kind::Bool,
      "the blocks of actions say their name (Display, Move, Save, AI…) beside their icon"),
    k("window", "bar_height", Kind::Int(14, 48), "height of the status bar or toolbar, for a 12 pt text of the bar"),
    k("window", "bar_size", Kind::Choice(&["small", "medium", "large"]),
      "size of the icons and texts of the status bar or toolbar, as in a Mac app: small, medium or large; the bar's height follows"),
    k("window", "block_style", Kind::Choice(&["plain", "pill"]),
      "plain: icon, name and key side by side; pill: each block in a pill, the account and the folder in bold, the block open highlighted"),
    k("window", "bar_line", Kind::Bool, "a line between the status bar and the mails"),
    k("window", "blocks", Kind::Blocks,
      "blocks shown, in order; \"|\" is a wide gap, \"->\" sends what follows to the right; a block left out is hidden, its key still works"),
    k("window", "default_columns", Kind::Int(1, 3), "columns of a first window: 1, 2 or 3"),
    k("window", "list_layout", Kind::Choice(&["columns", "stacked"]),
      "the list of mails until you choose with v l: columns, one line per mail; stacked, three lines (sender and date, subject, the beginning of the mail)"),
    // [fonts] (section 6.2).
    k("fonts", "interface", Kind::Font, "the whole interface: list, bars, menus, pickers"),
    k("fonts", "reading", Kind::Font, "the body of the mails, and the default font of their HTML"),
    k("fonts", "reading_scale", Kind::Float(0.75, 1.5), "size of the body of the mails, times ui.text_size"),
    k("fonts", "reading_line_spacing", Kind::Int(0, 16),
      "points added between two lines of the body of the mails, whatever the text size"),
    k("fonts", "title_scale", Kind::Float(0.75, 2.0), "size of the subject at the top of the reader, times ui.text_size"),
    // [layout]: lengths in points for a 12 pt text (section 5.3).
    k("layout", "row_height", Kind::Int(14, 48), "height of a row of the list"),
    k("layout", "row_radius", Kind::Int(0, 16), "corner radius of the selected row; the buttons of the reader's title line are rounded in proportion"),
    k("layout", "row_inset", Kind::Int(0, 16), "margin of the selected row from the edges of the list"),
    k("layout", "zebra", Kind::Bool, "alternate row backgrounds"),
    k("layout", "menu_row_height", Kind::IntOrZero(14, 40),
      "height of a row of the menus and pickers; 0: the height of its text"),
    k("layout", "popup_radius", Kind::Int(0, 24), "corner radius of menus, pickers, questions and panels"),
    k("layout", "popup_shadow", Kind::Bool, "a shadow under them"),
    k("layout", "popup_padding", Kind::Int(4, 32),
      "margin inside menus, pickers and panels, around their title and rows"),
    k("layout", "menu_keys", Kind::Choice(&["left", "right"]), "side of the key on a menu row"),
    k("layout", "message_cards", Kind::Bool, "each message of the conversation in a rounded frame"),
    k("layout", "avatars", Kind::Bool, "the initials of the sender before each message (nothing is downloaded)"),
    k("layout", "attachments", Kind::Choice(&["tiles", "rows"]),
      "attachments of a message: tiles with a symbol, or a row each with the icon of macOS and the whole name"),
    k("layout", "reader_max_width", Kind::IntOrZero(320, 1200),
      "widest column of the reader, centered, in text and in HTML; the title lines up with it; 0: the whole width"),
    k("layout", "reader_title_padding", Kind::Int(0, 32),
      "room above and below the subject of the reader, never on its sides (it stays lined up with the text); half of it between the two lines of a long title"),
    k("layout", "scrollers", Kind::Choice(&["none", "thin", "standard"]), "scroll bars"),
    k("layout", "separators", Kind::Choice(&["lines", "space"]), "areas set apart by lines, or mostly by white space"),
    k("layout", "account_colors", Kind::Choice(&["off", "unified", "always"]),
      "when to apply each account's color in the list: off, unified (when several accounts are mixed), or always"),
    k("layout", "account_color_style", Kind::Choice(&["bar", "background", "text"]),
      "how each account's color is drawn in the list: a vertical bar on the left, the row's background, or the text"),
    k("layout", "show_account_name", Kind::Bool,
      "show the account's name on each row of unified views, independent of account colors"),
    k("layout", "folder_icons", Kind::Bool,
      "show icons beside folder names in the folder column, and replace folder names with icons in the list of Everything"),
    // [motion]: milliseconds, 0 when System Settings reduce motion (6.4).
    k("motion", "sidebar_ms", Kind::Int(0, 600), "the folder column slides in"),
    k("motion", "popup_ms", Kind::Int(0, 300), "menus and pickers fade in"),
    // [colors] (section 6.5).
    k("colors", "background", Kind::Color, "window and reader"),
    k("colors", "sidebar", Kind::Color, "folder column"),
    k("colors", "list", Kind::Color, "list of the mails"),
    k("colors", "bar", Kind::Color, "status bar or toolbar"),
    k("colors", "text", Kind::Color, "text of the interface, and of the mails without reading_text"),
    k("colors", "reading_text", Kind::Color, "body of the mails, read and written; follows text when text alone is set"),
    k("colors", "muted", Kind::Color, "secondary text: dates, counts, headers"),
    k("colors", "accent", Kind::Color, "what is not text: a frame"),
    k("colors", "accent_text", Kind::Color, "keys of the menus, tags, caret"),
    k("colors", "selection", Kind::Color, "selected row"),
    k("colors", "selection_text", Kind::Color, "text of the selected row"),
    k("colors", "marked", Kind::Color, "rows marked for a grouped action"),
    k("colors", "marked_bar", Kind::Color, "bar of the marked rows"),
    k("colors", "separator", Kind::Color, "lines"),
    k("colors", "popup", Kind::Color, "menus, pickers, panels"),
    k("colors", "unread", Kind::Color, "dot of the unread mails"),
    k("colors", "flag", Kind::Color, "flag"),
    k("colors", "error", Kind::Color, "errors"),
    k("colors", "virtual_folder", Kind::Color, "virtual folders: Work, All Mail, Everything"),
    // [reader] (section 6.6): how a received mail is shown. Only the
    // reading: what is sent stays `compose.format` of `config.toml`, so
    // that a theme never changes the MIME the recipients get.
    k("reader", "body_format", Kind::Choice(&["text", "html"]),
      "mails shown as text or HTML when nothing is remembered for their sender; vh remembers a choice for a sender, which wins"),
    // What the images mode shows (`ui.md`, "Images distantes", "Pièces
    // jointes"), by itself: nothing, what the mail carries (drawn on the
    // Mac, no request), or also what must be asked to the senders' servers.
    // `all` gives the senders the time and the IP address of each opening:
    // the app warns about it, and an imported theme never brings it
    // (`edit.rs`, `import`).
    k("reader", "images", Kind::Choice(&["on_demand", "local", "all"]),
      "images of a mail when nothing is remembered for its sender: on_demand, once you ask (i); local, the attached images and the first page of the documents by themselves, nothing downloaded; all, the remote images too, which tells each sender when and from which IP address the mail was opened"),
    // The smallest text of a mail in HTML, for a 12 pt text: grown with
    // the text size (⌘+ ⌘−) as the whole page is (section 6.6).
    k("reader", "html_min_font_size", Kind::IntOrZero(6, 24),
      "smallest text of a mail in HTML, in points for a 12 pt text, grown with the text size; smaller text is drawn at this size; 0: no minimum"),
    // The white, pale grey or cream sheet of an HTML mail made transparent
    // so that the theme's background shows (`MailBackground` in the app):
    // always, in the dark appearance only (where Dark Reader would
    // otherwise paint it a dark of its own, not the palette's), or never
    // (section 6.6).
    k("reader", "transparent_background", Kind::Choice(&["always", "dark_only", "never"]),
      "the white, pale grey or cream sheet of an HTML mail lets the theme's background show: always; dark_only, in the dark appearance only; never, the mail keeps its sheet; coloured banners, buttons and images keep their colours in every case"),
    k("reader", "title_actions", Kind::Names(READER_ACTIONS),
      "controls of the title line of the reader, in order: folder_name, show_all, pixels, unsubscribed, move_inbox, move_todo, move_waiting, move_archive, move_newsletter, move_paperwork, move_quarantine, move_deleted, move_junk, move_banned, reply_all, reply_sender, forward, unsubscribe, flag, text_or_html; \"|\" is a gap between two groups; \"->\", once, sends what follows to the right end and keeps what comes before next to the subject; one left out is hidden, its key still works; one without an object for the mail shown (unsubscribe without an offer, text_or_html without HTML, a move the folder of the mail refuses) is hidden too"),
    // The framed buttons of the title lines, the reader's and a reply's:
    // their icon, words and frame grow together (section 6.6).
    k("reader", "title_button_size", Kind::Choice(&["small", "medium", "large"]),
      "size of the buttons of the title line, in the reader and in a reply: small (85 %), medium, large (125 %); what the line says (folder, pixels, T) keeps the size of the text"),
    // How the buttons of the reader's title line show away from the
    // pointer: always, dimmed (just visible, full over the title) or only
    // over the title (section 6.6).
    k("reader", "title_button_visibility", Kind::Choice(&["always", "dimmed", "on_hover"]),
      "how the buttons of the reader's title line show: always; dimmed, just visible and full while the pointer is over the title; on_hover, only while the pointer is over the title; their room is kept so that the subject does not move; what the line says stays, and so do the commands of a reply"),
    // Which of the two titles of a conversation with a private title takes
    // the big line of the reader: the mail's subject (what was written)
    // or the private title (what the user gave it to read it better); the
    // other goes small above (section 6.6).
    k("reader", "title_text", Kind::Choice(&["subject", "private_title"]),
      "the big line of the reader's title when the conversation has a private title: subject, the mail's, with the private title small above it; private_title, the private title after its pencil, with the subject of the mail small above it"),
];

/// The key `name` of `table`.
pub fn key(table: &str, name: &str) -> Option<&'static Key> {
    KEYS.iter().find(|k| k.table == table && k.name == name)
}

/// The pairs whose contrast is checked (section 6.5): a text color and the
/// background it is read on.
pub const CONTRAST_PAIRS: &[(&str, &str)] = &[
    ("text", "background"),
    ("text", "list"),
    ("reading_text", "background"),
    ("muted", "background"),
    ("muted", "list"),
    ("accent_text", "background"),
    ("accent_text", "list"),
    ("selection_text", "selection"),
];

/// The least contrast between a text and its background, WCAG AA for
/// normal text.
pub const MIN_CONTRAST: f64 = 4.5;

/// The themes shipped with the app, embedded in the core, in the order they
/// are listed.
pub const BUILTINS: &[&str] = &["geek", "clean", "regular", "minimal"];

/// The default theme (`docs/themes.md`, "The default theme"; `themes.md`,
/// "Choix du thème"): the one of a new install, the parent of a theme that
/// does not say its own, and the one applied in place of a theme that cannot
/// be. An install from before the themes keeps geek instead
/// (`config_write::keep_geek_for_earlier_install`).
pub const DEFAULT_THEME: &str = "clean";

/// Whether `name` can name a theme file: lowercase letters, digits and
/// hyphens, starting with a letter or a digit, 40 at most.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
}

/// The displayed names of the built-in themes, in the order of
/// [`BUILTINS`]: a theme of the user cannot take one (`themes.md`,
/// section 12.3).
pub const BUILTIN_DISPLAY_NAMES: &[&str] = &["Geek", "Clean", "Regular", "Minimal"];

/// The displayed name of the built-in theme `name`.
pub fn builtin_display_name(name: &str) -> Option<&'static str> {
    BUILTINS.iter().position(|b| *b == name).map(|i| BUILTIN_DISPLAY_NAMES[i])
}

/// The catalog as `theme_catalog` sends it: the editor of the Preferences
/// builds a control for each key from its kind (`themes.md`, section 12.6),
/// so a key added here gets one without code in the app.
pub fn view() -> nm_api::ThemeCatalogView {
    let keys = KEYS
        .iter()
        .map(|k| {
            let (kind, min, max, choices): (&str, Option<f64>, Option<f64>, Vec<String>) = match k.kind {
                Kind::Choice(c) => ("choice", None, None, c.iter().map(|s| s.to_string()).collect()),
                Kind::Bool => ("bool", None, None, Vec::new()),
                Kind::Int(a, b) => ("int", Some(a as f64), Some(b as f64), Vec::new()),
                Kind::IntOrZero(a, b) => ("int_or_zero", Some(a as f64), Some(b as f64), Vec::new()),
                Kind::Float(a, b) => ("float", Some(a), Some(b), Vec::new()),
                Kind::Color => ("color", None, None, Vec::new()),
                Kind::Font => ("font", None, None, Vec::new()),
                Kind::Blocks => ("blocks", None, None, Vec::new()),
                Kind::Names(n) => ("names", None, None, n.iter().map(|s| s.to_string()).collect()),
            };
            nm_api::ThemeCatalogKey {
                key: k.dotted(),
                table: k.table.into(),
                name: k.name.into(),
                kind: kind.into(),
                min,
                max,
                choices,
                role: k.role.into(),
            }
        })
        .collect();
    let strings = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
    nm_api::ThemeCatalogView {
        keys,
        system_colors: strings(SYSTEM_COLORS),
        system_fonts: strings(SYSTEM_FONTS),
        blocks: strings(BLOCKS),
        block_gap: BLOCK_GAP.into(),
        block_spring: BLOCK_SPRING.into(),
    }
}
