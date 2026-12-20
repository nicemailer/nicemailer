import AppKit
import Observation
import SwiftUI

// The theme in effect (`specifications/themes.md`, `docs/themes.md`): what
// the core resolved from `ui.theme` and the files of `themes/`, received
// with `theme_get` and read again at each `ThemeChanged`. The app never
// reads a theme file nor walks the inheritance itself: every key of the
// catalog comes with its value.

/// Dynamic light/dark palette reference on a resolved theme
/// (`nm_api::ThemePaletteRef`).
struct ThemePaletteRef: Decodable, Equatable {
    let light: String
    let dark: String
}

/// Result of `theme_get` (`nm_api::ThemeView`).
///
/// Swift note: `Decodable` with the client's `.convertFromSnakeCase` turns
/// `row_height` into `rowHeight`; the embedded file is read the same way
/// (`ThemeStore.builtins`), so both follow one shape.
struct ThemeView: Decodable, Equatable {
    let name: String
    /// From the theme to the built-in one it rests on: `["sepia", "clean"]`.
    let chain: [String]
    /// The folder of the themes, next to `config.toml`.
    let path: String
    let window: Window
    let fonts: Fonts
    let layout: Layout
    let motion: Motion
    let colors: ThemeColors
    let reader: Reader
    /// Why a file of the chain is refused: the theme is then made of its
    /// last valid version.
    let error: KeymapProblem?
    /// Unknown keys, a contrast below WCAG AA, a `ui.theme` naming no theme.
    let warnings: [KeymapProblem]
    /// What to say once, in the core's words: a file of a built-in theme
    /// that became a theme of the user (`themes.md`, section 12.11).
    /// Absent from the embedded themes and from an older core.
    let notices: [String]?
    /// Dynamic light/dark color palette active on this theme (`nil` when no
    /// palette is referenced).
    let palette: ThemePaletteRef?
    /// Where `palette` comes from: a theme name in the chain or `"config"`.
    let paletteOrigin: String?

    /// `[window]` (`themes.md`, section 6.1).
    struct Window: Decodable, Equatable {
        /// `status_bar` or `toolbar`.
        let barType: String
        /// `shown`, `hidden` or `merged`.
        let titleBar: String
        let keyHints: Bool
        /// The blocks of actions say their name beside their icon.
        let blockLabels: Bool
        /// Height of the status bar or toolbar, in points for a 12 pt text of the bar.
        let barHeight: Double
        /// `small`, `medium` or `large`: the icons and texts of the bar.
        let barSize: String
        /// `plain` or `pill`.
        let blockStyle: String
        /// A line between the status bar and the mails.
        let barLine: Bool
        /// The blocks shown, in order, with the separators `|` and `->`.
        let blocks: [String]
        let defaultColumns: Int
        /// The list until the user chooses with `v` `l`: `columns` or
        /// `stacked` (`ListLayout`).
        let listLayout: String
    }

    /// `[fonts]` (section 6.2).
    struct Fonts: Decodable, Equatable {
        let interface: String
        let reading: String
        let readingScale: Double
        /// Points added between two lines of the body, whatever the text
        /// size.
        let readingLineSpacing: Double
        let titleScale: Double
    }

    /// `[layout]` (section 6.3): lengths in points for a 12 pt text.
    struct Layout: Decodable, Equatable {
        let rowHeight: Double
        let rowRadius: Double
        let rowInset: Double
        let zebra: Bool
        /// 0: the height of the text of the row.
        let menuRowHeight: Double
        let popupRadius: Double
        let popupShadow: Bool
        /// Margin inside menus, pickers and panels.
        let popupPadding: Double
        let menuKeys: String
        let messageCards: Bool
        let avatars: Bool
        /// `tiles` (geek) or `rows` (a row per file, the icon of macOS).
        let attachments: String
        let readerMaxWidth: Double
        /// Room above and below the subject of the reader, also added to
        /// the 12 pt on its sides.
        let readerTitlePadding: Double
        let scrollers: String
        let separators: String
        /// When to apply account colors in the list: `off`, `unified` or `always`.
        let accountColors: String
        /// How to draw account colors in the list: `bar`, `background` or `text`.
        let accountColorStyle: String
        /// Whether to show the account's name on rows of unified views.
        let showAccountName: Bool
        /// Replace folder names with icons in the folder column and in Everything.
        let folderIcons: Bool
    }

    /// `[reader]` (section 6.6).
    struct Reader: Decodable, Equatable {
        /// `text` or `html`: how a received mail is shown when nothing is
        /// remembered for its sender (`AppModel.bodyFormat`).
        let bodyFormat: String
        /// `on_demand`, `local` or `all`: which images show by themselves
        /// when nothing is remembered for the sender (`ImagePolicy`).
        let images: String
        /// The smallest text of a mail in HTML, in points for a 12 pt
        /// text; 0: no minimum (`Look.htmlMinFontSize`).
        let htmlMinFontSize: Int
        /// `always`, `dark_only` or `never`: when the sheet of an HTML mail
        /// lets the theme's background show (`MailBackground`).
        let transparentBackground: String
        /// The controls of the title line, in order (`ReaderTitleAction`):
        /// `folder_name`, `show_all`, `pixels`, `unsubscribed`,
        /// `move_inbox` … `move_banned`, `reply_all`, `reply_sender`,
        /// `forward`, `unsubscribe`, `flag`, `text_or_html`, and `|` for a
        /// gap.
        let titleActions: [String]
        /// `small`, `medium` or `large`: the framed buttons of the title
        /// lines (`Look.titleButtonScale`).
        let titleButtonSize: String
        /// `always`, `dimmed` or `on_hover`: how the buttons of the
        /// reader's title line show away from the pointer
        /// (`TitleButtonPresence`).
        let titleButtonVisibility: String
        /// `subject` or `private_title`: which title of a conversation
        /// with a private title takes the big line of the reader
        /// (`ReaderTitleBar.Titles`).
        let titleText: String

        enum CodingKeys: String, CodingKey {
            case bodyFormat, images, htmlMinFontSize, transparentBackground
            case titleActions, titleButtonSize, titleButtonVisibility, titleText
        }

        init(from decoder: Decoder) throws {
            let c = try decoder.container(keyedBy: CodingKeys.self)
            bodyFormat = try c.decode(String.self, forKey: .bodyFormat)
            images = try c.decodeIfPresent(String.self, forKey: .images) ?? "on_demand"
            htmlMinFontSize = try c.decode(Int.self, forKey: .htmlMinFontSize)
            transparentBackground = try c.decode(String.self, forKey: .transparentBackground)
            titleActions = try c.decode([String].self, forKey: .titleActions)
            titleButtonSize = try c.decode(String.self, forKey: .titleButtonSize)
            titleButtonVisibility = try c.decode(String.self, forKey: .titleButtonVisibility)
            titleText = try c.decode(String.self, forKey: .titleText)
        }
    }

    /// `[motion]` (section 6.4), in milliseconds.
    struct Motion: Decodable, Equatable {
        let sidebarMs: Int
        let popupMs: Int
    }

    /// Returns a copy of this theme with only its `[colors]` replaced (used for
    /// instant client-side live preview while navigating the `v` `p` palette
    /// picker without modifying any file on disk).
    func withColors(_ newColors: ThemeColors) -> ThemeView {
        ThemeView(
            name: name,
            chain: chain,
            path: path,
            window: window,
            fonts: fonts,
            layout: layout,
            motion: motion,
            colors: newColors,
            reader: reader,
            error: error,
            warnings: warnings,
            notices: notices,
            palette: palette,
            paletteOrigin: paletteOrigin
        )
    }
}

/// `[colors]` (section 6.5): every color of the catalog.
struct ThemeColors: Decodable, Equatable {
    let background, sidebar, list, bar, text, readingText, muted, accent, accentText: ThemeColor
    let selection, selectionText, marked, markedBar, separator, popup: ThemeColor
    let unread, flag, error, virtualFolder: ThemeColor
}

/// A color of a theme: a pair `#RRGGBB` / `#RRGGBBAA` for the light and the
/// dark appearance, or a color of macOS by its name (section 5.1).
///
/// Swift note: an `enum` with associated values; its `init(from:)` tells
/// the two JSON forms apart by their keys, `{"light", "dark"}` or
/// `{"system"}`.
enum ThemeColor: Decodable, Equatable {
    case pair(light: String, dark: String)
    case system(String)

    private enum Keys: String, CodingKey { case light, dark, system }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        if let name = try c.decodeIfPresent(String.self, forKey: .system) {
            self = .system(name)
        } else {
            self = .pair(light: try c.decode(String.self, forKey: .light), dark: try c.decode(String.self, forKey: .dark))
        }
    }

    /// The color for `appearance`. A color of the system is resolved in that
    /// appearance, so that it can be given a web page as a hexadecimal
    /// value too (`hex`). A `.pair` may also carry a `"system.<name>"` spec on
    /// either side when combining a system palette with a hex palette (e.g.
    /// `{ light = "macos", dark = "dracula" }`).
    func resolved(for appearance: NSAppearance) -> NSColor {
        let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        switch self {
        case .pair(let light, let darkSpec):
            return ThemeColor.resolveSpec(dark ? darkSpec : light, for: appearance)
        case .system(let name):
            return ThemeColor.resolveSystem(name, for: appearance)
        }
    }

    /// Resolves a single color spec (`"#RRGGBB"`, `"#RRGGBBAA"`, or
    /// `"system.<name>"`) for `appearance`. Reused by palette preview swatches.
    static func resolveSpec(_ spec: String, for appearance: NSAppearance) -> NSColor {
        if spec.hasPrefix("system.") {
            return resolveSystem(String(spec.dropFirst(7)), for: appearance)
        }
        return NSColor(hex: spec) ?? .magenta
    }

    private static func resolveSystem(_ name: String, for appearance: NSAppearance) -> NSColor {
        let color = ThemeColor.systemColor(name)
        var out = color
        // Swift note: a dynamic system color has no components until it
        // is resolved in an appearance; `performAsCurrentDrawingAppearance`
        // makes `appearance` the current one for the closure.
        appearance.performAsCurrentDrawingAppearance {
            out = color.usingColorSpace(.sRGB) ?? color
        }
        return out
    }

    /// `#rrggbb` (or `#rrggbbaa`) for one appearance: what the editor and
    /// Dark Reader receive. Lowercase, as the palette always wrote them.
    func hex(dark: Bool) -> String {
        switch self {
        case .pair(let light, let d):
            return ThemeColor.hexOfSpec(dark ? d : light, dark: dark)
        case .system(let name):
            return ThemeColor.hexOfSpec("system.\(name)", dark: dark)
        }
    }

    /// Converts `"#RRGGBB[AA]"` or `"system.<name>"` into lowercase `#rrggbb[aa]`
    /// for the requested appearance.
    static func hexOfSpec(_ spec: String, dark: Bool) -> String {
        guard spec.hasPrefix("system.") else { return spec.lowercased() }
        let appearance = NSAppearance(named: dark ? .darkAqua : .aqua)!
        let c = resolveSystem(String(spec.dropFirst(7)), for: appearance).usingColorSpace(.sRGB) ?? .black
        let v = { (x: CGFloat) in Int((x * 255).rounded()) }
        return c.alphaComponent < 1
            ? String(format: "#%02x%02x%02x%02x", v(c.redComponent), v(c.greenComponent), v(c.blueComponent), v(c.alphaComponent))
            : String(format: "#%02x%02x%02x", v(c.redComponent), v(c.greenComponent), v(c.blueComponent))
    }

    /// The AppKit color of a name of `catalog::SYSTEM_COLORS` (the core
    /// refuses any other). Each follows the appearance, the increased
    /// contrast and the accent color of System Settings by itself.
    static func systemColor(_ name: String) -> NSColor {
        switch name {
        case "accent": .controlAccentColor
        case "label": .labelColor
        case "secondary_label": .secondaryLabelColor
        case "tertiary_label": .tertiaryLabelColor
        case "separator": .separatorColor
        case "window_background": .windowBackgroundColor
        case "control_background": .controlBackgroundColor
        case "under_page_background": .underPageBackgroundColor
        case "text_background": .textBackgroundColor
        case "selected_content_background": .selectedContentBackgroundColor
        case "unemphasized_selected_content_background": .unemphasizedSelectedContentBackgroundColor
        case "alternating_content_background": NSColor.alternatingContentBackgroundColors.last ?? .controlBackgroundColor
        case "find_highlight": .findHighlightColor
        case "red": .systemRed
        case "orange": .systemOrange
        case "yellow": .systemYellow
        case "green": .systemGreen
        case "blue": .systemBlue
        case "purple": .systemPurple
        case "gray": .systemGray
        default: .magenta
        }
    }
}

extension NSColor {
    /// A color from `#RRGGBB` or `#RRGGBBAA`; nil for anything else.
    convenience init?(hex: String) {
        guard hex.hasPrefix("#") else { return nil }
        let digits = hex.dropFirst()
        guard digits.count == 6 || digits.count == 8, let v = UInt64(digits, radix: 16) else { return nil }
        let rgb = digits.count == 8 ? v >> 8 : v
        let alpha = digits.count == 8 ? CGFloat(v & 0xFF) / 255 : 1
        self.init(
            srgbRed: CGFloat((rgb >> 16) & 0xFF) / 255,
            green: CGFloat((rgb >> 8) & 0xFF) / 255,
            blue: CGFloat(rgb & 0xFF) / 255,
            alpha: alpha
        )
    }
}

/// The theme in effect, shared by the whole app (`ui.md`, « Fenêtres »: the
/// theme is common to every window).
///
/// Two readers: SwiftUI views, which observe `current` (Swift note:
/// `@Observable` records which properties a `body` read, and redraws it when
/// one changes); and the dynamic colors of `Palette`, which AppKit asks for
/// at drawing time from any thread. Those read `ThemeStore.colors`, a copy
/// behind a lock, set together with `current`.
@MainActor
@Observable
final class ThemeStore {
    /// The store of the app, the one the colors of `Palette` follow. A unit
    /// test makes its own (`ThemeStore()`), which leaves them alone: tests
    /// run in parallel.
    static let shared = ThemeStore(drivesPalette: true)

    /// The theme the views draw. Geek until the core answers, although the
    /// core's default is clean (`defaultName`): the unit tests share
    /// `ThemeStore.shared` and were written for geek, so the app opening on
    /// clean waits for them to say their theme. Until then, a new install
    /// shows geek for the moment the core takes to answer `theme_get`.
    private(set) var current: ThemeView

    /// Changes at each new theme: the window is rebuilt with it
    /// (`WindowContent`, `.id`), as for a new text size. A color already
    /// resolved by SwiftUI would otherwise keep its old value.
    private(set) var revision = 0

    /// Whether this store sets the colors of `Palette`: only the app's.
    @ObservationIgnored private let drivesPalette: Bool

    init(_ theme: ThemeView = ThemeStore.builtins["geek"]!, drivesPalette: Bool = false) {
        current = theme
        self.drivesPalette = drivesPalette
        if drivesPalette { ThemeStore.active = theme }
    }

    /// Applies a theme received from the core; nothing when it is the same.
    func apply(_ theme: ThemeView) {
        guard theme != current else { return }
        current = theme
        if drivesPalette {
            ThemeStore.active = theme
            // The window rebuilds in the new theme: drop stale main-window
            // targets for UI scripts regardless of whether the change came from
            // `loadTheme()`, the `v t` picker, or Settings > Appearance.
            if UIScript.isActive {
                UIScript.frames = UIScript.frames.filter { $0.key.hasPrefix("prefs-") }
            }
        }
        revision += 1
    }

    /// The theme of the app's store, for what is drawn outside SwiftUI's
    /// observation: the dynamic colors of `Palette`, which AppKit asks for
    /// from any thread, and the fonts (`Fonts.interface`).
    ///
    /// Swift note: `nonisolated(unsafe)` lets code outside the main actor
    /// read the property; the lock makes that safe.
    nonisolated static var active: ThemeView {
        get { lock.withLock { drawingStored ?? stored } }
        set { lock.withLock { stored = newValue } }
    }

    /// The theme another theme's preview draws with, while it draws
    /// (`drawing`): `nil` the rest of the time.
    nonisolated static var drawingTheme: ThemeView? { lock.withLock { drawingStored } }
    private nonisolated(unsafe) static var drawingStored: ThemeView?

    /// Runs `body`, which draws views at once, as if `theme` were in
    /// effect: `Look`, the colors of `Palette` and the fonts read it
    /// instead of the app's theme (the preview of Settings > Appearance,
    /// `themes.md`, section 12.7). The app's theme is not changed, so the
    /// windows open are neither redrawn nor rebuilt.
    ///
    /// Only for drawing done before `body` returns, on the main thread
    /// (`ThemePreviewRenderer`): the main window does not draw meanwhile,
    /// since the main thread is busy with `body`.
    static func drawing<T>(_ theme: ThemeView, _ body: () -> T) -> T {
        lock.withLock { drawingStored = theme }
        defer { lock.withLock { drawingStored = nil } }
        return body()
    }
    /// The colors of `active`.
    nonisolated static var colors: ThemeColors { active.colors }
    private nonisolated(unsafe) static var stored: ThemeView = builtins["geek"]!
    private nonisolated static let lock = NSLock()

    /// The name of the core's default theme, `DEFAULT_THEME`
    /// (`crates/nm-engine/src/theme/catalog.rs`), the parent of a theme
    /// that does not say its own: a test checks they agree.
    nonisolated static let defaultName = "clean"

    /// The four built-in themes resolved, embedded in the app
    /// (`Resources/themes-builtin.json`, written by the core: `nicemailer
    /// theme show --builtins --json`). In effect until the core answers, and
    /// in the tests.
    nonisolated static let builtins: [String: ThemeView] = {
        guard let url = AppResources.bundle.url(forResource: "themes-builtin", withExtension: "json"),
              let data = try? Data(contentsOf: url)
        else { fatalError("themes-builtin.json is missing from the app's resources") }
        let d = JSONDecoder()
        d.keyDecodingStrategy = .convertFromSnakeCase
        do {
            return try d.decode([String: ThemeView].self, from: data)
        } catch {
            fatalError("themes-builtin.json cannot be read: \(error)")
        }
    }()
}
