import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// Unit tests for color palettes: mixed system/hex color resolution,
/// `PaletteChooser`, the `v` `p` picker in `InterfaceController`, and palette
/// selection + undo/redo in `ThemeEditor`.
struct PaletteColorTests {
    @Test func mixedSystemAndHexPairResolvesBothAppearances() {
        let color = ThemeColor.pair(light: "system.text_background", dark: "#282A36")
        let light = NSAppearance(named: .aqua)!
        let dark = NSAppearance(named: .darkAqua)!

        let darkResolved = color.resolved(for: dark).usingColorSpace(.sRGB)
        #expect(color.hex(dark: true) == "#282a36")
        #expect(darkResolved != nil)
        // Light resolves a macOS system color to a concrete #rrggbb hex string
        // rather than falling back to magenta or returning "system.*".
        let lightHex = color.hex(dark: false)
        #expect(lightHex.hasPrefix("#") && lightHex.count >= 7)
        #expect(color.resolved(for: light) != .magenta)
    }
}

@MainActor
struct PalettePickerTests {
    let model: AppModel
    let controller: InterfaceController
    let core: FakeCore
    private var currentPalette: [String: String]? = nil

    nonisolated static func sampleColors(bgLight: String, bgDark: String) -> [String: Any] {
        var colors = ThemeTests.themeJSON("clean")["colors"] as? [String: Any] ?? [:]
        colors["background"] = ["light": bgLight, "dark": bgDark]
        return colors
    }

    nonisolated static let samplePalettes: [[String: Any]] = [
        [
            "name": "catppuccin",
            "display_name": "Catppuccin",
            "origin": "builtin",
            "file": NSNull(),
            "preview_light": ["#EFF1F5", "#E6E9EF", "#4C4F69", "#1856D6", "#DCE0E8", "#1856D6"],
            "preview_dark": ["#1E1E2E", "#181825", "#CDD6F4", "#89B4FA", "#313244", "#89B4FA"],
            "colors": sampleColors(bgLight: "#EFF1F5", bgDark: "#1E1E2E"),
            "error": NSNull(),
        ],
        [
            "name": "dracula",
            "display_name": "Dracula",
            "origin": "builtin",
            "file": NSNull(),
            "preview_light": ["#F8F8F2", "#EFEFE8", "#282A36", "#6A3CB8", "#E2DFEE", "#6A3CB8"],
            "preview_dark": ["#282A36", "#21222C", "#F8F8F2", "#BD93F9", "#44475A", "#BD93F9"],
            "colors": sampleColors(bgLight: "#F8F8F2", bgDark: "#282A36"),
            "error": NSNull(),
        ],
        [
            "name": "broken",
            "display_name": "broken",
            "origin": "user",
            "file": "/tmp/nm/palettes/broken.toml",
            "preview_light": [],
            "preview_dark": [],
            "colors": NSNull(),
            "error": ["file": "palettes/broken.toml", "line": 3, "key": "colors.text", "message": "missing key"],
        ],
    ]

    init() async {
        let box = Box()
        model = AppModel()
        core = FakeCore { method, params in
            switch method {
            case "theme_get":
                var t = ThemeTests.themeJSON("clean")
                if let p = box.palette {
                    t["palette"] = p
                    t["palette_origin"] = "config"
                }
                return t
            case "palette_list":
                return ["path": "/tmp/nm/palettes", "palettes": Self.samplePalettes]
            case "config_set_palette":
                if let l = params["light"] as? String, let d = params["dark"] as? String {
                    box.palette = ["light": l, "dark": d]
                } else {
                    box.palette = nil
                }
                var t = ThemeTests.themeJSON("clean")
                if let p = box.palette {
                    t["palette"] = p
                    t["palette_origin"] = "config"
                }
                return t
            default:
                return Fixture.answer(method, params)
            }
        }
        model.theme = ThemeStore()
        controller = InterfaceController(model: model, defaults: TestDefaults.make(), textSize: TextSize())
        await model.attach(core)
    }

    private final class Box: @unchecked Sendable {
        var palette: [String: String]? = nil
    }

    @Test func showMenuOffersPaletteOnKeyP() {
        let row = controller.menuEntries(.view).first { $0.key == "p" }
        #expect(row?.label == ThreadFilter.capitalizedFirst(L("palette…")))
        #expect(KeyAction.viewChoosePalette.viewBlock == KeyAction.viewChooseTheme.viewBlock)
    }

    @Test func pickingPaletteAppliesBothAndResetsViaThemeDefault() async {
        controller.menuEntries(.view).first { $0.key == "p" }?.action()
        #expect(controller.overlay == .picker(.palettes))
        #expect(await eventually { controller.pickerEntries(.palettes).count == 4 })
        let rows = controller.pickerEntries(.palettes)
        #expect(rows[0].label == "Catppuccin")
        #expect(rows[0].swatches?.count == 6)
        #expect(rows[3].label == L("Edit Themes…"))

        // Choose Catppuccin (Light & Dark).
        controller.clickPicker(.palettes, 0)
        #expect(controller.overlay == .none)
        #expect(await eventually { model.theme.current.palette == ThemePaletteRef(light: "catppuccin", dark: "catppuccin") })
        let call = core.calls("config_set_palette").last
        #expect(call?["light"] as? String == "catppuccin")
        #expect(call?["dark"] as? String == "catppuccin")

        // Reopen: "Theme default" reset row appears at index 0.
        controller.openPicker(.palettes)
        #expect(await eventually { controller.pickerEntries(.palettes).count == 5 })
        #expect(controller.pickerEntries(.palettes)[0].label == L("Theme default"))
        controller.clickPicker(.palettes, 0)
        #expect(await eventually { model.theme.current.palette == nil })
    }

    @Test func commandActionChangesOnlyCurrentAppearance() async {
        controller.openPicker(.palettes)
        #expect(await eventually { controller.pickerEntries(.palettes).count == 4 })
        let dracula = controller.pickerEntries(.palettes)[1]
        dracula.commandAction?()
        #expect(await eventually { model.theme.current.palette != nil })
        let isDark = NSApplication.shared.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let expected = isDark
            ? ThemePaletteRef(light: "clean", dark: "dracula")
            : ThemePaletteRef(light: "dracula", dark: "clean")
        #expect(model.theme.current.palette == expected)
    }

    @Test func refusedPaletteFlashesErrorWithoutCallingCore() async {
        controller.openPicker(.palettes)
        #expect(await eventually { controller.pickerEntries(.palettes).count == 4 })
        controller.clickPicker(.palettes, 2)
        #expect(model.flash?.contains("broken") == true)
        #expect(core.calls("config_set_palette").isEmpty)
    }

    @Test func navigatingLivePreviewsPaletteAndClosingRestoresOriginalColors() async {
        let originalBg = model.theme.current.colors.background
        controller.openPicker(.palettes)
        #expect(await eventually { controller.pickerEntries(.palettes).count == 4 })
        // Opening does not alter the theme before the user moves.
        #expect(model.theme.current.colors.background == originalBg)
        #expect(core.calls("config_set_palette").isEmpty)

        // Moving to Dracula previews its colors immediately without calling the core.
        controller.pickerIndex = 1
        #expect(model.theme.current.colors.background.hex(dark: true) == "#282a36")
        #expect(core.calls("config_set_palette").isEmpty)

        // Moving to a refused row or "Edit Themes…" restores original colors.
        controller.pickerIndex = 2
        #expect(model.theme.current.colors.background == originalBg)
        controller.pickerIndex = 1
        #expect(model.theme.current.colors.background.hex(dark: true) == "#282a36")

        // Cancelling (Escape / closing overlay) restores original colors cleanly.
        controller.overlay = .none
        #expect(model.theme.current.colors.background == originalBg)
        #expect(core.calls("config_set_palette").isEmpty)
    }
}

@MainActor
struct ThemeEditorPaletteTests {
    private final class FakePaletteThemes: @unchecked Sendable {
        var palette: [String: String]? = nil
        var ownColors: [String: Any] = ["colors.background": "#F6F0E4"]

        lazy var core = FakeCore { [unowned self] method, params in
            switch method {
            case "theme_catalog":
                return ThemeEditorTests.catalogJSON
            case "theme_list":
                return [
                    "path": "/tmp/nm/themes",
                    "selected": "studio",
                    "themes": [
                        ["name": "clean", "display_name": "Clean", "origin": "builtin", "parent": NSNull(), "error": NSNull()],
                        ["name": "studio", "display_name": "Studio", "origin": "user", "file": "/tmp/nm/themes/studio.toml", "parent": "clean", "error": NSNull()],
                    ],
                ]
            case "palette_list":
                return ["path": "/tmp/nm/palettes", "palettes": PalettePickerTests.samplePalettes]
            case "theme_get":
                return theme(params["name"] as? String ?? "studio")
            case "theme_set_palette":
                if let l = params["light"] as? String, let d = params["dark"] as? String {
                    palette = ["light": l, "dark": d]
                } else {
                    palette = nil
                }
                // Changing palette resets manual [colors] overrides.
                ownColors.removeAll()
                return theme("studio")
            case "theme_set":
                for v in params["values"] as? [[String: Any]] ?? [] {
                    if let k = v["key"] as? String { ownColors[k] = v["value"] }
                }
                return theme("studio")
            default:
                return Fixture.answer(method, params)
            }
        }

        private func theme(_ name: String) -> [String: Any] {
            var t = ThemeTests.themeJSON("clean")
            t["name"] = name
            t["display_name"] = name == "studio" ? "Studio" : "Clean"
            var origins = Dictionary(uniqueKeysWithValues: ThemeEditorTests.catalog.keys.map { ($0.key, "clean") })
            if name == "studio" {
                t["parent"] = "clean"
                if let p = palette {
                    t["palette"] = p
                    t["palette_origin"] = "studio"
                    let tag = p["light"] == p["dark"] ? "palette:\(p["light"]!)" : "palette:\(p["light"]!)/\(p["dark"]!)"
                    for k in ThemeSection.colors.keys { origins[k] = tag }
                }
                var colors = t["colors"] as? [String: Any] ?? [:]
                for (k, v) in ownColors {
                    origins[k] = "studio"
                    let field = String(k.dropFirst("colors.".count))
                    if let s = v as? String {
                        colors[field] = ["light": s, "dark": s]
                    } else {
                        colors[field] = v
                    }
                }
                t["colors"] = colors
            }
            t["origins"] = origins
            return t
        }
    }

    @Test func setPaletteResetsCustomColorsAndUndoRestoresEverything() async {
        let fake = FakePaletteThemes()
        let editor = ThemeEditor(client: fake.core)
        await editor.load(select: "studio")

        #expect(editor.palettes.count == 3)
        #expect(editor.ownCount(.colors) == 1)
        #expect(editor.theme?.palette == nil)

        // Assigning a split palette resets the manual colors.accent override.
        await editor.setPalette(light: "catppuccin", dark: "dracula")
        #expect(editor.theme?.palette == ThemePaletteRef(light: "catppuccin", dark: "dracula"))
        #expect(editor.ownCount(.colors) == 0)
        #expect(editor.originDisplayName("palette:catppuccin/dracula") == L("Palette %1$@ / %2$@", "Catppuccin", "Dracula"))
        #expect(editor.undoStack.count == 1)

        // Undo restores both the previous palette (nil) AND the custom colors.accent override.
        await editor.undo()
        #expect(editor.theme?.palette == nil)
        #expect(editor.ownCount(.colors) == 1)
        #expect(editor.redoStack.count == 1)

        // Redo re-applies the split palette and clears custom colors again.
        await editor.redo()
        #expect(editor.theme?.palette == ThemePaletteRef(light: "catppuccin", dark: "dracula"))
        #expect(editor.ownCount(.colors) == 0)
    }
}
