import AppKit
import Testing
@testable import NiceMailer

/// The frames and the initials of the messages of the reader
/// (`MessageCards.swift`, `layout.message_cards` and `layout.avatars`).
@MainActor
struct MessageCardsTests {
    // MARK: Initials

    @Test(arguments: [
        ("Claire Morel", "CM"), ("Alice", "A"), ("Hugo de la Plaine", "HP"), ("élodie brun", "ÉB"),
        // Marks around the words are not letters.
        ("\"Morel, Claire\"", "MC"), ("Atelier 🪵", "A"), ("3 Suisses", "3S"),
        // A remark in parentheses is not a name, unless alone.
        ("Alice (via Forum)", "A"), ("(Forum)", "F"),
        // A name that is an address: the words before its @.
        ("claire.morel@example.org", "CM"), ("田中 太郎", "田太"),
    ])
    func initialsOfAName(name: String, expected: String) {
        #expect(SenderInitials.of(name: name, address: "x@example.org") == expected)
    }

    @Test func withoutANameTheAddressGivesTheInitials() {
        #expect(SenderInitials.of(name: nil, address: "claire.morel@example.org") == "CM")
        #expect(SenderInitials.of(name: "", address: "info@example.org") == "I")
        #expect(SenderInitials.of(name: "***", address: "info@example.org") == "I")
        #expect(SenderInitials.of(name: nil, address: nil) == "?")
    }

    // MARK: Frames

    /// A text of two messages, each in its frame, laid out 400 pt wide.
    private func twoMessages() -> (NSTextView, NSMutableAttributedString) {
        let text = NSMutableAttributedString()
        let font: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 12)]
        text.append(NSAttributedString(string: "one\nmore\n\n\n", attributes: font))
        MessageCard.trimEnd(text, from: 0)
        MessageCard.enclose(text, from: 0, color: .red)
        text.append(NSAttributedString(string: "\n", attributes: font))
        let second = text.length
        text.append(NSAttributedString(string: "two\n", attributes: font))
        MessageCard.enclose(text, from: second, color: .red)
        let view = NSTextView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.drawsBackground = false
        view.layoutManager?.ensureLayout(for: view.textContainer!)
        view.textStorage?.setAttributedString(text)
        return (view, text)
    }

    @Test func theEmptyLinesAtTheFootOfAMessageAreRemoved() {
        #expect(twoMessages().1.string == "one\nmore\n\ntwo\n")
        // Not those of the message before.
        let text = NSMutableAttributedString(string: "a\n\n\n")
        MessageCard.trimEnd(text, from: 3)
        #expect(text.string == "a\n\n\n")
    }

    /// After a table, a line of 1 pt keeps the padding of the frame's foot.
    @Test func aThinLineStaysAfterTheTiles() throws {
        let cell = NSTextTableBlock(table: NSTextTable(), startingRow: 0, rowSpan: 1, startingColumn: 0, columnSpan: 1)
        let style = NSMutableParagraphStyle()
        style.textBlocks = [cell]
        let text = NSMutableAttributedString(string: "file\n", attributes: [.paragraphStyle: style])
        text.append(NSAttributedString(string: "\n\n"))
        MessageCard.trimEnd(text, from: 0)
        #expect(text.string == "file\n\n")
        let last = try #require(text.attribute(.paragraphStyle, at: 5, effectiveRange: nil) as? NSParagraphStyle)
        #expect(last.maximumLineHeight == 1)
    }

    @Test func theParagraphsOfAMessageShareAFrameOfItsOwn() {
        let text = twoMessages().1
        func block(_ at: Int) -> NSTextBlock? {
            (text.attribute(.paragraphStyle, at: at, effectiveRange: nil) as? NSParagraphStyle)?.textBlocks.first
        }
        #expect(block(0) is MessageCardBlock)
        #expect(block(0) === block(5))
        #expect(block(9) == nil, "the gap is outside of the frames")
        #expect(block(10) is MessageCardBlock)
        #expect(block(10) !== block(0))
    }

    /// The tiles of the attachments stay cells of their table, in the frame.
    @Test func aTableStaysATableInsideTheFrame() {
        let cell = NSTextTableBlock(table: NSTextTable(), startingRow: 0, rowSpan: 1, startingColumn: 0, columnSpan: 1)
        let style = NSMutableParagraphStyle()
        style.textBlocks = [cell]
        let text = NSMutableAttributedString(string: "file\n", attributes: [.paragraphStyle: style])
        MessageCard.enclose(text, from: 0, color: .red)
        let blocks = (text.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?.textBlocks ?? []
        #expect(blocks.count == 2)
        #expect(blocks.first is MessageCardBlock)
        #expect(blocks.last === cell)
    }

    /// Drawn for real: AppKit asks a block to draw itself only under
    /// conditions its attributes do not show (`setContentWidth`).
    @Test func theFramesAreDrawnFromEdgeToEdge() throws {
        let view = twoMessages().0
        let rep = try #require(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: rep)
        let scale = CGFloat(rep.pixelsWide) / view.bounds.width
        func red(_ x: CGFloat, _ y: CGFloat) -> Bool {
            guard let c = rep.colorAt(x: Int(x * scale), y: Int(y * scale))?.usingColorSpace(.deviceRGB) else { return false }
            return c.alphaComponent > 0.5 && c.redComponent > 0.8 && c.greenComponent < 0.4
        }
        // Down the middle: the top and the bottom of each of the two frames.
        var lines = 0, inside = false
        for step in 0..<Int(view.bounds.height * scale) {
            let hit = red(200, CGFloat(step) / scale)
            if hit && !inside { lines += 1 }
            inside = hit
        }
        #expect(lines == 4)
        let middle = scaled(MessageCard.verticalPadding) + 12
        #expect(red(0.5, middle))
        #expect(red(399.5, middle))
        #expect(!red(0.5, 0.5), "the corner is rounded")
    }

    // MARK: In the blocks of the reader

    private func thread(_ n: Int) throws -> ThreadView {
        let messages = (1...n).map { id in
            """
            {"id": \(id), "folder_id": 1, "folder_role": "inbox", "subject": "Devis", "from_name": "Claire Morel",
             "from_addr": "claire@example.org", "to": [], "cc": [], "date_sent": null, "date_received": \(1_700_000_000 + id),
             "body_text": "Bonjour", "is_seen": true, "is_flagged": false, "is_answered": false, "has_attachments": false,
             "auth_result": "pass", "body_html": null, "has_remote_content": false, "from_body_format": null,
             "segments": [{"kind": "text", "text": "Bonjour", "depth": 0, "hidden": false, "in_thread": false}],
             "only_quotes": false, "no_text": false, "expanded": \(id == n), "show_recipients": false, "attachments": [],
             "unsubscribe": null, "tracking_pixels": 0, "links": []}
            """
        }
        let json = """
        {"id": 1, "subject": "Devis", "messages": [\(messages.joined(separator: ","))], "tags": [],
         "correspondent": "claire@example.org", "correspondent_groups": [], "as_of": {"epoch": "e", "seq": 1}}
        """
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(ThreadView.self, from: Data(json.utf8))
    }

    /// Before each header, folded or not; a click folds only a conversation.
    @Test func theInitialsComeBeforeEachHeaderWhenTheThemeShowsThem() throws {
        let blocks = ThreadDisplay.blocks(try thread(2), .init(), avatars: true)
        #expect(blocks[0] == .initials(messageId: 1, text: "CM", foldable: true))
        if case .header(1, true, _, _, _, _, _, _, _) = blocks[1] {} else { Issue.record("\(blocks[1])") }
        #expect(blocks.contains(.initials(messageId: 2, text: "CM", foldable: true)))
        #expect(ThreadDisplay.blocks(try thread(1), .init(), avatars: true).first
            == .initials(messageId: 1, text: "CM", foldable: false))
        let without = ThreadDisplay.blocks(try thread(2), .init())
        #expect(!without.contains { if case .initials = $0 { true } else { false } })
    }
}
