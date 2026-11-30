import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// Previews of the attached images and PDFs, at the foot of each unfolded
// mail in the images mode (`ui.md`, "Pièces jointes" and "Images
// distantes"; `docs/thread-display.md`, "Previews of attachments").
//
// The images mode (`i`, `vi`, the word `images` of the switch) shows a
// mail's remote images and, above its attachment tiles, a preview of its
// attached images and of the first page of its PDFs. Everything stays on
// the machine: the core extracts the file into its cache (`get_attachment`,
// as for Quick Look), and the app draws a preview of it here. Nothing new
// crosses the contract but the `small` flag of each attachment.
//
// Light and fast, whatever the mail holds:
// - an image is decoded straight at the size shown (ImageIO's thumbnail),
//   so a 50-megapixel photo never sits whole in memory;
// - a PDF is opened lazily and only its first page is drawn;
// - the result, a JPEG (or a PNG when the image has transparency) of at
//   most `maxPixels` on its longest side, is kept in a memory cache: a mail
//   opened again draws nothing again;
// - one preview is drawn at a time (`PreviewRenderer`, an actor), so ten
//   PDFs do not take ten times the memory at once.
//
// Decoding a file sent by a stranger is a classic attack path: the files
// are checked before they are decoded (an allowlist of formats, read from
// the content and not from the name; pixel counts; the PDF signature), and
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

    /// What a preview is made from.
    enum Kind: Equatable {
        case image
        case pdf
    }

    /// The image formats previewed: the common ones, decoded by ImageIO.
    /// SVG is left out (a document, able to hold links and references to
    /// other files), as are camera RAW, PSD and the rarer formats ImageIO
    /// also reads, whose decoders are less exercised.
    static let imageTypes: [UTType] = [.png, .jpeg, .gif, .heic, .heif, .webP, .tiff, .bmp]

    /// The type identifiers of `imageTypes`, as ImageIO names what it finds
    /// in a file (`CGImageSourceGetType`).
    static let imageIdentifiers: Set<String> = Set(imageTypes.map(\.identifier))

    /// What `a` is previewed as, from its MIME type and its name (the
    /// extension wins, as for the icon of the tiles:
    /// `AttachmentDisplay.contentType`); nil when it is neither a
    /// previewed image nor a PDF.
    static func kind(_ a: AttachmentView) -> Kind? {
        let type = AttachmentDisplay.contentType(mimeType: a.mimeType, filename: a.filename)
        if type.conforms(to: .pdf) { return .pdf }
        // Swift note: `contains(where:)` takes a closure; `$0` is each
        // element of `imageTypes`.
        if imageTypes.contains(where: { type.conforms(to: $0) }) { return .image }
        return nil
    }

    /// Whether `a` gets a preview: an image or a PDF, not a small image (a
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
    static func automatic(_ m: MessageView) -> Bool {
        offered(m) && RemoteImages.remembered(m)
    }

    /// Whether the previews of `m` are shown now: the images mode, the
    /// message unfolded (a folded one would draw previews nobody sees), and
    /// either its sender's choice applies or the user asked for this
    /// conversation (`once`).
    static func shows(_ m: MessageView, mode: String, unfolded: Bool, once: Bool) -> Bool {
        mode == "images" && unfolded && offered(m) && (once || automatic(m))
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
    /// (`nm://preview/<id>`, a click opens Quick Look) around its image,
    /// then, beyond `maxPerMessage`, a line for the others. `esc` escapes
    /// the names for HTML.
    ///
    /// A PDF reserves the room of an A4 page before its preview arrives
    /// (`aspect-ratio: auto …`, replaced by the page's own proportions once
    /// drawn), so the tiles below do not jump; an image takes its room when
    /// it arrives.
    static func html(_ files: [AttachmentView], more: Int, esc: (String) -> String) -> String {
        guard !files.isEmpty else { return "" }
        var out = "<div class=\"pv\">"
        for a in files {
            let name = esc(AttachmentDisplay.name(a))
            let cls = kind(a) == .pdf ? "pdf" : "img"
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
    /// never stretched. A PDF page on white, as on paper.
    static let css = """
    .pv { margin: 12px 0; }
    .pv a { display: block; margin: 0 0 10px; width: fit-content; max-width: 100%; }
    .pv img { display: block; max-width: 100%; max-height: 85vh; width: auto; height: auto;
              border: 1px solid #8884; }
    .pv img.pdf { background: #fff; max-height: none; width: min(100%, calc(85vh * 0.7071));
                  aspect-ratio: auto 0.7071; }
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
    nonisolated static func render(_ url: URL, kind: Kind, maxPixels: Int = maxPixels) -> (data: Data, mimeType: String)? {
        switch kind {
        case .image: renderImage(url, maxPixels: maxPixels)
        case .pdf: renderPDF(url, maxPixels: maxPixels)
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

    /// The preview of the file at `path`, drawn once.
    func preview(path: String, kind: AttachmentPreviews.Kind) -> (data: Data, mimeType: String)? {
        let key = "\(kind == .pdf ? "pdf" : "img"):\(path)" as NSString
        if let hit = cache.object(forKey: key) { return (hit.data, hit.mimeType) }
        guard let made = AttachmentPreviews.render(URL(fileURLWithPath: path), kind: kind) else { return nil }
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
