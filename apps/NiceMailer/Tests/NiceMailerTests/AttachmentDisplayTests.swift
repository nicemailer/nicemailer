import AppKit
import Testing
import UniformTypeIdentifiers
@testable import NiceMailer

/// Presentation of attachments (`AttachmentDisplay`) and their place in the
/// reader's blocks (`ThreadDisplay`).
@MainActor
struct AttachmentDisplayTests {
    func file(_ name: String?, _ mime: String, size: Int = 1000, id: Int = 1) -> AttachmentView {
        AttachmentView(id: id, filename: name, mimeType: mime, size: size)
    }

    /// The type for the icon of macOS (`layout.attachments = "rows"`): the
    /// extension first, as the Finder does, then the MIME type, else data.
    @Test func theTypeOfAFileComesFromItsExtensionThenItsMimeType() {
        let t = AttachmentDisplay.contentType
        #expect(t("application/octet-stream", "budget.xlsx").conforms(to: .spreadsheet))
        #expect(t("application/pdf", "devis.pdf") == .pdf)
        #expect(t("image/png", nil) == .png)
        #expect(t("application/pdf", "sans-extension") == .pdf)
        #expect(t("application/x-nothing-known", "fichier") == .data)
        #expect(t("application/x-nothing-known", "fichier.zzzqqq") == .data)
    }

    /// A row per file: the icon, the whole name, never cut, then the size;
    /// the whole row a link to the file.
    @Test func rowsShowTheWholeNameWithTheIconOfMacOS() throws {
        let long = "Rapport annuel de l'association des riverains du quartier nord 2025 version finale.pdf"
        let text = AttachmentDisplay.rowsText([file(long, "application/pdf", size: 245_000, id: 7),
                                               file("photo.png", "image/png", id: 8)])
        let lines = text.string.split(separator: "\n")
        #expect(lines.count == 2)
        #expect(text.string.contains(long), "the name is never cut")
        #expect(text.string.contains(AttachmentDisplay.size(245_000)))
        // An icon (an attachment of the text) at the start of each row.
        var icons = 0
        text.enumerateAttribute(.attachment, in: NSRange(location: 0, length: text.length)) { v, _, _ in
            if (v as? NSTextAttachment)?.image != nil { icons += 1 }
        }
        #expect(icons == 2)
        // Each row, icon included, is the link to its file.
        let first = text.attribute(.link, at: 0, effectiveRange: nil) as? URL
        #expect(first?.absoluteString == "nm://attachment/7")
        let second = (text.string as NSString).range(of: "photo.png").location
        #expect((text.attribute(.link, at: second, effectiveRange: nil) as? URL)?.absoluteString == "nm://attachment/8")
        // A long name wraps under the name, not under the icon.
        let style = try #require(text.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)
        #expect(style.headIndent > 0 && style.lineBreakMode == .byWordWrapping)
    }

    @Test func iconsFollowTheTypeThenTheExtension() {
        let s = AttachmentDisplay.symbol
        #expect(s("application/pdf", "devis.pdf") == "doc.richtext")
        #expect(s("image/jpeg", "IMG_1.jpg") == "photo")
        #expect(s("audio/mpeg", "a.mp3") == "waveform")
        #expect(s("video/mp4", "v.mp4") == "film")
        #expect(s("text/calendar", "invite.ics") == "calendar")
        #expect(s("text/vcard", nil) == "person.crop.rectangle")
        #expect(s("message/rfc822", nil) == "envelope")
        #expect(s("application/zip", "a.zip") == "doc.zipper")
        #expect(s("text/plain", "notes.txt") == "doc.plaintext")
        // Office files: by type, or by extension when sent as bytes.
        #expect(s("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "a.docx") == "doc.text")
        #expect(s("application/octet-stream", "budget.XLSX") == "tablecells")
        #expect(s("application/octet-stream", "slides.pptx") == "rectangle.on.rectangle")
        #expect(s("application/octet-stream", "script.sh") == "chevron.left.forwardslash.chevron.right")
        // Unknown: a plain document.
        #expect(s("application/octet-stream", "data.bin") == "doc")
        #expect(s("application/octet-stream", nil) == "doc")
    }

    @Test func namesSizesAndCuts() {
        #expect(AttachmentDisplay.name(file("devis.pdf", "application/pdf")) == "devis.pdf")
        #expect(AttachmentDisplay.name(file(nil, "application/pdf")) == L("Unnamed attachment"))
        #expect(AttachmentDisplay.name(file("  ", "application/pdf")) == L("Unnamed attachment"))
        #expect(!AttachmentDisplay.size(245_000).isEmpty)
        // Cut in the middle, the extension kept.
        let cut = AttachmentDisplay.middleTruncated("Rapport-annuel-du-conseil-2025.pdf", max: 20)
        #expect(cut.count == 20 && cut.hasSuffix("2025.pdf") && cut.contains("…"))
        #expect(AttachmentDisplay.middleTruncated("court.pdf", max: 20) == "court.pdf")
    }

    @Test func graphicsAreImagesByTypeOrExtension() {
        #expect(AttachmentDisplay.isGraphic(mimeType: "image/png", filename: "logo.png"))
        #expect(AttachmentDisplay.isGraphic(mimeType: "application/octet-stream", filename: "photo.HEIC"))
        #expect(!AttachmentDisplay.isGraphic(mimeType: "application/pdf", filename: "devis.pdf"))
        #expect(!AttachmentDisplay.isGraphic(mimeType: "application/octet-stream", filename: nil))
    }

    @Test func aThreadsFilesAreSavedOnceEach() {
        let files = [
            file("devis.pdf", "application/pdf", size: 9, id: 1),
            file("logo.png", "image/png", size: 8, id: 2),
            // Attached again to a reply: same name, type and size.
            file("devis.pdf", "application/pdf", size: 9, id: 3),
            // Same name, another size: another file.
            file("devis.pdf", "application/pdf", size: 10, id: 4),
        ]
        #expect(AttachmentDisplay.toSave(files, includingGraphics: true).map(\.id) == [1, 2, 4])
        #expect(AttachmentDisplay.toSave(files, includingGraphics: false).map(\.id) == [1, 4])
    }

    @Test func threeToFiveTilesPerRow() {
        // 24-character tiles of 7-point characters (168 points each).
        #expect(AttachmentDisplay.columns(width: 300, charWidth: 7) == 3)
        #expect(AttachmentDisplay.columns(width: 700, charWidth: 7) == 4)
        #expect(AttachmentDisplay.columns(width: 2000, charWidth: 7) == 5)
        #expect(AttachmentDisplay.columns(width: 800, charWidth: 0) == 3)
    }

    @Test func aSavedFileNeverOverwritesAnother() {
        let dir = URL(fileURLWithPath: "/d")
        let taken: Set<String> = ["/d/devis.pdf", "/d/devis (2).pdf", "/d/notes"]
        let free = { (name: String) in AttachmentDisplay.freeURL(in: dir, name: name) { taken.contains($0.path) }.path }
        #expect(free("devis.pdf") == "/d/devis (3).pdf")
        #expect(free("photo.jpg") == "/d/photo.jpg")
        #expect(free("notes") == "/d/notes (2)")
    }

    @Test func copyOrReuseReusesIdenticalFilesAndNumbersDifferentOnes() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent("nicemailer-copy-\(UUID().uuidString)")
        let srcDir = root.appendingPathComponent("src")
        let dstDir = root.appendingPathComponent("dst")
        try fm.createDirectory(at: srcDir, withIntermediateDirectories: true)
        defer { try? fm.removeItem(at: root) }

        let pdfA = srcDir.appendingPathComponent("a.pdf")
        let pdfB = srcDir.appendingPathComponent("b.pdf")
        try Data("PDF content A".utf8).write(to: pdfA)
        try Data("PDF content B".utf8).write(to: pdfB)

        // First copy: written fresh.
        let r1 = try AttachmentDisplay.copyOrReuse(from: pdfA, into: dstDir, name: "devis.pdf", mimeType: "application/pdf")
        #expect(r1 == AttachmentDisplay.SavedAttachment(url: dstDir.appendingPathComponent("devis.pdf"), alreadyPresent: false))
        #expect(AttachmentDisplay.readMimeType(of: r1.url) == "application/pdf")

        // Same content, name and MIME type (case/params normalized): reused, no duplicate created.
        let r2 = try AttachmentDisplay.copyOrReuse(from: pdfA, into: dstDir, name: "devis.pdf", mimeType: "Application/PDF; name=devis.pdf")
        #expect(r2 == AttachmentDisplay.SavedAttachment(url: dstDir.appendingPathComponent("devis.pdf"), alreadyPresent: true))
        #expect(try fm.contentsOfDirectory(atPath: dstDir.path) == ["devis.pdf"])

        // Same name, different SHA-256: never overwritten, saved as "devis (2).pdf".
        let r3 = try AttachmentDisplay.copyOrReuse(from: pdfB, into: dstDir, name: "devis.pdf", mimeType: "application/pdf")
        #expect(r3 == AttachmentDisplay.SavedAttachment(url: dstDir.appendingPathComponent("devis (2).pdf"), alreadyPresent: false))

        // Re-requesting pdfB reuses "devis (2).pdf" instead of creating "devis (3).pdf".
        let r4 = try AttachmentDisplay.copyOrReuse(from: pdfB, into: dstDir, name: "devis.pdf", mimeType: "application/pdf")
        #expect(r4 == AttachmentDisplay.SavedAttachment(url: dstDir.appendingPathComponent("devis (2).pdf"), alreadyPresent: true))
        #expect(try fm.contentsOfDirectory(atPath: dstDir.path).sorted() == ["devis (2).pdf", "devis.pdf"])

        // Same content and name, different MIME type: not reused, numbered copy created.
        let r5 = try AttachmentDisplay.copyOrReuse(from: pdfA, into: dstDir, name: "devis.pdf", mimeType: "text/plain")
        #expect(r5 == AttachmentDisplay.SavedAttachment(url: dstDir.appendingPathComponent("devis (3).pdf"), alreadyPresent: false))

        // An identical file already on disk without NiceMailer's xattr (e.g. saved by Safari)
        // matches by extension-derived UTType + SHA-256.
        let extDir = root.appendingPathComponent("external")
        try fm.createDirectory(at: extDir, withIntermediateDirectories: true)
        try Data("PDF content A".utf8).write(to: extDir.appendingPathComponent("devis.pdf"))
        let r6 = try AttachmentDisplay.copyOrReuse(from: pdfA, into: extDir, name: "devis.pdf", mimeType: "application/pdf")
        #expect(r6 == AttachmentDisplay.SavedAttachment(url: extDir.appendingPathComponent("devis.pdf"), alreadyPresent: true))
        // A different declared MIME type does not match that external PDF.
        let r7 = try AttachmentDisplay.copyOrReuse(from: pdfA, into: extDir, name: "devis.pdf", mimeType: "text/html")
        #expect(r7 == AttachmentDisplay.SavedAttachment(url: extDir.appendingPathComponent("devis (2).pdf"), alreadyPresent: false))
    }

    // MARK: Blocks of the reader

    func thread(expanded: Bool, files: [AttachmentView]) -> ThreadView {
        let m = MessageView(
            id: 7, folderId: 1, folderRole: "archive", subject: "S", fromName: "Alice", fromAddr: "a@x.org",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_000, bodyText: "Bonjour",
            isSeen: true, isFlagged: false, isAnswered: false, hasAttachments: !files.isEmpty, authResult: "unknown",
            bodyHtml: nil, hasRemoteContent: false, fromBodyFormat: nil,
            segments: [SegmentView(kind: "text", text: "Bonjour", depth: 0, hidden: false, inThread: false)],
            onlyQuotes: false, expanded: expanded, showRecipients: false, attachments: files)
        return ThreadView(id: 1, subject: "S", messages: [m], asOf: Position(epoch: "e", seq: 0))
    }

    @Test func anUnfoldedMailEndsWithItsTiles() {
        let files = [file("devis.pdf", "application/pdf", id: 1), file("photo.jpg", "image/jpeg", id: 2)]
        let blocks = ThreadDisplay.blocks(thread(expanded: true, files: files), .init())
        #expect(blocks.last == .attachments(messageId: 7, files: files))
        // No tiles block without attachments.
        let none = ThreadDisplay.blocks(thread(expanded: true, files: []), .init())
        #expect(!none.contains { if case .attachments = $0 { return true } else { return false } })
    }

    @Test func aFoldedMailShowsHowManyFilesItHas() {
        let files = [file("a.pdf", "application/pdf", id: 1), file("b.pdf", "application/pdf", id: 2)]
        // A conversation: a single mail is never folded. A later reply,
        // without files, is open.
        var t = thread(expanded: false, files: files)
        let first = t.messages[0]
        let reply = MessageView(
            id: 8, folderId: 1, folderRole: "archive", subject: "S", fromName: "Bob", fromAddr: "b@x.org",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_100, bodyText: "Merci",
            isSeen: true, isFlagged: false, isAnswered: false, hasAttachments: false, authResult: "unknown",
            bodyHtml: nil, hasRemoteContent: false, fromBodyFormat: nil,
            segments: [SegmentView(kind: "text", text: "Merci", depth: 0, hidden: false, inThread: false)],
            onlyQuotes: false, expanded: true, showRecipients: false, attachments: [])
        t = ThreadView(id: 1, subject: "S", messages: [first, reply], asOf: t.asOf)
        let blocks = ThreadDisplay.blocks(t, .init())
        guard case .header(7, true, _, _, let n, _, _, _, _) = blocks.first else { Issue.record("\(blocks)"); return }
        #expect(n == 2)
        #expect(!blocks.contains { if case .attachments = $0 { return true } else { return false } })
    }
}
