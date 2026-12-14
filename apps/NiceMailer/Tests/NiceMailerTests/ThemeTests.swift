import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The themes in the app (`docs/themes.md`): the built-in ones embedded,
/// their colors, the theme received from the core and followed.
@MainActor
struct ThemeTests {
    /// The built-in theme `name` as the core sends it, editable: the JSON
    /// the app embeds.
    nonisolated static func themeJSON(_ name: String) -> [String: Any] {
        let url = AppResources.bundle.url(forResource: "themes-builtin", withExtension: "json")!
        let all = try! JSONSerialization.jsonObject(with: Data(contentsOf: url)) as! [String: Any]
        return all[name] as! [String: Any]
    }

    @Test func theBuiltInThemesAreEmbedded() {
        #expect(Set(ThemeStore.builtins.keys) == ["geek", "clean", "regular", "minimal"])
        #expect(ThemeStore.builtins["regular"]?.window.barType == "toolbar")
        #expect(ThemeStore.builtins["clean"]?.motion.sidebarMs == 120)
        #expect(ThemeStore.builtins["geek"]?.layout.rowHeight == 20)
    }

    /// The default theme the app names (the parent of a theme without
    /// `extends`, in the theme chooser) is the core's `DEFAULT_THEME`, read
    /// in its source (`themes.md`, "The default theme"): changing one
    /// without the other fails here.
    @Test func theDefaultThemeIsTheCoresOne() throws {
        // Tests/NiceMailerTests/ThemeTests.swift → the root of the repository.
        let repo = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let catalog = try String(contentsOf: repo.appendingPathComponent("crates/nm-engine/src/theme/catalog.rs"), encoding: .utf8)
        #expect(catalog.contains("pub const DEFAULT_THEME: &str = \"\(ThemeStore.defaultName)\";"))
        #expect(ThemeStore.defaultName == "clean")
    }

    /// minimal is clean in the font of geek, with a smaller bar that
    /// reminds the keys, a wider text, no animation and mails as text
    /// (`themes.md`, "Thème minimal").
    @Test func minimalIsCleanWithItsOwnSettings() {
        let minimal = ThemeStore.builtins["minimal"]!
        let clean = ThemeStore.builtins["clean"]!
        #expect(minimal.window.titleBar == "merged")
        #expect(minimal.window.barSize == "small")
        #expect(Look.barScale(minimal) == 0.85)
        #expect(minimal.window.barHeight == 30)
        #expect(minimal.window.keyHints)
        #expect(minimal.fonts.interface == "iA Writer Mono V")
        #expect(minimal.fonts.reading == "iA Writer Mono V")
        #expect(minimal.layout.readerMaxWidth == 760)
        #expect(minimal.motion.sidebarMs == 0 && minimal.motion.popupMs == 0)
        #expect(minimal.reader.bodyFormat == "text")
        // The rest is clean's: its colors, its list, its rows.
        #expect(minimal.colors == clean.colors)
        #expect(minimal.window.listLayout == clean.window.listLayout)
        #expect(minimal.layout.rowHeight == clean.layout.rowHeight)
        #expect(minimal.layout.readerTitlePadding == clean.layout.readerTitlePadding)
    }

    /// geek draws what it drew before the themes became files: the colors
    /// of its file are those the palette had in its code, but the
    /// secondary text, darkened in November 2026 to reach WCAG AA.
    @Test func geekKeepsThePaletteOfBefore() {
        let c = ThemeStore.builtins["geek"]!.colors
        let pairs: [(ThemeColor, String, String)] = [
            (c.background, "#fafaf8", "#1b1d23"), (c.text, "#24262b", "#c3c6c1"), (c.muted, "#6b6e75", "#868b97"),
            (c.accent, "#8aa581", "#8aa581"), (c.accentText, "#56704e", "#8aa581"), (c.selection, "#d3e0ce", "#33432f"),
            (c.marked, "#f3e3ee", "#3a2e45"), (c.markedBar, "#c2408f", "#e08ac0"), (c.bar, "#ededea", "#24262e"),
            (c.popup, "#ffffff", "#262833"), (c.separator, "#ddddd8", "#30333c"), (c.unread, "#b07d16", "#e6c07b"),
            (c.error, "#c0392b", "#e06c75"), (c.flag, "#d9661c", "#f0883e"),
        ]
        for (color, light, dark) in pairs {
            #expect(color.hex(dark: false) == light)
            #expect(color.hex(dark: true) == dark)
        }
    }

    @Test func aPairResolvesPerAppearance() {
        let color = ThemeColor.pair(light: "#FFFFFF", dark: "#00000080")
        let dark = color.resolved(for: NSAppearance(named: .darkAqua)!)
        #expect(dark.alphaComponent < 0.51 && dark.alphaComponent > 0.49)
        #expect(color.resolved(for: NSAppearance(named: .aqua)!).redComponent == 1)
        #expect(NSColor(hex: "red") == nil && NSColor(hex: "#12345") == nil)
    }

    /// A color of the system is resolved in each appearance: a web page
    /// receives it as a plain hexadecimal value.
    @Test func aColorOfTheSystemFollowsTheAppearance() {
        let label = ThemeColor.system("label")
        #expect(label.hex(dark: false) != label.hex(dark: true))
        #expect(label.hex(dark: false).hasPrefix("#"))
        for name in ["accent", "secondary_label", "separator", "text_background", "orange", "alternating_content_background"] {
            #expect(ThemeColor.systemColor(name) != .magenta, "\(name)")
        }
    }

    /// The theme of the core is applied, the window rebuilt with it, and a
    /// refused file said; an equal theme changes nothing.
    @Test func theThemeOfTheCoreIsAppliedAndFollowed() async {
        final class Box { var theme = ThemeTests.themeJSON("clean") }
        let box = Box()
        let core = FakeCore { method, params in
            method == "theme_get" ? box.theme : Fixture.answer(method, params)
        }
        let model = AppModel()
        model.theme = ThemeStore()
        #expect(model.theme.current.name == "geek", "geek until the core answers")
        await model.attach(core)
        #expect(model.theme.current.name == "clean")
        let revision = model.theme.revision
        #expect(model.themeProblem == nil)

        // Another theme, with a refused file: applied, and the problem said.
        var regular = ThemeTests.themeJSON("regular")
        regular["error"] = ["file": "themes/regular.toml", "line": 3, "key": "layout.row_height", "message": "must be from 14 to 48"]
        // A first event places the stream (a gap for the model, which
        // reads its settings again), then `ThemeChanged` in order.
        model.handle(CoreClient.Event(method: "FolderChanged", epoch: "e_test", seq: 1, params: [:]))
        #expect(await eventually { model.theme.revision == revision })
        box.theme = regular
        model.handle(CoreClient.Event(method: "ThemeChanged", epoch: "e_test", seq: 2, params: [:]))
        #expect(await eventually { model.theme.current.name == "regular" })
        #expect(model.theme.revision == revision + 1)
        #expect(model.themeProblem?.text.contains("themes/regular.toml") == true)

        // The same theme again: no rebuild.
        await model.loadTheme()
        #expect(model.theme.revision == revision + 1)
    }

    /// The title bar: as the theme says, unless `ui.title_bar` is written
    /// in `config.toml` (`themes.md`, section 9).
    @Test func theTitleBarFollowsTheThemeUnlessConfigSaysIt() async {
        final class Box { var titleBar: Any = NSNull() }
        let box = Box()
        var hidden = ThemeTests.themeJSON("geek")
        var window = hidden["window"] as! [String: Any]
        window["title_bar"] = "hidden"
        hidden["window"] = window
        let core = FakeCore { method, params in
            switch method {
            case "theme_get": return hidden
            case "config_status": return ["ui": ["title_bar": box.titleBar]]
            default: return Fixture.answer(method, params)
            }
        }
        let model = AppModel()
        model.theme = ThemeStore()
        #expect(!model.titleBarHidden)
        await model.attach(core)
        #expect(model.titleBarHidden, "the theme hides it")
        box.titleBar = "shown"
        await model.loadUISettings()
        #expect(!model.titleBarHidden, "written in config.toml, it wins")
    }

    /// Events were missed (a gap in the stream): the theme is read again,
    /// a `ThemeChanged` may have been among them.
    @Test func aGapReadsTheThemeAgain() async {
        final class Box { var theme = ThemeTests.themeJSON("geek") }
        let box = Box()
        let core = FakeCore { method, params in
            method == "theme_get" ? box.theme : Fixture.answer(method, params)
        }
        let model = AppModel()
        model.theme = ThemeStore()
        await model.attach(core)
        box.theme = ThemeTests.themeJSON("clean")
        model.handle(CoreClient.Event(method: "FolderChanged", epoch: "e_test", seq: 7, params: [:]))
        #expect(await eventually { model.theme.current.name == "clean" })
    }

    /// A store of a test leaves the colors of the app alone: the tests run
    /// in parallel, and the palette is shared.
    @Test func aStoreOfATestDoesNotDriveThePalette() {
        let before = Palette.hex(\.background, dark: false)
        let store = ThemeStore()
        store.apply(ThemeStore.builtins["clean"]!)
        #expect(store.current.name == "clean")
        #expect(Palette.hex(\.background, dark: false) == before)
    }
}

/// The Appearance tab of the Preferences (`themes.md`, section 9): the
/// themes listed by the core, the choice written by it.
@MainActor
struct ThemeChooserTests {
    static func list(selected: String) -> [String: Any] {
        [
            "path": "/tmp/nm/themes", "selected": selected,
            "themes": [
                ["name": "geek", "origin": "builtin", "parent": NSNull(), "error": NSNull()],
                ["name": "clean", "display_name": "Clean", "origin": "builtin", "parent": NSNull(), "error": NSNull()],
                ["name": "regular", "origin": "builtin", "parent": NSNull(), "error": NSNull()],
                ["name": "minimal", "origin": "builtin", "parent": NSNull(), "error": NSNull()],
                ["name": "sepia", "origin": "user", "parent": "clean", "error": NSNull()],
                ["name": "broken", "origin": "user", "parent": NSNull(),
                 "error": ["file": "themes/broken.toml", "line": 2, "key": "layout.zebra", "message": "expected true or false"]],
            ],
        ]
    }

    @Test func theThemesAreListedAndOneIsChosen() async {
        final class Calls { var set: [String] = [] }
        let calls = Calls()
        let core = FakeCore { method, params in
            switch method {
            case "theme_list": return ThemeChooserTests.list(selected: "geek")
            case "config_set_theme":
                calls.set.append(params["name"] as? String ?? "")
                return ThemeTests.themeJSON("clean")
            default: return Fixture.answer(method, params)
            }
        }
        let chooser = ThemeChooser(client: core)
        await chooser.load()
        #expect(chooser.themes.map(\.name) == ["geek", "clean", "regular", "minimal", "sepia", "broken"])
        #expect(chooser.selected == "geek")
        #expect(chooser.detail(chooser.themes[1]) == L("Built in"))
        #expect(chooser.detail(chooser.themes[3]) == L("Built in"))
        #expect(chooser.detail(chooser.themes[4]) == L("Extends %@", "Clean"))

        // The theme the core answers is applied at once.
        let store = ThemeStore()
        await chooser.choose("clean") { store.apply($0) }
        #expect(calls.set == ["clean"])
        #expect(chooser.selected == "clean")
        #expect(store.current.name == "clean")

        // The one chosen already, or a refused one: nothing asked.
        await chooser.choose("clean") { store.apply($0) }
        await chooser.choose("broken") { store.apply($0) }
        #expect(calls.set == ["clean"])
    }

    @Test func aRefusalIsSaid() async {
        let core = FakeCore { method, params in
            switch method {
            case "theme_list": return ThemeChooserTests.list(selected: "geek")
            case "config_set_theme":
                return CoreClient.RPCError(code: -32602, message: "config.toml was not changed: refused",
                                           data: ["reason": "config_not_written", "detail": "refused"])
            default: return Fixture.answer(method, params)
            }
        }
        let chooser = ThemeChooser(client: core)
        await chooser.load()
        await chooser.choose("regular") { _ in }
        #expect(chooser.selected == "geek")
        #expect(chooser.error == L("config.toml was not changed: %@", "refused"))
    }
}

/// The order of the blocks of the status bar and the toolbar
/// (`window.blocks`, `themes.md`, section 6.1).
struct StatusLayoutTests {
    let geek = ["account", "folder", "attributes", "|", "view", "|", "move", "save", "ai", "->", "help"]

    @Test func everythingShownIsTheThemesOrder() {
        #expect(StatusLayout.items(geek) { _ in true } == geek)
    }

    @Test func aGapStaysOnlyBetweenTwoBlocksShown() {
        // In Quarantine, m and s go: the gap after `v` now leads to the AI.
        #expect(StatusLayout.items(geek) { !["move", "save"].contains($0) }
                == ["account", "folder", "attributes", "|", "view", "|", "ai", "->", "help"])
        // A screen (contacts): no attributes nor menus of the mail, no gap.
        #expect(StatusLayout.items(geek) { ["folder", "help"].contains($0) }
                == ["folder", "->", "help"])
        // Gaps at the start, doubled, or before the spring: dropped.
        #expect(StatusLayout.items(["|", "view", "|", "|", "move", "|", "->", "|", "help"]) { _ in true }
                == ["view", "|", "move", "->", "help"])
    }

    @Test func theMessagesAlwaysHaveTheirPlace() {
        // Without a spring, one at the end: what the app says always shows.
        #expect(StatusLayout.items(["help", "move"]) { _ in true } == ["help", "move", "->"])
        #expect(StatusLayout.items([]) { _ in true } == ["->"])
        // Two springs: the first.
        #expect(StatusLayout.items(["view", "->", "move", "->", "help"]) { _ in true } == ["view", "->", "move", "help"])
        // A theme's own order.
        #expect(StatusLayout.items(["help", "->", "ai", "folder"]) { _ in true } == ["help", "->", "ai", "folder"])
    }
}

/// How the status bar fits a narrow window (`BarFit`, `themes.md`,
/// "Narrow windows"): the bar is drawn in the first fit that holds, so
/// their order is the order in which it gives things up.
struct BarFitTests {
    @Test func theFitsGiveUpTheGapsBeforeTheNames() {
        #expect(BarFit.allCases == [.full, .tight, .icons])
        // Whole: wide gaps and the names of the actions.
        #expect(BarFit.full.wideGaps && BarFit.full.labels)
        // Then the gaps narrow, the names stay.
        #expect(!BarFit.tight.wideGaps && BarFit.tight.labels)
        // Last, the actions by their icon alone.
        #expect(!BarFit.icons.wideGaps && !BarFit.icons.labels)
    }

    @Test func theFitIsNamedForTheUIScripts() {
        #expect(BarFit.allCases.map(\.rawValue) == ["full", "tight", "icons"])
    }
}

/// How the toolbar of regular (`ToolbarLayout`, `themes.md`, section 6.1)
/// groups its blocks: navigation (`account`, `attributes`, `view`) on the left
/// right after the folder selector, actions (`move`, `save`, `ai`) on the
/// right, and `?` at the far right end.
struct ToolbarLayoutTests {
    let regular = ["account", "folder", "attributes", "|", "view", "|", "move", "save", "ai", "->", "help"]

    @Test func splitsNavigationLeftActionsRightAndHelpLast() {
        let s = ToolbarLayout.split(regular) { _ in true }
        #expect(s.left == ["account", "attributes", "view"])
        #expect(s.right == ["move", "save", "ai"])
        #expect(s.help)
    }

    @Test func inQuarantineMoveAndSaveLeaveAndAIStaysOnTheRight() {
        let s = ToolbarLayout.split(regular) { !["move", "save"].contains($0) }
        #expect(s.left == ["account", "attributes", "view"])
        #expect(s.right == ["ai"])
        #expect(s.help)
    }

    @Test func withASingleAccountAccountIsOmittedFromTheLeft() {
        let s = ToolbarLayout.split(regular) { $0 != "account" }
        #expect(s.left == ["attributes", "view"])
        #expect(s.right == ["move", "save", "ai"])
        #expect(s.help)
    }

    @Test func everyQuarantineTargetHasAnIconOfItsOwn() {
        let roles = ["inbox", "newsletter", "paperwork", "junk", "banned", "deleted"]
        let icons = roles.map(ToolbarLayout.targetIcon(for:))
        #expect(icons.allSatisfy { !$0.isEmpty })
        #expect(Set(icons).count == roles.count)
        #expect(ToolbarLayout.targetIcon(for: "other") == "folder")
    }

    @Test func titleSlotWidthIsConstantAndCoversEveryGotoTitle() {
        let titles = ToolbarLayout.gotoTitles(names: .english)
        // Includes workflow folders, virtual folders and non-folder panels.
        #expect(titles.contains("Inbox"))
        #expect(titles.contains("Quarantine"))
        #expect(titles.contains("Everything"))
        #expect(titles.contains(L("Contacts")))
        #expect(titles.contains(L("Files")))
        #expect(titles.contains(L("History")))
        // Constant width based on the longest title, clamped to [min, max].
        let w = ToolbarLayout.titleSlotWidth(
            titles: ["Inbox", "Quarantine", "Files"],
            measure: { CGFloat($0.count) * 8 },
            chromeWidth: 26,
            minWidth: 90,
            maxWidth: 190
        )
        #expect(w == 106) // "Quarantine" (10 * 8 = 80) + 26
        // Very short titles respect minWidth; very long custom names cap at maxWidth.
        #expect(ToolbarLayout.titleSlotWidth(titles: ["Hi"], measure: { CGFloat($0.count) * 8 },
                                             chromeWidth: 26, minWidth: 90, maxWidth: 190) == 90)
        #expect(ToolbarLayout.titleSlotWidth(titles: [String(repeating: "a", count: 40)],
                                             measure: { CGFloat($0.count) * 8 },
                                             chromeWidth: 26, minWidth: 90, maxWidth: 190) == 190)
    }
}

/// How the toolbar of regular fits a narrow window (`ToolbarFit`, `themes.md`,
/// "Narrow windows"): either every button with its full label, or every button
/// as its icon alone (never truncated text beside an icon).
struct ToolbarFitTests {
    @Test func fullShowsLabelsAndIconsShowsIconsAlone() {
        #expect(ToolbarFit.allCases == [.full, .icons])
        #expect(ToolbarFit.full.labels)
        #expect(!ToolbarFit.icons.labels)
        #expect(ToolbarFit.allCases.map(\.rawValue) == ["full", "icons"])
    }
}

/// Two-line splitting and dual-message stacking in tall top bars
/// (`StatusMessageLayout`, `Look.twoLineMessages`: `regular` and `clean`).
struct StatusMessageLayoutTests {
    @Test func moveWithDecisionBreaksBeforeNextMailsClause() {
        let fr = "« Votre service Exemple évolue avec vos conseils… » déplacé dans Listes · les prochains mails de no-reply@example.com aussi · z : annuler"
        let splitFr = StatusMessageLayout.lines(fr)
        #expect(splitFr.first == "« Votre service Exemple évolue avec vos conseils… » déplacé dans Listes")
        #expect(splitFr.second == "les prochains mails de no-reply@example.com aussi · z : annuler")

        let en = "“Quarterly invoice summary” moved to Newsletter · next mails of news@example.org too · z: undo"
        let splitEn = StatusMessageLayout.lines(en)
        #expect(splitEn.first == "“Quarterly invoice summary” moved to Newsletter")
        #expect(splitEn.second == "next mails of news@example.org too · z: undo")
    }

    @Test func moveWithDecisionAndFiledMailsKeepsActionOnFirstLine() {
        let msg = "“Monthly report” moved to Paperwork · next mails of billing@example.org too · 4 other mails filed · z: undo"
        let split = StatusMessageLayout.lines(msg)
        #expect(split.first == "“Monthly report” moved to Paperwork")
        #expect(split.second == "next mails of billing@example.org too · 4 other mails filed · z: undo")
    }

    @Test func shortCompoundMessageStaysOnOneLineWhenAlone() {
        let split = StatusMessageLayout.lines("Sending in 5 s · z to cancel")
        #expect(split.first == "Sending in 5 s · z to cancel")
        #expect(split.second == nil)
    }

    @Test func longTwoClauseMessageSplitsAtSeparator() {
        let msg = "AI: Newsletter (↩) · Promotional newsletter with unsubscribe link from example.org"
        let split = StatusMessageLayout.lines(msg)
        #expect(split.first == "AI: Newsletter (↩)")
        #expect(split.second == "Promotional newsletter with unsubscribe link from example.org")
    }

    @Test func singleClauseMessageIsReturnedUnsplit() {
        let msg = "“A long subject without any clause separator” moved to Archive"
        let split = StatusMessageLayout.lines(msg)
        #expect(split.first == msg)
        #expect(split.second == nil)
    }

    @Test func explicitLineCountStacksTwoLinesForLongOrDualMessagesInTallBars() {
        #expect(StatusMessageLayout.explicitLines(message: nil, hasSecondary: false, twoLines: true) == 0)
        #expect(StatusMessageLayout.explicitLines(message: nil, hasSecondary: true, twoLines: true) == 1)
        #expect(StatusMessageLayout.explicitLines(message: "Sending in 5 s · z to cancel", hasSecondary: false, twoLines: true) == 1)
        // Two simultaneous messages (e.g. undo notice + background import): two lines in tall bars.
        #expect(StatusMessageLayout.explicitLines(message: "Sending in 5 s · z to cancel", hasSecondary: true, twoLines: true) == 2)
        // Compact bars (geek, minimal) stay single-line.
        #expect(StatusMessageLayout.explicitLines(message: "Sending in 5 s · z to cancel", hasSecondary: true, twoLines: false) == 1)
        // Long compound message alone splits onto two lines in tall bars only.
        let longMove = "“Invoice” moved to Newsletter · next mails of news@example.org too · z: undo"
        #expect(StatusMessageLayout.explicitLines(message: longMove, hasSecondary: false, twoLines: true) == 2)
        #expect(StatusMessageLayout.explicitLines(message: longMove, hasSecondary: false, twoLines: false) == 1)
    }

    @Test func backgroundSyncYieldsToActionFeedbackAndReturnsOnceCleared() {
        let sync = "perso · Importing Inbox: 300 of 829"
        // Visible when no action feedback is shown.
        #expect(StatusMessageLayout.showsSync(syncLine: sync, message: nil))
        // Hidden while an action feedback message (move, send, undo…) is active.
        #expect(!StatusMessageLayout.showsSync(syncLine: sync, message: "Sending in 5 s · z to cancel"))
        // Not shown when no sync is running.
        #expect(!StatusMessageLayout.showsSync(syncLine: nil, message: nil))
    }
}

/// The size of the bar (`window.bar_size`): a proportion of the text size
/// of the bar, as the three sizes of a Mac toolbar.
@MainActor
struct BarSizeTests {
    /// clean, with `window.bar_size` set to `size`.
    private func theme(_ size: String) -> ThemeView {
        var json = ThemeTests.themeJSON("clean")
        var window = json["window"] as! [String: Any]
        window["bar_size"] = size
        json["window"] = window
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try! decoder.decode(ThemeView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    @Test func theThreeSizesScaleTheBar() {
        #expect(Look.barScale(theme("small")) == 0.85)
        #expect(Look.barScale(theme("medium")) == 1)
        #expect(Look.barScale(theme("large")) == 1.2)
    }

    @Test func theBuiltInThemesKeepTheBarTheyDrew() {
        // minimal has its own, smaller bar (`minimalIsCleanWithItsOwnSettings`).
        for name in ["geek", "clean", "regular"] {
            #expect(ThemeStore.builtins[name]!.window.barSize == "medium", "\(name)")
            #expect(Look.barScale(ThemeStore.builtins[name]!) == 1, "\(name)")
        }
    }
}

/// The unread count of a menu row beside a key on the right
/// (`KeyMenu.detailAsBadge`), and the colors of the highlighted row.
@MainActor
struct MenuBadgeTests {
    @Test func aCountBesideAKeyOnTheRightIsABadge() {
        #expect(KeyMenu.detailAsBadge(keysRight: true, muted: false))
        // An information ("T: and open") stays plain text.
        #expect(!KeyMenu.detailAsBadge(keysRight: true, muted: true))
        // geek: the key first, the count alone at the right end.
        #expect(!KeyMenu.detailAsBadge(keysRight: false, muted: false))
    }

    /// The highlighted row of a menu takes the selection's text color in
    /// a theme whose selection has one (regular), and only that row.
    @Test func onlyTheHighlightedRowOfAStrongSelectionTurnsWhite() {
        #expect(KeyMenu.onAccent(0, highlighted: 0, strongSelection: true))
        #expect(!KeyMenu.onAccent(1, highlighted: 0, strongSelection: true))
        #expect(!KeyMenu.onAccent(0, highlighted: nil, strongSelection: true))
        // geek and clean: a pale highlight, the texts keep their colors.
        #expect(!KeyMenu.onAccent(0, highlighted: 0, strongSelection: false))
        #expect(!Look.strongSelection(ThemeStore.builtins["clean"]!))
        #expect(Look.strongSelection(ThemeStore.builtins["regular"]!))
    }

    /// On a selection of the accent (regular), a text or an icon takes the
    /// selection's text color, whatever its own; a secondary one a little
    /// fainter. Elsewhere, or not selected, it keeps its color.
    @Test func aTextOnTheAccentTurnsToTheSelectionsColor() {
        let white = Palette.selectionText
        #expect(Look.ink(Palette.text, selected: true, faint: false, strong: true) == white)
        #expect(Look.ink(Palette.unread, selected: true, faint: false, strong: true) == white)
        #expect(Look.ink(Palette.muted, selected: true, faint: true, strong: true) == white.opacity(0.8))
        #expect(Look.ink(Palette.muted, selected: false, faint: true, strong: true) == Palette.muted)
        // geek, clean: a pale highlight, the colors stay.
        #expect(Look.ink(Palette.unread, selected: true, faint: false, strong: false) == Palette.unread)
    }

    /// The text of the folder column inside its rounded highlight: the
    /// inset of the highlight and 10 pt more; 8 in geek, as before.
    /// The frames of the messages replace the line under the title.
    @Test func theLineUnderTheTitleGivesWayToTheFrames() {
        let before = ThemeStore.shared.current
        defer { ThemeStore.shared.apply(before) }
        ThemeStore.shared.apply(ThemeStore.builtins["regular"]!)
        #expect(Look.readerTitleLine == .clear)
        #expect(Look.separator != .clear, "the lines between the columns stay")
        ThemeStore.shared.apply(ThemeStore.builtins["geek"]!)
        #expect(Look.readerTitleLine != .clear)
    }

    @Test func theFolderColumnKeepsItsTextInsideTheHighlight() {
        #expect(Look.sidebarTextInset(ThemeStore.builtins["geek"]!) == 8)
        #expect(Look.sidebarTextInset(ThemeStore.builtins["clean"]!) == scaled(18))
        #expect(Look.sidebarTextInset(ThemeStore.builtins["regular"]!) == scaled(18))
    }
}

/// The picker of the themes (`v` `t`): the themes of `theme_list`, the
/// one in effect marked, Return writes the one chosen (`config_set_theme`)
/// and applies it at once.
@MainActor
struct ThemePickerTests {
    let model = AppModel()
    let controller: InterfaceController
    let core: FakeCore

    init() async {
        core = FakeCore { method, params in
            switch method {
            case "theme_list":
                return ["path": "/tmp/themes", "selected": "geek", "themes": [
                    ["name": "geek", "origin": "builtin"],
                    ["name": "clean", "origin": "builtin"],
                    ["name": "regular", "origin": "builtin"],
                    ["name": "broken", "origin": "user", "parent": "clean",
                     "error": ["file": "themes/broken.toml", "line": 2, "key": "layout.row_height",
                               "message": "must be from 14 to 48"]],
                ]] as [String: Any]
            case "config_set_theme":
                return ThemeTests.themeJSON(params["name"] as? String ?? "geek")
            default:
                return Fixture.answer(method, params)
            }
        }
        model.theme = ThemeStore()
        controller = InterfaceController(model: model, defaults: TestDefaults.make(), textSize: TextSize())
        await model.attach(core)
    }

    @Test func theDisplayMenuOffersTheTheme() {
        let row = controller.menuEntries(.view).first { $0.key == "t" }
        #expect(row?.label == ThreadFilter.capitalizedFirst(L("theme…")))
        #expect(row?.key == "t")
    }

    @Test func returnAppliesTheThemeChosen() async {
        controller.menuEntries(.view).first { $0.key == "t" }?.action()
        #expect(controller.overlay == .picker(.themes))
        #expect(await eventually { controller.pickerEntries(.themes).count == 5 })
        let rows = controller.pickerEntries(.themes)
        // The theme in effect marked, the others with what they are, then
        // "Edit Themes…".
        #expect(rows.map(\.key) == ["•", " ", " ", " ", " "])
        #expect(rows[1].detail == L("Built in"))
        // The cursor on it.
        #expect(await eventually { controller.pickerIndex == 0 })
        // Return on clean: written by the core, applied at once.
        controller.clickPicker(.themes, 1)
        #expect(controller.overlay == .none)
        #expect(await eventually { model.theme.current.name == "clean" })
        #expect(core.calls("config_set_theme").first?["name"] as? String == "clean")
    }

    @Test func aRefusedThemeSaysWhyInsteadOfBeingChosen() async {
        controller.menuEntries(.view).first { $0.key == "t" }?.action()
        #expect(await eventually { controller.pickerEntries(.themes).count == 5 })
        let broken = controller.pickerEntries(.themes)[3]
        #expect(broken.detail?.contains("themes/broken.toml") == true)
        controller.clickPicker(.themes, 3)
        #expect(model.flash?.contains("broken") == true)
        #expect(core.calls("config_set_theme").isEmpty)
        #expect(model.theme.current.name == "geek")
    }

    /// The last row, after a gap, opens the Appearance tab of the
    /// Preferences on the theme in effect (`themes.md`, section 12.1).
    @Test func theLastRowOpensTheEditorOfTheThemes() async {
        var opened = 0
        model.openSettingsAction = { opened += 1 }
        controller.menuEntries(.view).first { $0.key == "t" }?.action()
        #expect(await eventually { controller.pickerEntries(.themes).count == 5 })
        let last = controller.pickerEntries(.themes)[4]
        #expect(last.label == L("Edit Themes…"))
        #expect(last.gapBefore)
        controller.clickPicker(.themes, 4)
        #expect(controller.overlay == .none)
        #expect(opened == 1)
        #expect(model.preferencesTab == .appearance)
        #expect(model.appearanceRequest == "geek")
        #expect(core.calls("config_set_theme").isEmpty)
    }
}
