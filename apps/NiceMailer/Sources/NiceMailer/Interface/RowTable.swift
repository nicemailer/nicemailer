import AppKit
import CoreText
import SwiftUI

/// A row of a list that draws itself (`RowTable`): the mail list
/// (`ThreadRowModel`), Files (`FilesRow`), contacts, history, tags and groups
/// (`ColumnsRow`).
///
/// Everything the row shows is in it: two equal rows draw the same pixels,
/// and a row is drawn again only when it changes.
@MainActor
protocol ListRow: Equatable {
    /// Its place in the list, for the alternate rows (`layout.zebra`).
    var index: Int { get }
    /// Under the cursor.
    var cursor: Bool { get }
    var marked: Bool { get }
    /// The color of the row's account, for a theme that shows it.
    var accountColor: NSColor? { get }
    /// The name the UI scripts know the row by (`UIScript.frames`).
    var target: String { get }
    /// What VoiceOver reads.
    var spoken: String { get }
    /// What the row shows, in a row `width` points wide.
    func items(_ style: RowStyle, width: CGFloat) -> [RowItem]
}

extension ListRow {
    var marked: Bool { false }
    var accountColor: NSColor? { nil }

    /// Swift note: `any ListRow` is a row of whatever type; two of them
    /// have no `==`, so the types are compared first.
    func isSame(as other: (any ListRow)?) -> Bool { (other as? Self) == self }
}

/// The lists of the app: an AppKit table whose rows draw themselves
/// (`ThreadRowContent.swift` says what for the mail list, and why not in
/// SwiftUI).
///
/// SwiftUI gives it the whole list at each change; the table compares the
/// rows on screen, and draws again those that differ: two for a move of the
/// cursor. The cost of a key depends neither on the number of rows loaded
/// nor on the size of the window's other views.
///
/// Swift note: `NSViewRepresentable` puts an AppKit view in SwiftUI.
/// `makeNSView` makes it once, `updateNSView` runs at each change, and the
/// *coordinator* is the object that lives as long as the view.
struct RowTable: NSViewRepresentable {
    let count: Int
    /// The place of the row under the cursor.
    let cursor: Int?
    let style: RowStyle
    /// Which row is at a place, the same as long as it is the same mail or
    /// file: the list follows the cursor when this changes under it.
    let id: (Int) -> Int
    /// What the row at a place shows.
    let row: (Int) -> any ListRow
    let click: (Int, ClickModifiers) -> Void
    /// The rows are on screen as far as this place. Said once until the
    /// place or the end of the list changes.
    let shownUpTo: (Int) -> Void
    /// A click on a piece of a row that acts by itself (`RowItem.action`).
    var act: (Int, String) -> Void = { _, _ in }
    /// The entries of the context menu of a row: a right click acts on the
    /// row clicked and does not move the cursor.
    var menu: ((Int) -> [MenuEntry])?
    /// Finds the row under a point, for a list that shows something on the
    /// row under the pointer (`RowFinder`).
    var finder: RowFinder?
    @Environment(\.recordsUITargets) private var recordsTargets

    struct MenuEntry {
        let label: String
        let action: () -> Void
    }

    /// The row under the cursor.
    var cursorId: Int? { cursor.flatMap { (0..<count).contains($0) ? id($0) : nil } }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = RowScrollView()
        scroll.drawsBackground = false
        scroll.automaticallyAdjustsContentInsets = false
        scroll.documentView = context.coordinator.table
        scroll.horizontalScrollElasticity = .none
        // The scroll bars of the lists (`Look.scrollIndicators`).
        scroll.hasVerticalScroller = Look.theme.layout.scrollers != "none"
        scroll.autohidesScrollers = true
        context.coordinator.attach(to: scroll)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.update(self, recordsTargets: UIScript.isActive && recordsTargets)
    }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        let table = RowTableView()
        private var list: RowTable?
        private var recordsTargets = false
        /// The cursor to bring into view once the table has a height.
        private var scrollsToCursor = false
        /// The names given to `UIScript.frames` last time.
        private var recorded: [String] = []
        /// What `shownUpTo` last said: the place, and the last row then.
        private var announced: (place: Int, last: Int)?

        func attach(to scroll: RowScrollView) {
            let column = NSTableColumn(identifier: .init("row"))
            column.resizingMask = .autoresizingMask
            table.addTableColumn(column)
            table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
            table.headerView = nil
            table.style = .plain
            table.backgroundColor = .clear
            table.intercellSpacing = .zero
            table.selectionHighlightStyle = .none
            // The keys go through `InterfaceController`, never the table.
            table.refusesFirstResponder = true
            table.dataSource = self
            table.delegate = self
            table.clicked = { [weak self] index, modifiers in
                guard let list = self?.list, index < list.count else { return }
                list.click(index, modifiers)
            }
            table.acted = { [weak self] index, action in self?.list?.act(index, action) }
            table.menuEntries = { [weak self] index in self?.list?.menu?(index) ?? [] }
            scroll.resized = { [weak self] in self?.shown() }
            // Swift note: the notification is sent on the main thread, but
            // its type does not say so; `assumeIsolated` states it.
            scroll.contentView.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
                                                   object: scroll.contentView)
        }

        func update(_ new: RowTable, recordsTargets: Bool) {
            let old = list
            list = new
            self.recordsTargets = recordsTargets
            new.finder?.table = table
            if old?.style.rowHeight != new.style.rowHeight { table.rowHeight = new.style.rowHeight }
            if old?.count != new.count {
                // Without the animation of the table, which fades the new
                // rows in: a list is there at once.
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0
                    context.allowsImplicitAnimation = false
                    table.noteNumberOfRowsChanged()
                    table.tile()
                }
            }
            // The rows kept by the table, on screen and just around it.
            table.enumerateAvailableRowViews { [self] view, index in
                if let view = view as? DrawnRowView { fill(view, index) }
            }
            // The cursor is kept in view when it moves, and when the list
            // is laid out otherwise (another text size, `v` `l`): scrolled
            // only as much as needed. The user's own scrolling stays.
            if old == nil || old?.cursorId != new.cursorId || old?.style.rowHeight != new.style.rowHeight { scrollsToCursor = true }
            shown()
        }

        private func fill(_ view: DrawnRowView, _ index: Int) {
            guard let list, index < list.count else { return }
            view.show(list.row(index), list.style)
        }

        @objc private func scrolled() { shown() }

        /// After a change of the rows, of the place or of the size.
        private func shown() {
            guard let list, let clip = table.enclosingScrollView?.contentView, clip.bounds.height > 0 else { return }
            if scrollsToCursor, let index = list.cursor, index < list.count {
                scrollsToCursor = false
                // The table takes its new height before it scrolls in it.
                table.tile()
                table.scrollRowToVisible(index)
            }
            let visible = table.rows(in: clip.bounds)
            // The next page, when the list is scrolled to its end with the
            // mouse or the trackpad; the cursor asks for it sooner
            // (`AppModel.prefetchIfNearEnd`).
            if visible.length > 0, visible.upperBound <= list.count {
                let now = (place: visible.upperBound - 1, last: list.id(list.count - 1))
                if announced == nil || announced! != now {
                    announced = now
                    list.shownUpTo(now.place)
                }
            }
            if recordsTargets, !UIScript.measuring { record(visible) }
        }

        /// Where the rows on screen and their pieces are, for the scripts.
        private func record(_ visible: NSRange) {
            guard let list, let content = table.window?.contentView else { return }
            UIScript.rowTable = table
            // What left the list, or a row, is nowhere.
            for id in recorded { UIScript.frames[id] = nil }
            recorded = []
            for index in visible.lowerBound..<visible.upperBound where index < list.count {
                let row = table.convert(table.rect(ofRow: index), to: nil)
                func record(_ id: String, _ rect: CGRect) {
                    recorded.append(id)
                    // `UIScript.record` takes SwiftUI's global space: from
                    // the top left corner of the window.
                    UIScript.record(id, CGRect(x: row.minX + rect.minX, y: content.bounds.height - row.maxY + rect.minY,
                                               width: rect.width, height: rect.height))
                }
                let model = list.row(index)
                record(model.target, CGRect(origin: .zero, size: row.size))
                // The row's own pieces, unless the table has not made it yet,
                // or not given it its new width.
                let view = table.rowView(atRow: index, makeIfNecessary: false) as? DrawnRowView
                let items = view.flatMap { $0.bounds.width == row.width ? $0.content() : nil }
                    ?? model.items(list.style, width: row.width)
                for item in items {
                    if let target = item.target { record(target, item.rect) }
                }
            }
        }

        // MARK: The table asks

        func numberOfRows(in tableView: NSTableView) -> Int { list?.count ?? 0 }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? { nil }

        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let id = NSUserInterfaceItemIdentifier("row")
            let view = tableView.makeView(withIdentifier: id, owner: nil) as? DrawnRowView ?? DrawnRowView()
            view.identifier = id
            fill(view, row)
            return view
        }

        func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }
    }
}

/// Tells when it gets another size: a row can only be brought into view once
/// the list has a height.
final class RowScrollView: NSScrollView {
    var resized: (() -> Void)?

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        resized?()
    }
}

/// The table, which gives its clicks to the controller instead of selecting
/// rows: the cursor and the marks are the model's.
final class RowTableView: NSTableView {
    var clicked: ((Int, ClickModifiers) -> Void)?
    var acted: ((Int, String) -> Void)?
    var menuEntries: ((Int) -> [RowTable.MenuEntry])?
    /// The row under the button pressed.
    private var pressed: Int?

    override var acceptsFirstResponder: Bool { false }

    /// The names of the rows the user can see (`ListRow.target`): the rows
    /// on screen that are opaque and have something to draw (`rows_shown` of
    /// the UI scripts).
    var shownRows: [String] {
        let visible = rows(in: visibleRect)
        return (visible.lowerBound..<visible.upperBound).compactMap { index in
            guard let row = rowView(atRow: index, makeIfNecessary: false) as? DrawnRowView,
                  row.alphaValue == 1, !row.isHidden, row.bounds.width > 0 else { return nil }
            return row.model?.target
        }
    }

    override func mouseDown(with event: NSEvent) {
        let index = row(at: convert(event.locationInWindow, from: nil))
        pressed = index >= 0 ? index : nil
    }

    /// A click counts when the button is released on the row it was pressed
    /// on, as for a button.
    override func mouseUp(with event: NSEvent) {
        defer { pressed = nil }
        guard let pressed, row(at: convert(event.locationInWindow, from: nil)) == pressed else { return }
        if let view = rowView(atRow: pressed, makeIfNecessary: false) as? DrawnRowView,
           let action = view.action(at: view.convert(event.locationInWindow, from: nil)) {
            acted?(pressed, action)
            return
        }
        clicked?(pressed, event.modifierFlags.contains(.command) ? .command : event.modifierFlags.contains(.shift) ? .shift : .none)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let index = row(at: convert(event.locationInWindow, from: nil))
        guard index >= 0, let entries = menuEntries?(index), !entries.isEmpty else { return nil }
        let menu = NSMenu()
        for entry in entries { menu.addItem(ActionMenuItem(entry)) }
        return menu
    }

    /// AppKit note: a menu entry sends a message to an object; this one is
    /// its own, and runs a closure.
    private final class ActionMenuItem: NSMenuItem {
        private let run: () -> Void

        init(_ entry: RowTable.MenuEntry) {
            run = entry.action
            super.init(title: entry.label, action: #selector(chosen), keyEquivalent: "")
            target = self
        }

        required init(coder: NSCoder) { fatalError("made by code only") }

        @objc private func chosen() { run() }
    }
}

/// Which row is under the pointer. SwiftUI follows the pointer
/// (`onContinuousHover`) and only the table knows its rows: this object,
/// kept by the view, joins them.
@MainActor
final class RowFinder {
    fileprivate(set) weak var table: RowTableView?

    /// The row at `point` of the list's visible part, from its top left
    /// corner.
    func row(at point: CGPoint) -> Int? {
        guard let table, let clip = table.enclosingScrollView?.contentView else { return nil }
        let index = table.row(at: CGPoint(x: point.x, y: point.y + clip.bounds.minY))
        return index >= 0 ? index : nil
    }
}

/// One row, which draws its items. It is a view of its own, so macOS keeps
/// its pixels: scrolling moves them without drawing.
final class DrawnRowView: NSTableRowView, NSViewToolTipOwner {
    private(set) var model: (any ListRow)?
    private var style: RowStyle?
    /// Computed when the row is first drawn at a width.
    private var items: [RowItem]?

    func show(_ model: any ListRow, _ style: RowStyle) {
        guard !model.isSame(as: self.model) || style !== self.style else { return }
        self.model = model
        self.style = style
        items = nil
        needsDisplay = true
    }

    override func setFrameSize(_ size: NSSize) {
        guard size != frame.size else { return }
        super.setFrameSize(size)
        items = nil
        needsDisplay = true
        // One tooltip area for the row; which text depends on the point.
        removeAllToolTips()
        addToolTip(bounds, owner: self, userData: nil)
    }

    /// What the row shows, computed once until the row changes.
    func content() -> [RowItem] {
        if let items { return items }
        guard let model, let style else { return [] }
        let made = model.items(style, width: bounds.width)
        items = made
        return made
    }

    /// What a click at `point` does by itself, nil for a click on the row.
    func action(at point: CGPoint) -> String? { content().last { $0.action != nil && $0.rect.contains(point) }?.action }

    func view(_ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint, userData: UnsafeMutableRawPointer?) -> String {
        content().last { $0.tooltip != nil && $0.rect.contains(point) }?.tooltip ?? ""
    }

    // MARK: Drawing

    /// The colors of the theme depend on light or dark.
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }

    /// The row gives its layer a picture instead of drawing in it.
    ///
    /// AppKit note: a view drawn by `draw(_:)` is recorded as a list of
    /// commands, then played in a bitmap of 16 bits per color. Half a page
    /// is some twenty rows: painting each once, in the 8 bits the colors of
    /// a theme have, is what lets it fit in a frame.
    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        guard let layer else { return }
        layer.contentsScale = scale
        layer.contents = picture()
    }

    private var scale: CGFloat { window?.backingScaleFactor ?? style?.pixels ?? 2 }

    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }

    /// What the screen shows of the row.
    func picture() -> CGImage? {
        // In the colors of the screen, so that macOS has nothing to convert.
        guard let space = window?.colorSpace?.cgColorSpace ?? CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: Int((bounds.width * scale).rounded(.up)), height: Int((bounds.height * scale).rounded(.up)),
                                      bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)
        else { return nil }
        // From the top down, as the view.
        context.translateBy(x: 0, y: CGFloat(context.height))
        context.scaleBy(x: scale, y: -scale)
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: true)
        paint(context)
        return context.makeImage()
    }

    /// For what is not a screen: a snapshot of the window, a print.
    override func draw(_ dirtyRect: NSRect) {
        if let context = NSGraphicsContext.current?.cgContext { paint(context) }
    }

    private func paint(_ context: CGContext) {
        guard let model, let style else { return }
        if style.zebra, model.index % 2 == 1 {
            style.color(.zebra).setFill()
            bounds.fill(using: .sourceOver)
        }
        let fill = model.cursor ? style.color(.cursor) : model.marked ? style.color(.marked)
            : style.accountColorStyle == .background ? model.accountColor : nil
        if let fill {
            fill.setFill()
            path(bounds.insetBy(dx: style.rowInset, dy: 0), radius: style.rowRadius).fill()
        }
        for item in content() {
            let color = color(of: item, model, style)
            switch item.kind {
            case .text(let line):
                context.setFillColor(color.cgColor)
                // The row is drawn from the top down, glyphs from the
                // bottom up. On whole pixels, as SwiftUI places a text.
                context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
                context.textPosition = CGPoint(x: style.pixel(item.rect.minX), y: style.pixel(item.rect.minY) + style.ascent)
                CTLineDraw(line.line, context)
            case .symbol(let name, let size, let weight):
                // Tinted opaque, then drawn with the color's alpha: a symbol
                // applies the alpha of its own color twice.
                RowSymbols.image(name, size, weight, color: color.withAlphaComponent(1))?
                    .draw(in: CGRect(x: style.pixel(item.rect.minX), y: style.pixel(item.rect.minY), width: item.rect.width, height: item.rect.height),
                          from: .zero, operation: .sourceOver, fraction: color.alphaComponent, respectFlipped: true, hints: nil)
            case .fill(let radius):
                color.setFill()
                path(item.rect, radius: radius).fill()
            case .area:
                break
            }
        }
    }

    /// Rounded as SwiftUI's `.continuous` corners.
    private func path(_ rect: CGRect, radius: CGFloat) -> NSBezierPath {
        radius > 0 ? NSBezierPath(cgPath: RoundedRectangle(cornerRadius: radius, style: .continuous).path(in: rect).cgPath) : NSBezierPath(rect: rect)
    }

    private func color(of item: RowItem, _ model: any ListRow, _ style: RowStyle) -> NSColor {
        if model.cursor, style.strongSelection, !item.keepsInk {
            return style.color(item.faint ? .fainterSelection : .selection)
        }
        if item.ink == .account, let color = model.accountColor { return color }
        return style.color(.ink(item.ink))
    }

    // MARK: VoiceOver

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityLabel() -> String? { model?.spoken }
    override func isAccessibilitySelected() -> Bool { model?.cursor ?? false }
    override func accessibilityPerformPress() -> Bool {
        guard let table = superview as? RowTableView else { return false }
        table.clicked?(table.row(for: self), .none)
        return true
    }
}
