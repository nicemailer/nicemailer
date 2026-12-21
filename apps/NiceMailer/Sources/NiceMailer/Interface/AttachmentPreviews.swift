import CoreGraphics
import Foundation
import ImageIO
import os
// Swift note: `@preconcurrency` tells Swift 6 concurrency checking that
// Apple's Objective-C `QLThumbnailGenerator` API predates `Sendable`
// annotations (`cancel(_:)` is safe to call from the timeout queue).
@preconcurrency import QuickLookThumbnailing
import UniformTypeIdentifiers

// Previews of the attached images, PDFs and Word and PowerPoint documents,
// at the foot of each unfolded mail in the images mode (`ui.md`, "Pièces jointes" and "Images
// distantes"; `docs/thread-display.md`, "Previews of attachments").
//
// The images mode (`i`, `vi`, the word `images` of the switch) shows a
// mail's remote images and, above its attachment tiles, a preview of its
// attached images, of the first page of its PDFs and Word documents, and of
// the first slide of its PowerPoint presentations. Everything stays on
// the machine: the core extracts the file into its cache (`get_attachment`,
// as for Quick Look), and the app draws a preview of it here. Nothing new
// crosses the contract but the `small` flag of each attachment.
//
// Light and fast, whatever the mail holds:
// - an image is decoded straight at the size shown (ImageIO's thumbnail),
//   so a 50-megapixel photo never sits whole in memory;
// - a PDF is opened lazily and only its first page is drawn;
// - a Word or PowerPoint document is drawn by macOS's own Quick Look
//   generator (`QLThumbnailGenerator`), in a separate, sandboxed process:
//   the app never parses an Office file itself. Only the first page or
//   slide, a little smaller than a PDF page, and given up after
//   `documentTimeout` (a damaged file can keep the generator busy forever);
// - the result, a JPEG (or a PNG when the image has transparency) of at
//   most `maxPixels` on its longest side, is kept in a memory cache: a mail
//   opened again draws nothing again;
// - one preview is drawn at a time (`PreviewRenderer`, an actor), so ten
//   PDFs do not take ten times the memory at once.
//
// Decoding a file sent by a stranger is a classic attack path: the files
// are checked before they are decoded (an allowlist of formats, read from
// the content and not from the name; pixel counts; the PDF and Office
// signatures; Office files drawn out of the app's process), and
// no preview is ever drawn in Junk, Quarantine or Banned.
//
// - `AttachmentPreviews`: the rules, as pure functions (tested without a
//   window, `AttachmentPreviewsTests`);
// - `AttachmentPreviews.render`: the drawing, off the main thread;
// - `PreviewRenderer`: the cache and the one-at-a-time queue.
// The web view gets the previews through `InlineImageLoader`, on the
// `nm-preview:` scheme.

/// The rules of the previews, as pure functions.
enum AttachmentPreviews {
    /// The app's scheme for previews: `nm-preview://file/<attachment id>`.
    static let scheme = "nm-preview"
    static let sourcePrefix = "nm-preview://file/"
    /// Heavier files are not previewed (a big TIFF, a scanned PDF of
    /// 200 pages): their tile stays.
    static let maxBytes = 30 * 1024 * 1024
    /// Previews per mail; beyond, a line says how many other files the
    /// tiles hold.
    static let maxPerMessage = 10
    /// Longest side of a preview, in pixels: a column of the reader at its
    /// widest (`layout.reader_max_width`) on a Retina screen, a PDF page
    /// readable without opening it.
    static let maxPixels = 2000
    /// An image with more pixels than this is refused before decoding: a
    /// file of a few kB can claim a size whose decoding would fill the
    /// memory (a "decompression bomb").
    static let maxSourcePixels = 200_000_000
    /// Longest side of the preview of a Word page or a PowerPoint slide:
    /// smaller than a PDF page, as the Quick Look generator lays the whole
    /// document out before drawing (heavier than a PDF, whose pages are
    /// already laid out), and its time grows with the size asked.
    static let maxDocumentPixels = 1600
    /// How long the Quick Look generator may take for one document, in
    /// seconds. A damaged file (a Word file cut short, a presentation
    /// missing a part) can keep it busy with no end: the tile stays, and
    /// the next preview is not held up.
    static let documentTimeout: TimeInterval = 3

    /// What a preview is made from.
    enum Kind: Equatable {
        case image
        case pdf
        /// A Word document: its first page.
        case word
        /// A PowerPoint presentation: its first slide.
        case slides
    }

    /// The image formats previewed: the common ones, decoded by ImageIO.
    /// SVG is left out (a document, able to hold links and references to
    /// other files), as are camera RAW, PSD and the rarer formats ImageIO
    /// also reads, whose decoders are less exercised.
    static let imageTypes: [UTType] = [.png, .jpeg, .gif, .heic, .heif, .webP, .tiff, .bmp]

    /// The type identifiers of `imageTypes`, as ImageIO names what it finds
    /// in a file (`CGImageSourceGetType`).
    static let imageIdentifiers: Set<String> = Set(imageTypes.map(\.identifier))

    /// The Word and PowerPoint formats previewed: the current ones (Office
    /// Open XML, `.docx` and `.pptx`) and the older binary ones (`.doc`,
    /// `.ppt`), all drawn by the Office generator of macOS. Excel is left
    /// out on purpose: a corner of a first sheet tells little about a
    /// spreadsheet. Templates, slide shows and macro-enabled variants are
    /// rarer in mail and are left out too.
    ///
    /// Swift note: `compactMap` drops the nils: `UTType(filenameExtension:)`
    /// is optional, though macOS declares all four types.
    static let wordTypes: [UTType] = ["docx", "doc"].compactMap { UTType(filenameExtension: $0) }
    static let slidesTypes: [UTType] = ["pptx", "ppt"].compactMap { UTType(filenameExtension: $0) }

    /// What `a` is previewed as, from its MIME type and its name (the
    /// extension wins, as for the icon of the tiles:
    /// `AttachmentDisplay.contentType`); nil when it is neither a
    /// previewed image, a PDF, nor a Word or PowerPoint document.
    static func kind(_ a: AttachmentView) -> Kind? {
        kind(AttachmentDisplay.contentType(mimeType: a.mimeType, filename: a.filename))
    }

    /// What a file of type `type` is previewed as.
    static func kind(_ type: UTType) -> Kind? {
        if type.conforms(to: .pdf) { return .pdf }
        // Swift note: `contains(where:)` takes a closure; `$0` is each
        // element of `imageTypes`.
        if imageTypes.contains(where: { type.conforms(to: $0) }) { return .image }
        if wordTypes.contains(where: { type.conforms(to: $0) }) { return .word }
        if slidesTypes.contains(where: { type.conforms(to: $0) }) { return .slides }
        return nil
    }

    /// Whether `a` gets a preview: an image, a PDF, a Word or PowerPoint
    /// document, not a small image (a
    /// logo, a signature icon: the core's rule, `AttachmentView.small`),
    /// not empty and not too heavy. The images the HTML of the mail
    /// already shows (`cid:`) are not in the attachments at all (the core
    /// leaves them out of the tiles).
    static func previewable(_ a: AttachmentView) -> Bool {
        kind(a) != nil && !a.small && a.size > 0 && a.size <= maxBytes
    }

    /// The files of `m` previewed, in the order of the tiles, at most
    /// `maxPerMessage`, and how many others could have been.
    static func files(_ m: MessageView) -> (shown: [AttachmentView], more: Int) {
        let all = m.attachments.filter(previewable)
        return (Array(all.prefix(maxPerMessage)), max(0, all.count - maxPerMessage))
    }

    /// Whether `m` has files to preview, in a folder that allows it: never
    /// in Junk, Quarantine or Banned, the same rule as for remote images
    /// (`RemoteImages.blockedRoles`).
    static func offered(_ m: MessageView) -> Bool {
        !RemoteImages.blockedRoles.contains(m.folderRole ?? "") && m.attachments.contains(where: previewable)
    }

    /// Whether the previews of `m` show by themselves when the conversation
    /// opens: its sender is remembered in the images mode and the mail is
    /// authenticated (`RemoteImages.remembered`, the same rule as remote
    /// images: one mode, one memory).
    ///
    /// Or the user sent it (`MessageView.sentByMe`: in Sent, or filed
    /// elsewhere since, such as a mail in Waiting for its answer): the
    /// files are their own, and a sent mail has no authentication result,
    /// which only a receiving server writes. Only for attached files, drawn on this Mac: the
    /// remote images of a sent mail, often those of the mail it quotes,
    /// keep the rule above (`RemoteImages.automatic`). This alone never
    /// opens a thread in the images mode (`AppModel.bodyFormat`).
    ///
    /// Or the theme shows the local images by themselves (`ImagePolicy`),
    /// authenticated or not: nothing leaves the Mac, and the files are
    /// checked before they are decoded, whoever sent them.
    static func automatic(_ m: MessageView, policy: ImagePolicy = .onDemand) -> Bool {
        offered(m) && (m.sentByMe == true || RemoteImages.remembered(m)
            || (policy != .onDemand && ImagePolicy.applies(to: m.fromBodyFormat)))
    }

    /// Whether the previews of `m` are shown now: the images mode, the
    /// message unfolded (a folded one would draw previews nobody sees), and
    /// either its sender's choice applies or the user asked for this
    /// conversation (`once`). `inHTML`: the conversation shows its previews
    /// in the html display too (`RemoteImages.display`).
    static func shows(_ m: MessageView, mode: String, unfolded: Bool, once: Bool,
                      policy: ImagePolicy = .onDemand, inHTML: Bool = false) -> Bool {
        (mode == "images" || (mode == "html" && inHTML)) && unfolded && offered(m)
            && (once || automatic(m, policy: policy))
    }

    /// The attachment id of an `nm-preview:` URL, or nil for anything else:
    /// digits only, as `html` writes them.
    static func attachmentId(_ url: URL) -> Int? {
        let text = url.absoluteString
        guard text.hasPrefix(sourcePrefix) else { return nil }
        let digits = text.dropFirst(sourcePrefix.count)
        guard !digits.isEmpty, digits.count <= 18, digits.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }
        return Int(digits)
    }

    /// The previews of one message for the HTML reader: each file a link
    /// (`nm://preview/<id>`, a click saves the file and opens it) around its image,
    /// then, beyond `maxPerMessage`, a line for the others. `esc` escapes
    /// the names for HTML.
    ///
    /// A PDF or a Word document reserves the room of an A4 page before its
    /// preview arrives, a presentation the room of a 16:9 slide
    /// (`aspect-ratio: auto …`, replaced by the real proportions once
    /// drawn), so the tiles below do not jump; an image takes its room when
    /// it arrives.
    static func html(_ files: [AttachmentView], more: Int, esc: (String) -> String) -> String {
        guard !files.isEmpty else { return "" }
        var out = "<div class=\"pv\">"
        for a in files {
            let name = esc(AttachmentDisplay.name(a))
            let cls = switch kind(a) {
            case .pdf, .word: "pdf"
            case .slides: "slide"
            case .image, nil: "img"
            }
            out += "<a href=\"nm://preview/\(a.id)\" title=\"\(name)\">"
                + "<img class=\"\(cls)\" src=\"\(sourcePrefix)\(a.id)\" alt=\"\(name)\"></a>"
        }
        if more > 0 {
            out += "<div class=\"m\">\(esc(L("+ %lld other files below", more)))</div>"
        }
        return out + "</div>"
    }

    /// The page's styles for the previews (`threadHTML`): each preview the
    /// width of the column at most, never taller than most of the window,
    /// never stretched. A page or a slide on white, as on paper.
    static let css = """
    .pv { margin: 12px 0; }
    .pv a { display: block; margin: 0 0 10px; width: fit-content; max-width: 100%; }
    .pv img { display: block; max-width: 100%; max-height: 85vh; width: auto; height: auto;
              border: 1px solid #8884; }
    .pv img.pdf { background: #fff; max-height: none; width: min(100%, calc(85vh * 0.7071));
                  aspect-ratio: auto 0.7071; }
    .pv img.slide { background: #fff; max-height: none; width: min(100%, calc(85vh * 1.7778));
                    aspect-ratio: auto 1.7778; }
    """

    // MARK: - Drawing

    /// The preview of the file at `url`: the encoded bytes and their MIME
    /// type, or nil when the file is not what it claims, is damaged,
    /// locked, or too large to decode safely. Runs on any thread: it only
    /// uses CoreGraphics and ImageIO, which are thread-safe for separate
    /// objects.
    ///
    /// Swift note: `nonisolated` lets this function of a type used on the
    /// main actor run elsewhere: `PreviewRenderer` calls it off the main
    /// thread.
    /// Word and PowerPoint documents are drawn by `renderDocument`, which
    /// waits for another process: nil here.
    nonisolated static func render(_ url: URL, kind: Kind, maxPixels: Int = maxPixels) -> (data: Data, mimeType: String)? {
        switch kind {
        case .image: renderImage(url, maxPixels: maxPixels)
        case .pdf: renderPDF(url, maxPixels: maxPixels)
        case .word, .slides: nil
        }
    }

    /// An image, decoded straight at `maxPixels` on its longest side.
    nonisolated static func renderImage(_ url: URL, maxPixels: Int) -> (data: Data, mimeType: String)? {
        // `ShouldCache: false`: the source keeps no decoded copy of its own.
        let options = [kCGImageSourceShouldCache: false] as CFDictionary
        guard let source = CGImageSourceCreateWithURL(url as CFURL, options),
              CGImageSourceGetCount(source) > 0,
              // The format ImageIO finds in the bytes, not the one the name
              // claims: a "photo.jpg" in a rare format is not decoded.
              let type = CGImageSourceGetType(source) as String?, imageIdentifiers.contains(type) else { return nil }
        // The size the file declares, read from its header without
        // decoding: a bomb is refused before any pixel is made.
        guard let props = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = props[kCGImagePropertyPixelWidth] as? Int, let height = props[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0, width.multipliedReportingOverflow(by: height).partialValue <= maxSourcePixels,
              !width.multipliedReportingOverflow(by: height).overflow else { return nil }
        let thumbnail: [CFString: Any] = [
            // Always from the image itself: an embedded thumbnail (EXIF)
            // is often tiny, and may show something else than the image.
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            // Turned as the camera says (EXIF orientation): a portrait
            // photo is shown upright.
            kCGImageSourceCreateThumbnailWithTransform: true,
            // ImageIO never enlarges: a small image keeps its size.
            kCGImageSourceThumbnailMaxPixelSize: maxPixels,
            kCGImageSourceShouldCacheImmediately: true,
        ]
        // The first frame of an animated GIF: a preview, not a player.
        guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbnail as CFDictionary) else { return nil }
        return encode(image)
    }

    /// The first page of a PDF, `maxPixels` on its longest side, on white.
    nonisolated static func renderPDF(_ url: URL, maxPixels: Int) -> (data: Data, mimeType: String)? {
        // A PDF starts with `%PDF-` (within its first kB, as readers
        // allow): anything else named ".pdf" is not handed to the parser.
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        let head = (try? handle.read(upToCount: 1024)) ?? Data()
        try? handle.close()
        guard head.range(of: Data("%PDF-".utf8)) != nil else { return nil }
        // The document is read lazily: only what page 1 needs.
        guard let document = CGPDFDocument(url as CFURL) else { return nil }
        // A locked PDF may open with an empty password (it only forbids
        // printing or copying); otherwise there is nothing to show.
        if document.isEncrypted, !document.isUnlocked { _ = document.unlockWithPassword("") }
        guard document.isUnlocked, let page = document.page(at: 1) else { return nil }
        let box = page.getBoxRect(.cropBox)
        // The size of the page as shown: a page turned a quarter
        // (`/Rotate 90`) swaps its sides.
        let rotation = ((page.rotationAngle % 360) + 360) % 360
        let size = rotation == 90 || rotation == 270 ? CGSize(width: box.height, height: box.width) : box.size
        guard size.width >= 1, size.height >= 1 else { return nil }
        let scale = CGFloat(maxPixels) / max(size.width, size.height)
        let width = max(1, Int((size.width * scale).rounded()))
        let height = max(1, Int((size.height * scale).rounded()))
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                      space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        // White paper: a PDF draws on a transparent page.
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        context.interpolationQuality = .high
        context.scaleBy(x: scale, y: scale)
        // The page's own transform into a rectangle of its shown size, at
        // scale 1: it turns and moves the page. (It never enlarges, hence
        // the scale applied above rather than a larger rectangle.)
        context.concatenate(page.getDrawingTransform(.cropBox, rect: CGRect(origin: .zero, size: size),
                                                     rotate: 0, preserveAspectRatio: true))
        context.clip(to: box)
        context.drawPDFPage(page)
        guard let image = context.makeImage() else { return nil }
        return encode(image)
    }

    /// The signatures of the Office files: a ZIP archive (Office Open XML,
    /// `.docx`, `.pptx`) or an OLE compound file (the older `.doc`, `.ppt`).
    static let zipSignature = Data([0x50, 0x4B, 0x03, 0x04])
    static let oleSignature = Data([0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])

    /// Whether the file at `url` starts like an Office file: anything else
    /// named ".docx" is not handed to the generator.
    nonisolated static func hasOfficeSignature(_ url: URL) -> Bool {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return false }
        defer { try? handle.close() }
        let head = (try? handle.read(upToCount: 8)) ?? Data()
        return head.starts(with: zipSignature) || head.starts(with: oleSignature)
    }

    /// The first page of a Word document or the first slide of a
    /// PowerPoint presentation, at most `maxPixels` on its longest side, on
    /// white; nil when the file is not an Office file, the generator has
    /// nothing to draw, or takes more than `timeout` seconds.
    ///
    /// The drawing is done by Quick Look, the system's previews (as in the
    /// Finder): its Office generator runs in a separate, sandboxed process,
    /// so a malicious document never runs in the app. `type` is told to
    /// Quick Look, which otherwise goes by the extension: a file sent
    /// without one (a "devis" sent as a Word document) is still drawn.
    ///
    /// Swift note: `withCheckedContinuation` turns a callback API into an
    /// `async` one: the function waits until `resume` is called, exactly
    /// once. Two things may call it here (the generator's answer and the
    /// timer), so a lock lets only the first through.
    nonisolated static func renderDocument(_ url: URL, type: UTType, maxPixels: Int = maxDocumentPixels,
                                           timeout: TimeInterval = documentTimeout) async -> (data: Data, mimeType: String)? {
        guard hasOfficeSignature(url) else { return nil }
        // `.thumbnail` only: never the file's icon (what Quick Look gives
        // when it cannot draw the document), never a low-quality version.
        let request = QLThumbnailGenerator.Request(fileAt: url, size: CGSize(width: maxPixels, height: maxPixels),
                                                   scale: 1, representationTypes: .thumbnail)
        request.contentType = type
        let generator = QLThumbnailGenerator.shared
        // Swift note: `OSAllocatedUnfairLock` guards a value shared by
        // threads; `withLock` gives the closure the only access to it.
        let answered = OSAllocatedUnfairLock(initialState: false)
        return await withCheckedContinuation { continuation in
            // Swift note: `@Sendable` marks a closure safe to call from
            // another thread, as the generator and the timer do.
            let finish: @Sendable ((data: Data, mimeType: String)?) -> Void = { result in
                let first = answered.withLock { done in
                    defer { done = true }
                    return !done
                }
                if first { continuation.resume(returning: result) }
            }
            generator.generateBestRepresentation(for: request) { representation, _ in
                // Encoded here, on the generator's queue: off the main
                // thread, and only bytes cross back.
                guard let representation, representation.type == .thumbnail,
                      let page = onWhite(representation.cgImage) else { return finish(nil) }
                finish(encode(page))
            }
            DispatchQueue.global(qos: .utility).asyncAfter(deadline: .now() + timeout) {
                generator.cancel(request)
                finish(nil)
            }
        }
    }

    /// `image` drawn on white, without transparency: a page or a slide is
    /// shown as on paper, and is encoded as a light JPEG.
    nonisolated static func onWhite(_ image: CGImage) -> CGImage? {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8,
                                      bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        let rect = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        context.fill(rect)
        context.draw(image, in: rect)
        return context.makeImage()
    }

    /// `image` as a JPEG, light for photos and pages, or as a PNG when it
    /// has transparency (a JPEG would put it on black).
    nonisolated static func encode(_ image: CGImage) -> (data: Data, mimeType: String)? {
        let alpha: Bool = switch image.alphaInfo {
        case .none, .noneSkipFirst, .noneSkipLast: false
        default: true
        }
        let type: UTType = alpha ? .png : .jpeg
        let data = NSMutableData()
        guard let destination = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil) else { return nil }
        let properties = alpha ? nil : [kCGImageDestinationLossyCompressionQuality: 0.8] as CFDictionary
        CGImageDestinationAddImage(destination, image, properties)
        guard CGImageDestinationFinalize(destination) else { return nil }
        return (data as Data, alpha ? "image/png" : "image/jpeg")
    }
}

/// Draws the previews one at a time, off the main thread, and keeps them in
/// memory.
///
/// Swift note: an `actor` runs its methods one after the other, never two
/// at once, on a background thread: the queue comes for free. `await`
/// on one of its methods waits for its turn.
actor PreviewRenderer {
    static let shared = PreviewRenderer()

    /// The previews drawn, by the path of the extracted file. The core
    /// names that file after the raw message's hash and the part
    /// (`attachments.rs`, `AttachmentFiles::path`): a path always holds the
    /// same content, so it is a safe key. At most 64 MB (some hundreds of
    /// previews); the system empties it when memory runs short. Not on
    /// disk: a preview of a deleted mail must not outlive it.
    ///
    /// Swift note: `NSCache` is safe to use from several threads.
    private let cache: NSCache<NSString, CachedPreview> = {
        let cache = NSCache<NSString, CachedPreview>()
        cache.totalCostLimit = 64 * 1024 * 1024
        return cache
    }()

    /// How many previews were drawn (not taken from the cache), for the
    /// UI scripts and the tests.
    private(set) var drawn = 0

    /// The last document asked of Quick Look: the next one waits for it.
    private var documents: Task<Void, Never>?

    /// The preview of the file at `path`, drawn once. `type` is the type of
    /// the file, told to Quick Look for a Word or PowerPoint document.
    func preview(path: String, kind: AttachmentPreviews.Kind,
                 type: UTType? = nil) async -> (data: Data, mimeType: String)? {
        let key = "\(kind):\(path)" as NSString
        if let hit = cache.object(forKey: key) { return (hit.data, hit.mimeType) }
        let url = URL(fileURLWithPath: path)
        let made: (data: Data, mimeType: String)?
        switch kind {
        case .image, .pdf:
            // Drawn right here: the actor does nothing else meanwhile,
            // which is the one-at-a-time queue.
            made = AttachmentPreviews.render(url, kind: kind)
        case .word, .slides:
            // Drawn by another process: the actor is free while it waits
            // (Swift note: an actor runs other calls during an `await`), so
            // the documents are chained by hand, each task waiting for the
            // one before. Ten presentations are drawn one after the other,
            // not ten at once.
            let fileType = type ?? (kind == .word ? .init(filenameExtension: "docx") : .init(filenameExtension: "pptx")) ?? .data
            let previous = documents
            let task = Task {
                await previous?.value
                return await AttachmentPreviews.renderDocument(url, type: fileType)
            }
            documents = Task { _ = await task.value }
            made = await task.value
        }
        guard let made else { return nil }
        drawn += 1
        cache.setObject(CachedPreview(made.data, made.mimeType), forKey: key, cost: made.data.count)
        return made
    }
}

/// A preview in `PreviewRenderer`'s cache (`NSCache` keeps objects, not
/// tuples).
final class CachedPreview: Sendable {
    let data: Data
    let mimeType: String
    init(_ data: Data, _ mimeType: String) {
        self.data = data
        self.mimeType = mimeType
    }
}
