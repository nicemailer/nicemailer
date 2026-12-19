import CoreGraphics
import Foundation
import ImageIO
import Testing
import UniformTypeIdentifiers
@testable import NiceMailer

/// Previews of the attached images, PDFs and Word and PowerPoint documents
/// (`AttachmentPreviews.swift`): the rules, the page's HTML, and the
/// drawing, on files made here (images and PDFs drawn by CoreGraphics,
/// documents written by `OfficeFixtures`, in a temporary directory).
@MainActor
struct AttachmentPreviewsTests {
    func file(_ name: String?, _ mime: String, size: Int = 100_000, id: Int = 1, small: Bool = false) -> AttachmentView {
        var a = AttachmentView(id: id, filename: name, mimeType: mime, size: size)
        a.small = small
        return a
    }

    func message(_ files: [AttachmentView], role: String = "inbox", auth: String = "pass",
                 format: String? = "images", html: String? = nil, mine: Bool? = nil) -> MessageView {
        MessageView(
            id: 1, folderId: 1, folderRole: role, subject: "S", fromName: "A", fromAddr: "a@x.org",
            to: [], cc: [], dateSent: nil, dateReceived: 1_700_000_000, bodyText: "x", isSeen: true,
            isFlagged: false, isAnswered: false, hasAttachments: !files.isEmpty, authResult: auth, bodyHtml: html,
            hasRemoteContent: false, fromBodyFormat: format, segments: [], onlyQuotes: false, expanded: true,
            showRecipients: false, attachments: files, sentByMe: mine)
    }

    // MARK: Rules

    @Test func imagesAndPDFsArePreviewedByTypeOrExtension() {
        #expect(AttachmentPreviews.kind(file("devis.pdf", "application/pdf")) == .pdf)
        // Sent as an unknown type: the extension says what it is.
        #expect(AttachmentPreviews.kind(file("devis.pdf", "application/octet-stream")) == .pdf)
        #expect(AttachmentPreviews.kind(file("photo.jpg", "application/octet-stream")) == .image)
        for (name, mime) in [("a.png", "image/png"), ("a.jpeg", "image/jpeg"), ("a.heic", "image/heic"),
                             ("a.gif", "image/gif"), ("a.webp", "image/webp"), ("a.tif", "image/tiff"), (nil, "image/png")] {
            #expect(AttachmentPreviews.kind(file(name, mime)) == .image, "\(name ?? "-") \(mime)")
        }
        // A drawing that is a document, rarer formats, and the rest: no.
        for (name, mime) in [("a.svg", "image/svg+xml"), ("a.psd", "image/vnd.adobe.photoshop"), ("a.zip", "application/zip"),
                             ("a.txt", "text/plain"), ("a.ico", "image/x-icon")] {
            #expect(AttachmentPreviews.kind(file(name, mime)) == nil, "\(name)")
        }
    }

    @Test func wordAndPowerPointDocumentsArePreviewedButNotSpreadsheets() {
        let docx = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        let pptx = "application/vnd.openxmlformats-officedocument.presentationml.presentation"
        for (name, mime) in [("devis.docx", docx), ("devis.docx", "application/octet-stream"), ("devis.doc", "application/msword"),
                             (nil, docx), (nil, "application/msword")] {
            #expect(AttachmentPreviews.kind(file(name, mime)) == .word, "\(name ?? "-") \(mime)")
        }
        for (name, mime) in [("bilan.pptx", pptx), ("bilan.pptx", "application/octet-stream"),
                             ("bilan.ppt", "application/vnd.ms-powerpoint"), (nil, pptx)] {
            #expect(AttachmentPreviews.kind(file(name, mime)) == .slides, "\(name ?? "-") \(mime)")
        }
        // A corner of a first sheet tells little: no Excel, no Numbers; nor
        // the other text formats.
        for (name, mime) in [("a.xlsx", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
                             ("a.xls", "application/vnd.ms-excel"), ("a.numbers", "application/octet-stream"),
                             ("a.odt", "application/vnd.oasis.opendocument.text"), ("a.rtf", "application/rtf"),
                             ("a.pages", "application/octet-stream"), ("a.key", "application/octet-stream")] {
            #expect(AttachmentPreviews.kind(file(name, mime)) == nil, "\(name)")
        }
        #expect(AttachmentPreviews.previewable(file("devis.docx", docx)))
        #expect(!AttachmentPreviews.previewable(file("devis.docx", docx, size: AttachmentPreviews.maxBytes + 1)))
        #expect(AttachmentPreviews.offered(message([file("bilan.pptx", pptx)])))
    }

    @Test func smallEmptyAndHeavyFilesAreNotPreviewed() {
        #expect(AttachmentPreviews.previewable(file("a.png", "image/png")))
        // A logo or a signature icon: the core's rule.
        #expect(!AttachmentPreviews.previewable(file("logo.png", "image/png", small: true)))
        #expect(!AttachmentPreviews.previewable(file("a.png", "image/png", size: 0)))
        #expect(AttachmentPreviews.previewable(file("a.pdf", "application/pdf", size: AttachmentPreviews.maxBytes)))
        #expect(!AttachmentPreviews.previewable(file("a.pdf", "application/pdf", size: AttachmentPreviews.maxBytes + 1)))
    }

    @Test func tenFilesAtMostArePreviewedInTheOrderOfTheTiles() {
        let zip = file("a.zip", "application/zip", id: 100)
        let files = [zip] + (1...12).map { file("p\($0).png", "image/png", id: $0) }
        let shown = AttachmentPreviews.files(message(files))
        #expect(shown.shown.map(\.id) == Array(1...10))
        #expect(shown.more == 2)
        #expect(AttachmentPreviews.files(message([zip, file("a.pdf", "application/pdf", id: 7)])).shown.map(\.id) == [7])
        #expect(AttachmentPreviews.files(message([zip, file("a.pdf", "application/pdf", id: 7)])).more == 0)
    }

    @Test func previewsAreNeverOfferedInJunkQuarantineOrBanned() {
        let pdf = [file("a.pdf", "application/pdf")]
        #expect(AttachmentPreviews.offered(message(pdf)))
        #expect(AttachmentPreviews.offered(message(pdf, role: "archive")))
        for role in ["junk", "quarantine", "banned"] {
            #expect(!AttachmentPreviews.offered(message(pdf, role: role)), "\(role)")
        }
        #expect(!AttachmentPreviews.offered(message([file("a.zip", "application/zip")])))
        #expect(!AttachmentPreviews.offered(message([file("logo.png", "image/png", small: true)])))
    }

    @Test func previewsShowInTheImagesModeForUnfoldedMessagesWithTheSameMemoryAsRemoteImages() {
        let pdf = [file("a.pdf", "application/pdf")]
        let m = message(pdf)
        #expect(AttachmentPreviews.automatic(m))
        #expect(AttachmentPreviews.shows(m, mode: "images", unfolded: true, once: false))
        #expect(!AttachmentPreviews.shows(m, mode: "html", unfolded: true, once: false))
        #expect(!AttachmentPreviews.shows(m, mode: "text", unfolded: true, once: false))
        #expect(!AttachmentPreviews.shows(m, mode: "images", unfolded: false, once: false))
        // Not authenticated, or not remembered: only when asked for the
        // conversation.
        for other in [message(pdf, auth: "unknown"), message(pdf, format: nil), message(pdf, format: "html")] {
            #expect(!AttachmentPreviews.automatic(other))
            #expect(!AttachmentPreviews.shows(other, mode: "images", unfolded: true, once: false))
            #expect(AttachmentPreviews.shows(other, mode: "images", unfolded: true, once: true))
        }
        // The user's own mail, in Sent or filed elsewhere: no authentication
        // result nor choice needed, but the images mode still is.
        for role in ["sent", "waiting", "archive"] {
            let sent = message(pdf, role: role, auth: "unknown", format: nil, mine: true)
            #expect(AttachmentPreviews.shows(sent, mode: "images", unfolded: true, once: false), "\(role)")
            #expect(!AttachmentPreviews.shows(sent, mode: "html", unfolded: true, once: false), "\(role)")
        }
        // The core does not say it is theirs: a stranger's, as any other.
        #expect(!AttachmentPreviews.automatic(message(pdf, role: "waiting", auth: "unknown", mine: false)))
        #expect(!AttachmentPreviews.offered(message(pdf, role: "junk", mine: true)))
        // Never in Junk, even when asked.
        #expect(!AttachmentPreviews.shows(message(pdf, role: "junk"), mode: "images", unfolded: true, once: true))
    }

    /// The theme's local images (`reader.images`, `ImagePolicy`): shown by
    /// themselves, authenticated or not, in the html display too when the
    /// conversation says so; an explicit choice for the sender wins.
    @Test func theThemeMayShowThePreviewsByThemselves() {
        let pdf = [file("a.pdf", "application/pdf")]
        for policy in [ImagePolicy.local, .all] {
            for format in [nil, "images"] as [String?] {
                let m = message(pdf, auth: "unknown", format: format)
                #expect(!AttachmentPreviews.automatic(m))
                #expect(AttachmentPreviews.automatic(m, policy: policy))
                #expect(AttachmentPreviews.shows(m, mode: "images", unfolded: true, once: false, policy: policy))
                #expect(!AttachmentPreviews.shows(m, mode: "html", unfolded: true, once: false, policy: policy))
                #expect(AttachmentPreviews.shows(m, mode: "html", unfolded: true, once: false, policy: policy, inHTML: true))
                #expect(!AttachmentPreviews.shows(m, mode: "html", unfolded: false, once: false, policy: policy, inHTML: true))
            }
            #expect(!AttachmentPreviews.automatic(message(pdf, format: "text"), policy: policy))
            #expect(!AttachmentPreviews.automatic(message(pdf, format: "html"), policy: policy))
            #expect(!AttachmentPreviews.automatic(message(pdf, role: "junk", format: nil), policy: policy))
        }
    }

    @Test func onlyTheDigitsOfThePreviewSchemeNameAnAttachment() {
        #expect(AttachmentPreviews.attachmentId(URL(string: "nm-preview://file/42")!) == 42)
        for refused in ["nm-preview://file/", "nm-preview://file/4a", "nm-preview://file/../1", "nm-cid://image/42",
                        "nm-preview://file/1234567890123456789"] {
            #expect(AttachmentPreviews.attachmentId(URL(string: refused)!) == nil, "\(refused)")
        }
    }

    @Test func thePageLinksEachPreviewToQuickLookAndCountsTheOthers() {
        let esc: (String) -> String = { $0.replacingOccurrences(of: "<", with: "&lt;") }
        let html = AttachmentPreviews.html([file("devis.pdf", "application/pdf", id: 4), file("<b>.png", "image/png", id: 5)],
                                           more: 3, esc: esc)
        #expect(html.contains(#"<a href="nm://preview/4" title="devis.pdf"><img class="pdf" src="nm-preview://file/4""#))
        #expect(html.contains(#"<img class="img" src="nm-preview://file/5" alt="&lt;b>.png">"#))
        #expect(html.contains(L("+ %lld other files below", 3)))
        // A Word page reserves the room of a PDF page, a slide its own.
        let documents = AttachmentPreviews.html([file("a.docx", "application/msword", id: 6),
                                                 file("b.pptx", "application/vnd.ms-powerpoint", id: 7)], more: 0, esc: esc)
        #expect(documents.contains(#"<img class="pdf" src="nm-preview://file/6""#))
        #expect(documents.contains(#"<img class="slide" src="nm-preview://file/7""#))
        #expect(AttachmentPreviews.css.contains(".pv img.slide"))
        #expect(!AttachmentPreviews.html([file("a.png", "image/png")], more: 0, esc: esc).contains("class=\"m\""))
        #expect(AttachmentPreviews.html([], more: 0, esc: esc).isEmpty)
    }

    @Test func thePageMayLoadPreviews() {
        // The Content Security Policy lets the scheme through, and only it.
        #expect(ContentPolicy.header.contains("img-src nm-remote: nm-cid: nm-preview: data:"))
    }

    // MARK: Drawing

    /// A new temporary directory for the files of one test.
    func directory() throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("previews-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    /// An image of `width` × `height`, red, written as `type`, with an
    /// EXIF orientation when given.
    func writeImage(_ url: URL, width: Int, height: Int, type: UTType, alpha: Bool = false, orientation: Int? = nil) throws {
        let info = alpha ? CGImageAlphaInfo.premultipliedLast.rawValue : CGImageAlphaInfo.noneSkipLast.rawValue
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                             space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: info))
        context.setFillColor(CGColor(red: 1, green: 0, blue: 0, alpha: alpha ? 0.5 : 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try #require(context.makeImage())
        let destination = try #require(CGImageDestinationCreateWithURL(url as CFURL, type.identifier as CFString, 1, nil))
        let props = orientation.map { [kCGImagePropertyOrientation: $0] as CFDictionary }
        CGImageDestinationAddImage(destination, image, props)
        #expect(CGImageDestinationFinalize(destination))
    }

    /// A PDF of `pages` pages of `size` points, the first one red;
    /// `password` locks its opening.
    func writePDF(_ url: URL, pages: Int = 2, size: CGSize = CGSize(width: 595, height: 842), password: String? = nil) throws {
        var box = CGRect(origin: .zero, size: size)
        var info: [CFString: Any] = [:]
        if let password { info[kCGPDFContextUserPassword] = password; info[kCGPDFContextOwnerPassword] = password }
        let context = try #require(CGContext(url as CFURL, mediaBox: &box, info as CFDictionary))
        for page in 0..<pages {
            context.beginPDFPage(nil)
            context.setFillColor(page == 0 ? CGColor(red: 1, green: 0, blue: 0, alpha: 1) : CGColor(red: 0, green: 0, blue: 1, alpha: 1))
            context.fill(box.insetBy(dx: 50, dy: 50))
            context.endPDFPage()
        }
        context.closePDF()
    }

    /// The size, type and centre pixel of an encoded preview.
    func decoded(_ data: Data) throws -> (width: Int, height: Int, type: String, center: (r: UInt8, g: UInt8, b: UInt8)) {
        let source = try #require(CGImageSourceCreateWithData(data as CFData, nil))
        let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
        var pixel = [UInt8](repeating: 0, count: 4)
        let context = try #require(CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                             space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                             bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        // The centre pixel only, drawn into a 1×1 context.
        context.draw(image, in: CGRect(x: -image.width / 2, y: -image.height / 2, width: image.width, height: image.height))
        return (image.width, image.height, CGImageSourceGetType(source) as String? ?? "", (pixel[0], pixel[1], pixel[2]))
    }

    @Test func aPhotoIsDecodedAtTheSizeShownAsAJPEG() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("photo.png")
        try writeImage(url, width: 4000, height: 3000, type: .png)
        let preview = try #require(AttachmentPreviews.render(url, kind: .image))
        #expect(preview.mimeType == "image/jpeg")
        let d = try decoded(preview.data)
        #expect(d.width == 2000 && d.height == 1500)
        #expect(d.center.r > 200 && d.center.g < 50 && d.center.b < 50)
        // Light: a fraction of the decoded image.
        #expect(preview.data.count < 200_000)
    }

    @Test func aSmallImageIsNotEnlargedAndTransparencyStaysAPNG() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("a.png")
        try writeImage(url, width: 300, height: 100, type: .png, alpha: true)
        let preview = try #require(AttachmentPreviews.render(url, kind: .image))
        #expect(preview.mimeType == "image/png")
        let d = try decoded(preview.data)
        #expect(d.width == 300 && d.height == 100)
    }

    @Test func aPortraitPhotoIsTurnedAsTheCameraSays() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("IMG.jpg")
        // Stored landscape, orientation 6: shown turned a quarter, portrait.
        try writeImage(url, width: 3000, height: 2000, type: .jpeg, orientation: 6)
        let d = try decoded(try #require(AttachmentPreviews.render(url, kind: .image)).data)
        #expect(d.width == 1333 && d.height == 2000)
    }

    @Test func theFormatIsReadFromTheContentNotFromTheName() throws {
        let dir = try directory()
        // A PDF, a text and an icon (a format left out) named as photos.
        let pdf = dir.appendingPathComponent("photo.jpg")
        try writePDF(pdf)
        #expect(AttachmentPreviews.render(pdf, kind: .image) == nil)
        let text = dir.appendingPathComponent("photo.png")
        try Data("not an image".utf8).write(to: text)
        #expect(AttachmentPreviews.render(text, kind: .image) == nil)
        let icon = dir.appendingPathComponent("logo.png")
        try writeImage(icon, width: 64, height: 64, type: UTType("com.microsoft.ico")!)
        #expect(AttachmentPreviews.render(icon, kind: .image) == nil)
        // And a file named ".pdf" that is not one.
        let fake = dir.appendingPathComponent("devis.pdf")
        try Data("<html>not a pdf</html>".utf8).write(to: fake)
        #expect(AttachmentPreviews.render(fake, kind: .pdf) == nil)
    }

    @Test func anImageClaimingTooManyPixelsIsRefusedBeforeDecoding() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("bomb.png")
        try Self.pngHeader(width: 30_000, height: 30_000).write(to: url)
        #expect(AttachmentPreviews.render(url, kind: .image) == nil)
    }

    @Test func onlyTheFirstPageOfAPDFIsDrawnOnWhite() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("devis.pdf")
        try writePDF(url, pages: 3)
        let preview = try #require(AttachmentPreviews.render(url, kind: .pdf))
        #expect(preview.mimeType == "image/jpeg")
        let d = try decoded(preview.data)
        // An A4 page, 2000 px high.
        #expect(d.height == 2000 && d.width == 1413)
        // Page 1 is the red one (page 2 is blue).
        #expect(d.center.r > 200 && d.center.b < 50)
        // A landscape page keeps its proportions.
        let wide = dir.appendingPathComponent("plan.pdf")
        try writePDF(wide, pages: 1, size: CGSize(width: 842, height: 595))
        let w = try decoded(try #require(AttachmentPreviews.render(wide, kind: .pdf)).data)
        #expect(w.width == 2000 && w.height == 1413)
    }

    @Test func aPDFLockedByAPasswordHasNoPreview() throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("secret.pdf")
        try writePDF(url, password: "s3cret")
        #expect(AttachmentPreviews.render(url, kind: .pdf) == nil)
    }

    @Test func aPreviewIsDrawnOnce() async throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("photo.png")
        try writeImage(url, width: 800, height: 600, type: .png)
        let renderer = PreviewRenderer()
        let first = await renderer.preview(path: url.path, kind: .image)
        let again = await renderer.preview(path: url.path, kind: .image)
        #expect(first != nil && first?.data == again?.data)
        #expect(await renderer.drawn == 1)
    }

    @Test func theFirstPageOfAWordDocumentIsDrawnByQuickLook() async throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("devis.docx")
        try OfficeFixtures.writeDocx(url, text: "Devis n°42\n\nLot 1 : maçonnerie\nLot 2 : charpente")
        let type = try #require(UTType(filenameExtension: "docx"))
        let preview = try #require(await AttachmentPreviews.renderDocument(url, type: type))
        let d = try decoded(preview.data)
        // A portrait page, as large as asked on its longest side, on white,
        // as a JPEG.
        #expect(preview.mimeType == "image/jpeg" && d.type == UTType.jpeg.identifier)
        #expect(d.height == AttachmentPreviews.maxDocumentPixels && d.width < d.height)
        #expect(d.center.r > 240 && d.center.g > 240 && d.center.b > 240)
    }

    @Test func theFirstSlideOfAPresentationIsDrawnByQuickLook() async throws {
        let dir = try directory()
        // Named without its extension, as a file sent without one: the
        // type told to Quick Look is enough.
        let url = dir.appendingPathComponent("bilan")
        try OfficeFixtures.writePptx(url)
        let type = try #require(UTType(filenameExtension: "pptx"))
        let preview = try #require(await AttachmentPreviews.renderDocument(url, type: type))
        let d = try decoded(preview.data)
        // A 16:9 slide, its dark blue background (#1F4E79) at its centre.
        #expect(d.width == AttachmentPreviews.maxDocumentPixels && abs(Double(d.width) / Double(d.height) - 16.0 / 9) < 0.02)
        #expect(d.center.b > d.center.r + 60 && d.center.b < 160)
    }

    @Test func aFileThatIsNotAnOfficeFileIsNotHandedToQuickLook() async throws {
        let dir = try directory()
        let type = try #require(UTType(filenameExtension: "docx"))
        let text = dir.appendingPathComponent("faux.docx")
        try Data("Ceci n'est pas un document Word".utf8).write(to: text)
        #expect(!AttachmentPreviews.hasOfficeSignature(text))
        #expect(await AttachmentPreviews.renderDocument(text, type: type) == nil)
        // A PDF named ".docx" neither.
        let pdf = dir.appendingPathComponent("devis.docx")
        try writePDF(pdf)
        #expect(await AttachmentPreviews.renderDocument(pdf, type: type) == nil)
    }

    @Test func aDocumentQuickLookNeverFinishesIsGivenUp() async throws {
        let dir = try directory()
        let url = dir.appendingPathComponent("abime.pptx")
        try OfficeFixtures.writePptx(url, complete: false)
        let type = try #require(UTType(filenameExtension: "pptx"))
        let start = Date()
        #expect(await AttachmentPreviews.renderDocument(url, type: type, timeout: 1) == nil)
        // Given up at the timeout (or earlier, if Quick Look says it
        // cannot), never waited for.
        #expect(Date().timeIntervalSince(start) < 3)
        // A good document given no time at all: the timer answers first.
        let word = dir.appendingPathComponent("devis.docx")
        try OfficeFixtures.writeDocx(word, text: "Devis")
        #expect(await AttachmentPreviews.renderDocument(word, type: try #require(UTType(filenameExtension: "docx")),
                                                        timeout: 0) == nil)
    }

    @Test func documentsAreDrawnOneAfterTheOtherAndOnce() async throws {
        let dir = try directory()
        let word = dir.appendingPathComponent("devis.docx")
        let slides = dir.appendingPathComponent("bilan.pptx")
        try OfficeFixtures.writeDocx(word, text: "Devis")
        try OfficeFixtures.writePptx(slides)
        let renderer = PreviewRenderer()
        // Swift note: `async let` starts both at once; the renderer chains
        // them.
        async let a = renderer.preview(path: word.path, kind: .word)
        async let b = renderer.preview(path: slides.path, kind: .slides)
        let (first, second) = await (a, b)
        #expect(first != nil && second != nil)
        let again = await renderer.preview(path: word.path, kind: .word)
        #expect(again?.data == first?.data)
        #expect(await renderer.drawn == 2)
    }

    /// A PNG with only its header: `width` × `height` declared, no pixel.
    static func pngHeader(width: UInt32, height: UInt32) -> Data {
        func chunk(_ type: String, _ body: [UInt8]) -> [UInt8] {
            let typed = Array(type.utf8) + body
            return be(UInt32(body.count)) + typed + be(crc32(typed))
        }
        func be(_ v: UInt32) -> [UInt8] { [UInt8(v >> 24), UInt8(v >> 16 & 0xFF), UInt8(v >> 8 & 0xFF), UInt8(v & 0xFF)] }
        // 8 bits per channel, RGB, no interlace.
        let ihdr = be(width) + be(height) + [8, 2, 0, 0, 0]
        return Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] + chunk("IHDR", ihdr) + chunk("IEND", []))
    }

    /// The CRC-32 of PNG chunks (ISO 3309), bit by bit: a few bytes only.
    static func crc32(_ bytes: [UInt8]) -> UInt32 {
        var crc: UInt32 = 0xFFFF_FFFF
        for byte in bytes {
            crc ^= UInt32(byte)
            for _ in 0..<8 { crc = crc & 1 == 1 ? (crc >> 1) ^ 0xEDB8_8320 : crc >> 1 }
        }
        return ~crc
    }
}
