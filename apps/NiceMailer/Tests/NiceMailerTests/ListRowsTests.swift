import AppKit
import SwiftUI
import Testing
@testable import NiceMailer

/// The rows of the lists other than the mail list: Files, and the plain
/// columns of the contacts, the history, the tags and the groups.
@MainActor
struct ListRowsTests {
    private func file(_ id: Int, sentTo: String? = nil) throws -> AttachmentRow {
        let json = Fixture.attachmentRow(id, message: 1, thread: 1, filename: "un-nom-de-fichier-assez-long-pour-etre-coupe.pdf", mime: "application/pdf",
                                         kind: "pdf", size: 120_000, date: 1_700_000_000, sender: "Sender 1", subject: "Subject 1", sentTo: sentTo)
        return try CoreClient.decoder.decode(AttachmentRow.self, from: JSONSerialization.data(withJSONObject: json))
    }

    private func filesRow(_ id: Int, cursor: Bool = false, hovered: Bool = false, width: CGFloat = 900, sentTo: String? = nil) throws -> FilesRow {
        FilesRow(row: try file(id, sentTo: sentTo), layout: FilesLayout(width: width - 20), index: 0, cursor: cursor, hovered: hovered, marked: false)
    }

    private func style(_ width: CGFloat) -> RowStyle { .current(stacked: false, width: width, pixels: 2) }

    @Test func theIconsOfAFileShowUnderThePointerOrTheCursorOnly() throws {
        func actions(_ row: FilesRow) -> [String] { row.items(style(900), width: 900).compactMap(\.action) }
        #expect(try actions(filesRow(1)).isEmpty)
        #expect(try actions(filesRow(1, cursor: true)) == [FilesRow.save, FilesRow.mail])
        #expect(try actions(filesRow(1, hovered: true)) == [FilesRow.save, FilesRow.mail])
    }

    /// At every width the pieces of a row follow each other, in its limits.
    @Test func aFilesRowStaysInItsWidth() throws {
        for width in stride(from: FilesLayout.smallest + 20, through: 1400, by: 97) {
            for row in [try filesRow(1, width: width, sentTo: "Helen Martin"), try filesRow(1, cursor: true, width: width)] {
                let drawn = row.items(style(width), width: width).filter { $0.action == nil }.map(\.rect)
                #expect(drawn.allSatisfy { $0.minX >= 0 && $0.maxX <= width })
                for (a, b) in zip(drawn, drawn.dropFirst()) { #expect(a.maxX <= b.minX + 1, "width \(width)") }
            }
        }
    }

    /// Wherever the cut falls, a space included, the "…" fits.
    @Test func aTextCutNeverGoesPastItsRoom() {
        let style = style(500)
        for text in [String(repeating: "long ", count: 40), String(repeating: "abcdefgh", count: 20)] {
            for room in stride(from: CGFloat(30), through: 300, by: 1) {
                #expect(style.line(text, room: room).width <= room + 0.5)
                #expect(style.line(text, room: room, cutsMiddle: true).width <= room + 0.5)
            }
        }
    }

    @Test func columnsKeepTheirPlacesAndTheFreeOneTakesTheRest() {
        func cells(_ title: String) -> [ColumnsRow.Cell] {
            [.init(text: "a", width: 100), .init(text: title, mark: "▸", suffix: "+3"), .init(text: "12", width: 60, trailing: true)]
        }
        let long = ColumnsRow(index: 0, cursor: false, cells: cells(String(repeating: "long ", count: 80))).items(style(500), width: 500)
        let short = ColumnsRow(index: 1, cursor: false, cells: cells("court")).items(style(500), width: 500)
        // a, ▸, the title, +3, 12.
        #expect(long.count == 5 && short.count == 5)
        // The title is cut, never what follows it.
        #expect(long[3].rect.maxX <= 500 - 10 - 60 - 8 + 0.5)
        #expect(long[4].rect == short[4].rect)
        #expect(abs(long[4].rect.maxX - 490) < 0.5)
        #expect(ColumnsRow(index: 0, cursor: false, cells: cells("titre")).spoken == "a, titre +3, 12")
    }

    /// A list of two files in a window: what a click and a right click do.
    @Test func anIconActsAndTheMenuIsThatOfTheRowClicked() throws {
        let rows = [try filesRow(1, cursor: true, width: 600), try filesRow(2, width: 600)]
        var clicks: [Int] = [], acts: [(Int, String)] = [], chosen: [Int] = []
        let finder = RowFinder()
        let host = NSHostingView(rootView: RowTable(
            count: 2, cursor: 0, style: style(600), id: { rows[$0].row.attachmentId }, row: { rows[$0] }, click: { place, _ in clicks.append(place) },
            shownUpTo: { _ in }, act: { acts.append(($0, $1)) }, menu: { place in [.init(label: "Save", action: { chosen.append(place) })] }, finder: finder))
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 600, height: 200), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        host.layoutSubtreeIfNeeded()
        let table = try #require(finder.table)
        func event(_ type: NSEvent.EventType, row: Int, x: CGFloat) -> NSEvent {
            let rect = table.convert(table.rect(ofRow: row), to: nil)
            return NSEvent.mouseEvent(with: type, location: CGPoint(x: x, y: rect.midY), modifierFlags: [], timestamp: 0,
                                      windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        func click(row: Int, x: CGFloat) {
            table.mouseDown(with: event(.leftMouseDown, row: row, x: x))
            table.mouseUp(with: event(.leftMouseUp, row: row, x: x))
        }
        // The icons are at the end of the row, 16 points each.
        click(row: 0, x: 600 - 10 - 8)
        click(row: 0, x: 600 - 10 - 28)
        #expect(acts.map(\.1) == [FilesRow.mail, FilesRow.save] && clicks.isEmpty)
        click(row: 0, x: 40)
        // No icon on the other row: the same place is the row.
        click(row: 1, x: 600 - 10 - 8)
        #expect(clicks == [0, 1])
        // The menu, without opening it: it would take the keyboard.
        let menu = try #require(table.menu(for: event(.rightMouseDown, row: 1, x: 40)))
        #expect(menu.items.map(\.title) == ["Save"])
        menu.performActionForItem(at: 0)
        #expect(chosen == [1])
        #expect(clicks == [0, 1])
        // The row under the pointer.
        #expect(finder.row(at: CGPoint(x: 5, y: style(600).rowHeight * 1.5)) == 1)
        #expect(finder.row(at: CGPoint(x: 5, y: 190)) == nil)
    }
}
