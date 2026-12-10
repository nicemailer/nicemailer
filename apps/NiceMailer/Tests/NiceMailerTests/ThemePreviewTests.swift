import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The preview of Settings > Appearance (`themes.md`, section 12.7): the
/// window's own views on invented mails, drawn in the theme being edited.
@MainActor
struct ThemePreviewTests {
    @Test func theInventedMailsLoadWithoutAnError() async {
        let r = ThemePreviewRenderer()
        await r.load(like: AppModel())
        #expect(r.model.threads.count == 4)
        #expect(r.model.openThread?.id == 1)
        #expect(r.model.marked == [3])
        #expect(r.model.lastError == nil, "\(r.model.lastError ?? "")")
        #expect(r.model.flash == nil, "\(r.model.flash ?? "")")
    }
}

extension ThemePreviewTests {
    /// The theme drawn is in effect only while it draws: the app's theme,
    /// its colors and its fonts are back as soon as the drawing is done.
    @Test func aThemeIsInEffectOnlyWhileItDraws() {
        let minimal = ThemeStore.builtins["minimal"]!
        let before = Look.theme
        let inside = ThemeStore.drawing(minimal) { (Look.theme.name, ThemeStore.active.name) }
        #expect(inside == ("minimal", "minimal"))
        #expect(ThemeStore.drawingTheme == nil)
        #expect(Look.theme == before)
        #expect(ThemeStore.active.name != "minimal" || before.name == "minimal")
    }

    /// The window and the menu are drawn, each at its size, without
    /// touching the app's theme. One theme, one appearance: each drawing
    /// holds the main actor for a while, which the tests that count time
    /// on it (`RefreshPacingTests`, `ReadingTests`) feel when run beside
    /// many; the UI scenarios draw every theme, light and dark.
    @Test func theWindowAndTheMenuAreDrawn() async throws {
        let r = ThemePreviewRenderer()
        await r.load(like: AppModel())
        let revision = ThemeStore.shared.revision
        let theme = try #require(ThemeStore.builtins["minimal"])
        let dark = NSAppearance(named: .darkAqua)
        let window = try #require(r.window(theme, appearance: dark))
        #expect(window.size == ThemePreviewRenderer.windowSize)
        let menu = try #require(r.menu(theme, appearance: dark))
        #expect(menu.size.width > 50 && menu.size.height > 50)
        #expect(ThemeStore.shared.revision == revision)
        // The preview's own model follows the theme it drew.
        #expect(r.model.theme.current.name == "minimal")
    }
}

/// The theme the preview draws: the selected theme's values with those
/// not written yet (`ThemeEditor.previewTheme`).
@MainActor
struct ThemeEditorPreviewTests {
    @Test func theStepsOfADragAreDrawnBeforeTheyAreWritten() async throws {
        let fake = FakeThemes()
        let e = ThemeEditor(client: fake.core)
        await e.load()
        #expect(e.previewTheme?.layout.rowHeight == 32)
        e.preview("layout.row_height", .number(41))
        #expect(e.previewTheme?.layout.rowHeight == 41)
        #expect(fake.writesDone.isEmpty)
        // A color of the color panel, one color: both halves.
        e.colorPanelChanged("colors.background", .color(.same("#102030")))
        let background = try #require(e.previewTheme?.colors.background)
        #expect(background.hex(dark: false).uppercased() == "#102030")
        #expect(background.hex(dark: true).uppercased() == "#102030")
    }

    /// "Light and dark" with both halves equal reads back from the core as
    /// one color: the row keeps the form chosen for the session.
    @Test func aColorTurnedIntoLightAndDarkKeepsItsForm() async {
        let fake = FakeThemes()
        let e = ThemeEditor(client: fake.core)
        await e.load()
        await e.set("colors.muted", .color(.pair(light: "#777777", dark: "#777777")))
        #expect(e.theme?.values["colors.muted"] == .color(.same("#777777")))
        #expect(e.value("colors.muted") == .color(.pair(light: "#777777", dark: "#777777")))
        // Read again after its file changed: still light and dark.
        await e.themesChanged(["sepia"])
        #expect(e.value("colors.muted")?.color?.form == .pair)
        // Turned back into one color, or another theme shown: one color.
        await e.set("colors.muted", .color(.same("#777777")))
        #expect(e.value("colors.muted") == .color(.same("#777777")))
    }

    @Test func theJSONOfATheme() throws {
        let json = ThemeJSON.object(["layout": .object(["rowHeight": .number(30), "zebra": .bool(true)])])
        let set = json.setting("layout", "row_height", to: .number(41))
        #expect(set["layout"]?["row_height"] == .number(41))
        #expect(set.setting("colors", "text", to: ThemeJSON(.color(.same("#000000"))))["colors"]?["text"]
                == .object(["light": .string("#000000"), "dark": .string("#000000")]))
        let data = try JSONEncoder().encode(set)
        #expect(String(decoding: data, as: UTF8.self).contains("\"rowHeight\":41"))
        #expect(try JSONDecoder().decode(ThemeJSON.self, from: data) == set)
    }
}
