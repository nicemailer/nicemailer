import AppKit

/// A row of plain columns: contacts, history, tags and groups
/// (`ScreenList`), drawn by the list itself (`RowTable`).
struct ColumnsRow: ListRow {
    /// One column. The one without a width takes the room the others leave.
    struct Cell: Equatable {
        var text: String
        var ink = RowItem.Ink.text
        /// Secondary: fainter on a strong selection (`Look.ink`).
        var faint = false
        var width: CGFloat?
        var trailing = false
        /// Before the text, muted: "▸", a group of lines folded.
        var mark: String?
        /// After it, muted and never cut: "+3".
        var suffix: String?
        /// Room before the text: a line under its group.
        var indent: CGFloat = 0
    }

    let index: Int
    let cursor: Bool
    let cells: [Cell]

    var target: String { "screen-\(index)" }
    var spoken: String {
        cells.filter { !$0.text.isEmpty }
            .map { [$0.text, $0.suffix].compactMap(\.self).joined(separator: " ") }
            .joined(separator: ", ")
    }

    /// The margin on each side of the row, and the gap between columns.
    static let margin: CGFloat = 10, gap: CGFloat = 8

    func items(_ style: RowStyle, width: CGFloat) -> [RowItem] {
        let middle = style.rowHeight / 2
        let fixed = cells.compactMap(\.width).reduce(0, +) + Self.gap * CGFloat(cells.count - 1)
        let left = max(0, width - 2 * Self.margin - fixed)
        var items: [RowItem] = [], x = Self.margin
        for cell in cells {
            let column = cell.width ?? left
            var at = x + cell.indent, room = column - cell.indent
            let inner = scaled(5)
            if let mark = cell.mark {
                let line = style.line(mark)
                items.append(.text(line, x: at, middle: middle, style, ink: .muted, faint: true))
                at += line.width + inner
                room -= line.width + inner
            }
            let suffix = cell.suffix.map { style.line($0) }
            if let suffix { room -= suffix.width + inner }
            let line = style.line(cell.text, room: max(0, room))
            items.append(.text(line, x: cell.trailing ? x + column - line.width : at, middle: middle, style, ink: cell.ink, faint: cell.faint))
            if let suffix {
                items.append(.text(suffix, x: at + line.width + inner, middle: middle, style, ink: .muted, faint: true))
            }
            x += column + Self.gap
        }
        return items.filter { $0.rect.width > 0 }
    }
}

extension RowItem {
    /// `line` from `x`, its middle at `middle`.
    @MainActor
    static func text(_ line: RowStyle.Line, x: CGFloat, middle: CGFloat, _ style: RowStyle, ink: Ink, faint: Bool = false,
                     keepsInk: Bool = false) -> RowItem {
        RowItem(kind: .text(line), ink: ink, faint: faint, keepsInk: keepsInk,
                rect: CGRect(x: x, y: middle - style.lineHeight / 2, width: line.width, height: style.lineHeight))
    }

    /// A symbol of `size` points, not scaled with the text, in the middle
    /// of `box`.
    @MainActor
    static func symbol(_ name: String, size: CGFloat, weight: NSFont.Weight = .regular, in box: CGRect, ink: Ink) -> RowItem {
        let s = RowSymbols.size(name, size, weight)
        return RowItem(kind: .symbol(name, size: size, weight: weight), ink: ink,
                       rect: CGRect(x: box.midX - s.width / 2, y: box.midY - s.height / 2, width: s.width, height: s.height))
    }
}
