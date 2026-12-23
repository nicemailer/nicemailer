import AppKit
import CoreText
import SwiftUI

// What a row of the mail list shows, and where: the texts, symbols and
// fills of one conversation, placed by plain functions (`ui.md`, "Liste").
// `RowTable` draws them.
//
// Why not SwiftUI views: the list is what the keys move through, and each
// key has 8 ms to reach the screen at 120 Hz. Built of SwiftUI views, a row
// is some thirty views to compare and lay out again, and half a page
// (`ctrl-d`) took 45 ms. Here a row is an array of rectangles, computed once
// and drawn by CoreText.

/// Everything one row depends on. Two equal values draw the same pixels, so
/// a row is drawn again only when its value changes.
struct ThreadRowModel: ListRow {
    let thread: ThreadSummary
    var target: String { "thread-\(thread.id)" }
    /// Its place in the list, for the alternate rows (`layout.zebra`).
    var index = 0
    /// Under the cursor.
    var cursor = false
    var marked = false
    /// Folder of the row, shown in "Everything" only (`nil` elsewhere).
    var folder: AppModel.FolderLabel? = nil
    /// The icon person / robot before the name (Quarantine only,
    /// `AppModel.listShowsSenderKind`).
    var showsKind = false
    /// The name of the target the AI suggests (`a` `s`).
    var suggestion: String? = nil
    /// Account name shown on unified rows when `layout.show_account_name`
    /// is on.
    var accountName: String? = nil
    /// The account's color, when `layout.account_colors` applies.
    var accountColor: NSColor? = nil
}

/// What every row of the list shares: the theme, the text size, the width.
///
/// Swift note: a `final class` compared by identity (`===`). Making one
/// measures fonts and sample dates, so the last ones are kept (`current`)
/// and a move of the cursor finds the same object again.
@MainActor
final class RowStyle {
    let stacked: Bool
    /// The widths of the columns, for the width of the list.
    let layout: RowLayout
    let rowHeight: CGFloat
    let font: NSFont
    let bold: NSFont
    /// Height of a line and place of its baseline, as SwiftUI has them.
    let lineHeight: CGFloat
    let ascent: CGFloat
    /// The text size factor, for the sizes written for 12 pt.
    let scale: CGFloat
    /// Pixels in a point: 2 on a Retina screen.
    let pixels: CGFloat
    let trailingPadding: CGFloat
    let rowInset: CGFloat
    let rowRadius: CGFloat
    let zebra: Bool
    let strongSelection: Bool
    let accountColorStyle: AccountColorStyle
    let folderIcons: Bool

    private struct Key: Equatable {
        let theme: ThemeView
        let stacked: Bool
        let width, scale, pixels: CGFloat
        let locale: String
    }
    private static var kept: [(key: Key, style: RowStyle)] = []

    /// The style of a list `width` points wide, in the theme and at the
    /// text size in effect.
    static func current(stacked: Bool, width: CGFloat, pixels: CGFloat) -> RowStyle {
        let key = Key(theme: Look.theme, stacked: stacked, width: width, scale: TextSize.shared.scale, pixels: pixels,
                      locale: Format.dates.geekDayMonth.locale.identifier)
        if let found = kept.first(where: { $0.key == key }) { return found.style }
        let style = RowStyle(key)
        // Two: the main window's, and that of the preview of the Settings.
        kept = [(key, style)] + kept.prefix(1)
        return style
    }

    private init(_ key: Key) {
        stacked = key.stacked
        layout = RowLayout(width: key.width)
        rowHeight = ListLayout.rowHeight(key.stacked ? .stacked : .columns)
        font = Fonts.scaled(RowLayout.fontSize)
        bold = Fonts.scaled(RowLayout.fontSize, weight: .bold)
        ascent = font.ascender.rounded()
        lineHeight = Self.lineHeight(of: font)
        scale = key.scale
        pixels = key.pixels
        trailingPadding = RowLayout.trailingPadding(key.theme)
        rowInset = key.scale * CGFloat(key.theme.layout.rowInset)
        rowRadius = key.scale * CGFloat(key.theme.layout.rowRadius)
        zebra = key.theme.layout.zebra
        strongSelection = Look.strongSelection(key.theme)
        accountColorStyle = Look.accountColorStyle
        folderIcons = Look.folderIcons
    }

    /// The height SwiftUI gives a line in `font`: asked to it, since the
    /// one of AppKit (`NSLayoutManager`) is a point less for the system
    /// font at some sizes. The rows keep the place of their lines so.
    private static func lineHeight(of font: NSFont) -> CGFloat {
        let key = "\(font.fontName) \(font.pointSize)"
        if let found = lineHeights[key] { return found }
        let height = NSHostingView(rootView: Text("0").font(Font(font))).fittingSize.height
        lineHeights[key] = height
        return height
    }
    private static var lineHeights: [String: CGFloat] = [:]

    // MARK: Colors

    /// The colors of the theme as they are in the appearance being drawn
    /// (light or dark), looked up once: the theme's own choose at each use.
    private var colors: [ColorKey: NSColor] = [:]
    enum ColorKey: Hashable { case ink(RowItem.Ink), selection, fainterSelection, cursor, marked, zebra }
    private var colorsAppearance: NSAppearance.Name?

    func color(_ key: ColorKey) -> NSColor {
        let appearance = NSAppearance.currentDrawing().name
        if appearance != colorsAppearance {
            colors = [:]
            colorsAppearance = appearance
        }
        if let found = colors[key] { return found }
        let color = switch key {
        case .ink(.text), .ink(.account): NSColor(Palette.text).resolved
        case .ink(.muted): NSColor(Palette.muted).resolved
        case .ink(.unread): NSColor(Palette.unread).resolved
        case .ink(.accent): NSColor(Palette.accentText).resolved
        case .ink(.error): NSColor(Palette.error).resolved
        case .ink(.flag): NSColor(Palette.flag).resolved
        case .ink(.markedBar): NSColor(Palette.markedBar).resolved
        case .selection: NSColor(Palette.selectionText).resolved
        case .fainterSelection: self.color(.selection).withAlphaComponent(self.color(.selection).alphaComponent * 0.8)
        case .cursor: NSColor(Palette.cursor).resolved
        case .marked: NSColor(Palette.marked).resolved
        case .zebra: NSColor(Palette.statusBar).resolved.withAlphaComponent(0.45)
        }
        colors[key] = color
        return color
    }

    // MARK: Measured texts

    /// A text ready to draw, on one line. It takes its color from the
    /// drawing context: the same line serves a row under the cursor or not.
    struct Line {
        let line: CTLine
        /// Rounded up to a whole pixel, as SwiftUI sizes a text.
        let width: CGFloat
    }
    private struct LineKey: Hashable {
        let text: String
        let bold: Bool
        /// The room left, for a text that is cut; nil for a whole one.
        let room: CGFloat?
        var cutsMiddle = false
    }
    private var lines: [LineKey: Line] = [:]

    /// `text` on one line, whole.
    func line(_ text: String, bold isBold: Bool = false) -> Line {
        let key = LineKey(text: text, bold: isBold, room: nil)
        if let found = lines[key] { return found }
        let made = CTLineCreateWithAttributedString(attributed(text, isBold))
        return keep(made, key)
    }

    /// `text` in at most `room` points, cut with "…" when it is longer: at
    /// its end, or in its middle (a file name keeps its extension).
    func line(_ text: String, bold isBold: Bool = false, room: CGFloat, cutsMiddle: Bool = false) -> Line {
        let whole = line(text, bold: isBold)
        guard whole.width > room else { return whole }
        let key = LineKey(text: text, bold: isBold, room: room, cutsMiddle: cutsMiddle)
        if let found = lines[key] { return found }
        func cut(to width: CGFloat) -> CTLine? {
            CTLineCreateTruncatedLine(whole.line, Double(width), cutsMiddle ? .middle : .end, line("…", bold: isBold).line)
        }
        guard room > 0, var made = cut(to: room) else { return Line(line: line("").line, width: 0) }
        // CoreText does not count a space it cuts after, and the "…" then
        // goes past the room by one character: aim shorter, by half a space
        // at a time, until the cut falls before that space.
        let step = max(1, line(" ", bold: isBold).width / 2)
        var aim = room
        while CTLineGetTypographicBounds(made, nil, nil, nil) > room, aim > room - 4 * step, let shorter = cut(to: aim - step) {
            aim -= step
            made = shorter
        }
        return keep(made, key)
    }

    private func attributed(_ text: String, _ isBold: Bool) -> NSAttributedString {
        NSAttributedString(string: text, attributes: [
            .font: isBold ? bold : font,
            NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String): true,
        ])
    }

    private func keep(_ line: CTLine, _ key: LineKey) -> Line {
        // Some thirty screens of rows: past that, start again rather than
        // keep every mail seen since the launch.
        if lines.count > 8_000 { lines.removeAll(keepingCapacity: true) }
        let made = Line(line: line, width: pixelsUp(CTLineGetTypographicBounds(line, nil, nil, nil)))
        lines[key] = made
        return made
    }

    func pixelsUp(_ x: CGFloat) -> CGFloat { (x * pixels).rounded(.up) / pixels }
    func pixel(_ x: CGFloat) -> CGFloat { (x * pixels).rounded() / pixels }
}

/// One thing drawn in a row.
struct RowItem {
    enum Kind {
        case text(RowStyle.Line)
        /// An SF Symbol, at `size` points.
        case symbol(String, size: CGFloat, weight: NSFont.Weight)
        case fill(radius: CGFloat)
        /// Nothing drawn: a place to click, or that the UI scripts look for.
        case area
    }
    /// The colors of the theme, named; `account` is the row's own.
    enum Ink { case text, muted, unread, accent, error, flag, markedBar, account }

    let kind: Kind
    var ink = Ink.text
    /// Secondary: a little fainter on a strong selection (`Look.ink`).
    var faint = false
    /// Keeps its color on a strong selection: what says something by its
    /// color alone (the bar of a marked row), and the arrow of the sender.
    var keepsInk = false
    /// In the row, from its top left corner.
    var rect: CGRect
    var tooltip: String? = nil
    /// The name the UI scripts know it by (`UIScript.frames`).
    var target: String? = nil
    /// What a click on it does, instead of a click on the row
    /// (`RowTable.act`).
    var action: String? = nil
}

@MainActor
extension ThreadRowModel {
    /// What the row shows, in a row `width` points wide.
    func items(_ style: RowStyle, width: CGFloat) -> [RowItem] {
        var b = ThreadRowBuilder(row: self, style: style, width: width)
        if style.stacked { b.stacked() } else { b.columns() }
        return b.items
    }

    /// What VoiceOver reads: the marks in words, then the texts of the row
    /// in the order of the columns.
    var spoken: String {
        var parts: [String] = []
        if thread.unreadCount > 0 { parts.append(L("unread")) }
        parts.append(SenderColumn.spoken(thread, showsKind: showsKind))
        if let mark = DraftMarks.listMark(thread) { parts.append(mark.label) }
        if thread.customSubject != nil { parts.append(L("private title")) }
        parts.append(subject)
        if let alias = thread.alias { parts.append(AliasLabel.full(alias)) }
        parts += thread.tags.map { "#\($0)" }
        if thread.hasAttachments { parts.append(L("with attachments")) }
        if thread.isFlagged { parts.append(L("flagged")) }
        if let folder { parts.append(folder.folder) }
        if let accountName { parts.append(accountName) }
        if let suggestion { parts.append(L("AI suggests %@", suggestion)) }
        parts.append(Format.geekListDate(thread.dateLastReceived))
        if thread.messageCount > 1 { parts.append("\(thread.messageCount)") }
        return parts.joined(separator: ", ")
    }

    /// The subject, or the words that say there is none.
    var subject: String { thread.shownSubject.isEmpty ? L("(no subject)") : thread.shownSubject }
}

/// Places the items of one row, from left to right.
///
/// The rules are those SwiftUI's stacks gave the list before: a column of
/// fixed width, or a group that shares the room left. In a group the subject
/// is served first; the alias and the tags share what it leaves, the
/// shortest first, and are cut before it.
@MainActor
struct ThreadRowBuilder {
    let row: ThreadRowModel
    let style: RowStyle
    let width: CGFloat
    private(set) var items: [RowItem] = []

    private var thread: ThreadSummary { row.thread }
    private var gap: CGFloat { style.layout.char }
    private var unread: Bool { thread.unreadCount > 0 }
    /// The color of the sender and the subject: the account's when the
    /// theme colors the text (`layout.account_color_style`).
    private var textInk: RowItem.Ink {
        style.accountColorStyle == .text && row.accountColor != nil ? .account : .text
    }

    init(row: ThreadRowModel, style: RowStyle, width: CGFloat) {
        self.row = row
        self.style = style
        self.width = width
    }

    // MARK: On one line

    /// Mark bar, unread dot, date, sender, paperclip, subject and tags, (in
    /// "Everything") folder, count, flag. Every column but the subject has a
    /// fixed width, the same for every row: the columns line up.
    ///
    /// The paperclip says the conversation has attachments, without a
    /// number, and sits before the subject: next to the message count at
    /// the end of the row, "📎 3" would read as three attachments.
    mutating func columns() {
        let l = style.layout, middle = style.rowHeight / 2
        var x = bars(barInset: 2, gapWhenMarked: 1) + gap

        let dot = style.line(RowLayout.unreadDot)
        if unread { text(dot, x: x + (l.dot - dot.width) / 2, middle: middle, ink: .unread) }
        x += l.dot + gap

        text(style.line(Format.geekListDate(thread.dateLastReceived), room: l.date), x: x, middle: middle, ink: .muted, faint: true)
        x += l.date + gap

        // In Quarantine the icon comes first, inside the column: the
        // columns after it stay where they are, and the name gives up the
        // room. A row without verdict keeps the blank place, so every name
        // starts at the same x.
        var nameX = x
        if row.showsKind {
            if let symbol = SenderColumn.kindSymbol(thread) {
                self.symbol(symbol, 10, .medium, ink: kindInk, centeredIn: nameX, l.icon, middle: middle)
            }
            nameX += l.icon + gap / 2
        }
        sender(x: nameX, room: x + l.sender - gap / 2 - nameX, middle: middle, layout: .columns)
        x += l.sender + gap

        if thread.hasAttachments {
            symbol("paperclip", 11, .medium, ink: .muted, faint: true, centeredIn: x, l.icon, middle: middle)
        }
        x += l.icon + gap

        // The end of the row, from the right.
        var end = width - style.trailingPadding
        if thread.isFlagged {
            symbol("flag.fill", 11, .semibold, ink: .flag, centeredIn: end - l.icon, l.icon, middle: middle, target: "flag-\(thread.id)")
        }
        end -= l.icon + gap
        if thread.messageCount > 1 {
            let count = style.line("\(thread.messageCount)", room: l.count)
            text(count, x: end - count.width, middle: middle, ink: .muted, faint: true)
        }
        end -= l.count + gap
        // The AI's suggestion, before the count: the target's name in the
        // accent colour, after an arrow, as the move it proposes.
        if let name = row.suggestion {
            let tag = style.line(AI.suggestionTag(name, narrow: l.narrowSuggestion))
            text(tag, x: end - tag.width, middle: middle, ink: .accent)
            end -= tag.width + gap
        }
        // Muted, fixed width. The account follows only when the subject
        // keeps enough room (`RowLayout.showsAccount`) and
        // `layout.show_account_name` is on; the reader always shows it.
        let account = l.showsAccount ? row.accountName : nil
        if let folder = row.folder {
            let column = l.folder(withAccount: account != nil, icons: style.folderIcons)
            var at = end - column
            if style.folderIcons {
                symbol(FolderIcon.symbol(forRole: folder.role), 11, .medium, ink: .muted, faint: true, centeredIn: at, l.icon,
                       middle: middle, tooltip: folder.folder)
                at += l.icon + gap
                if let account { accountText(account, x: at, column: l.account, middle: middle) }
            } else {
                let label = account.map { "\(folder.folder) · \($0)" } ?? folder.folder
                text(style.line(label, room: column), x: at, middle: middle, ink: .muted, faint: true)
            }
            end -= column + gap
        } else if let account {
            accountText(account, x: end - l.account, column: l.account, middle: middle)
            end -= l.account + gap
        }
        subject(x: x, end: end, middle: middle, withAlias: true)
    }

    // MARK: On three lines

    /// 1. the unread dot, the person (always bold, "→" when the user wrote
    ///    last, the icon person / robot in Quarantine), then on the right
    ///    the paperclip, the flag and the date;
    /// 2. the subject and its tags, then on the right the folder (in
    ///    "Everything"), the AI's suggestion and the number of messages;
    /// 3. the beginning of the latest message, muted.
    ///
    /// The same marks as on one line, in the same colours, so that
    /// switching presentation changes where things are, never what they
    /// mean.
    mutating func stacked() {
        let l = style.layout
        let left = bars(barInset: 3 * style.scale, gapWhenMarked: 1) + style.rowInset + 4 * style.scale
        let right = width - style.trailingPadding
        // The lines start under the name, as in Apple Mail.
        let under = left + l.dot + gap
        var top = style.scale * ListLayout.stackedPadding

        // 1. Who, and when. The line is as tall as its tallest symbol.
        var height = style.lineHeight
        for (shown, name, weight) in [(thread.hasAttachments, "paperclip", NSFont.Weight.medium), (thread.isFlagged, "flag.fill", .semibold)] where shown {
            height = max(height, RowSymbols.size(name, 11 * style.scale, weight).height)
        }
        var middle = top + height / 2
        let dot = style.line(RowLayout.unreadDot)
        if unread { text(dot, x: left + (l.dot - dot.width) / 2, middle: middle, ink: .unread) }
        var end = right
        let date = style.line(Format.geekListDate(thread.dateLastReceived))
        text(date, x: end - date.width, middle: middle, ink: .muted, faint: true)
        end -= date.width + gap
        if thread.isFlagged {
            end -= symbol("flag.fill", 11, .semibold, ink: .flag, endingAt: end, middle: middle, target: "flag-\(thread.id)") + gap
        }
        if thread.hasAttachments {
            end -= symbol("paperclip", 11, .medium, ink: .muted, faint: true, endingAt: end, middle: middle) + gap
        }
        var x = under
        if row.showsKind, let name = SenderColumn.kindSymbol(thread) {
            let size = RowSymbols.size(name, 10 * style.scale, .medium)
            symbol(name, 10, .medium, ink: kindInk, centeredIn: x, size.width, middle: middle)
            x += size.width + gap
        }
        // Three gaps at least between the name and what follows.
        sender(x: x, room: end - 2 * gap - x, middle: middle, layout: .stacked)
        top += height

        // 2. What about.
        height = max(style.lineHeight, subjectHeight)
        if row.folder != nil, style.folderIcons {
            height = max(height, RowSymbols.size(FolderIcon.symbol(forRole: row.folder?.role), 11 * style.scale, .medium).height)
        }
        middle = top + height / 2
        end = right
        if thread.messageCount > 1 {
            let count = style.line("\(thread.messageCount)")
            text(count, x: end - count.width, middle: middle, ink: .muted, faint: true)
            end -= count.width + gap
        }
        if let name = row.suggestion {
            let tag = style.line(AI.suggestionTag(name, narrow: true))
            text(tag, x: end - tag.width, middle: middle, ink: .accent)
            end -= tag.width + gap
        }
        if let folder = row.folder, style.folderIcons {
            if let account = row.accountName {
                let name = style.line(account)
                text(name, x: end - name.width, middle: middle, ink: .muted, faint: true, target: "row-account-\(thread.id)")
                end -= name.width + 4 * style.scale
            }
            end -= symbol(FolderIcon.symbol(forRole: folder.role), 11, .medium, ink: .muted, faint: true, endingAt: end,
                          middle: middle, tooltip: folder.folder) + gap
        } else if let label = row.folder.map({ f in row.accountName.map { "\(f.folder) · \($0)" } ?? f.folder }) ?? row.accountName {
            let name = style.line(label)
            text(name, x: end - name.width, middle: middle, ink: .muted, faint: true,
                 target: row.folder == nil ? "row-account-\(thread.id)" : nil)
            end -= name.width + gap
        }
        subject(x: under, end: end, middle: middle, withAlias: false)
        top += height

        // 3. How it begins.
        let snippet = style.line(ListLayout.snippetLine(thread.snippet), room: right - under)
        text(snippet, x: under, middle: top + style.lineHeight / 2, ink: .muted, faint: true)
        items.append(RowItem(kind: .area, rect: CGRect(x: under, y: top, width: right - under, height: 0),
                                   target: "snippet-\(thread.id)"))
    }

    // MARK: Pieces

    /// The bar of a marked row and that of the account, at the left edge;
    /// returns where they end.
    private mutating func bars(barInset: CGFloat, gapWhenMarked: CGFloat) -> CGFloat {
        if row.marked {
            items.append(RowItem(kind: .fill(radius: 0), ink: .markedBar, keepsInk: true,
                                       rect: CGRect(x: 0, y: 0, width: 2, height: style.rowHeight)))
        }
        guard style.accountColorStyle == .bar, row.accountColor != nil else { return 2 }
        let x = 2 + (row.marked ? gapWhenMarked : 0)
        let inset = style.stacked ? barInset : barInset * style.scale
        items.append(RowItem(kind: .fill(radius: style.rowRadius > 0 ? 1.5 : 0), ink: .account, keepsInk: true,
                                   rect: CGRect(x: x, y: inset, width: 3, height: style.rowHeight - 2 * inset)))
        return x + 3
    }

    /// The person in the accent colour: among the robots of Quarantine, the
    /// mail that most likely deserves the Inbox stands out.
    private var kindInk: RowItem.Ink { thread.correspondentKind == "person" ? .accent : .muted }

    /// The person the conversation is with, not the user who answered last;
    /// "→", muted, says the user spoke last and the conversation waits on
    /// them. A long name is cut, never the arrow.
    private mutating func sender(x: CGFloat, room: CGFloat, middle: CGFloat, layout: ListLayout) {
        let bold = ListLayout.senderIsBold(layout, unread: unread)
        var x = x, room = room
        if thread.lastIsMine {
            let arrow = style.line("\(SenderColumn.mark) ", bold: bold)
            // Not rounded: the name follows as in one text.
            let width = CTLineGetTypographicBounds(arrow.line, nil, nil, nil)
            text(arrow, x: x, middle: middle, ink: .muted, keepsInk: true)
            x += width
            room -= width
        }
        text(style.line(thread.correspondentName, bold: bold, room: room), x: x, middle: middle, ink: textInk)
    }

    /// The height of the subject's line, with its symbols.
    private var subjectHeight: CGFloat {
        var height = style.lineHeight
        if let mark = DraftMarks.listMark(thread) { height = max(height, RowSymbols.size(mark.icon, 11 * style.scale, .semibold).height) }
        if thread.customSubject != nil { height = max(height, RowSymbols.size("pencil", 10 * style.scale, .semibold).height) }
        return height
    }

    /// The subject, after the marks of a draft and of a private title, then
    /// the alias and the tags, between `x` and `end`.
    private mutating func subject(x start: CGFloat, end: CGFloat, middle: CGFloat, withAlias: Bool) {
        // What follows the subject, with its tooltip.
        var labels: [(text: String, ink: RowItem.Ink, tooltip: String?)] = []
        // The alias the latest mail used ("via billing"), muted like the
        // other details of the row; the whole address in its tooltip.
        if withAlias, let alias = thread.alias { labels.append((AliasLabel.list(alias), .muted, alias)) }
        labels += thread.tags.map { ("#\($0)", .accent, nil) }

        // A list too narrow for its fixed columns: no subject rather than
        // one over the folder.
        guard end - start > gap else { return }
        let small = 3 * style.scale
        // One gap after the subject and after each label.
        let room = max(0, end - start - gap * CGFloat(labels.count + 1))
        var x = start
        if let mark = DraftMarks.listMark(thread) {
            let size = RowSymbols.size(mark.icon, 11 * style.scale, .semibold)
            symbol(mark.icon, 11, .semibold, ink: .error, centeredIn: x, size.width, middle: middle, tooltip: mark.label,
                   target: "draft-mark-\(thread.id)")
            x += size.width + 2 * style.scale + small
        }
        if thread.customSubject != nil {
            let size = RowSymbols.size("pencil", 10 * style.scale, .semibold)
            symbol("pencil", 10, .semibold, ink: .muted, faint: true, centeredIn: x, size.width, middle: middle)
            x += size.width + small
        }
        let line = style.line(row.subject, room: room - (x - start))
        text(line, x: x, middle: middle, ink: textInk,
             tooltip: thread.customSubject == nil ? nil : L("Subject of the mail: %@", thread.subject))
        x += line.width
        items.append(RowItem(kind: .area, rect: CGRect(x: start, y: middle - subjectHeight / 2, width: x - start, height: 0),
                                   target: "subject-\(thread.id)"))
        guard !labels.isEmpty else { return }
        // The labels share the room left, the shortest first: each may take
        // an equal part of what remains, and leaves the rest to the others.
        var left = room - (x - start)
        var widths = labels.map { style.line($0.text).width }
        for (n, i) in widths.indices.sorted(by: { (widths[$0], $0) < (widths[$1], $1) }).enumerated() {
            widths[i] = style.line(labels[i].text, room: left / CGFloat(labels.count - n)).width
            left -= widths[i]
        }
        x += gap
        for (label, width) in zip(labels, widths) {
            // The same line again: a text cut to a width fits in it.
            let line = width == style.line(label.text).width ? style.line(label.text) : style.line(label.text, room: width)
            text(line, x: x, middle: middle, ink: label.ink, faint: label.ink == .muted, tooltip: label.tooltip)
            x += width + gap
        }
    }

    private mutating func accountText(_ name: String, x: CGFloat, column: CGFloat, middle: CGFloat) {
        text(style.line(name, room: column), x: x, middle: middle, ink: .muted, faint: true, target: "row-account-\(thread.id)")
    }

    private mutating func text(_ line: RowStyle.Line, x: CGFloat, middle: CGFloat, ink: RowItem.Ink, faint: Bool = false,
                               keepsInk: Bool = false, tooltip: String? = nil, target: String? = nil) {
        guard line.width > 0 else { return }
        items.append(RowItem(kind: .text(line), ink: ink, faint: faint, keepsInk: keepsInk,
                                   rect: CGRect(x: x, y: middle - style.lineHeight / 2, width: line.width, height: style.lineHeight),
                                   tooltip: tooltip, target: target))
    }

    /// A symbol of `size` points (for a 12 pt text) in the middle of a
    /// column.
    private mutating func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, ink: RowItem.Ink, faint: Bool = false,
                                 centeredIn x: CGFloat, _ column: CGFloat, middle: CGFloat, tooltip: String? = nil, target: String? = nil) {
        let s = RowSymbols.size(name, size * style.scale, weight)
        items.append(RowItem(kind: .symbol(name, size: size * style.scale, weight: weight), ink: ink, faint: faint,
                                   rect: CGRect(x: x + (column - s.width) / 2, y: middle - s.height / 2, width: s.width, height: s.height),
                                   tooltip: tooltip, target: target))
    }

    /// The same, ending at `end`; returns its width.
    private mutating func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, ink: RowItem.Ink, faint: Bool = false,
                                 endingAt end: CGFloat, middle: CGFloat, tooltip: String? = nil, target: String? = nil) -> CGFloat {
        let width = RowSymbols.size(name, size * style.scale, weight).width
        symbol(name, size, weight, ink: ink, faint: faint, centeredIn: end - width, width, middle: middle, tooltip: tooltip, target: target)
        return width
    }
}

/// The SF Symbols of the rows, made once for each size and color: making
/// one takes longer than drawing the row.
@MainActor
enum RowSymbols {
    private struct Key: Hashable {
        let name: String
        let size: CGFloat
        let weight: CGFloat
        let color: NSColor?
    }
    private static var kept: [Key: NSImage] = [:]

    /// The symbol in `color` (nil: only its size matters).
    static func image(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, color: NSColor?) -> NSImage? {
        let key = Key(name: name, size: size, weight: weight.rawValue, color: color)
        if let found = kept[key] { return found }
        var configuration = NSImage.SymbolConfiguration(pointSize: size, weight: weight)
        if let color { configuration = configuration.applying(.init(paletteColors: [color])) }
        let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(configuration)
        // A color dragged in the theme editor makes one at each step.
        if kept.count > 500 { kept.removeAll() }
        kept[key] = image
        return image
    }

    static func size(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight) -> CGSize {
        image(name, size, weight, color: nil)?.size ?? .zero
    }
}

private extension NSColor {
    /// The color in the appearance being drawn. The theme's colors choose
    /// between light and dark each time they are used; a copy with another
    /// alpha, or a key of a cache, needs the one in effect.
    var resolved: NSColor { NSColor(cgColor: cgColor) ?? self }
}
