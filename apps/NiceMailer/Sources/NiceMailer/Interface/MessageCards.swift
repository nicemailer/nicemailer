import AppKit

// The two looks a theme can give to the messages of the reader
// (`specifications/themes.md`, section 6.3): each in a rounded frame
// (`layout.message_cards`), and the initials of its sender before it
// (`layout.avatars`). The text reader draws them with the types below, the
// HTML reader with `MessageCard.css`; both use the same lengths, written for
// a 12 pt text, so that `v h` moves nothing.

/// The rounded frame of one message.
enum MessageCard {
    /// Room between the frame and what it holds, on the sides and above and
    /// below, the radius of its corners, and the gap between two frames.
    static let sidePadding: CGFloat = 12
    static let verticalPadding: CGFloat = 8
    static let radius: CGFloat = 8
    static let gap: CGFloat = 8
    /// The thickness of the line.
    static let border: CGFloat = 1

    /// Puts the text of one message, from `start` to the end of `text`, in a
    /// frame of its own.
    ///
    /// The frame is added around what the paragraphs already are in: the
    /// tiles of the attachments are cells of a table (`TextReader.tiles`),
    /// which stays a table, inside the frame.
    ///
    /// AppKit note: consecutive paragraphs whose styles hold the *same*
    /// `NSTextBlock` object are laid out in one block. One object per
    /// message gives one frame per message.
    @MainActor
    static func enclose(_ text: NSMutableAttributedString, from start: Int, color: NSColor) {
        let range = NSRange(location: start, length: text.length - start)
        guard range.length > 0 else { return }
        let block = MessageCardBlock(color: color)
        // Swift note: the changes are made after the enumeration, not while
        // the string is being walked.
        var styles: [(NSParagraphStyle, NSRange)] = []
        text.enumerateAttribute(.paragraphStyle, in: range) { value, part, _ in
            styles.append((value as? NSParagraphStyle ?? .default, part))
        }
        for (style, part) in styles {
            // `mutableCopy` returns `Any`; on a paragraph style it is always
            // a mutable paragraph style.
            let boxed = style.mutableCopy() as! NSMutableParagraphStyle
            boxed.textBlocks = [block] + style.textBlocks
            text.addAttribute(.paragraphStyle, value: boxed, range: part)
        }
    }

    /// Removes the empty lines that end the message begun at `start`, but
    /// for the line break that ends its last line: between two messages
    /// without frames they are the gap, inside a frame they would only make
    /// its foot deeper than its head.
    ///
    /// After the tiles of the attachments, one line stays, 1 pt high: AppKit
    /// forgets the padding at the foot of a block that ends with a table,
    /// and the tiles would be drawn over the frame.
    static func trimEnd(_ text: NSMutableAttributedString, from start: Int) {
        let string = text.string as NSString
        var end = string.length
        func inTable(_ at: Int) -> Bool {
            (text.attribute(.paragraphStyle, at: at, effectiveRange: nil) as? NSParagraphStyle)?.textBlocks.isEmpty == false
        }
        while end - start >= 2, string.character(at: end - 1) == 10, string.character(at: end - 2) == 10,
              !inTable(end - 2) { end -= 1 }
        text.deleteCharacters(in: NSRange(location: end, length: string.length - end))
        if end - start >= 2, inTable(end - 2), !inTable(end - 1) {
            let thin = NSMutableParagraphStyle()
            thin.minimumLineHeight = 1
            thin.maximumLineHeight = 1
            text.addAttribute(.paragraphStyle, value: thin, range: NSRange(location: end - 1, length: 1))
        }
    }

    /// The same looks in the HTML reader's page. The class `card` is on the
    /// `<details>` of a message, `avatar` on the initials in its line.
    ///
    /// The colour of the line is the gray of the page's other lines. The
    /// `prefers-color-scheme` query follows the app's appearance, as the rest
    /// of the page (`ReaderColumn.threadHTML`).
    static func css(lightText: String, darkText: String) -> String {
        """
        details.card { box-sizing: border-box; border: \(px(border)) solid #8884; border-radius: \(px(radius));
                       padding: \(px(verticalPadding)) \(px(sidePadding)); margin: 0 0 \(px(gap)); }
        /* The initials at the left of the lines of the header, which all
           start after them. Not selected with the text: not the mail's. */
        summary.initials { position: relative; min-height: \(px(SenderInitials.size)); line-height: \(px(SenderInitials.size));
                           padding-left: \(px(SenderInitials.indent)); }
        summary.initials .rcpt { line-height: normal; }
        summary .avatar { position: absolute; left: 0; top: 0; width: \(px(SenderInitials.size)); height: \(px(SenderInitials.size));
                          border-radius: 50%; background-color: #8884; color: \(lightText); text-align: center;
                          font-size: \(px(SenderInitials.fontSize)); font-weight: 600; -webkit-user-select: none; }
        @media (prefers-color-scheme: dark) { summary .avatar { color: \(darkText); } }
        """
    }

    private static func px(_ length: CGFloat) -> String { "\(Int(length))px" }
}

/// The block that draws the frame: AppKit's own borders have square corners.
///
/// Swift note: `NSTextBlock` is an Objective-C class that can be archived,
/// so a subclass must provide `init?(coder:)`, though nothing archives ours.
final class MessageCardBlock: NSTextBlock {
    private let color: NSColor
    /// Read once, at the text size of the moment: a new size builds the
    /// text again (`TextReader.refresh`), and AppKit may draw the block from
    /// code that is not bound to the main actor, where `scaled` is not
    /// available.
    private let radius: CGFloat

    @MainActor
    init(color: NSColor) {
        self.color = color
        radius = scaled(MessageCard.radius)
        super.init()
        // AppKit note: without a width of its own, a block that is not a
        // cell of a table is never asked to draw its background.
        setContentWidth(100, type: .percentageValueType)
        for edge in [NSRectEdge.minX, .maxX] {
            setWidth(scaled(MessageCard.sidePadding), type: .absoluteValueType, for: .padding, edge: edge)
        }
        for edge in [NSRectEdge.minY, .maxY] {
            setWidth(scaled(MessageCard.verticalPadding), type: .absoluteValueType, for: .padding, edge: edge)
        }
    }

    required init?(coder: NSCoder) {
        color = .separatorColor
        radius = MessageCard.radius
        super.init(coder: coder)
    }

    /// Called by the layout manager with the whole frame of the block, even
    /// when only a part of it is redrawn. `color` is dynamic: it resolves
    /// here, for the appearance being drawn.
    override func drawBackground(withFrame frameRect: NSRect, in controlView: NSView?, characterRange charRange: NSRange,
                                 layoutManager: NSLayoutManager) {
        // Half of the line inside, so that it is not cut at the edges.
        let rect = frameRect.insetBy(dx: MessageCard.border / 2, dy: MessageCard.border / 2)
        let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
        path.lineWidth = MessageCard.border
        color.setStroke()
        path.stroke()
    }
}

/// The initials of a sender, in a disc before its message. Made from the
/// name the mail gives: nothing is asked to the network nor to Contacts.
enum SenderInitials {
    /// Diameter of the disc, size of its letters, and where the text beside
    /// it starts, for a 12 pt text.
    static let size: CGFloat = 20
    static let fontSize: CGFloat = 9
    static let indent: CGFloat = 28

    /// The first letters of the first and last words of `name` ("Alice de
    /// la Tour": AT), of one word its first letter. What is in parentheses
    /// is a remark, not a name ("Alice (via Forum)": A), unless nothing else
    /// is left. Without a name, or when the name is an address, the words
    /// are those before its `@` ("alice.martin@example.org": AM). "?" when
    /// there is no letter nor digit at all.
    static func of(name: String?, address: String?) -> String {
        for candidate in [name, address] {
            guard let candidate else { continue }
            let plain = candidate.replacing(#/\([^)]*\)/#, with: " ")
            for text in [plain, candidate] {
                let found = initials(text)
                if !found.isEmpty { return found }
            }
        }
        return "?"
    }

    private static func initials(_ text: String) -> String {
        var words: [Substring]
        if let at = text.firstIndex(of: "@"), !text[..<at].contains(where: \.isWhitespace) {
            words = text[..<at].split { !$0.isLetter && !$0.isNumber }
        } else {
            words = text.split(whereSeparator: \.isWhitespace)
        }
        // Swift note: a `Character` is what the reader sees as one letter,
        // accents included; `uppercased()` may give several ("ß": "SS"), of
        // which the first is kept.
        let letters = words.compactMap { $0.first { $0.isLetter || $0.isNumber } }
            .compactMap { $0.uppercased().first }
        guard let first = letters.first else { return "" }
        return letters.count > 1 ? "\(first)\(letters[letters.count - 1])" : "\(first)"
    }

    /// The disc as a character of the text reader, centered on the line of
    /// 12 pt text beside it.
    @MainActor
    static func attachment(_ initials: String) -> NSAttributedString {
        let side = scaled(size)
        let font = Fonts.scaled(fontSize, weight: .semibold)
        let disc = NSColor(Palette.muted), ink = NSColor(Palette.text)
        // AppKit note: the handler runs each time the image is drawn, in the
        // appearance of the moment, so the dynamic colours follow it.
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            disc.withAlphaComponent(0.25).setFill()
            NSBezierPath(ovalIn: rect).fill()
            let letters = NSAttributedString(string: initials, attributes: [.font: font, .foregroundColor: ink])
            let box = letters.size()
            // Centered on the capitals, not on the line, which keeps room
            // for descenders the initials do not have.
            let baseline = rect.midY - font.capHeight / 2
            letters.draw(at: NSPoint(x: rect.midX - box.width / 2, y: baseline + font.descender))
            return true
        }
        let attachment = NSTextAttachment()
        attachment.image = image
        attachment.bounds = CGRect(x: 0, y: (Fonts.scaled(12).capHeight - side) / 2, width: side, height: side)
        return NSAttributedString(attachment: attachment)
    }
}
