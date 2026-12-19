import AppKit
import Foundation

// What the theme editor of the Appearance tab knows of the keys of a theme
// (`specifications/themes.md`, sections 12.5 and 12.6), as pure values and
// functions the unit tests reach without a view: the catalog the core
// sends, the section of each key, its label and help, the control its type
// calls for, and the values the controls write.

// MARK: - The catalog

/// Result of `theme_catalog` (`nm_api::ThemeCatalogView`): every key of a
/// theme with its type and bounds. The editor builds its controls from it,
/// so that a key added to the core's catalog gets a control without code
/// here; it only lacks a label, which a test asks for (section 12.13).
struct ThemeCatalog: Decodable, Equatable {
    let keys: [Key]
    /// The colors of macOS a theme may name: `accent` for `system.accent`.
    let systemColors: [String]
    /// `system`, `system-mono`, `system-serif`, `system-rounded`.
    let systemFonts: [String]
    /// The blocks of the bar, without the separators.
    let blocks: [String]
    /// `|`: a wide gap between two blocks.
    let blockGap: String
    /// `->`: what follows goes to the right edge.
    let blockSpring: String

    /// One key (`nm_api::ThemeCatalogKey`).
    struct Key: Decodable, Equatable, Identifiable {
        /// `layout.row_height`.
        let key: String
        let table: String
        let name: String
        /// `choice`, `bool`, `int`, `int_or_zero`, `float`, `color`,
        /// `font`, `blocks` or `names`.
        let kind: String
        /// The bounds of a number, both included.
        let min: Double?
        let max: Double?
        /// The values of a `choice`, the names of `names`.
        let choices: [String]
        /// What it does, in English: only a fallback for a key the app
        /// has no label for yet.
        let role: String
        var id: String { key }

        // Swift note: a custom decoder only to give `choices` a default:
        // `Decodable` synthesized for a `let` would require the field.
        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            key = try c.decode(String.self, forKey: .key)
            table = try c.decode(String.self, forKey: .table)
            name = try c.decode(String.self, forKey: .name)
            kind = try c.decode(String.self, forKey: .kind)
            min = try c.decodeIfPresent(Double.self, forKey: .min)
            max = try c.decodeIfPresent(Double.self, forKey: .max)
            choices = try c.decodeIfPresent([String].self, forKey: .choices) ?? []
            role = try c.decodeIfPresent(String.self, forKey: .role) ?? ""
        }

        init(key: String, kind: String, min: Double? = nil, max: Double? = nil, choices: [String] = [], role: String = "") {
            self.key = key
            let parts = key.split(separator: ".", maxSplits: 1).map(String.init)
            table = parts.first ?? ""
            name = parts.count > 1 ? parts[1] : ""
            self.kind = kind
            self.min = min
            self.max = max
            self.choices = choices
            self.role = role
        }

        private enum CodingKeys: String, CodingKey { case key, table, name, kind, min, max, choices, role }
    }

    func key(_ dotted: String) -> Key? { keys.first { $0.key == dotted } }
}

// MARK: - Sections

/// The sections of the editor, by area of the screen rather than by table
/// of the file (section 12.5): `row_radius` (the list) and `popup_radius`
/// (the menus) are both in `[layout]`, not at the same place.
enum ThemeSection: String, CaseIterable, Identifiable {
    case fonts, window, list, reader, menus, colors
    var id: String { rawValue }

    /// Its keys, in the order the editor shows them.
    var keys: [String] {
        switch self {
        case .fonts:
            ["fonts.interface", "fonts.reading", "fonts.reading_scale", "fonts.reading_line_spacing", "fonts.title_scale"]
        case .window:
            ["window.bar_type", "window.title_bar", "window.bar_size", "window.bar_height", "window.block_style",
             "window.block_labels", "window.key_hints", "window.bar_line", "window.blocks", "window.default_columns",
             "layout.separators", "layout.scrollers", "motion.sidebar_ms", "layout.folder_icons"]
        case .list:
            ["window.list_layout", "layout.row_height", "layout.row_radius", "layout.row_inset", "layout.zebra",
             "layout.account_colors", "layout.account_color_style", "layout.show_account_name"]
        case .reader:
            ["reader.body_format", "reader.images", "layout.reader_max_width", "layout.reader_title_padding", "layout.message_cards",
             "layout.avatars", "layout.attachments", "reader.html_min_font_size", "reader.transparent_background", "reader.title_actions",
             "reader.title_button_size", "reader.title_button_visibility", "reader.title_text"]
        case .menus:
            ["layout.menu_row_height", "layout.menu_keys", "layout.popup_radius", "layout.popup_padding",
             "layout.popup_shadow", "motion.popup_ms"]
        case .colors:
            ThemeColorGroup.allCases.flatMap(\.keys)
        }
    }

    var title: String {
        switch self {
        case .fonts: L("Fonts")
        case .window: L("Window and bar")
        case .list: L("List")
        case .reader: L("Reader")
        case .menus: L("Menus and panels")
        case .colors: L("Colors")
        }
    }

    /// The section of `key`; nil for a key the app does not place yet (a
    /// key added to the core's catalog), which a test catches.
    static func of(_ key: String) -> ThemeSection? {
        allCases.first { $0.keys.contains(key) }
    }
}

/// The groups of the Colors section (section 12.5).
enum ThemeColorGroup: CaseIterable {
    case backgrounds, texts, accents, selection, lines

    var keys: [String] {
        switch self {
        case .backgrounds: ["colors.background", "colors.sidebar", "colors.list", "colors.bar", "colors.popup"]
        case .texts: ["colors.text", "colors.reading_text", "colors.muted", "colors.selection_text", "colors.error"]
        case .accents: ["colors.accent", "colors.accent_text", "colors.virtual_folder", "colors.unread", "colors.flag"]
        case .selection: ["colors.selection", "colors.marked", "colors.marked_bar"]
        case .lines: ["colors.separator"]
        }
    }

    var title: String {
        switch self {
        case .backgrounds: L("Backgrounds")
        case .texts: L("Texts")
        case .accents: L("Accents")
        case .selection: L("Selection and marks")
        case .lines: L("Lines")
        }
    }
}

// MARK: - Controls

/// The control a key calls for, read from its type in the catalog
/// (section 12.6). Only `window.default_columns` is chosen by its name: a
/// segmented control reads three values faster than a slider.
enum ThemeControl: Equatable {
    /// A segmented control, one segment per value.
    case choice([String])
    /// A switch.
    case toggle
    /// A slider, a field and arrows, in steps of 1.
    case integer(ClosedRange<Int>)
    /// A switch saying what 0 means, then the slider of `integer`.
    case integerOrZero(ClosedRange<Int>)
    /// A slider and a field in percent, in steps of 0.05.
    case percent(ClosedRange<Double>)
    /// The segmented "1", "2", "3".
    case columns
    case color
    case font
    /// The ordered strip of the blocks of the bar.
    case blocks
    /// An ordered list with a checkbox per name.
    case names([String])

    static func of(_ key: ThemeCatalog.Key) -> ThemeControl {
        if key.key == "window.default_columns" { return .columns }
        let lo = key.min ?? 0, hi = Swift.max(key.max ?? 0, key.min ?? 0)
        switch key.kind {
        case "choice": return .choice(key.choices)
        case "bool": return .toggle
        case "int": return .integer(Int(lo)...Int(hi))
        case "int_or_zero": return .integerOrZero(Int(lo)...Int(hi))
        case "float": return .percent(lo...hi)
        case "color": return .color
        case "font": return .font
        case "blocks": return .blocks
        case "names": return .names(key.choices)
        // A type the app does not know yet (a newer core): shown as a
        // choice-less toggle would be wrong; nothing is safer than a
        // read-only text, the editor's `fallback`.
        default: return .choice([])
        }
    }
}

// MARK: - Words

/// The label, help and words of each key, localized (section 12.5). Every
/// text is a literal call of `L` with its English key: the catalog's tests find the keys in the
/// sources, which a key built at run time would hide from them.
enum ThemeKeyText {
    /// The label of `key`; nil for a key the app has no label for.
    static func label(_ key: String) -> String? {
        switch key {
        case "fonts.interface": L("Interface font")
        case "fonts.reading": L("Reading font")
        case "fonts.reading_scale": L("Size of the mails")
        case "fonts.reading_line_spacing": L("Line spacing of the mails")
        case "fonts.title_scale": L("Size of the subject")
        case "window.bar_type": L("Command bar")
        case "window.title_bar": L("Title bar")
        case "window.bar_size": L("Size of the bar")
        case "window.bar_height": L("Height of the bar")
        case "window.block_style": L("Style of the blocks")
        case "window.block_labels": L("Names of the blocks")
        case "window.key_hints": L("Key hints")
        case "window.bar_line": L("Line under the bar")
        case "window.blocks": L("Blocks of the bar")
        case "window.default_columns": L("Columns of a new window")
        case "window.list_layout": L("Layout of the list")
        case "layout.separators": L("Areas set apart by")
        case "layout.scrollers": L("Scroll bars")
        case "motion.sidebar_ms": L("Folder column slide")
        case "layout.folder_icons": L("Folder icons")
        case "layout.row_height": L("Row height")
        case "layout.row_radius": L("Corner radius of the selection")
        case "layout.row_inset": L("Margin of the selection")
        case "layout.zebra": L("Alternate row backgrounds")
        case "layout.account_colors": L("Account colors")
        case "layout.account_color_style": L("Account color style")
        case "layout.show_account_name": L("Show account name")
        case "reader.body_format": L("Show the mails as")
        case "reader.images": L("Show the images")
        case "layout.reader_max_width": L("Widest column of the reader")
        case "layout.reader_title_padding": L("Room around the subject")
        case "layout.message_cards": L("Messages in cards")
        case "layout.avatars": L("Initials of the senders")
        case "layout.attachments": L("Attachments")
        case "reader.html_min_font_size": L("Smallest text in HTML")
        case "reader.transparent_background": L("Transparent background")
        case "reader.title_actions": L("Controls of the title line")
        case "reader.title_button_size": L("Size of the title buttons")
        case "reader.title_button_visibility": L("Title buttons")
        case "reader.title_text": L("Main title")
        case "layout.menu_row_height": L("Height of a menu row")
        case "layout.menu_keys": L("Side of the keys")
        case "layout.popup_radius": L("Corner radius of the menus")
        case "layout.popup_padding": L("Margin inside the menus")
        case "layout.popup_shadow": L("Shadow under the menus")
        case "motion.popup_ms": L("Menus fade in")
        case "colors.background": L("Window and reader")
        case "colors.sidebar": L("Folder column")
        case "colors.list": L("List of the mails")
        case "colors.bar": L("Status bar or toolbar")
        case "colors.popup": L("Menus and panels")
        case "colors.text": L("Text")
        case "colors.reading_text": L("Text of the mails")
        case "colors.muted": L("Secondary text")
        case "colors.selection_text": L("Text of the selected row")
        case "colors.error": L("Errors")
        case "colors.accent": L("Accent")
        case "colors.accent_text": L("Keys and tags")
        case "colors.virtual_folder": L("Virtual folders")
        case "colors.unread": L("Unread dot")
        case "colors.flag": L("Flag")
        case "colors.selection": L("Selected row")
        case "colors.marked": L("Marked rows")
        case "colors.marked_bar": L("Bar of the marked rows")
        case "colors.separator": L("Lines")
        default: nil
        }
    }

    /// What the user must know of the value `value` of `key`, written under
    /// its control as long as it is chosen, not in a tooltip: loading every
    /// remote image tells the senders that their mails are read (`ui.md`,
    /// "Images distantes").
    static func caution(_ key: String, _ value: String?) -> String? {
        switch (key, value) {
        case ("reader.images", "all"):
            L("Privacy: loading an image tells its sender that you opened the mail, when, and from which IP address. Images are never loaded in Junk, Quarantine or Banned.")
        default: nil
        }
    }

    /// What `key` changes, shown on hovering its label (`themes.md`, section
    /// 12.5): where it shows in the window and, for a choice, what each
    /// value does, named by the word of its control (`choice`), so that the
    /// tooltip reads with the control in sight. A test checks that every
    /// choice is named, in every language. A length and a duration add what
    /// applies to their unit (`help`).
    static func role(_ key: String) -> String? {
        switch key {
        case "fonts.interface": L("The font of the whole interface: the list of mails, the bars, the menus and the pickers. The body of the mails has its own font, Reading font.")
        case "fonts.reading": L("The font of the body of the mails, in the reader and in a reply. It is also the default font of mails in HTML; a font the sender chose stays in their text.")
        case "fonts.reading_scale": L("The size of the body of the mails, compared with the text size (⌘+ ⌘−). At 100 %, the mails are as large as the interface.")
        case "fonts.reading_line_spacing": L("Room added between two lines of the body of the mails, in points. 0: the font's own spacing. It stays the same whatever the text size.")
        case "fonts.title_scale": L("The size of the subject at the top of the reader, compared with the text size. Larger, a long subject goes on a line of its own, above the buttons.")
        case "window.bar_type": L("The bar of commands at the top of the window. Status bar: a compact line of blocks. Toolbar: a macOS toolbar whose buttons are the same blocks.")
        case "window.title_bar": L("The window's title bar. Shown: above the bar. Hidden: the bar is at the very top. In the bar: the red, yellow and green buttons go into the status bar or the toolbar, which saves a line.")
        case "window.bar_size": L("The size of the icons and texts of the bar: small, medium or large, as in other Mac apps. The height of the bar follows.")
        case "window.bar_height": L("The height of the status bar or the toolbar, in points. Its icons and texts keep their size (Size of the bar).")
        case "window.block_style": L("How the blocks of the bar are drawn. Plain: icon, name and key side by side. Pills: each block in a rounded pill, the account and the folder in bold, the block whose menu is open highlighted.")
        case "window.block_labels": L("The blocks of actions (Show, Move, Save, AI…) say their name beside their icon. Off: their icon alone, the name in its tooltip.")
        case "window.key_hints": L("Each block of the bar shows the key that opens it. Show keys or Hide keys (v ?) wins over the theme, in every theme. The keys work either way.")
        case "window.bar_line": L("A thin line between the bar and the rest of the window. Off: the bar is set apart by its color alone.")
        case "window.blocks": L("The blocks of the bar, in order. Drag them to order them; a gap sets two groups apart, a spring sends what follows to the right end. A block left out is hidden; its key still works.")
        case "window.default_columns": L("The columns a new window opens with: the list alone (1), the list and the reader (2), or the folders too (3).")
        case "window.list_layout": L("How the list shows each mail. Columns: one line per mail. Stacked: three lines, the sender and the date, the subject, then the beginning of the mail. v l changes it in a window, and that choice wins.")
        case "layout.separators": L("How the areas of the window (folders, list, reader, bar) are set apart. Lines: a thin line between them. Space: mostly white space and their background colors.")
        case "layout.scrollers": L("The scroll bars of the lists and of the reader. None: hidden; scrolling still works. Thin: shown over the content while it scrolls. Standard: as System Settings say.")
        case "motion.sidebar_ms": L("How long the folder column takes to slide in, in milliseconds. 0: it appears at once.")
        case "layout.folder_icons": L("An icon beside each folder name in the folder column. In the list of Everything, the folder of each mail is then shown by its icon instead of its name.")
        case "layout.row_height": L("The height of a row of the list of mails, in points. Higher rows are easier to aim at; lower ones show more mails at once.")
        case "layout.row_radius": L("How rounded the corners of the selected row are, in points. 0: square corners. The buttons of the reader's title line are rounded in proportion.")
        case "layout.row_inset": L("The room between the selected row and the edges of the list, in points. 0: the selection runs from edge to edge.")
        case "layout.zebra": L("Every other row of the list is drawn on a slightly different background, which helps follow a line across a wide list.")
        case "layout.account_colors": L("When each account's color marks its mails in the list. Off: never. Unified views: only in the views that mix several accounts. Always: everywhere.")
        case "layout.account_color_style": L("How an account's color is drawn on its rows, when Account colors is not off. Left bar: a thin bar on the left edge. Background: the row is tinted. Text: the text takes the color.")
        case "layout.show_account_name": L("The name of the account on each row of the views that mix several accounts, whether account colors are shown or not.")
        case "reader.body_format": L("How a received mail is shown when you chose nothing for its sender. Text: its plain text, in the theme's fonts. HTML: the mail as its sender laid it out. v h remembers a choice for a sender, and that choice wins.")
        case "reader.images": L("Which images of a received mail show by themselves when you chose nothing for its sender. On demand: none, i shows them. Local images: the attached images and the first page of the attached PDF, Word and PowerPoint files; nothing is downloaded. All images: also those stored on the senders' servers, which tells them that you opened the mail. A mail with such images opens in HTML, even if the mails are shown as text.")
        case "layout.reader_max_width": L("The widest the text of a mail may be, in points, centered in the reader, in text and in HTML; the subject lines up with it. Full width: the text takes the whole reader.")
        case "layout.reader_title_padding": L("Room above and below the subject at the top of the reader, in points; half of it between the two lines of a long subject. On the sides, the subject stays lined up with the text.")
        case "layout.message_cards": L("Each message of a conversation in a rounded frame of its own, which sets the messages apart. Off: they follow one another on the reader's background.")
        case "layout.avatars": L("The initials of the sender in a circle before each message, to see at a glance who wrote. Nothing is downloaded: no photo is looked for.")
        case "layout.attachments": L("How the attachments of a message are shown. Tiles: a square with a symbol for each file. Rows: a line per file, with its macOS icon and its whole name.")
        case "reader.html_min_font_size": L("The smallest text of a mail in HTML, in points: text the sender wrote smaller (legal notices, footers) is drawn at this size. No minimum: the sizes the mail wrote.")
        case "reader.transparent_background": L("The white, pale grey or cream background of mails in HTML (newsletters) lets the theme's background show. Always: in light and dark mode. In dark mode: only there; in light mode the mail keeps its white page. Off: the mail keeps its background. Colored banners, buttons and images keep their colors.")
        case "reader.title_actions": L("The buttons and indications of the reader's title line, in order: moves, replies, flag, text or HTML… Check one to show it, drag it to order it; a space sets two groups apart, a spring sends what follows to the right end. One left out is hidden; its key still works.")
        case "reader.title_button_size": L("The size of the buttons of the title line, in the reader and in a reply: small (85 %), medium, large (125 %). What the line says (the folder, the pixels) keeps the size of the text.")
        case "reader.title_button_visibility": L("When the buttons of the reader's title line show. Always: all the time. Dimmed: just visible, in full while the pointer is over the title. On hover: only while the pointer is over the title. Their room is kept: the subject never moves.")
        case "reader.title_text": L("For a conversation you gave a private title (ctrl-r), which title the reader shows large. Subject: the subject of the mail, the private title small above it. Private title: the private title after its pencil, the subject of the mail small above it.")
        case "layout.menu_row_height": L("The height of a row of the menus and pickers, in points. Text height: as tall as its text, the most compact.")
        case "layout.menu_keys": L("Which side of a menu row its key is on. Left: the key first, then the action. Right: the action first, the key at the end, as in macOS menus.")
        case "layout.popup_radius": L("How rounded the corners of the menus, pickers, questions and panels are, in points. 0: square corners.")
        case "layout.popup_padding": L("The room inside the menus, pickers and panels, around their title and their rows, in points.")
        case "layout.popup_shadow": L("A shadow under the menus, pickers and panels, which lifts them above the window. Off: they lie flat on it.")
        case "motion.popup_ms": L("How long the menus and pickers take to fade in, in milliseconds. 0: they appear at once.")
        case "colors.background": L("The background of the window and of the reader, under the mails. Mails in HTML let it show through their white background (Transparent background).")
        case "colors.sidebar": L("The background of the folder column, on the left of the window.")
        case "colors.list": L("The background of the list of mails, behind its rows.")
        case "colors.bar": L("The background of the status bar or of the toolbar, at the top of the window.")
        case "colors.popup": L("The background of the menus, pickers, questions and panels.")
        case "colors.text": L("The text of the interface: folders, rows of the list, menus. Also the body of the mails, until Text of the mails has a color of its own.")
        case "colors.reading_text": L("The body of the mails, read and written. It follows Text until you give it a color: make it softer than the interface if it glares in the dark.")
        case "colors.muted": L("The secondary text: dates, counts, headers of the messages, hints. Readable, but less striking than the text.")
        case "colors.selection_text": L("The text of the selected row of the list, drawn on the color of the selected row.")
        case "colors.error": L("The errors the app shows: a value refused, an action that failed.")
        case "colors.accent": L("What the theme highlights without text: frames, and the block of the bar whose menu is open.")
        case "colors.accent_text": L("The text the theme highlights: the keys in the menus, the tags (#tag) and the caret of the text being typed.")
        case "colors.virtual_folder": L("The names of the virtual folders, which gather mails kept elsewhere: Work, All Mail, Everything.")
        case "colors.unread": L("The dot before an unread mail in the list.")
        case "colors.flag": L("The flag of the flagged mails, in the list and in the reader.")
        case "colors.selection": L("The background of the selected row of the list.")
        case "colors.marked": L("The background of the rows you marked (J) for an action on several mails at once.")
        case "colors.marked_bar": L("The bar at the edge of the marked rows, which tells them apart from the selected row.")
        case "colors.separator": L("The lines between the areas of the window, when they are set apart by lines (Areas set apart by).")
        default: nil
        }
    }

    /// The help of `key`: its role, then what its unit adds.
    static func help(_ key: String, fallback: String = "") -> String {
        var parts = [role(key) ?? fallback]
        switch unit(key) {
        case .points where scalesWithText(key): parts.append(L("Given for a 12 pt text: it grows with the text size."))
        case .milliseconds: parts.append(L("0 when System Settings reduce motion."))
        default: break
        }
        return parts.filter { !$0.isEmpty }.joined(separator: " ")
    }

    /// The unit of a number.
    enum Unit { case points, milliseconds, none }

    static func unit(_ key: String) -> Unit {
        if key.hasPrefix("motion.") { return .milliseconds }
        return lengths.contains(key) ? .points : .none
    }

    /// The keys that are lengths in points (section 5.3): `[layout]` holds
    /// switches and choices too.
    static let lengths: Set<String> = [
        "window.bar_height", "fonts.reading_line_spacing", "reader.html_min_font_size",
        "layout.row_height", "layout.row_radius", "layout.row_inset", "layout.menu_row_height", "layout.popup_radius",
        "layout.popup_padding", "layout.reader_max_width", "layout.reader_title_padding",
    ]

    /// A length given for a 12 pt text, grown with the text size (section
    /// 5.3); the line spacing of the mails is not.
    static func scalesWithText(_ key: String) -> Bool {
        unit(key) == .points && key != "fonts.reading_line_spacing"
    }

    /// `24 pt`, `120 ms`, `3`.
    static func number(_ value: Int, key: String) -> String {
        switch unit(key) {
        case .points: L("%lld pt", value)
        case .milliseconds: L("%lld ms", value)
        case .none: "\(value)"
        }
    }

    /// The word of the value `value` of a choice; the value itself for one
    /// the app does not know (a newer core).
    static func choice(_ key: String, _ value: String) -> String {
        switch (key, value) {
        case ("window.bar_type", "status_bar"): L("Status bar")
        case ("window.bar_type", "toolbar"): L("Toolbar")
        case ("window.title_bar", "shown"): L("Shown")
        case ("window.title_bar", "hidden"): L("Hidden")
        case ("window.title_bar", "merged"): L("In the bar")
        case ("window.bar_size", "small"): L("Small")
        case ("window.bar_size", "medium"): L("Medium")
        case ("window.bar_size", "large"): L("Large")
        case ("window.block_style", "plain"): L("Plain")
        case ("window.block_style", "pill"): L("Pills")
        case ("window.list_layout", "columns"): L("Columns")
        case ("window.list_layout", "stacked"): L("Stacked")
        case ("layout.menu_keys", "left"): L("Left")
        case ("layout.menu_keys", "right"): L("Right")
        case ("layout.attachments", "tiles"): L("Tiles")
        case ("layout.attachments", "rows"): L("Rows")
        case ("layout.scrollers", "none"): L("None")
        case ("layout.scrollers", "thin"): L("Thin")
        case ("layout.scrollers", "standard"): L("Standard")
        case ("layout.separators", "lines"): L("Lines")
        case ("layout.separators", "space"): L("Space")
        case ("layout.account_colors", "off"): L("Off")
        case ("layout.account_colors", "unified"): L("Unified views")
        case ("layout.account_colors", "always"): L("Always")
        case ("layout.account_color_style", "bar"): L("Left bar")
        case ("layout.account_color_style", "background"): L("Background")
        case ("layout.account_color_style", "text"): L("Text")
        case ("reader.images", "on_demand"): L("On demand")
        case ("reader.images", "local"): L("Local images")
        case ("reader.images", "all"): L("All images")
        case ("reader.title_button_size", "small"): L("Small")
        case ("reader.title_button_size", "medium"): L("Medium")
        case ("reader.title_button_size", "large"): L("Large")
        case ("reader.title_button_visibility", "always"): L("Always")
        case ("reader.title_button_visibility", "dimmed"): L("Dimmed")
        case ("reader.title_button_visibility", "on_hover"): L("On hover")
        case ("reader.title_text", "subject"): L("Subject")
        case ("reader.transparent_background", "always"): L("Always")
        // Short words: a segmented control as wide as the others, or the
        // editor would grow over the list of themes.
        case ("reader.transparent_background", "dark_only"): L("In dark mode")
        case ("reader.transparent_background", "never"): L("Off")
        case ("reader.title_text", "private_title"): L("Private title")
        case ("reader.body_format", "text"): L("Text")
        case ("reader.body_format", "html"): "HTML"
        default: value
        }
    }

    /// What the switch of an integer-or-zero key says 0 means (section
    /// 12.6).
    static func zeroLabel(_ key: String) -> String {
        switch key {
        case "layout.menu_row_height": L("Text height")
        case "layout.reader_max_width": L("Full width")
        case "reader.html_min_font_size": L("No minimum")
        default: L("None")
        }
    }

    /// The value the slider of an integer-or-zero key takes back when its
    /// switch is turned off and nothing better is known (section 12.6).
    static func zeroFallback(_ key: String, range: ClosedRange<Int>) -> Int {
        let wanted = switch key {
        case "layout.menu_row_height": 22
        case "layout.reader_max_width": 560
        case "reader.html_min_font_size": 11
        default: range.lowerBound
        }
        return Swift.min(Swift.max(wanted, range.lowerBound), range.upperBound)
    }

    /// The name of a color of macOS (section 5.1).
    static func systemColor(_ name: String) -> String {
        switch name {
        case "accent": L("Accent color")
        case "label": L("Label")
        case "secondary_label": L("Secondary label")
        case "tertiary_label": L("Tertiary label")
        case "separator": L("Separator")
        case "window_background": L("Window background")
        case "control_background": L("Control background")
        case "under_page_background": L("Under-page background")
        case "text_background": L("Text background")
        case "selected_content_background": L("Selected content background")
        case "unemphasized_selected_content_background": L("Inactive selection background")
        case "alternating_content_background": L("Alternating rows background")
        case "find_highlight": L("Find highlight")
        case "red": L("Red")
        case "orange": L("Orange")
        case "yellow": L("Yellow")
        case "green": L("Green")
        case "blue": L("Blue")
        case "purple": L("Purple")
        case "gray": L("Gray")
        default: name
        }
    }

    /// The name of a font of the system (section 12.6).
    static func systemFont(_ name: String) -> String {
        switch name {
        case "system": L("System (SF Pro)")
        case "system-mono": L("System, monospaced (SF Mono)")
        case "system-serif": L("System, serif (New York)")
        case "system-rounded": L("System, rounded (SF Pro Rounded)")
        default: name
        }
    }

    /// The name of a block of the bar, as its button says it.
    static func block(_ name: String) -> String {
        switch name {
        case "account": L("Account")
        case "folder": L("Folder")
        case "attributes": L("Filter")
        case "view": L("Show")
        case "move": L("Move")
        case "save": L("Save")
        case "ai": L("AI")
        case "help": L("Help")
        case "|": L("Gap")
        case "->": L("Spring")
        default: name
        }
    }

    /// The symbol of a block, the one of its button in the bar.
    static func blockIcon(_ name: String) -> String {
        switch name {
        case "account": "at"
        case "folder": "folder"
        case "attributes": "line.3.horizontal.decrease"
        case "view": "eye"
        case "move": "arrowshape.turn.up.right"
        case "save": "square.and.arrow.down"
        case "ai": "sparkles"
        case "help": "questionmark.circle"
        case "|": "space"
        case "->": "arrow.right.to.line"
        default: "square"
        }
    }

    /// The name of a control of the reader's title line (section 6.6).
    static func titleAction(_ name: String) -> String {
        switch name {
        case "folder_name": L("Folder name")
        case "show_all": L("Show all")
        case "pixels": L("Tracking pixels")
        case "unsubscribed": L("Unsubscribed")
        // The folder's name by default (`Role.names`, as `config.toml`
        // starts from): the editor describes a theme, which every Mac may
        // share, not the names this one gave its folders.
        case let n where n.hasPrefix("move_"): L("Move to %@", Role.name(String(n.dropFirst(5))))
        case "|": L("Space")
        case "->": L("Spring")
        case "reply_all": L("Reply all")
        case "reply_sender": L("Reply to sender")
        case "forward": L("Forward")
        case "unsubscribe": L("Unsubscribe")
        case "flag": L("Flag")
        case "text_or_html": L("Text or HTML")
        default: name
        }
    }
}

// MARK: - Values

/// A value of a key, as `theme_get` gives it and `theme_set` takes it
/// (section 12.10): a number, a boolean, a name, a list of names or a
/// color.
enum ThemeValue: Equatable {
    case bool(Bool)
    case number(Double)
    case string(String)
    case strings([String])
    case color(ThemeColorValue)

    var bool: Bool? { if case .bool(let b) = self { b } else { nil } }
    var number: Double? { if case .number(let n) = self { n } else { nil } }
    var int: Int? { number.map { Int($0.rounded()) } }
    var string: String? { if case .string(let s) = self { s } else { nil } }
    var strings: [String]? { if case .strings(let s) = self { s } else { nil } }
    var color: ThemeColorValue? { if case .color(let c) = self { c } else { nil } }

    /// The JSON `theme_set` takes, for `JSONSerialization`. An integer
    /// key gets an integer: the core refuses `24.0` for `row_height`.
    func json(kind: String) -> Any {
        switch self {
        case .bool(let b): b
        case .number(let n): kind == "float" ? ThemeNumbers.rounded(n) : Int(n.rounded()) as Any
        case .string(let s): s
        case .strings(let s): s
        case .color(let c): c.json
        }
    }

    /// The value of a key read from the JSON of `theme_get`, by its type.
    init?(json: ThemeJSON, kind: String) {
        switch (kind, json) {
        case ("bool", .bool(let b)): self = .bool(b)
        case ("int", .number(let n)), ("int_or_zero", .number(let n)), ("float", .number(let n)): self = .number(n)
        case ("choice", .string(let s)), ("font", .string(let s)): self = .string(s)
        case ("blocks", .array(let a)), ("names", .array(let a)): self = .strings(a.compactMap(\.string))
        case ("color", _):
            guard let c = ThemeColorValue(json: json) else { return nil }
            self = .color(c)
        default: return nil
        }
    }

    /// Short text for the help of ↺ and for the UI scripts: `8`, `115 %`,
    /// `#F6F0E4`, `#F6F0E4 / #221E18`, `system.accent`.
    func text(kind: String) -> String {
        switch self {
        case .bool(let b): b ? L("On") : L("Off")
        case .number(let n): kind == "float" ? ThemeNumbers.percentText(n) : "\(Int(n.rounded()))"
        case .string(let s): s
        case .strings(let s): s.joined(separator: " ")
        case .color(let c): c.text
        }
    }
}

/// A color of a theme in one of the three forms of a file (section 5.1).
enum ThemeColorValue: Equatable {
    /// `"#RRGGBB"` or `"#RRGGBBAA"`, the same in both appearances.
    case same(String)
    /// `{ light, dark }`.
    case pair(light: String, dark: String)
    /// `"system.accent"`: a color of macOS, by its name.
    case system(String)

    /// The form, for the menu of the color row.
    enum Form: String, CaseIterable { case same, pair, system }

    var form: Form {
        switch self {
        case .same: .same
        case .pair: .pair
        case .system: .system
        }
    }

    /// From `theme_get`, which gives every written color as `{light,
    /// dark}`: equal halves read as one color, the form the editor shows
    /// for `"#RRGGBB"`.
    init?(json: ThemeJSON) {
        guard case .object(let o) = json else { return nil }
        if let s = o["system"]?.string {
            self = .system(s)
        } else if let l = o["light"]?.string, let d = o["dark"]?.string {
            self = l.caseInsensitiveCompare(d) == .orderedSame ? .same(l) : .pair(light: l, dark: d)
        } else {
            return nil
        }
    }

    /// What `theme_set` takes: `"#RRGGBB"`, `{"light", "dark"}` or
    /// `{"system"}`.
    var json: Any {
        switch self {
        case .same(let h): h
        case .pair(let l, let d): ["light": l, "dark": d]
        case .system(let n): ["system": n]
        }
    }

    var text: String {
        switch self {
        case .same(let h): h
        case .pair(let l, let d): "\(l) / \(d)"
        case .system(let n): "system.\(n)"
        }
    }

    /// The hexadecimal value in one appearance: a color of macOS resolved
    /// in it, as macOS draws it now (accent, increased contrast). Also
    /// resolves `"system.<name>"` halves inside a `.pair` (mixed palettes).
    func hex(dark: Bool) -> String {
        switch self {
        case .same(let h):
            return ThemeHex.normalized(ThemeColor.hexOfSpec(h, dark: dark)) ?? h
        case .pair(let l, let d):
            let raw = dark ? d : l
            return ThemeHex.normalized(ThemeColor.hexOfSpec(raw, dark: dark)) ?? raw
        case .system(let n):
            return ThemeHex.normalized(ThemeColor.system(n).hex(dark: dark)) ?? "#000000"
        }
    }

    /// The color in `form`, looking the same (section 12.6): one color
    /// becomes two equal halves; two halves become the one the preview
    /// shows (`dark`); a color of macOS becomes its value in each
    /// appearance, which no longer follows the accent afterwards.
    func converted(to form: Form, dark: Bool, systemName: String = "accent") -> ThemeColorValue {
        switch (self, form) {
        case (.same, .same), (.pair, .pair), (.system, .system): self
        case (.same(let h), .pair): .pair(light: ThemeHex.normalized(h) ?? h, dark: ThemeHex.normalized(h) ?? h)
        case (.pair, .same): .same(hex(dark: dark))
        case (.system, .same): .same(hex(dark: dark))
        case (.system, .pair): .pair(light: hex(dark: false), dark: hex(dark: true))
        // Nothing of a written color tells which color of macOS it is: the
        // accent, the first of the swatches, until one is chosen.
        case (_, .system): .system(systemName)
        }
    }

    /// This color with the half of `dark` set to `hex` (a click on one of
    /// the two swatches); a color of macOS or a single color becomes a
    /// written one.
    func setting(_ hex: String, dark: Bool?) -> ThemeColorValue {
        switch (self, dark) {
        case (.pair(let l, let d), .some(let isDark)): isDark ? .pair(light: l, dark: hex) : .pair(light: hex, dark: d)
        default: .same(hex)
        }
    }
}

/// The hexadecimal field of the swatches (section 12.6).
enum ThemeHex {
    /// `#RRGGBB` or `#RRGGBBAA` in capitals, from what was typed: the `#`
    /// is optional, spaces around are dropped. Nil for anything else.
    static func normalized(_ typed: String) -> String? {
        var s = typed.trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("#") { s.removeFirst() }
        guard s.count == 6 || s.count == 8, s.allSatisfy(\.isHexDigit) else { return nil }
        return "#" + s.uppercased()
    }

    /// `#RRGGBB` (`#RRGGBBAA` when not opaque) of an AppKit color, as the
    /// macOS color panel gives it.
    static func of(_ color: NSColor) -> String {
        let c = color.usingColorSpace(.sRGB) ?? .black
        let v = { (x: CGFloat) in Int((x * 255).rounded()) }
        return c.alphaComponent < 1
            ? String(format: "#%02X%02X%02X%02X", v(c.redComponent), v(c.greenComponent), v(c.blueComponent), v(c.alphaComponent))
            : String(format: "#%02X%02X%02X", v(c.redComponent), v(c.greenComponent), v(c.blueComponent))
    }
}

/// The numbers of the fields (section 12.6).
enum ThemeNumbers {
    /// The value typed in the field of an integer, on Return or on
    /// leaving it: brought to the nearest bound when out of them; nil
    /// (the previous value comes back) for a text that is no number.
    /// `24 pt` is read as 24.
    static func integer(_ typed: String, range: ClosedRange<Int>) -> Int? {
        let digits = typed.trimmingCharacters(in: .whitespaces).prefix { $0.isNumber || $0 == "-" }
        guard let n = Int(digits) else { return nil }
        return Swift.min(Swift.max(n, range.lowerBound), range.upperBound)
    }

    /// The value typed in the field of a percentage: `112` or `112 %` is
    /// 1.12, brought into the bounds, kept to two decimals.
    static func percent(_ typed: String, range: ClosedRange<Double>) -> Double? {
        let cleaned = typed.replacingOccurrences(of: "%", with: "").replacingOccurrences(of: ",", with: ".")
            .trimmingCharacters(in: .whitespaces)
        guard let p = Double(cleaned), p.isFinite else { return nil }
        return Swift.min(Swift.max(rounded(p / 100), range.lowerBound), range.upperBound)
    }

    /// Two decimals, as the core writes them back: `1.12`.
    static func rounded(_ v: Double) -> Double { (v * 100).rounded() / 100 }

    /// `115 %` for 1.15.
    static func percentText(_ v: Double) -> String { L("%lld %%", Int((v * 100).rounded())) }

    /// A step of the slider of a percentage: 0.05 (section 12.6).
    static func snapped(_ v: Double, range: ClosedRange<Double>) -> Double {
        Swift.min(Swift.max(rounded((v / 0.05).rounded() * 0.05), range.lowerBound), range.upperBound)
    }
}

// MARK: - JSON

/// Any JSON value, for the parts of `theme_get` whose keys the app reads by
/// name from the catalog rather than by a Swift property: so a key added to
/// the catalog is read with no code here.
///
/// Swift note: `indirect` lets an enum hold values of its own type (an
/// array of `ThemeJSON`); Swift then boxes them.
indirect enum ThemeJSON: Codable, Equatable {
    case bool(Bool)
    case number(Double)
    case string(String)
    case array([ThemeJSON])
    case object([String: ThemeJSON])
    case null

    init(from decoder: Decoder) throws {
        if let c = try? decoder.container(keyedBy: AnyKey.self) {
            var o: [String: ThemeJSON] = [:]
            for k in c.allKeys { o[k.stringValue] = try c.decode(ThemeJSON.self, forKey: k) }
            self = .object(o)
        } else if var c = try? decoder.unkeyedContainer() {
            var a: [ThemeJSON] = []
            while !c.isAtEnd { a.append(try c.decode(ThemeJSON.self)) }
            self = .array(a)
        } else {
            let c = try decoder.singleValueContainer()
            if c.decodeNil() {
                self = .null
            } else if let b = try? c.decode(Bool.self) {
                self = .bool(b)
            } else if let n = try? c.decode(Double.self) {
                self = .number(n)
            } else {
                self = .string(try c.decode(String.self))
            }
        }
    }

    var string: String? { if case .string(let s) = self { s } else { nil } }

    /// Written back as JSON: the theme of the preview is decoded from it
    /// (`ThemeEditor.previewTheme`).
    func encode(to encoder: Encoder) throws {
        switch self {
        case .object(let o):
            var c = encoder.container(keyedBy: AnyKey.self)
            for (k, v) in o { try c.encode(v, forKey: AnyKey(stringValue: k)) }
        case .array(let a):
            var c = encoder.unkeyedContainer()
            for v in a { try c.encode(v) }
        case .bool(let b):
            var c = encoder.singleValueContainer()
            try c.encode(b)
        case .number(let n):
            var c = encoder.singleValueContainer()
            // A whole number as an integer: `ThemeView` reads `row_height`
            // as an `Int`, which `30.0` would not give.
            if n == n.rounded(), abs(n) < 1e15 { try c.encode(Int(n)) } else { try c.encode(n) }
        case .string(let str):
            var c = encoder.singleValueContainer()
            try c.encode(str)
        case .null:
            var c = encoder.singleValueContainer()
            try c.encodeNil()
        }
    }

    /// A key's value in the form `theme_get` gives it: a color always as
    /// `{light, dark}` or `{system}`, the only forms `ThemeColor` reads.
    init(_ value: ThemeValue) {
        switch value {
        case .bool(let b): self = .bool(b)
        case .number(let n): self = .number(n)
        case .string(let str): self = .string(str)
        case .strings(let a): self = .array(a.map { .string($0) })
        case .color(.same(let h)): self = .object(["light": .string(h), "dark": .string(h)])
        case .color(.pair(let l, let d)): self = .object(["light": .string(l), "dark": .string(d)])
        case .color(.system(let n)): self = .object(["system": .string(n)])
        }
    }

    /// The same object with `value` at `table`.`name`, under the spelling
    /// the object already uses for it (`rowHeight` after the client's
    /// decoding), or `name` when it has none.
    func setting(_ table: String, _ name: String, to value: ThemeJSON) -> ThemeJSON {
        guard case .object(var o) = self else { return self }
        let tableKey = o.keys.first { ThemeJSON.folded($0) == ThemeJSON.folded(table) } ?? table
        guard case .object(var t)? = o[tableKey] ?? .object([:]) else { return self }
        let key = t.keys.first { ThemeJSON.folded($0) == ThemeJSON.folded(name) } ?? name
        t[key] = value
        o[tableKey] = .object(t)
        return .object(o)
    }

    /// The value at `key` of an object. The client turns `row_height` into
    /// `rowHeight` (`convertFromSnakeCase`): both spellings are found.
    subscript(key: String) -> ThemeJSON? {
        guard case .object(let o) = self else { return nil }
        return o[key] ?? o.first { ThemeJSON.folded($0.key) == ThemeJSON.folded(key) }?.value
    }

    /// `row_height`, `rowHeight` and `layout.row_height` → `rowheight`,
    /// `layout.rowheight`: the keys compared whatever the decoder did.
    static func folded(_ key: String) -> String {
        key.replacingOccurrences(of: "_", with: "").lowercased()
    }

    struct AnyKey: CodingKey {
        var stringValue: String
        var intValue: Int? { nil }
        init(stringValue: String) { self.stringValue = stringValue }
        init?(intValue: Int) { nil }
    }
}
