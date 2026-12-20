import AppKit

// The buttons under the header of a draft (`DraftMarks.actions`,
// `docs/thread-display.md`, "Drafts in a conversation") in the text reader:
// links of its text, each with a rounded border, as the CSS `.draft-actions`
// gives them in the HTML reader. Both use the same lengths, written for a
// 12 pt text.

extension NSAttributedString.Key {
    /// On the characters of a button: its border, drawn by
    /// `ButtonLayoutManager`. The value is the colour of the line.
    static let buttonBorder = NSAttributedString.Key("NiceMailerButtonBorder")
}

enum DraftButtons {
    /// Room between the border and the label, the gap between two buttons,
    /// the radius of the corners and the thickness of the line.
    static let sidePadding: CGFloat = 8
    static let verticalPadding: CGFloat = 3
    static let gap: CGFloat = 6
    static let radius: CGFloat = 5
    static let border: CGFloat = 1
    /// The gray of the HTML buttons (`#8886`), readable on light and dark.
    static let borderColor = NSColor(srgbRed: 0x88 / 255, green: 0x88 / 255, blue: 0x88 / 255, alpha: 0x66 / 255)

    /// The line of buttons, without its line break, then `origin` (who wrote
    /// the draft), muted.
    ///
    /// The padding is made of characters that carry the link, so a click
    /// anywhere inside the border works, not only on the label. The line is
    /// as high as a button: the border stays within the line, where AppKit
    /// redraws and finds the link.
    @MainActor
    static func line(_ buttons: [(label: String, link: String, tip: String)], origin: String?,
                     color: NSColor, muted: NSColor) -> NSAttributedString {
        let font = Fonts.scaled(12, weight: .medium)
        let out = NSMutableAttributedString()
        for (i, button) in buttons.enumerated() {
            if i > 0 { out.append(space(width: scaled(gap), font: font)) }
            let text = NSMutableAttributedString(attributedString: space(width: scaled(sidePadding), font: font))
            // Unbreakable spaces: a button never continues on the next line.
            text.append(NSAttributedString(string: button.label.replacingOccurrences(of: " ", with: "\u{A0}"),
                                           attributes: [.font: font]))
            text.append(space(width: scaled(sidePadding), font: font))
            var attributes: [NSAttributedString.Key: Any] = [
                .foregroundColor: color, .buttonBorder: borderColor, .toolTip: button.tip,
            ]
            if let url = URL(string: button.link) { attributes[.link] = url }
            text.addAttributes(attributes, range: NSRange(location: 0, length: text.length))
            out.append(text)
        }
        if let origin {
            out.append(space(width: scaled(2 * gap), font: font))
            out.append(NSAttributedString(string: origin, attributes: [.font: Fonts.scaled(12), .foregroundColor: muted]))
        }
        let style = NSMutableParagraphStyle()
        style.minimumLineHeight = ceil(font.ascender - font.descender + 2 * scaled(verticalPadding))
        // AppKit puts the room of a higher line above the text: the text is
        // raised by half of it, to be in the middle of the border.
        out.addAttributes([.paragraphStyle: style, .baselineOffset: scaled(verticalPadding)],
                          range: NSRange(location: 0, length: out.length))
        return out
    }

    /// An unbreakable space of an exact width, whatever the font of the
    /// theme: the kerning adds what its own space lacks.
    private static func space(width: CGFloat, font: NSFont) -> NSAttributedString {
        let own = ("\u{A0}" as NSString).size(withAttributes: [.font: font]).width
        return NSAttributedString(string: "\u{A0}", attributes: [.font: font, .kern: width - own])
    }
}

/// The layout manager of the text reader: AppKit's, which also draws the
/// border of the buttons. AppKit has no attribute for a border around a few
/// characters (`NSTextBlock` frames whole paragraphs, see `MessageCardBlock`).
final class ButtonLayoutManager: NSLayoutManager {
    override func drawBackground(forGlyphRange glyphsToShow: NSRange, at origin: NSPoint) {
        super.drawBackground(forGlyphRange: glyphsToShow, at: origin)
        guard let storage = textStorage else { return }
        let shown = characterRange(forGlyphRange: glyphsToShow, actualGlyphRange: nil)
        // Cheap on a long mail: the enumeration goes by runs of attributes,
        // and only over the part being drawn.
        storage.enumerateAttribute(.buttonBorder, in: shown) { value, part, _ in
            guard let color = value as? NSColor else { return }
            // The whole button, even when only a part of it is redrawn.
            var whole = NSRange()
            _ = storage.attribute(.buttonBorder, at: part.location, longestEffectiveRange: &whole,
                                  in: NSRange(location: 0, length: storage.length))
            let glyphs = glyphRange(forCharacterRange: whole, actualCharacterRange: nil)
            guard glyphs.length > 0,
                  let container = textContainer(forGlyphAt: glyphs.location, effectiveRange: nil) else { return }
            // Half of the line inside, so that it is not cut at the edges.
            let rect = boundingRect(forGlyphRange: glyphs, in: container)
                .offsetBy(dx: origin.x, dy: origin.y)
                .insetBy(dx: DraftButtons.border / 2, dy: DraftButtons.border / 2)
            // Never more than half of the height, for a very small text.
            let radius = min(DraftButtons.radius, rect.height / 2)
            let path = NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius)
            path.lineWidth = DraftButtons.border
            color.setStroke()
            path.stroke()
        }
    }
}
