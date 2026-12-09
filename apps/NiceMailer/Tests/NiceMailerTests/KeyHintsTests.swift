import Foundation
import Testing
@testable import NiceMailer

/// The reminder of the keys in the blocks of the bar: the theme's
/// (`window.key_hints`) until the user chooses with `v` `?`
/// (`view.toggle_key_hints`), then remembered in every theme, as the
/// presentation of the list (`raccourcis.md`, `menu.view`).
@MainActor
struct KeyHintsTests {
    func controller(_ theme: String, defaults: UserDefaults = TestDefaults.make()) -> InterfaceController {
        let model = AppModel()
        model.theme = ThemeStore(ThemeStore.builtins[theme]!)
        return InterfaceController(model: model, defaults: defaults, textSize: TextSize())
    }

    @Test func theThemeDecidesUntilTheUserChooses() {
        // geek reminds the keys, clean does not.
        #expect(controller("geek").keyHints)
        #expect(!controller("clean").keyHints)
        let defaults = TestDefaults.make()
        let c = controller("clean", defaults: defaults)
        #expect(c.keyHintsChoice == nil)
        // Another theme, nothing chosen: its value, nothing remembered.
        c.model.theme.apply(ThemeStore.builtins["geek"]!)
        #expect(c.keyHints)
        #expect(defaults.object(forKey: InterfaceController.keyHintsKey) == nil)
    }

    @Test func vQuestionMarkTurnsTheKeysOffThenOn() {
        let defaults = TestDefaults.make()
        let c = controller("geek", defaults: defaults)
        c.perform(.viewToggleKeyHints)
        #expect(!c.keyHints)
        #expect(defaults.object(forKey: InterfaceController.keyHintsKey) as? Bool == false)
        c.perform(.viewToggleKeyHints)
        #expect(c.keyHints)
        #expect(defaults.object(forKey: InterfaceController.keyHintsKey) as? Bool == true)
    }

    @Test func theChoiceHoldsInEveryThemeAndAcrossLaunches() {
        let defaults = TestDefaults.make()
        let c = controller("clean", defaults: defaults)
        // Shown in clean, which hides them…
        c.perform(.viewToggleKeyHints)
        #expect(c.keyHints)
        // …stays shown in regular, which hides them too.
        c.model.theme.apply(ThemeStore.builtins["regular"]!)
        c.applyThemeLayout()
        #expect(c.keyHints)
        // Hidden in geek, which shows them: a new window finds them hidden.
        c.model.theme.apply(ThemeStore.builtins["geek"]!)
        c.perform(.viewToggleKeyHints)
        #expect(!c.keyHints)
        #expect(!controller("geek", defaults: defaults).keyHints)
    }

    /// The row of the Show menu says what choosing it does, and comes right
    /// after the reset of the columns width, in the block of the
    /// presentation.
    @Test func theMenuRowSaysWhatItDoes() {
        let c = controller("geek")
        let row = { c.menuEntries(.view).first { $0.key == "?" } }
        // `L`: the tests run in the Mac's language, as the app.
        #expect(row()?.label == L("Hide keys"))
        c.perform(.viewToggleKeyHints)
        #expect(row()?.label == L("Show keys"))
        // `v` `r` is offered (the list is not at its standard width): `?`
        // follows it, the sort begins a new block after it.
        let keys = c.menuEntries(.view).map(\.key)
        let reset = keys.firstIndex(of: "r")!
        #expect(keys[reset + 1] == "?")
        let after = c.menuEntries(.view)[reset + 2]
        #expect(after.key == "c" && after.gapBefore)
        #expect(!row()!.gapBefore)
    }
}
