import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The editor of the themes, Settings > Appearance (`themes.md`, section
/// 12; the tests asked by section 12.13): the keys and their controls as
/// pure functions, then the model against a fake core that keeps a theme
/// of the user, sepia, extending clean.
struct ThemeEditorKeysTests {
    /// The keys of the core's catalog, read in its source: `(dotted key,
    /// kind, arguments)`, so that a key added there fails here until the
    /// app places and names it.
    static func coreKeys() throws -> [(key: String, kind: String, args: String)] {
        let repo = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let source = try String(contentsOf: repo.appendingPathComponent("crates/nm-engine/src/theme/catalog.rs"), encoding: .utf8)
        let pattern = try NSRegularExpression(pattern: #"k\("(\w+)",\s*"(\w+)",\s*Kind::(\w+)(?:\(([^)]*)\))?"#)
        return pattern.matches(in: source, range: NSRange(source.startIndex..., in: source)).map { m in
            let g = { (i: Int) in Range(m.range(at: i), in: source).map { String(source[$0]) } ?? "" }
            return ("\(g(1)).\(g(2))", g(3), g(4))
        }
    }

    @Test func everyKeyOfTheCatalogHasOneSectionALabelAndAHelp() throws {
        let keys = try Self.coreKeys()
        #expect(keys.count == 65)
        for (key, _, _) in keys {
            let sections = ThemeSection.allCases.filter { $0.keys.contains(key) }
            #expect(sections.count == 1, "\(key) is in \(sections.count) sections")
            // Words, not the key: LocalizationTests and FormatTests check
            // that each of them is translated in every language.
            let label = try #require(ThemeKeyText.label(key), "\(key) has no label")
            let role = try #require(ThemeKeyText.role(key), "\(key) has no help")
            #expect(!label.isEmpty && label != key && !role.isEmpty, "\(key)")
        }
        // Each key once, and no key the core does not have.
        let placed = ThemeSection.allCases.flatMap(\.keys)
        #expect(placed.count == Set(placed).count)
        #expect(Set(placed) == Set(keys.map(\.key)))
    }

    /// Loading every remote image is the one value with a warning under its
    /// row, in every language (`ui.md`, "Images distantes").
    @Test func onlyLoadingEveryRemoteImageWarnsAboutPrivacy() throws {
        let caution = try #require(ThemeKeyText.caution("reader.images", "all"))
        #expect(!caution.isEmpty)
        for value in ["on_demand", "local", nil] {
            #expect(ThemeKeyText.caution("reader.images", value) == nil, "\(value ?? "-")")
        }
        #expect(ThemeKeyText.caution("reader.body_format", "html") == nil)
        // Right under the choice between text and HTML.
        #expect(Array(ThemeSection.reader.keys.prefix(2)) == ["reader.body_format", "reader.images"])
    }

    @Test func theControlFollowsTheType() throws {
        func key(_ k: String, _ kind: String, _ min: Double? = nil, _ max: Double? = nil, choices: [String] = []) -> ThemeCatalog.Key {
            ThemeCatalog.Key(key: k, kind: kind, min: min, max: max, choices: choices)
        }
        #expect(ThemeControl.of(key("window.bar_type", "choice", choices: ["status_bar", "toolbar"])) == .choice(["status_bar", "toolbar"]))
        #expect(ThemeControl.of(key("layout.zebra", "bool")) == .toggle)
        #expect(ThemeControl.of(key("layout.row_height", "int", 14, 48)) == .integer(14...48))
        #expect(ThemeControl.of(key("layout.menu_row_height", "int_or_zero", 14, 40)) == .integerOrZero(14...40))
        #expect(ThemeControl.of(key("fonts.reading_scale", "float", 0.75, 1.5)) == .percent(0.75...1.5))
        #expect(ThemeControl.of(key("colors.text", "color")) == .color)
        #expect(ThemeControl.of(key("fonts.reading", "font")) == .font)
        #expect(ThemeControl.of(key("window.blocks", "blocks")) == .blocks)
        #expect(ThemeControl.of(key("reader.title_actions", "names", choices: ["flag"])) == .names(["flag"]))
        // Chosen by its name: three columns read faster on a segmented
        // control than on a slider.
        #expect(ThemeControl.of(key("window.default_columns", "int", 1, 3)) == .columns)
        // Every choice of the core's catalog has its word, and at most 4
        // values (a segmented control).
        for (k, kind, args) in try Self.coreKeys() where kind == "Choice" {
            let values = args.components(separatedBy: "\"").enumerated().filter { $0.offset % 2 == 1 }.map(\.element)
            #expect((2...4).contains(values.count), "\(k)")
            for v in values where k != "reader.body_format" || v != "html" {
                #expect(ThemeKeyText.choice(k, v) != v, "\(k) = \(v) has no word")
            }
            // Short words: a choice too wide for its row becomes a pop-up
            // menu (`ChoiceControl`), which takes a click more and shows one
            // value at a time. In English, the fallback language, every
            // choice stays segmented: at most 32 characters in all (the
            // widest today, `window.bar_type`, has 29).
            let width = values.map { ThemeKeyText.choice(k, $0).count }.reduce(0, +)
            #expect(width <= 32, "\(k): \(width) characters")
        }
    }

    /// The tooltip of an option with choices explains each of them, by the
    /// word its control shows (`themes.md`, section 12.5), in every
    /// language: "Dimmed: …" tells nothing if the button says "Esmaecidos".
    @Test func theHelpOfAChoiceNamesEachOfItsChoicesInEveryLanguage() throws {
        // The English texts, which are the keys of the catalog, read in the
        // source: `role` and `choice` answer in the language of the Mac
        // running the tests, and `L(in:)` needs the key.
        let repo = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let source = try String(contentsOf: repo.appendingPathComponent("Sources/NiceMailer/Preferences/ThemeEditorKeys.swift"), encoding: .utf8)
        func english(_ pattern: String) throws -> [String: String] {
            let regex = try NSRegularExpression(pattern: pattern)
            var out: [String: String] = [:]
            for m in regex.matches(in: source, range: NSRange(source.startIndex..., in: source)) {
                let g = { (i: Int) in Range(m.range(at: i), in: source).map { String(source[$0]) } ?? "" }
                out[g(1)] = g(2).replacingOccurrences(of: "\\\"", with: "\"")
            }
            return out
        }
        let roles = try english(#"case "([a-z_.]+)": L\("((?:[^"\\]|\\.)*)"\)"#)
        let choices = try english(#"case \(("[a-z_.]+", "[a-z_]+")\): L\("([^"]*)"\)"#)
        let languages = AppResources.bundle.localizations.filter { $0 != "Base" }
        #expect(languages.count >= 18)
        for (k, kind, args) in try Self.coreKeys() where kind == "Choice" {
            let values = args.components(separatedBy: "\"").enumerated().filter { $0.offset % 2 == 1 }.map(\.element)
            let role = try #require(roles[k], "\(k) has no help")
            for language in ["en"] + languages {
                let help = L(in: language, role).lowercased()
                #expect(language == "en" || help != role.lowercased(), "\(language) \(k): the help is not translated")
                for v in values {
                    // "HTML" is a word of no language.
                    let key = choices["\"\(k)\", \"\(v)\""] ?? v.uppercased()
                    let word = L(in: language, key).lowercased()
                    #expect(help.contains(word), "\(language) \(k): “\(word)” is not explained")
                }
            }
        }
    }

    /// The tab opens with Fonts alone unfolded, so that it makes few rows;
    /// a search or "Only modified values" unfolds every section, whose rows
    /// would be hidden otherwise (section 12.5).
    @MainActor @Test func onlyTheFontsAreUnfoldedWhenTheTabOpens() {
        let unfolded = ThemeSection.allCases.filter(ThemeSectionView.unfoldedAtFirst)
        #expect(unfolded == [.fonts])
        #expect(!ThemeSectionView.shown(expanded: false, search: "", onlyModified: false))
        #expect(ThemeSectionView.shown(expanded: false, search: "zebra", onlyModified: false))
        #expect(ThemeSectionView.shown(expanded: false, search: "", onlyModified: true))
        #expect(ThemeSectionView.shown(expanded: true, search: "", onlyModified: false))
    }

    @Test func theFieldsBringAValueIntoItsBounds() {
        // An integer: brought to the nearest bound, the unit read; not a
        // number gives nil, and the field shows the previous value again.
        #expect(ThemeNumbers.integer("24", range: 14...48) == 24)
        #expect(ThemeNumbers.integer("24 pt", range: 14...48) == 24)
        #expect(ThemeNumbers.integer("200", range: 14...48) == 48)
        #expect(ThemeNumbers.integer("3", range: 14...48) == 14)
        #expect(ThemeNumbers.integer("-5", range: 0...16) == 0)
        #expect(ThemeNumbers.integer("tall", range: 14...48) == nil)
        #expect(ThemeNumbers.integer("", range: 14...48) == nil)
        #expect(ThemeKeyText.number(24, key: "layout.row_height") == L("%lld pt", 24))
        #expect(ThemeKeyText.number(120, key: "motion.popup_ms") == L("%lld ms", 120))
    }

    @Test func aFloatIsAPercentage() {
        // 1.15 shows as 115 %; 112 or 112 % typed is 1.12, two decimals.
        #expect(ThemeNumbers.percentText(1.15) == L("%lld %%", 115))
        #expect(ThemeNumbers.percent("112", range: 0.75...1.5) == 1.12)
        #expect(ThemeNumbers.percent("112 %", range: 0.75...1.5) == 1.12)
        #expect(ThemeNumbers.percent("112,5", range: 0.75...1.5) == 1.13)
        #expect(ThemeNumbers.percent("400", range: 0.75...1.5) == 1.5)
        #expect(ThemeNumbers.percent("big", range: 0.75...1.5) == nil)
        // The slider goes by 0.05.
        #expect(ThemeNumbers.snapped(1.12, range: 0.75...1.5) == 1.1)
        #expect(ThemeNumbers.snapped(1.13, range: 0.75...1.5) == 1.15)
        #expect(ThemeNumbers.snapped(0.7, range: 0.75...1.5) == 0.75)
    }

    @Test func theHexadecimalField() {
        #expect(ThemeHex.normalized("#f6f0e4") == "#F6F0E4")
        #expect(ThemeHex.normalized("f6f0e4") == "#F6F0E4")
        #expect(ThemeHex.normalized(" #F6F0E480 ") == "#F6F0E480")
        #expect(ThemeHex.normalized("#F6F0E") == nil)
        #expect(ThemeHex.normalized("#GGGGGG") == nil)
        #expect(ThemeHex.normalized("sepia") == nil)
        #expect(ThemeHex.of(NSColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)) == "#FF0000")
        #expect(ThemeHex.of(NSColor(srgbRed: 0, green: 0, blue: 1, alpha: 0.5)) == "#0000FF80")
    }

    @Test func aColorChangesFormWithoutLookingDifferent() {
        // One color → light and dark: both halves that color.
        let one = ThemeColorValue.same("#f6f0e4")
        #expect(one.converted(to: .pair, dark: false) == .pair(light: "#F6F0E4", dark: "#F6F0E4"))
        // Light and dark → one: the half the preview shows.
        let two = ThemeColorValue.pair(light: "#F6F0E4", dark: "#221E18")
        #expect(two.converted(to: .same, dark: true) == .same("#221E18"))
        #expect(two.converted(to: .same, dark: false) == .same("#F6F0E4"))
        // A color of macOS → each appearance its value now, which no
        // longer follows the accent afterwards.
        let red = ThemeColorValue.system("red")
        let light = ThemeColor.system("red").hex(dark: false).uppercased()
        let dark = ThemeColor.system("red").hex(dark: true).uppercased()
        #expect(light != dark)
        #expect(red.converted(to: .pair, dark: false) == .pair(light: light, dark: dark))
        #expect(red.converted(to: .same, dark: true) == .same(dark))
        // A written color made a color of macOS: the accent, until another
        // swatch is chosen.
        #expect(two.converted(to: .system, dark: false) == .system("accent"))
        #expect(red.converted(to: .system, dark: false) == red)
        // A swatch sets its half; a single color stays single.
        #expect(two.setting("#000000", dark: true) == .pair(light: "#F6F0E4", dark: "#000000"))
        #expect(two.setting("#000000", dark: false) == .pair(light: "#000000", dark: "#221E18"))
        #expect(one.setting("#000000", dark: nil) == .same("#000000"))
        #expect(red.setting("#000000", dark: nil) == .same("#000000"))
    }

    @Test func theFormsOfAColorAsTheCoreSendsAndTakesThem() {
        // `theme_get` gives every written color as `{light, dark}`: equal
        // halves read as one color.
        #expect(ThemeColorValue(json: .object(["light": .string("#F6F0E4"), "dark": .string("#f6f0e4")])) == .same("#F6F0E4"))
        #expect(ThemeColorValue(json: .object(["light": .string("#F6F0E4"), "dark": .string("#221E18")]))
                == .pair(light: "#F6F0E4", dark: "#221E18"))
        #expect(ThemeColorValue(json: .object(["system": .string("accent")])) == .system("accent"))
        #expect(ThemeColorValue.same("#F6F0E4").json as? String == "#F6F0E4")
        #expect(ThemeColorValue.pair(light: "#000000", dark: "#FFFFFF").json as? [String: String] == ["light": "#000000", "dark": "#FFFFFF"])
        #expect(ThemeColorValue.system("red").json as? [String: String] == ["system": "red"])
        // An integer key gets an integer: the core refuses 24.0.
        #expect(ThemeValue.number(24).json(kind: "int") as? Int == 24)
        #expect(ThemeValue.number(1.123).json(kind: "float") as? Double == 1.12)
    }

    @Test func theStripOfTheBlocks() throws {
        let catalog = ThemeEditorTests.catalog
        let strip = ["account", "|", "move", "->", "help"]
        // A block once at most; the gap and the spring as often as wanted.
        #expect(BlockStrip.available(strip, catalog: catalog) == ["folder", "attributes", "view", "save", "ai", "|", "->"])
        #expect(BlockStrip.adding("move", to: strip, catalog: catalog) == strip)
        #expect(BlockStrip.adding("|", to: strip, catalog: catalog) == strip + ["|"])
        #expect(BlockStrip.adding("save", at: 3, to: strip, catalog: catalog) == ["account", "|", "move", "save", "->", "help"])
        #expect(BlockStrip.adding("ai", at: 99, to: strip, catalog: catalog) == strip + ["ai"])
        // Moved, removed.
        #expect(BlockStrip.moving(4, to: 0, in: strip) == ["help", "account", "|", "move", "->"])
        #expect(BlockStrip.moving(0, to: 1, in: strip) == ["|", "account", "move", "->", "help"])
        #expect(BlockStrip.moving(9, to: 0, in: strip) == strip)
        #expect(BlockStrip.removing(1, from: strip) == ["account", "move", "->", "help"])
        #expect(BlockStrip.removing(9, from: strip) == strip)
    }

    /// A drag lands in a slot between two tokens, whichever way it goes: a
    /// token taken to the right can go before another, which a drop "on a
    /// token" did not allow.
    @Test func aDropLandsInASlot() throws {
        let catalog = ThemeEditorTests.catalog
        let strip = ["account", "|", "move", "->", "help"]
        // Five tokens 40 points wide, 10 apart, then a wide spring.
        let frames = [0, 50, 100].map { CGRect(x: $0, y: 4, width: 40, height: 30) }
            + [CGRect(x: 150, y: 4, width: 200, height: 30), CGRect(x: 360, y: 4, width: 40, height: 30)]
        // The slot: before the first token whose middle is right of the pointer.
        #expect(BlockStrip.slot(at: -5, frames: frames) == 0)
        #expect(BlockStrip.slot(at: 19, frames: frames) == 0)
        #expect(BlockStrip.slot(at: 21, frames: frames) == 1)
        #expect(BlockStrip.slot(at: 45, frames: frames) == 1)
        // The spring: its left half before it, its right half after it.
        #expect(BlockStrip.slot(at: 200, frames: frames) == 3)
        #expect(BlockStrip.slot(at: 300, frames: frames) == 4)
        #expect(BlockStrip.slot(at: 500, frames: frames) == 5)
        #expect(BlockStrip.slot(at: 10, frames: []) == 0)
        // The mark: halfway between two tokens, just outside the ends.
        #expect(BlockStrip.caretX(0, frames: frames, padding: 4) == -2)
        #expect(BlockStrip.caretX(1, frames: frames, padding: 4) == 45)
        #expect(BlockStrip.caretX(5, frames: frames, padding: 4) == 402)
        #expect(BlockStrip.caretX(0, frames: [], padding: 4) == 4)
        // Moved into a slot, to the right then to the left.
        #expect(BlockStrip.moving(0, toSlot: 3, in: strip) == ["|", "move", "account", "->", "help"])
        #expect(BlockStrip.moving(0, toSlot: 5, in: strip) == ["|", "move", "->", "help", "account"])
        #expect(BlockStrip.moving(4, toSlot: 0, in: strip) == ["help", "account", "|", "move", "->"])
        #expect(BlockStrip.moving(4, toSlot: 2, in: strip) == ["account", "|", "help", "move", "->"])
        // The two slots around a token leave it where it is: no mark there.
        #expect(BlockStrip.moving(2, toSlot: 2, in: strip) == strip)
        #expect(BlockStrip.moving(2, toSlot: 3, in: strip) == strip)
        #expect(BlockStrip.isInPlace(2, slot: 2) && BlockStrip.isInPlace(2, slot: 3))
        #expect(!BlockStrip.isInPlace(2, slot: 1) && !BlockStrip.isInPlace(2, slot: 4))
        // The text a drag carries.
        #expect(BlockStrip.Drag(payload: "move:3") == .move(3))
        #expect(BlockStrip.Drag(payload: "add:ai") == .add("ai"))
        #expect(BlockStrip.Drag(payload: "add:") == nil)
        #expect(BlockStrip.Drag(payload: "move:x") == nil)
        #expect(BlockStrip.Drag(payload: "hello") == nil)
        #expect(BlockStrip.Drag.add("->").payload == "add:->")
        // A drop on the strip: moved, or added in the slot.
        #expect(BlockStrip.dropping(.move(1), inSlot: 4, on: strip, catalog: catalog) == ["account", "move", "->", "|", "help"])
        #expect(BlockStrip.dropping(.add("ai"), inSlot: 0, on: strip, catalog: catalog) == ["ai"] + strip)
        #expect(BlockStrip.dropping(.add("move"), inSlot: 0, on: strip, catalog: catalog) == strip)
        #expect(BlockStrip.dropping(.add("|"), inSlot: 5, on: strip, catalog: catalog) == strip + ["|"])
        // A drop on "Add": a token brought back leaves, a block of "Add" stays out.
        #expect(BlockStrip.droppingOnTray(.move(0), from: strip) == ["|", "move", "->", "help"])
        #expect(BlockStrip.droppingOnTray(.add("ai"), from: strip) == strip)
    }

    @Test func theControlsOfTheTitleLine() {
        let all = ["folder_name", "show_all", "reply_all", "flag"]
        let shown = ["flag", "folder_name"]
        #expect(TitleActionList.hidden(shown, all: all) == ["show_all", "reply_all"])
        // Unchecked: hidden; checked: at the end of those shown.
        #expect(TitleActionList.toggling("flag", in: shown) == ["folder_name"])
        #expect(TitleActionList.toggling("reply_all", in: shown) == ["flag", "folder_name", "reply_all"])
        #expect(TitleActionList.moving(IndexSet(integer: 1), to: 0, in: shown) == ["folder_name", "flag"])
        for name in ["folder_name", "show_all", "pixels", "unsubscribed", "reply_all", "reply_sender", "forward",
                     "unsubscribe", "flag", "text_or_html", "move_todo", "move_banned", "|"] {
            #expect(ThemeKeyText.titleAction(name) != name)
        }
        // A move is named after the folder.
        #expect(ThemeKeyText.titleAction("move_waiting").contains("Waiting"))
    }

    @Test func aSpaceOfTheTitleLineIsAddedAndRemovedByItsPlace() {
        let shown = ["move_todo", "|", "flag"]
        // Added at the end, as often as wanted; never among the hidden.
        #expect(TitleActionList.addingGap(to: shown) == ["move_todo", "|", "flag", "|"])
        #expect(TitleActionList.hidden(["|", "flag"], all: ["flag", "forward"]) == ["forward"])
        // Removed by its place: the other gap stays.
        let two = ["|", "flag", "|"]
        #expect(TitleActionList.removing(2, from: two) == ["|", "flag"])
        #expect(TitleActionList.removing(9, from: two) == two)
        // Dragged as a control is.
        #expect(TitleActionList.moving(IndexSet(integer: 2), to: 0, in: shown) == ["flag", "move_todo", "|"])
    }

    @Test func theSpringOfTheTitleLineIsAddedOnce() {
        let shown = ["folder_name", "flag"]
        #expect(TitleActionList.addingSpring(to: shown) == ["folder_name", "flag", "->"])
        #expect(TitleActionList.addingSpring(to: ["->", "flag"]) == ["->", "flag"])
        #expect(TitleActionList.hidden(["->", "flag"], all: ["flag", "forward"]) == ["forward"])
        #expect(ThemeKeyText.titleAction("->") == L("Spring"))
    }

    @Test func aLengthAndADurationSayWhatTheirUnitDoes() {
        #expect(ThemeKeyText.help("layout.row_height").contains(L("Given for a 12 pt text: it grows with the text size.")))
        #expect(!ThemeKeyText.help("fonts.reading_line_spacing").contains(L("Given for a 12 pt text: it grows with the text size.")))
        #expect(ThemeKeyText.help("motion.popup_ms").contains(L("0 when System Settings reduce motion.")))
        #expect(ThemeKeyText.help("layout.zebra") == ThemeKeyText.role("layout.zebra"))
    }

    @Test func theNamesOfTheSystemAreWords() {
        for name in ThemeEditorTests.catalog.systemColors { #expect(ThemeKeyText.systemColor(name) != name) }
        for name in ThemeEditorTests.catalog.systemFonts { #expect(ThemeKeyText.systemFont(name) != name) }
        for name in ThemeEditorTests.catalog.blocks + ["|", "->"] { #expect(ThemeKeyText.block(name) != name) }
    }
}

// MARK: - The model

/// A fake core with the four built-in themes and sepia, which extends
/// clean and writes `layout.row_height` and `colors.background`. It keeps
/// sepia's values as `theme_set` and `theme_unset` change them.
final class FakeThemes: @unchecked Sendable {
    private let lock = NSLock()
    /// sepia's own values, by dotted key.
    private var own: [String: Any] = ["layout.row_height": 32, "colors.background": ["light": "#F6F0E4", "dark": "#221E18"]]
    private var users = ["sepia": "clean"]
    var selected = "sepia"
    /// `name=…` of each write, in order.
    private(set) var writes: [String] = []
    /// A refused theme of the list.
    var refused = false

    lazy var core = FakeCore { [unowned self] method, params in self.answer(method, params) }

    func answer(_ method: String, _ params: [String: Any]) -> Any {
        lock.lock()
        defer { lock.unlock() }
        switch method {
        case "theme_catalog": return ThemeEditorTests.catalogJSON
        case "theme_list":
            var themes: [[String: Any]] = ["geek", "clean", "regular", "minimal"].map {
                ["name": $0, "display_name": $0.capitalized, "origin": "builtin", "parent": NSNull(), "error": NSNull()]
            }
            for (name, parent) in users.sorted(by: { $0.key < $1.key }) {
                themes.append(["name": name, "display_name": name == "sepia" ? "Sépia" : name, "origin": "user",
                               "file": "/tmp/nm/themes/\(name).toml", "parent": parent, "error": NSNull()])
            }
            if refused {
                themes.append(["name": "broken", "display_name": "broken", "origin": "user", "file": "/tmp/nm/themes/broken.toml",
                               "parent": NSNull(),
                               "error": ["file": "themes/broken.toml", "line": 7, "key": "layout.row_height", "message": "expected 14 to 48"]])
            }
            return ["path": "/tmp/nm/themes", "selected": selected, "themes": themes]
        case "theme_get": return theme(params["name"] as? String ?? selected)
        case "theme_set":
            let name = params["name"] as? String ?? ""
            for v in params["values"] as? [[String: Any]] ?? [] {
                let key = v["key"] as? String ?? ""
                own[key] = v["value"]
                writes.append("set \(key)=\(Self.text(v["value"]))")
            }
            return theme(name)
        case "theme_unset":
            for key in params["keys"] as? [String] ?? [] {
                own[key] = nil
                writes.append("unset \(key)")
            }
            return theme(params["name"] as? String ?? "")
        case "theme_create":
            let name = (params["display_name"] as? String ?? "").lowercased().replacingOccurrences(of: " ", with: "-")
            users[name] = params["extends"] as? String
            writes.append("create \(name)")
            return ["name": name]
        case "theme_delete":
            let name = params["name"] as? String ?? ""
            if users.values.contains(name) {
                return CoreClient.RPCError(code: -32602, message: "has children",
                                           data: ["reason": "theme_has_children", "themes": "x"])
            }
            users[name] = nil
            writes.append("delete \(name)")
            return NSNull()
        case "config_set_theme":
            selected = params["name"] as? String ?? ""
            return ThemeTests.themeJSON("clean")
        default: return Fixture.answer(method, params)
        }
    }

    var writesDone: [String] { lock.withLock { writes } }

    static func text(_ v: Any?) -> String {
        switch v {
        case let b as Bool: "\(b)"
        case let n as Int: "\(n)"
        case let d as Double: "\(d)"
        case let s as String: s
        case let a as [String]: a.joined(separator: " ")
        case let o as [String: String]: o.sorted { $0.key < $1.key }.map { "\($0.key):\($0.value)" }.joined(separator: ",")
        default: "?"
        }
    }

    /// A theme as `theme_get` gives it: a built-in one from the embedded
    /// file; sepia, clean with its own values.
    private func theme(_ name: String) -> [String: Any] {
        guard let parent = users[name] else {
            var t = ThemeTests.themeJSON(name)
            t["display_name"] = name.capitalized
            t["origins"] = Dictionary(uniqueKeysWithValues: ThemeEditorTests.catalog.keys.map { ($0.key, name) })
            return t
        }
        // The built-in theme at the root of the chain gives the values.
        var root = parent
        while let up = users[root] { root = up }
        var t = ThemeTests.themeJSON(root)
        t["name"] = name
        t["display_name"] = name == "sepia" ? "Sépia" : name
        t["parent"] = parent
        t["chain"] = [name, parent]
        var origins: [String: String] = [:]
        for k in ThemeEditorTests.catalog.keys { origins[k.key] = parent }
        if name == "sepia" {
            for (key, value) in own {
                let parts = key.split(separator: ".").map(String.init)
                var table = t[parts[0]] as? [String: Any] ?? [:]
                // `theme_get` gives one color as both halves.
                if let s = value as? String, parts[0] == "colors" {
                    table[parts[1]] = ["light": s, "dark": s]
                } else {
                    table[parts[1]] = value
                }
                t[parts[0]] = table
                origins[key] = name
            }
            t["contrast"] = [["key": "colors.muted", "other_key": "colors.background", "appearance": "dark", "ratio": 3.27]]
            t["warnings"] = [["file": "themes/sepia.toml", "line": NSNull(), "key": "colors.muted", "message": "contrast 3.2:1 on colors.background"],
                             ["file": "themes/sepia.toml", "line": 9, "key": NSNull(), "message": "unknown key `layout.foo`"]]
        }
        t["origins"] = origins
        return t
    }
}

@MainActor
struct ThemeEditorTests {
    /// A catalog as `theme_catalog` gives it, of a few keys of each type.
    nonisolated static let catalogJSON: [String: Any] = [
        "keys": [
            ["key": "layout.row_height", "table": "layout", "name": "row_height", "kind": "int", "min": 14, "max": 48, "choices": [], "role": ""],
            ["key": "layout.zebra", "table": "layout", "name": "zebra", "kind": "bool", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
            ["key": "layout.menu_row_height", "table": "layout", "name": "menu_row_height", "kind": "int_or_zero", "min": 14, "max": 40, "choices": [], "role": ""],
            ["key": "fonts.reading_scale", "table": "fonts", "name": "reading_scale", "kind": "float", "min": 0.75, "max": 1.5, "choices": [], "role": ""],
            ["key": "window.bar_type", "table": "window", "name": "bar_type", "kind": "choice", "min": NSNull(), "max": NSNull(), "choices": ["status_bar", "toolbar"], "role": ""],
            ["key": "window.blocks", "table": "window", "name": "blocks", "kind": "blocks", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
            ["key": "colors.background", "table": "colors", "name": "background", "kind": "color", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
            ["key": "colors.text", "table": "colors", "name": "text", "kind": "color", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
            ["key": "colors.reading_text", "table": "colors", "name": "reading_text", "kind": "color", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
            ["key": "colors.muted", "table": "colors", "name": "muted", "kind": "color", "min": NSNull(), "max": NSNull(), "choices": [], "role": ""],
        ],
        "system_colors": ["accent", "label", "red"],
        "system_fonts": ["system", "system-mono", "system-serif", "system-rounded"],
        "blocks": ["account", "folder", "attributes", "view", "move", "save", "ai", "help"],
        "block_gap": "|",
        "block_spring": "->",
    ]

    nonisolated static let catalog: ThemeCatalog = {
        let data = try! JSONSerialization.data(withJSONObject: catalogJSON)
        return try! CoreClient.decoder.decode(ThemeCatalog.self, from: data)
    }()

    func loaded(_ fake: FakeThemes = FakeThemes()) async -> (ThemeEditor, FakeThemes) {
        let editor = ThemeEditor(client: fake.core)
        await editor.load()
        return (editor, fake)
    }

    @Test func itOpensOnTheThemeInEffect() async {
        let (e, _) = await loaded()
        #expect(e.loaded)
        #expect(e.selected == "sepia" && e.current == "sepia")
        #expect(e.builtinEntries.map(\.name) == ["geek", "clean", "regular", "minimal"])
        #expect(e.userEntries.map(\.displayName) == ["Sépia"])
        #expect(e.editable)
        // Its own values and the inherited ones, from the theme they come
        // from (section 12.5).
        #expect(e.value("layout.row_height") == .number(32))
        #expect(e.isOwn("layout.row_height") && !e.isOwn("layout.zebra"))
        #expect(e.origin("layout.zebra") == "clean")
        #expect(e.inherited("layout.row_height") == .number(30))
        #expect(e.value("colors.background") == .color(.pair(light: "#F6F0E4", dark: "#221E18")))
        #expect(e.ownCount(.list) == 1 && e.ownCount(.colors) == 1 && e.ownCount(.fonts) == 0)
    }

    /// Choosing a theme of the user while a built-in one is shown: until
    /// the core answers, the rows still show the built-in theme, every key
    /// of which comes from itself. None of them may get the dot of a value
    /// the theme writes; only the keys of the new theme do, once it is read.
    @Test func noRowIsMarkedOwnWhileTheChosenThemeIsRead() async throws {
        let (e, fake) = await loaded()
        defer { withExtendedLifetime(fake) {} }
        await e.select("clean")
        #expect(!e.isOwn("layout.zebra"))
        // A core slow enough for the check below to come first, even when
        // the whole suite runs at once.
        fake.core.delays["theme_get"] = .seconds(1)
        let reading = Task { await e.select("sepia") }
        while e.selected != "sepia" { try await Task.sleep(for: .milliseconds(5)) }
        #expect(e.theme?.name == "clean")
        #expect(!e.isOwn("layout.zebra") && !e.isOwn("layout.row_height"))
        #expect(e.labelHelp("layout.zebra") == ThemeKeyText.help("layout.zebra"))
        await reading.value
        #expect(e.theme?.name == "sepia")
        #expect(e.isOwn("layout.row_height") && !e.isOwn("layout.zebra"))
    }

    /// One tooltip on the label of a row: what the option does, then, when
    /// the theme does not write it, where its value comes from. The origin
    /// used to sit in a second tooltip around the row, which hid the first.
    @Test func theLabelSaysWhatTheOptionDoesThenWhereItsValueComesFrom() async {
        // Swift note: `fake` is kept to the end of the test: the editor's
        // core refers to it without owning it (`unowned`), and `select`
        // below goes through it.
        let (e, fake) = await loaded()
        defer { withExtendedLifetime(fake) {} }
        let role = ThemeKeyText.role("layout.zebra") ?? ""
        #expect(!role.isEmpty)
        #expect(e.labelHelp("layout.zebra") == role + "\n\n" + L("Value of %@", e.originDisplayName("clean")))
        // Written by sepia itself: the explanation alone, and the unit.
        #expect(e.isOwn("layout.row_height"))
        #expect(e.labelHelp("layout.row_height") == ThemeKeyText.help("layout.row_height"))
        // A built-in theme cannot be changed: nothing is inherited to say.
        await e.select("clean")
        #expect(e.labelHelp("layout.zebra") == role)
    }

    /// The text of the mails follows the text while it is moved, until the
    /// theme gives it a color (`colors.reading_text`).
    @Test func theTextOfTheMailsFollowsTheTextInThePreview() async {
        let (e, _) = await loaded()
        let soft = ThemeValue.color(.same("#B4B4B4")), other = ThemeValue.color(.same("#999999"))
        e.preview("colors.text", soft)
        #expect(e.previewTheme?.colors.text == .pair(light: "#B4B4B4", dark: "#B4B4B4"))
        #expect(e.previewTheme?.colors.readingText == e.previewTheme?.colors.text)
        e.preview("colors.reading_text", other)
        #expect(e.previewTheme?.colors.readingText == .pair(light: "#999999", dark: "#999999"))
        #expect(e.previewTheme?.colors.text == .pair(light: "#B4B4B4", dark: "#B4B4B4"))
        // Where its value comes from, when it follows the theme's own text.
        #expect(e.originDisplayName("colors.text") == ThemeKeyText.label("colors.text"))
    }

    @Test func aSliderShowsEachStepAndWritesOnce() async {
        let (e, fake) = await loaded()
        // Dragged: the preview follows, nothing is written.
        for v in [33.0, 34, 35, 36] { e.preview("layout.row_height", .number(v)) }
        #expect(e.value("layout.row_height") == .number(36))
        #expect(fake.writesDone.isEmpty)
        // Released: one write, one step of ⌘Z.
        await e.set("layout.row_height", .number(36))
        #expect(fake.writesDone == ["set layout.row_height=36"])
        #expect(e.undoStack.count == 1)
        #expect(e.preview.isEmpty)
        // The same value again: nothing.
        await e.set("layout.row_height", .number(36))
        #expect(fake.writesDone.count == 1)
    }

    @Test func undoAndRedoIncludingBackToAnInheritedValue() async {
        let (e, fake) = await loaded()
        await e.set("layout.zebra", .bool(true))
        #expect(e.isOwn("layout.zebra"))
        await e.set("layout.row_height", .number(40))
        // ⌘Z: row_height back to sepia's 32; then zebra inherited again,
        // the line commented out (`theme_unset`).
        await e.undo()
        #expect(e.value("layout.row_height") == .number(32))
        await e.undo()
        #expect(!e.isOwn("layout.zebra"))
        #expect(fake.writesDone.suffix(2) == ["set layout.row_height=32", "unset layout.zebra"])
        #expect(e.undoStack.isEmpty && e.redoStack.count == 2)
        // ⇧⌘Z writes them again, in order.
        await e.redo()
        #expect(e.isOwn("layout.zebra"))
        await e.redo()
        #expect(e.value("layout.row_height") == .number(40))
        // A new write empties what ⇧⌘Z had.
        await e.undo()
        await e.set("layout.zebra", .bool(false))
        #expect(e.redoStack.isEmpty)
        // ↺ is undone back to the theme's own value.
        await e.revert("layout.row_height")
        #expect(!e.isOwn("layout.row_height"))
        await e.undo()
        #expect(e.value("layout.row_height") == .number(32) && e.isOwn("layout.row_height"))
        // The history goes with the Preferences.
        e.forgetHistory()
        #expect(e.undoStack.isEmpty && e.redoStack.isEmpty)
    }

    @Test func theColorPanelWritesAfterItsLastChange() async throws {
        let (e, fake) = await loaded()
        let colors = ["#111111", "#222222", "#333333"]
        for c in colors {
            e.colorPanelChanged("colors.background", .color(.same(c)))
            try await Task.sleep(for: .milliseconds(50))
        }
        // Shown at once, not written yet.
        #expect(e.value("colors.background") == .color(.same("#333333")))
        #expect(fake.writesDone.isEmpty)
        try await Task.sleep(for: ThemeEditor.panelDelay + .milliseconds(300))
        #expect(fake.writesDone == ["set colors.background=#333333"])
    }

    @Test func anIntegerOrZero() async {
        let (e, fake) = await loaded()
        let range = 14...40
        // Off, before any value of the session: the parent's, unless it is
        // 0 too, then a value of the key (22 for a menu row).
        let inherited = e.inherited("layout.menu_row_height")?.int ?? 0
        #expect(e.nonZeroValue("layout.menu_row_height", range: range) == (inherited != 0 ? inherited : 22))
        await e.set("layout.menu_row_height", .number(28))
        // On writes 0; off takes back the last value of the session.
        await e.setZero("layout.menu_row_height", true, range: range)
        #expect(e.value("layout.menu_row_height") == .number(0))
        await e.setZero("layout.menu_row_height", false, range: range)
        #expect(e.value("layout.menu_row_height") == .number(28))
        #expect(fake.writesDone == ["set layout.menu_row_height=28", "set layout.menu_row_height=0", "set layout.menu_row_height=28"])
    }

    @Test func aBuiltInThemeIsShownNotChanged() async {
        let (e, fake) = await loaded()
        await e.select("clean")
        #expect(!e.editable)
        #expect(!e.isOwn("layout.row_height"))
        await e.set("layout.zebra", .bool(true))
        await e.revert("layout.zebra")
        e.preview("layout.row_height", .number(40))
        #expect(fake.writesDone.isEmpty)
        #expect(e.value("layout.row_height") == .number(30))
    }

    @Test func aRefusedThemeShowsItsErrorAndNoValues() async {
        let fake = FakeThemes()
        fake.refused = true
        let (e, _) = await loaded(fake)
        await e.select("broken")
        #expect(e.theme == nil && !e.editable)
        #expect(e.selectedEntry?.error?.text.contains("layout.row_height") == true)
        // Not a parent to choose.
        #expect(!e.parents.map(\.name).contains("broken"))
    }

    @Test func theWarningsOfAKey() async {
        let (e, _) = await loaded()
        // The contrast, on both lines, said once with the other key's
        // label; the core's English line of the same contrast is not
        // repeated.
        let muted = e.warnings("colors.muted")
        #expect(muted.count == 1)
        #expect(muted.first?.contains(e.label("colors.background")) == true)
        #expect(e.warnings("colors.background").first?.contains(e.label("colors.muted")) == true)
        #expect(e.warnings("layout.zebra").isEmpty)
        // A warning on no key: under the header.
        #expect(e.generalWarnings == ["unknown key `layout.foo`"])
    }

    @Test func theSearchAndTheModifiedValues() async {
        let (e, _) = await loaded()
        e.search = "row height"
        #expect(e.rows(.list) == ["layout.row_height"])
        e.search = "row_height"
        #expect(e.rows(.list) == ["layout.row_height"])
        e.search = ""
        e.onlyModified = true
        #expect(e.rows(.list) == ["layout.row_height"])
        #expect(e.rows(.menus).isEmpty)
        #expect(e.rows(.colors) == ["colors.background"])
    }

    @Test func createSelectsTheNewThemeWithoutApplyingIt() async {
        let (e, fake) = await loaded()
        #expect(e.freeName("Sépia") == "Sépia 2")
        #expect(e.nameTaken("sepia") && e.nameTaken("CLEAN") && !e.nameTaken("Night"))
        #expect(e.nameTaken("Sépia", except: "sepia") == false)
        await e.create("Night", extends: "clean")
        #expect(e.selected == "night" && e.current == "sepia")
        #expect(e.selectedEntry?.parent == "clean")
        // Duplicating a built-in theme is "New from" it.
        await e.select("regular")
        await e.duplicate("Copy")
        #expect(fake.writesDone.suffix(1) == ["create copy"])
        #expect(e.selectedEntry?.parent == "regular")
    }

    @Test func deleteIsRefusedForAThemeOthersExtend() async {
        let (e, fake) = await loaded()
        await e.create("Night", extends: "sepia")
        await e.select("sepia")
        #expect(e.children.map(\.name) == ["night"])
        #expect(await e.delete() == false)
        #expect(e.error != nil)
        await e.select("night")
        #expect(await e.delete())
        #expect(fake.writesDone.last == "delete night")
        #expect(e.selected == "sepia")
    }

    @Test func themesChangedReadsTheThemeShownAgain() async {
        let (e, fake) = await loaded()
        // Written by hand meanwhile: the core says sepia changed.
        _ = fake.answer("theme_set", ["name": "sepia", "values": [["key": "layout.zebra", "value": true]]])
        #expect(!e.isOwn("layout.zebra"))
        await e.themesChanged(["sepia"])
        #expect(e.isOwn("layout.zebra"))
        // Another theme's change leaves it be; a theme gone leaves the
        // selection on the theme in effect.
        await e.create("Night", extends: "clean")
        _ = fake.answer("theme_delete", ["name": "night"])
        await e.themesChanged(["night"])
        #expect(e.selected == "sepia")
    }

    @Test func useWritesTheChoiceAndAppliesIt() async {
        let fake = FakeThemes()
        var applied: [String] = []
        let e = ThemeEditor(client: fake.core) { applied.append($0.name) }
        await e.load()
        await e.select("clean")
        await e.use()
        #expect(e.current == "clean" && fake.selected == "clean")
        #expect(applied == ["clean"])
    }
}
