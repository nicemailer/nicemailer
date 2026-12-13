import AppKit
import Foundation
import Observation

/// One color palette entry returned by `palette_list` (`nm_api::PaletteEntry`).
///
/// Swift note: `Identifiable` lets SwiftUI `ForEach` identify each card or row
/// by its stable file-stem `name` without extra indices.
struct PaletteEntry: Decodable, Equatable, Identifiable {
    let name: String
    /// Human-readable name (`"Catppuccin"`, `"Tokyo Night"`, …).
    let displayName: String
    /// `"builtin"` or `"user"`.
    let origin: String
    /// Full path on disk for user palettes; `nil` for built-in palettes.
    let file: String?
    /// Six swatch specs (`#RRGGBB` or `system.<name>`) for Light appearance:
    /// background, sidebar, text, accent, selection, unread.
    let previewLight: [String]
    /// Six swatch specs (`#RRGGBB` or `system.<name>`) for Dark appearance.
    let previewDark: [String]
    /// Complete resolved `[colors]` table of this palette (`nil` for a refused
    /// palette file or an older core), used for instant live preview in `v` `p`.
    let colors: ThemeColors?
    /// Refusal reason when a user `.toml` file in `palettes/` is invalid.
    let error: KeymapProblem?

    var id: String { name }
    var builtin: Bool { origin == "builtin" }
    var shownName: String { displayName.isEmpty ? name : displayName }

    /// Preview swatches for the given appearance (`dark == true` → dark swatches).
    func preview(dark: Bool) -> [String] {
        dark ? previewDark : previewLight
    }
}

/// Result of `palette_list` (`nm_api::PaletteListView`).
struct PaletteListView: Decodable, Equatable {
    let path: String
    let palettes: [PaletteEntry]
}

/// Model backing the Show menu's Color Palette picker (`v` `p`):
/// lists palettes via `palette_list` and applies a choice via
/// `config_set_palette` (which writes the active user theme file, or
/// `ui.palette` in `config.toml` when the active theme is built in).
@MainActor
@Observable
final class PaletteChooser {
    private(set) var palettes: [PaletteEntry] = []
    /// Path of the user `palettes/` directory next to `config.toml`.
    private(set) var path = ""
    /// Last error returned by the core.
    private(set) var error: String?
    private(set) var loaded = false

    private let client: any CoreCalling

    init(client: any CoreCalling) {
        self.client = client
    }

    /// Natural built-in palette name for a theme that has no explicit `palette`
    /// set yet (used when `⌘↩` changes only one appearance on a theme with no
    /// palette so the untouched appearance keeps its look).
    static func defaultPalette(for theme: ThemeView) -> String {
        switch theme.chain.last ?? theme.name {
        case "geek": "geek"
        case "regular": "macos"
        default: "clean"
        }
    }

    func load() async {
        do {
            let list: PaletteListView = try await client.call("palette_list", [:])
            palettes = list.palettes
            path = list.path
            loaded = true
            error = nil
        } catch {
            self.error = AccountSetup.message(error)
        }
    }

    /// Applies `(light, dark)` to the active theme, or resets to the theme's
    /// default colors when both are `nil`.
    func choose(light: String?, dark: String?, apply: (ThemeView) -> Void) async {
        error = nil
        var params: [String: Any] = [:]
        if let light { params["light"] = light }
        if let dark { params["dark"] = dark }
        do {
            let view: ThemeView = try await client.call("config_set_palette", params)
            apply(view)
        } catch {
            self.error = AccountSetup.message(error)
        }
    }
}
