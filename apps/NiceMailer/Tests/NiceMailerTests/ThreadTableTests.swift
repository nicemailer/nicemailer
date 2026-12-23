import AppKit
import SwiftUI
import Testing
@testable import NiceMailer

/// The native mail list (`RowTable`), in a window that is never shown.
@MainActor
struct ThreadTableTests {
    private static func thread(_ id: Int, _ fields: [String: Any] = [:]) throws -> ThreadSummary {
        let json = Fixture.thread(id).merging(fields) { $1 }
        return try CoreClient.decoder.decode(ThreadSummary.self, from: JSONSerialization.data(withJSONObject: json))
    }

    /// A list in a window, given new contents as SwiftUI does.
    @MainActor
    private final class Harness {
        let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 600, height: 300), styleMask: [.borderless], backing: .buffered, defer: false)
        let host = NSHostingView(rootView: AnyView(EmptyView()))
        var clicks: [(Int, ClickModifiers)] = []
        var ends: [Int] = []

        init() {
            window.isReleasedWhenClosed = false
            window.contentView = host
        }

        func show(_ threads: [ThreadSummary], cursor: Int?, marked: Set<Int> = []) {
            host.rootView = AnyView(RowTable(
                count: threads.count, cursor: threads.firstIndex { $0.id == cursor }, style: .current(stacked: false, width: 600, pixels: 2),
                id: { threads[$0].id },
                row: { ThreadRowModel(thread: threads[$0], index: $0, cursor: threads[$0].id == cursor, marked: marked.contains(threads[$0].id)) },
                click: { self.clicks.append((threads[$0].id, $1)) },
                shownUpTo: { if $0 == threads.count - 1 { self.ends.append(threads[$0].id) } }))
            host.layoutSubtreeIfNeeded()
        }

        var table: RowTableView {
            func find(_ view: NSView) -> RowTableView? { view as? RowTableView ?? view.subviews.lazy.compactMap(find).first }
            return find(host)!
        }

        func rows() -> [DrawnRowView] {
            var rows: [DrawnRowView] = []
            table.enumerateAvailableRowViews { view, _ in rows.append(view as! DrawnRowView) }
            return rows
        }

        /// How many points of the list are painted, among some.
        func painted() -> Int {
            let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
            host.cacheDisplay(in: host.bounds, to: rep)
            var count = 0
            for x in stride(from: 0, to: rep.pixelsWide, by: 4) {
                for y in stride(from: 0, to: rep.pixelsHigh, by: 4) where (rep.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.5 { count += 1 }
            }
            return count
        }

        func mouse(_ type: NSEvent.EventType, row: Int, _ flags: NSEvent.ModifierFlags = []) {
            let rect = table.convert(table.rect(ofRow: row), to: nil)
            let event = NSEvent.mouseEvent(with: type, location: CGPoint(x: rect.midX, y: rect.midY), modifierFlags: flags, timestamp: 0,
                                           windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            if type == .leftMouseDown { table.mouseDown(with: event) } else { table.mouseUp(with: event) }
        }
    }

    /// The table fades new rows in unless told not to: they stayed invisible
    /// while everything else, keys and clicks included, worked.
    @Test func rowsThatArriveAfterTheListAreDrawnAtOnce() throws {
        let h = Harness()
        h.show([], cursor: nil)
        #expect(h.painted() == 0)
        h.show(try (1...40).map { try Self.thread($0) }, cursor: 1)
        #expect(h.rows().allSatisfy { $0.alphaValue == 1 })
        #expect(h.table.shownRows.first == "thread-1")
        #expect(h.table.shownRows.count > 8)
        #expect(h.painted() > 500)
    }

    @Test func aMoveOfTheCursorDrawsTwoRowsAgain() throws {
        let h = Harness(), threads = try (1...40).map { try Self.thread($0) }
        h.show(threads, cursor: 1)
        func models() -> [ThreadRowModel?] { h.rows().map { $0.model as? ThreadRowModel } }
        let before = models()
        h.show(threads, cursor: 2)
        let after = models()
        #expect(before.count == after.count)
        #expect(zip(before, after).filter { $0 != $1 }.count == 2)
    }

    @Test func theCursorStaysInViewAndTheEndIsSaidOnce() throws {
        let h = Harness(), threads = try (1...40).map { try Self.thread($0) }
        h.show(threads, cursor: 1)
        #expect(h.ends.isEmpty)
        h.show(threads, cursor: 40)
        #expect(h.table.shownRows.last == "thread-40")
        #expect(h.ends == [40])
        // Another change of the list, at the same place.
        h.show(threads, cursor: 40, marked: [39])
        #expect(h.ends == [40])
        // A next page: its own end is not on screen yet.
        h.show(threads + (try (41...80).map { try Self.thread($0) }), cursor: 40)
        #expect(h.ends == [40])
        #expect(h.table.shownRows.contains("thread-40"))
    }

    @Test func aClickGoesToTheRowPressedAndReleased() throws {
        let h = Harness()
        h.show(try (1...40).map { try Self.thread($0) }, cursor: 1)
        h.mouse(.leftMouseDown, row: 2)
        h.mouse(.leftMouseUp, row: 2)
        h.mouse(.leftMouseDown, row: 3, .command)
        h.mouse(.leftMouseUp, row: 3, .command)
        h.mouse(.leftMouseDown, row: 4, .shift)
        h.mouse(.leftMouseUp, row: 4, .shift)
        // Released on another row: no click.
        h.mouse(.leftMouseDown, row: 5)
        h.mouse(.leftMouseUp, row: 6)
        #expect(h.clicks.map(\.0) == [3, 4, 5])
        #expect(h.clicks.map(\.1) == [.none, .command, .shift])
    }

    /// The screen gets a picture (`picture`), a snapshot of the window the
    /// drawing itself (`draw`): the scenarios see the second only, so both
    /// must be the same.
    @Test(arguments: ["geek", "clean", "regular"])
    func theScreenShowsWhatASnapshotShows(theme: String) throws {
        // `drawing` takes a function that cannot fail: what fails is told
        // to the test inside it.
        let wanted = try #require(ThemeStore.builtins[theme])
        ThemeStore.drawing(wanted) {
            #expect(throws: Never.self) { try comparePictures() }
        }
    }

    private func comparePictures() throws {
        let thread = try Self.thread(1, ["unread_count": 1, "has_attachments": true, "is_flagged": true, "message_count": 3, "tags": ["urgent"]])
        let style = RowStyle.current(stacked: false, width: 600, pixels: 2)
        let row = DrawnRowView(frame: CGRect(x: 0, y: 0, width: 600, height: style.rowHeight))
        row.show(ThreadRowModel(thread: thread, cursor: true), style)
        let picture = try #require(row.picture())
        /// The pixels in one format, from the top.
        func pixels(_ draw: (CGContext) -> Void) throws -> [UInt8] {
            let context = try #require(CGContext(
                data: nil, width: picture.width, height: picture.height, bitsPerComponent: 8, bytesPerRow: picture.width * 4,
                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            draw(context)
            return Array(UnsafeRawBufferPointer(start: context.data, count: picture.width * picture.height * 4))
        }
        let screen = try pixels { $0.draw(picture, in: CGRect(x: 0, y: 0, width: picture.width, height: picture.height)) }
        let snapshot = try pixels { context in
            context.translateBy(x: 0, y: CGFloat(picture.height))
            context.scaleBy(x: 2, y: -2)
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
            row.draw(row.bounds)
            NSGraphicsContext.restoreGraphicsState()
        }
        #expect(screen.contains { $0 != screen[0] })
        let different = zip(screen, snapshot).filter { abs(Int($0) - Int($1)) > 8 }.count
        #expect(different < screen.count / 1000)
    }

    /// Finding a conversation of the list does not depend on its length, and
    /// follows every change.
    @Test func theModelFindsAConversationAfterEachChange() throws {
        let model = AppModel()
        model.threads = try (1...5).map { try Self.thread($0) }
        #expect(model.threadIndex(4) == 3)
        model.threads.removeFirst()
        #expect(model.threadIndex(4) == 2 && model.threadIndex(1) == nil && model.threadIndex(nil) == nil)
        #expect(model.thread(5)?.id == 5)
    }

    // MARK: What a row shows

    private func items(_ row: ThreadRowModel, width: CGFloat, stacked: Bool = false) -> [RowItem] {
        row.items(.current(stacked: stacked, width: width, pixels: 2), width: width).filter { $0.rect.height > 0 }
    }

    /// Whatever the width, nothing is drawn over something else, nor out of
    /// the row.
    @Test(arguments: [false, true])
    func thePiecesOfARowNeverOverlap(stacked: Bool) throws {
        let long = String(repeating: "un sujet assez long ", count: 12)
        let thread = try Self.thread(1, [
            "subject": long, "message_count": 12, "has_attachments": true, "is_flagged": true, "tags": ["travaux", "urgent"],
            "correspondent": long, "last_is_mine": true, "unread_count": 2, "correspondent_kind": "person", "snippet": long,
        ])
        for width in stride(from: 320.0, through: 1400, by: 60) {
            for folder in [nil, AppModel.FolderLabel(folder: "Newsletter", account: nil)] {
                let row = ThreadRowModel(thread: thread, folder: folder, showsKind: true, suggestion: "Archive")
                let pieces = items(row, width: width, stacked: stacked).map(\.rect)
                if width >= 500 { #expect(pieces.allSatisfy { $0.minX >= 0 && $0.maxX <= width + 0.5 }) }
                guard width >= 700 else { continue }
                for (i, a) in pieces.enumerated() {
                    for b in pieces[(i + 1)...] {
                        let both = a.intersection(b)
                        // Lines touch; a symbol is a little taller than one.
                        #expect(both.isNull || both.width < 1 || both.height < 4, "width \(width): \(a) over \(b)")
                    }
                }
            }
        }
    }

    @Test func theColumnsLineUpFromRowToRow() throws {
        let short = try Self.thread(1, ["subject": "Court", "message_count": 1])
        let full = try Self.thread(2, ["subject": "Un autre sujet", "message_count": 30, "has_attachments": true, "is_flagged": true])
        func start(_ t: ThreadSummary) -> CGFloat? {
            ThreadRowModel(thread: t).items(.current(stacked: false, width: 900, pixels: 2), width: 900).first { $0.target == "subject-\(t.id)" }?.rect.minX
        }
        #expect(start(short) != nil)
        #expect(start(short) == start(full))
    }

    @Test func voiceOverReadsTheMarksInWords() throws {
        let row = ThreadRowModel(thread: try Self.thread(1, ["subject": "", "unread_count": 1, "has_attachments": true, "is_flagged": true, "tags": ["urgent"]]))
        #expect(row.spoken.hasPrefix(L("unread")))
        for words in [L("(no subject)"), L("with attachments"), L("flagged"), "#urgent", "Sender 1"] { #expect(row.spoken.contains(words)) }
    }
}
