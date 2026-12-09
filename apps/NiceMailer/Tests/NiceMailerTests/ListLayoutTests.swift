import Foundation
import Testing
@testable import NiceMailer

/// The two presentations of the list (`ListLayout`, `ui.md`, "Liste",
/// "Deux présentations"): pure functions.
@MainActor
struct ListLayoutTests {
    @Test func vlGoesFromOnePresentationToTheOther() {
        #expect(ListLayout.columns.toggled == .stacked)
        #expect(ListLayout.stacked.toggled == .columns)
        #expect(ListLayout.columns.toggled.toggled == .columns)
    }

    @Test func theChoiceIsStoredAsItsName() {
        // `UserDefaults` keeps the raw value; a later version's unknown
        // value gives nil, which the controller replaces by columns.
        #expect(ListLayout(rawValue: "stacked") == .stacked)
        #expect(ListLayout(rawValue: "columns") == .columns)
        #expect(ListLayout(rawValue: "cards") == nil)
    }

    @Test func theSenderIsAlwaysBoldOnThreeLines() {
        // Three lines: bold, read or not; the dot says unread.
        #expect(ListLayout.senderIsBold(.stacked, unread: false))
        #expect(ListLayout.senderIsBold(.stacked, unread: true))
        // Columns: bold only while unread.
        #expect(ListLayout.senderIsBold(.columns, unread: true))
        #expect(!ListLayout.senderIsBold(.columns, unread: false))
    }

    @Test func theSnippetHoldsOnOneLine() {
        // Line breaks and runs of spaces become one space.
        #expect(ListLayout.snippetLine("Bonjour Alex,\n\nEst-ce que   tu as\tpu") == "Bonjour Alex, Est-ce que tu as pu")
        #expect(ListLayout.snippetLine("  au début et à la fin \n") == "au début et à la fin")
        // None, or only white space: an empty line, the row keeps its height.
        #expect(ListLayout.snippetLine(nil) == "")
        #expect(ListLayout.snippetLine(" \n\t ") == "")
    }

    @Test func aStackedRowHoldsThreeLinesAndItsPadding() {
        // Three lines of 15 and 7 above and below: 59.
        #expect(ListLayout.stackedRowHeight(lineHeight: 15, padding: 7) == 59)
        // Rounded up to a whole point.
        #expect(ListLayout.stackedRowHeight(lineHeight: 14.2, padding: 7) == 57)
    }

    @Test func aStackedRowIsTallerThanARowInColumnsInEveryTheme() {
        // The rows of a theme are at most 30 pt (clean); three lines of a
        // 12 pt text take more, so `ctrl-d` counts fewer rows in stacked.
        #expect(ListLayout.rowHeight(.stacked) > ListLayout.rowHeight(.columns))
        #expect(ListLayout.rowHeight(.stacked) > 3 * scaled(12))
        let height: CGFloat = 600
        #expect(InterfaceController.visibleRows(height: height, rowHeight: ListLayout.rowHeight(.stacked))
            < InterfaceController.visibleRows(height: height, rowHeight: ListLayout.rowHeight(.columns)))
    }
}

/// The presentation the theme gives (`window.list_layout`) until the user
/// chooses with `v` `l`, and the width of the list each presentation keeps.
@MainActor
struct ListLayoutChoiceTests {
    func controller(_ theme: String, defaults: UserDefaults = TestDefaults.make()) -> InterfaceController {
        let model = AppModel()
        model.theme = ThemeStore(ThemeStore.builtins[theme]!)
        return InterfaceController(model: model, defaults: defaults, textSize: TextSize())
    }

    @Test func theBuiltInThemesGiveTheirPresentation() {
        #expect(ThemeStore.builtins["geek"]!.window.listLayout == "columns")
        #expect(ThemeStore.builtins["clean"]!.window.listLayout == "stacked")
        #expect(ThemeStore.builtins["regular"]!.window.listLayout == "stacked")
        #expect(controller("geek").listLayout == .columns)
        #expect(controller("clean").listLayout == .stacked)
        #expect(controller("regular").listLayout == .stacked)
    }

    @Test func aNewThemeGivesItsPresentationUntilTheUserChooses() {
        let defaults = TestDefaults.make()
        let c = controller("clean", defaults: defaults)
        #expect(c.listLayout == .stacked)
        // Another theme, nothing chosen: its presentation, not remembered.
        c.model.theme.apply(ThemeStore.builtins["geek"]!)
        c.applyThemeLayout()
        #expect(c.listLayout == .columns)
        #expect(defaults.string(forKey: ListLayout.defaultsKey) == nil)
        // Chosen with v l: kept whatever the theme.
        c.perform(.viewToggleListLayout)
        #expect(c.listLayout == .stacked)
        c.model.theme.apply(ThemeStore.builtins["geek"]!)
        c.applyThemeLayout()
        #expect(c.listLayout == .stacked)
        #expect(controller("geek", defaults: defaults).listLayout == .stacked)
    }

    @Test func eachPresentationKeepsItsWidthOfTheList() {
        let defaults = TestDefaults.make()
        let c = controller("geek", defaults: defaults)
        // Until dragged: a third in columns, a quarter in stacked.
        #expect(c.listLayout == .columns && c.listFraction == 0.32)
        c.listFraction = 0.4
        c.perform(.viewToggleListLayout)
        #expect(c.listLayout == .stacked && c.listFraction == 0.24)
        c.listFraction = 0.2
        c.perform(.viewToggleListLayout)
        #expect(c.listFraction == 0.4)
        c.perform(.viewToggleListLayout)
        #expect(c.listFraction == 0.2)
        // Remembered: a new window finds both.
        let again = controller("geek", defaults: defaults)
        #expect(again.listLayout == .stacked && again.listFraction == 0.2)
        again.perform(.viewToggleListLayout)
        #expect(again.listFraction == 0.4)
        // The width of columns keeps the key it always had.
        #expect(defaults.double(forKey: "geek.listFraction") == 0.4)
    }

    /// `v` `r` (`view.reset_columns_width`) puts the standard width back:
    /// half the window in columns, a third in stacked.
    @Test func resetColumnsWidthPutsTheStandardWidthBack() {
        let defaults = TestDefaults.make()
        let c = controller("geek", defaults: defaults)
        c.listFraction = 0.7
        c.perform(.viewResetColumnsWidth)
        #expect(c.listFraction == 0.5)
        #expect(defaults.double(forKey: "geek.listFraction") == 0.5)
        c.perform(.viewToggleListLayout)
        c.listFraction = 0.2
        c.perform(.viewResetColumnsWidth)
        #expect(c.listLayout == .stacked && abs(c.listFraction - 1.0 / 3.0) < 0.001)
    }

    /// The `r` row of the Show menu (`v`) is there only when the width of
    /// the list is not the standard one: choosing it would change nothing
    /// otherwise (`ui.md`, menu `v`).
    @Test func theResetRowIsInTheMenuOnlyWhenTheWidthIsNotStandard() {
        let defaults = TestDefaults.make()
        let c = controller("geek", defaults: defaults)
        // A new list is at its default width (a third in columns), not the
        // standard one (half): the row is offered.
        #expect(c.listFraction == 0.32)
        #expect(c.menuEntries(.view).contains { $0.key == "r" })
        // After v r, the width is the standard one: the row is gone.
        c.perform(.viewResetColumnsWidth)
        #expect(c.listFraction == 0.5)
        #expect(!c.menuEntries(.view).contains { $0.key == "r" })
        // The separator dragged away from the standard width: back.
        c.listFraction = 0.4
        #expect(c.menuEntries(.view).contains { $0.key == "r" })
        // The same in stacked: a quarter by default, a third standard.
        c.perform(.viewToggleListLayout)
        #expect(c.listLayout == .stacked && c.listFraction == 0.24)
        #expect(c.menuEntries(.view).contains { $0.key == "r" })
        c.perform(.viewResetColumnsWidth)
        #expect(abs(c.listFraction - 1.0 / 3.0) < 0.001)
        #expect(!c.menuEntries(.view).contains { $0.key == "r" })
    }

    // MARK: Folder column resize (`MailSplit`)

    /// Pure geometry of the three-column split (`MailSplit`): default width,
    /// bounds, clamping when a window shrinks, and drag clamping.
    @Test func mailSplitSharesTheWidthWithinTheLimits() {
        // Inside the limits on a wide window: kept as is.
        #expect(MailSplit.folderWidth(total: 1400, stored: 190) == 190)
        #expect(MailSplit.folderWidth(total: 1400, stored: 300) == 300)
        // Below the minimum or above the maximum: clamped to the bounds.
        #expect(MailSplit.folderWidth(total: 1400, stored: 40) == MailSplit.folderMinimum)
        #expect(MailSplit.folderWidth(total: 1400, stored: 900) == MailSplit.folderMaximum)
        // In a narrower window, the folder column shrinks so the list (220),
        // reader (260) and both 1-pt separators keep their minimums.
        #expect(MailSplit.folderWidth(total: 700, stored: 400) == 218)
        // Even in a tiny window, the minimum wins over a negative bound.
        #expect(MailSplit.folderWidth(total: 400, stored: 300) == MailSplit.folderMinimum)
        // Dragging past a limit stores the limit, and zero total falls back.
        #expect(MailSplit.draggedFolderWidth(to: 280, total: 1400) == 280)
        #expect(MailSplit.draggedFolderWidth(to: 10, total: 1400) == MailSplit.folderMinimum)
        #expect(MailSplit.draggedFolderWidth(to: 1200, total: 1400) == MailSplit.folderMaximum)
        #expect(MailSplit.draggedFolderWidth(to: 600, total: 700) == 218)
        #expect(MailSplit.draggedFolderWidth(to: 250, total: 0) == MailSplit.defaultFolderWidth)
        // The list separator accounts for whatever width the folder column has.
        #expect(abs(MailSplit.draggedListFraction(to: 690, folderWidth: 290, rest: 1000) - 0.4) < 0.001)
        #expect(MailSplit.draggedListFraction(to: 0, folderWidth: 290, rest: 1000) == 0.15)
        #expect(MailSplit.draggedListFraction(to: 2000, folderWidth: 290, rest: 1000) == 0.7)
    }

    /// The folder column width is remembered across launches, and in three
    /// columns `v` `r` resets it to its default alongside the list column
    /// without disturbing it when `v` `r` runs in two columns.
    @Test func folderWidthIsRememberedAndResetByVRInThreeColumns() {
        let defaults = TestDefaults.make()
        let c = controller("geek", defaults: defaults)
        #expect(c.folderWidth == MailSplit.defaultFolderWidth)
        c.perform(.viewThreeColumns)
        #expect(c.columns == 3)
        // Reset the list column first so only the folder column differs.
        c.perform(.viewResetColumnsWidth)
        #expect(c.listFraction == 0.5)
        #expect(!c.menuEntries(.view).contains { $0.key == "r" })
        // Dragging the folder separator persists the width and brings back `v r`.
        c.folderWidth = 280
        #expect(defaults.double(forKey: MailSplit.folderWidthKey) == 280)
        #expect(c.menuEntries(.view).contains { $0.key == "r" })
        // A new window finds the remembered width.
        let again = controller("geek", defaults: defaults)
        #expect(again.folderWidth == 280)
        // In two columns the folder column is hidden: a standard list offers no `r`,
        // and resetting a non-standard list leaves the remembered folder width alone.
        c.perform(.viewTwoColumns)
        #expect(!c.menuEntries(.view).contains { $0.key == "r" })
        c.listFraction = 0.4
        c.perform(.viewResetColumnsWidth)
        #expect(c.listFraction == 0.5 && c.folderWidth == 280)
        // Back in three columns, `v r` puts the folder column back to 190 pt.
        c.perform(.viewThreeColumns)
        #expect(c.menuEntries(.view).contains { $0.key == "r" })
        c.perform(.viewResetColumnsWidth)
        #expect(c.folderWidth == MailSplit.defaultFolderWidth)
        #expect(defaults.double(forKey: MailSplit.folderWidthKey) == Double(MailSplit.defaultFolderWidth))
        #expect(!c.menuEntries(.view).contains { $0.key == "r" })
    }
}
