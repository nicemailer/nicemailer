import AppKit
import SwiftUI

/// How the list of mails shows each conversation (`ui.md`, "Liste",
/// "Deux présentations"; `v` `l` switches from one to the other).
///
/// - `columns`: one line per mail, in columns (`ThreadRowBuilder.columns`), as the list
///   has always been: dot, date, sender, paperclip, subject, count, flag.
/// - `stacked`: three lines per mail, as Apple Mail (`ThreadRowBuilder.stacked`):
///   the sender with the date on the right, then the subject, then the
///   beginning of the latest message. The list column can then be much
///   narrower than in columns, where the subject shares its line.
///
/// The theme gives the first one (`window.list_layout`: columns in geek,
/// stacked in clean and regular); once the user chooses with `v` `l`, the
/// app remembers it (`InterfaceController.listLayout`), as the number of
/// columns, and each presentation keeps its own width of the list. Pure
/// functions here, tested on their own (`ListLayoutTests`).
///
/// Swift note: an enum with a `String` raw value converts to and from the
/// text stored in `UserDefaults` (`ListLayout(rawValue:)`), and gives `nil`
/// for a text it does not know, which the caller replaces by the default.
enum ListLayout: String, CaseIterable {
    case columns
    case stacked

    /// Where the choice is remembered (`AppDefaults.store`), next to
    /// `geek.columns`.
    static let defaultsKey = "geek.listLayout"

    /// Where the width of the list in this presentation is remembered:
    /// columns keeps the key it always had, so an existing width stays.
    var fractionKey: String {
        switch self {
        case .columns: "geek.listFraction"
        case .stacked: "geek.listFraction.stacked"
        }
    }

    /// Width of the list, as a fraction of the window, until the user drags
    /// the separator: "un petit tiers" in columns, where the subject
    /// shares its line with the date, the sender and the count; a quarter
    /// in stacked, about Apple Mail's list (340 pt in a window of 1,400),
    /// since the subject has a line of its own.
    var defaultFraction: Double {
        switch self {
        case .columns: 0.32
        case .stacked: 0.24
        }
    }

    /// The standard width the menu's reset puts back (`v` `r`,
    /// `view.reset_columns_width`): half the window in columns, a third in
    /// stacked, whatever width the user left by dragging the separator.
    var standardFraction: Double {
        switch self {
        case .columns: 0.5
        case .stacked: 1.0 / 3.0
        }
    }

    /// The other presentation: `v` `l` goes from one to the other.
    var toggled: ListLayout { self == .columns ? .stacked : .columns }

    /// What the status bar says once switched.
    var flash: String {
        switch self {
        case .columns: L("List: one line per mail")
        case .stacked: L("List: three lines per mail")
        }
    }

    /// Room above the first line and below the last one of a stacked row,
    /// written for a 12 pt text.
    static let stackedPadding: CGFloat = 7

    /// Height of a stacked row: three lines of `lineHeight` (the
    /// interface font of the theme at the current size), and
    /// `stackedPadding` (already scaled) above and below. Rounded up to a
    /// whole point, so that the rows of the list do not blur on fractions.
    static func stackedRowHeight(lineHeight: CGFloat, padding: CGFloat) -> CGFloat {
        (3 * lineHeight + 2 * padding).rounded(.up)
    }

    /// Height of a row of the list in `layout`, in the theme and at the
    /// text size in effect: the theme's (`layout.row_height`) in columns,
    /// three lines of text in stacked. `ctrl-d` / `ctrl-u` count the rows
    /// that fit with it (`InterfaceController.visibleRows`).
    @MainActor
    static func rowHeight(_ layout: ListLayout) -> CGFloat {
        switch layout {
        case .columns: return Look.rowHeight
        case .stacked:
            // The height AppKit gives a line of that font: what a `Text`
            // of one line takes in SwiftUI too.
            let font = Fonts.scaled(RowLayout.fontSize)
            let line = NSLayoutManager().defaultLineHeight(for: font)
            return stackedRowHeight(lineHeight: line, padding: scaled(stackedPadding))
        }
    }

    /// Whether the name of the sender is bold: always on three lines, as
    /// in Apple Mail, where it heads each mail and sets the rows apart (the
    /// dot alone says unread); in columns, only while unread, where bold
    /// is what says it along the row.
    static func senderIsBold(_ layout: ListLayout, unread: Bool) -> Bool {
        layout == .stacked || unread
    }

    /// The third line of a stacked row: the beginning of the latest
    /// message (`ThreadSummary.snippet`), on one line. The core keeps the
    /// line breaks and runs of spaces of the text; on a single line they
    /// would leave holes, so every run of white space (line breaks
    /// included) becomes one space. `nil` or blank: an empty line, so that
    /// every row keeps the same height.
    static func snippetLine(_ snippet: String?) -> String {
        guard let snippet else { return "" }
        return snippet.split(whereSeparator: { $0.isWhitespace || $0.isNewline }).joined(separator: " ")
    }
}
