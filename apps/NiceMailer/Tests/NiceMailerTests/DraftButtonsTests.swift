import AppKit
import Testing
@testable import NiceMailer

/// The buttons of a draft in the text reader (`DraftButtons`): bordered, as
/// in the HTML reader.
@MainActor
struct DraftButtonsTests {
    private func line(origin: String? = nil) -> NSAttributedString {
        DraftButtons.line([("Continue", "nm://draft/2/resume", "Go on (↩)"), ("Discard it", "nm://draft/2/discard", "Delete (⌘⎋)")],
                          origin: origin, color: .blue, muted: .gray)
    }

    /// The character ranges of the borders.
    private func borders(_ text: NSAttributedString) -> [NSRange] {
        var found: [NSRange] = []
        text.enumerateAttribute(.buttonBorder, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            if value != nil { found.append(range) }
        }
        return found
    }

    @Test func eachActionHasItsBorderAndItsLinkUpToTheBorder() {
        let text = line(origin: "Written by an AI agent")
        let found = borders(text)
        // The padding is in the button; the spaces do not break.
        #expect(found.map { (text.string as NSString).substring(with: $0) }
            == ["\u{A0}Continue\u{A0}", "\u{A0}Discard\u{A0}it\u{A0}"])
        for (range, action) in zip(found, ["resume", "discard"]) {
            var linked = NSRange()
            let url = text.attribute(.link, at: range.location, longestEffectiveRange: &linked,
                                     in: NSRange(location: 0, length: text.length)) as? URL
            #expect(url?.absoluteString == "nm://draft/2/\(action)")
            #expect(linked == range)
            let tip = text.attribute(.toolTip, at: range.location, effectiveRange: nil) as? String
            #expect(tip == (action == "resume" ? "Go on (↩)" : "Delete (⌘⎋)"))
        }
        // Who wrote it is a note, not a button.
        #expect(text.string.hasSuffix("Written by an AI agent"))
        #expect(NSMaxRange(found[1]) < text.length - "Written by an AI agent".count)
    }

    /// Drawn for real: the four sides of each button, nothing between them.
    @Test func theBordersAreDrawn() throws {
        let storage = NSTextStorage()
        let layout = ButtonLayoutManager()
        let container = NSTextContainer(size: NSSize(width: 400, height: 1000))
        container.lineFragmentPadding = 0
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        let view = NSTextView(frame: NSRect(x: 0, y: 0, width: 400, height: 80), textContainer: container)
        view.textContainerInset = NSSize(width: 10, height: 10)
        view.drawsBackground = false
        // Only the borders are visible, in a colour easy to find.
        let text = NSMutableAttributedString(attributedString: line())
        let ranges = borders(text)
        text.addAttribute(.foregroundColor, value: NSColor.clear, range: NSRange(location: 0, length: text.length))
        text.removeAttribute(.link, range: NSRange(location: 0, length: text.length))
        for range in ranges { text.addAttribute(.buttonBorder, value: NSColor.red, range: range) }
        storage.setAttributedString(text)
        layout.ensureLayout(for: container)

        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let scale = CGFloat(rep.pixelsWide) / view.bounds.width
        func red(_ x: CGFloat, _ y: CGFloat) -> Bool {
            guard let c = rep.colorAt(x: Int(x * scale), y: Int(y * scale))?.usingColorSpace(.deviceRGB) else { return false }
            return c.alphaComponent > 0.4 && c.redComponent > 0.8 && c.greenComponent < 0.4
        }
        let origin = view.textContainerOrigin
        let frames = ranges.map { range in
            layout.boundingRect(forGlyphRange: layout.glyphRange(forCharacterRange: range, actualCharacterRange: nil),
                                in: container).offsetBy(dx: origin.x, dy: origin.y)
        }
        try #require(frames.count == 2)
        for frame in frames {
            #expect(red(frame.midX, frame.minY + 0.5), "top")
            #expect(red(frame.midX, frame.maxY - 0.5), "bottom")
            #expect(red(frame.minX + 0.5, frame.midY), "left")
            #expect(red(frame.maxX - 0.5, frame.midY), "right")
            #expect(!red(frame.midX, frame.midY))
        }
        let gap = frames[1].minX - frames[0].maxX
        #expect(abs(gap - scaled(DraftButtons.gap)) < 0.5)
        #expect(!red(frames[0].maxX + gap / 2, frames[0].midY))
    }
}
