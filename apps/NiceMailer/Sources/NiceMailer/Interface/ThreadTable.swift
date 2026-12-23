import AppKit
import CoreText
import SwiftUI

/// The mail list: an AppKit table whose rows draw themselves
/// (`ThreadRowContent.swift` says what, and why not in SwiftUI).
///
/// SwiftUI gives it the whole list at each change; the table compares the
/// rows on screen, and draws again those that differ: two for a move of the
/// cursor. The cost of a key depends neither on the number of conversations
/// loaded nor on the size of the window's other views.
///
/// Swift note: `NSViewRepresentable` puts an AppKit view in SwiftUI.
/// `makeNSView` makes it once, `updateNSView` runs at each change, and the
/// *coordinator* is the object that lives as long as the view.
struct ThreadTable: NSViewRepresentable {
    let threads: [ThreadSummary]
    /// The place of the conversation under the cursor.
    let cursor: Int?
    let style: ThreadListStyle
    /// What the row at `index` shows.
    let row: (Int) -> ThreadRowModel
    let click: (Int, ClickModifiers) -> Void
    /// The last conversation loaded came on screen.
    let lastRowShown: (ThreadSummary) -> Void
    @Environment(\.recordsUITargets) private var recordsTargets

    /// The conversation under the cursor.
    var cursorId: Int? { cursor.flatMap { threads.indices.contains($0) ? threads[$0].id : nil } }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = ThreadScrollView()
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
        let table = ThreadTableView()
        private var list: ThreadTable?
        private var recordsTargets = false
        /// The cursor to bring into view once the table has a height.
        private var scrollsToCursor = false
        /// The names given to `UIScript.frames` last time.
        private var recorded: [String] = []
        /// The last conversation already said to be on screen.
        private var announced: Int?

        func attach(to scroll: ThreadScrollView) {
            let column = NSTableColumn(identifier: .init("thread"))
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
                guard let list = self?.list, list.threads.indices.contains(index) else { return }
                list.click(list.threads[index].id, modifiers)
            }
            scroll.resized = { [weak self] in self?.shown() }
            // Swift note: the notification is sent on the main thread, but
            // its type does not say so; `assumeIsolated` states it.
            scroll.contentView.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
                                                   object: scroll.contentView)
        }

        func update(_ new: ThreadTable, recordsTargets: Bool) {
            let old = list
            list = new
            self.recordsTargets = recordsTargets
            if old?.style.rowHeight != new.style.rowHeight { table.rowHeight = new.style.rowHeight }
            if old?.threads.count != new.threads.count {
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
                if let view = view as? ThreadRowView { fill(view, index) }
            }
            // The cursor is kept in view when it moves, and when the list
            // is laid out otherwise (another text size, `v` `l`): scrolled
            // only as much as needed. The user's own scrolling stays.
            if old == nil || old?.cursorId != new.cursorId || old?.style.rowHeight != new.style.rowHeight { scrollsToCursor = true }
            shown()
        }

        private func fill(_ view: ThreadRowView, _ index: Int) {
            guard let list, list.threads.indices.contains(index) else { return }
            view.show(list.row(index), list.style)
        }

        @objc private func scrolled() { shown() }

        /// After a change of the rows, of the place or of the size.
        private func shown() {
            guard let list, let clip = table.enclosingScrollView?.contentView, clip.bounds.height > 0 else { return }
            if scrollsToCursor, let index = list.cursor, index < list.threads.count {
                scrollsToCursor = false
                // The table takes its new height before it scrolls in it.
                table.tile()
                table.scrollRowToVisible(index)
            }
            let visible = table.rows(in: clip.bounds)
            // The next page, when the list is scrolled to its end with the
            // mouse or the trackpad; the cursor asks for it sooner
            // (`AppModel.prefetchIfNearEnd`).
            if let last = list.threads.last, NSMaxRange(visible) == list.threads.count {
                if announced != last.id {
                    announced = last.id
                    list.lastRowShown(last)
                }
            } else {
                announced = nil
            }
            if recordsTargets, !UIScript.measuring { record(visible) }
        }

        /// Where the rows on screen and their pieces are, for the scripts.
        private func record(_ visible: NSRange) {
            guard let list, let content = table.window?.contentView else { return }
            UIScript.threadTable = table
            // What left the list, or a row, is nowhere.
            for id in recorded { UIScript.frames[id] = nil }
            recorded = []
            for index in visible.lowerBound..<visible.upperBound where list.threads.indices.contains(index) {
                let row = table.convert(table.rect(ofRow: index), to: nil)
                func record(_ id: String, _ rect: CGRect) {
                    recorded.append(id)
                    // `UIScript.record` takes SwiftUI's global space: from
                    // the top left corner of the window.
                    UIScript.record(id, CGRect(x: row.minX + rect.minX, y: content.bounds.height - row.maxY + rect.minY,
                                               width: rect.width, height: rect.height))
                }
                record("thread-\(list.threads[index].id)", CGRect(origin: .zero, size: row.size))
                // The row's own pieces, unless the table has not made it yet,
                // or not given it its new width.
                let view = table.rowView(atRow: index, makeIfNecessary: false) as? ThreadRowView
                let items = view.flatMap { $0.bounds.width == row.width ? $0.content() : nil }
                    ?? list.row(index).items(list.style, width: row.width)
                for item in items {
                    if let target = item.target { record(target, item.rect) }
                }
            }
        }

        // MARK: The table asks

        func numberOfRows(in tableView: NSTableView) -> Int { list?.threads.count ?? 0 }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? { nil }

        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let id = NSUserInterfaceItemIdentifier("thread")
            let view = tableView.makeView(withIdentifier: id, owner: nil) as? ThreadRowView ?? ThreadRowView()
            view.identifier = id
            fill(view, row)
            return view
        }

        func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }
    }
}

/// Tells when it gets another size: a row can only be brought into view once
/// the list has a height.
final class ThreadScrollView: NSScrollView {
    var resized: (() -> Void)?

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        resized?()
    }
}

/// The table, which gives its clicks to the controller instead of selecting
/// rows: the cursor and the marks are the model's.
final class ThreadTableView: NSTableView {
    var clicked: ((Int, ClickModifiers) -> Void)?
    /// The row under the button pressed.
    private var pressed: Int?

    override var acceptsFirstResponder: Bool { false }

    /// The conversations the user can see: the rows on screen that are
    /// opaque and have something to draw (`rows_shown` of the UI scripts).
    var shownThreads: [Int] {
        let visible = rows(in: visibleRect)
        return (visible.lowerBound..<visible.upperBound).compactMap { index in
            guard let row = rowView(atRow: index, makeIfNecessary: false) as? ThreadRowView,
                  row.alphaValue == 1, !row.isHidden, row.bounds.width > 0 else { return nil }
            return row.model?.thread.id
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
        clicked?(pressed, event.modifierFlags.contains(.command) ? .command : event.modifierFlags.contains(.shift) ? .shift : .none)
    }
}

/// One row, which draws its items. It is a view of its own, so macOS keeps
/// its pixels: scrolling moves them without drawing.
final class ThreadRowView: NSTableRowView, NSViewToolTipOwner {
    private(set) var model: ThreadRowModel?
    private var style: ThreadListStyle?
    /// Computed when the row is first drawn at a width.
    private var items: [ThreadRowItem]?

    func show(_ model: ThreadRowModel, _ style: ThreadListStyle) {
        guard model != self.model || style !== self.style else { return }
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
    func content() -> [ThreadRowItem] {
        if let items { return items }
        guard let model, let style else { return [] }
        let made = model.items(style, width: bounds.width)
        items = made
        return made
    }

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
                ThreadSymbols.image(name, size, weight, color: color.withAlphaComponent(1))?
                    .draw(in: CGRect(x: style.pixel(item.rect.minX), y: style.pixel(item.rect.minY), width: item.rect.width, height: item.rect.height),
                          from: .zero, operation: .sourceOver, fraction: color.alphaComponent, respectFlipped: true, hints: nil)
            case .fill(let radius) where item.rect.height > 0:
                color.setFill()
                path(item.rect, radius: radius).fill()
            case .fill:
                break
            }
        }
    }

    /// Rounded as SwiftUI's `.continuous` corners.
    private func path(_ rect: CGRect, radius: CGFloat) -> NSBezierPath {
        radius > 0 ? NSBezierPath(cgPath: RoundedRectangle(cornerRadius: radius, style: .continuous).path(in: rect).cgPath) : NSBezierPath(rect: rect)
    }

    private func color(of item: ThreadRowItem, _ model: ThreadRowModel, _ style: ThreadListStyle) -> NSColor {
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
        guard let table = superview as? ThreadTableView else { return false }
        table.clicked?(table.row(for: self), .none)
        return true
    }
}
