import AppKit
import CryptoKit
import Darwin
import UniformTypeIdentifiers

/// How attachments are presented (`ui.md`, "Pièces jointes"): at the foot
/// of each unfolded message, tiles with a symbol in geek, a row each with
/// the icon of macOS in clean and regular (`layout.attachments`,
/// `themes.md`, section 6.3); and rows of the `l` picker.
/// Pure functions of the attachment and of the reader's width, so they are
/// tested without any view (`Tests/NiceMailerTests/AttachmentDisplayTests.swift`).
enum AttachmentDisplay {
    /// SF Symbol of a file type, drawn in the theme's colours. Chosen from
    /// the MIME type first, then from the extension: senders often send
    /// Office files as `application/octet-stream`.
    static func symbol(mimeType: String, filename: String?) -> String {
        let mime = mimeType.lowercased()
        let ext = filename.flatMap { $0.split(separator: ".").count > 1 ? $0.split(separator: ".").last : nil }
            .map { $0.lowercased() } ?? ""
        // Swift note: `switch` on a tuple tests both values; `_` matches
        // anything, and the first matching case wins.
        switch (mime, ext) {
        case (_, "pdf"), ("application/pdf", _): return "doc.richtext"
        case (_, "ics"), ("text/calendar", _): return "calendar"
        case (_, "vcf"), ("text/vcard", _), ("text/x-vcard", _): return "person.crop.rectangle"
        case (_, "eml"), ("message/rfc822", _): return "envelope"
        case (_, "xls"), (_, "xlsx"), (_, "numbers"), (_, "csv"), (_, "ods"): return "tablecells"
        case (_, "ppt"), (_, "pptx"), (_, "key"), (_, "odp"): return "rectangle.on.rectangle"
        case (_, "doc"), (_, "docx"), (_, "pages"), (_, "odt"), (_, "rtf"): return "doc.text"
        case (_, "zip"), (_, "gz"), (_, "tgz"), (_, "7z"), (_, "rar"), (_, "tar"), (_, "dmg"),
             ("application/zip", _), ("application/gzip", _), ("application/x-7z-compressed", _):
            return "doc.zipper"
        case (_, "swift"), (_, "rs"), (_, "py"), (_, "js"), (_, "json"), (_, "xml"), (_, "sh"), (_, "html"):
            return "chevron.left.forwardslash.chevron.right"
        default: break
        }
        if mime.contains("spreadsheet") || mime.contains("excel") { return "tablecells" }
        if mime.contains("presentation") || mime.contains("powerpoint") { return "rectangle.on.rectangle" }
        if mime.contains("wordprocessing") || mime.contains("msword") || mime.contains("opendocument.text") {
            return "doc.text"
        }
        if mime.hasPrefix("image/") { return "photo" }
        if mime.hasPrefix("audio/") { return "waveform" }
        if mime.hasPrefix("video/") { return "film" }
        if mime.hasPrefix("text/") { return "doc.plaintext" }
        return "doc"
    }

    /// The type of a file, for the icon macOS gives it: from the extension
    /// of its name first (the Finder's own rule, and senders often send
    /// Office files as `application/octet-stream`), then from its MIME
    /// type, else plain data.
    static func contentType(mimeType: String, filename: String?) -> UTType {
        let ext = filename.map { ($0 as NSString).pathExtension } ?? ""
        if !ext.isEmpty, let t = UTType(filenameExtension: ext), !t.isDynamic { return t }
        if let t = UTType(mimeType: mimeType.lowercased()), !t.isDynamic { return t }
        return .data
    }

    /// The icon of macOS for the type of a file, as the Finder shows it.
    /// One per type, kept: the list of a long conversation asks for the
    /// same few icons again and again.
    ///
    /// Swift note: `@MainActor` keeps the cache on the main thread, where
    /// the views ask for it; `NSWorkspace` is used there too.
    @MainActor static func fileIcon(_ type: UTType) -> NSImage {
        if let icon = fileIcons[type.identifier] { return icon }
        let icon = NSWorkspace.shared.icon(for: type)
        fileIcons[type.identifier] = icon
        return icon
    }
    @MainActor private static var fileIcons: [String: NSImage] = [:]

    /// The attachments of a message as a row each (`layout.attachments =
    /// "rows"`, clean and regular): the icon macOS gives the file's type,
    /// as the Finder shows it, its whole name, never cut (a long one goes
    /// on to the next line, under the name, not under the icon), then its
    /// size, muted. The whole row is a link to `nm://attachment/<id>`, as
    /// a tile is: a click saves the file, ⌘-click saves and opens it.
    @MainActor static func rowsText(_ files: [AttachmentView]) -> NSAttributedString {
        let out = NSMutableAttributedString()
        let side = scaled(16)
        let gap = scaled(6)
        let font = Fonts.scaled(12)
        for a in files {
            let start = out.length
            let attachment = NSTextAttachment()
            let icon = fileIcon(contentType(mimeType: a.mimeType, filename: a.filename))
            attachment.image = icon
            // The icon centered on the text of its line.
            attachment.bounds = CGRect(x: 0, y: (font.capHeight - side) / 2, width: side, height: side)
            out.append(NSAttributedString(attachment: attachment))
            // A tab after the icon, and the lines of a long name start
            // there too: the names make a column, as in the Finder.
            out.append(NSAttributedString(string: "\t" + name(a), attributes: [
                .font: font, .foregroundColor: NSColor(Palette.text),
            ]))
            out.append(NSAttributedString(string: "  " + size(a.size) + "\n", attributes: [
                .font: Fonts.scaled(11), .foregroundColor: NSColor(Palette.muted),
            ]))
            let style = NSMutableParagraphStyle()
            style.tabStops = [NSTextTab(textAlignment: .left, location: side + gap)]
            style.headIndent = side + gap
            style.lineBreakMode = .byWordWrapping
            style.paragraphSpacing = scaled(4)
            let range = NSRange(location: start, length: out.length - start)
            out.addAttributes([.paragraphStyle: style, .link: URL(string: "nm://attachment/\(a.id)")!], range: range)
        }
        return out
    }

    /// Whether a file is a graphic, left out by `sg` ("attachments but
    /// graphics": logos and signature images first of all, photos too).
    static func isGraphic(mimeType: String, filename: String?) -> Bool {
        if mimeType.lowercased().hasPrefix("image/") { return true }
        let ext = filename.map { ($0 as NSString).pathExtension.lowercased() } ?? ""
        return ["gif", "png", "jpg", "jpeg", "webp", "bmp", "svg", "heic", "heif", "tif", "tiff", "ico"].contains(ext)
    }

    /// The files `sa` / `sg` save from one thread: graphics left out unless
    /// `includingGraphics`, and a file attached again to a later message
    /// (same name, type and size) saved once.
    static func toSave(_ files: [AttachmentView], includingGraphics: Bool) -> [AttachmentView] {
        var seen = Set<String>()
        return files.filter { a in
            if !includingGraphics && isGraphic(mimeType: a.mimeType, filename: a.filename) { return false }
            return seen.insert("\(a.filename ?? "")|\(a.mimeType)|\(a.size)").inserted
        }
    }

    /// Name shown: the sender's, or a neutral one when it gave none.
    static func name(_ a: AttachmentView) -> String {
        let n = a.filename?.trimmingCharacters(in: .whitespaces) ?? ""
        return n.isEmpty ? L("Unnamed attachment") : n
    }

    /// Size in the interface's locale ("245 kB", "1,2 Mo").
    static func size(_ bytes: Int) -> String {
        Format.bytes(bytes)
    }

    /// `name` cut to `max` characters in the middle, keeping the end and its
    /// extension: "Rapport-ann…2025.pdf" says more than "Rapport-annuel-…".
    static func middleTruncated(_ name: String, max: Int) -> String {
        guard name.count > max, max > 3 else { return name }
        let tail = (max - 1) / 2
        let head = max - 1 - tail
        return String(name.prefix(head)) + "…" + String(name.suffix(tail))
    }

    /// Tiles per row: as many tiles of `tileChars` characters as fit in the
    /// reader, between 3 and 5 (`ui.md`).
    static func columns(width: Double, charWidth: Double, tileChars: Double = 24) -> Int {
        guard charWidth > 0, width.isFinite else { return 3 }
        return min(5, max(3, Int(width / (charWidth * tileChars))))
    }

    /// A file in `dir` named `name` that does not exist yet: "devis.pdf",
    /// then "devis (2).pdf", "devis (3).pdf"… An existing file is never
    /// overwritten, as with `export_message`.
    static func freeURL(in dir: URL, name: String, exists: (URL) -> Bool) -> URL {
        let first = dir.appendingPathComponent(name)
        if !exists(first) { return first }
        let ext = (name as NSString).pathExtension
        let stem = (name as NSString).deletingPathExtension
        var n = 2
        while true {
            let candidate = dir.appendingPathComponent(ext.isEmpty ? "\(stem) (\(n))" : "\(stem) (\(n)).\(ext)")
            if !exists(candidate) { return candidate }
            n += 1
        }
    }

    /// Result of saving an attachment into `ui.export_directory`.
    struct SavedAttachment: Equatable, Sendable {
        let url: URL
        /// `true` when a file with the same name, MIME type and SHA-256 was
        /// already present on disk and reused without copying again.
        let alreadyPresent: Bool
    }

    /// Extended attribute written onto copied attachments to remember their
    /// declared MIME type even when the filename has no extension or uses a
    /// generic/custom type.
    static let mimeTypeAttr = "org.nicemailer.mime-type"

    /// Strips parameters (`; charset=…`) and lowercases a MIME type so
    /// comparisons are consistent.
    static func normalizedMimeType(_ mimeType: String) -> String {
        mimeType.split(separator: ";", maxSplits: 1).first?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased() ?? ""
    }

    /// Streams `url` in 64 KB chunks and returns its SHA-256 digest without
    /// loading large attachments wholly into memory.
    static func sha256(of url: URL) throws -> SHA256Digest {
        let handle = try FileHandle(forReadingFrom: url)
        defer { try? handle.close() }
        var hasher = SHA256()
        while true {
            let chunk = try handle.read(upToCount: 65_536) ?? Data()
            if chunk.isEmpty { break }
            hasher.update(data: chunk)
        }
        return hasher.finalize()
    }

    /// Records the attachment's normalized MIME type as an extended attribute
    /// (best-effort: silently skipped on filesystems without xattr support).
    static func writeMimeType(_ mimeType: String, to url: URL) {
        let normalized = normalizedMimeType(mimeType)
        guard !normalized.isEmpty else { return }
        let bytes = Array(normalized.utf8)
        _ = setxattr(url.path, mimeTypeAttr, bytes, bytes.count, 0, 0)
    }

    /// Reads the MIME type extended attribute written by NiceMailer, if any.
    static func readMimeType(of url: URL) -> String? {
        let len = getxattr(url.path, mimeTypeAttr, nil, 0, 0, 0)
        guard len > 0 else { return nil }
        var buf = [UInt8](repeating: 0, count: len)
        let read = getxattr(url.path, mimeTypeAttr, &buf, len, 0, 0)
        guard read == len else { return nil }
        return String(bytes: buf, encoding: .utf8)
    }

    /// Whether an existing file on disk matches `expectedMimeType` for an
    /// attachment named `filename`.
    ///
    /// If NiceMailer previously saved the file, its `org.nicemailer.mime-type`
    /// xattr is compared directly. Otherwise (a file saved by another app or
    /// earlier version), macOS's `UTType` for the file on disk is checked
    /// against `expectedMimeType` (falling back to the filename's type only
    /// when the sender gave the generic `application/octet-stream`).
    static func mimeTypeMatches(candidate: URL, expectedMimeType: String, filename: String) -> Bool {
        let expected = normalizedMimeType(expectedMimeType)
        if let recorded = readMimeType(of: candidate) {
            return normalizedMimeType(recorded) == expected
        }
        let candidateType = (try? candidate.resourceValues(forKeys: [.contentTypeKey]))?.contentType
            ?? UTType(filenameExtension: candidate.pathExtension)
        guard let candidateType else { return false }
        if expected.isEmpty || expected == "application/octet-stream" {
            let fallback = contentType(mimeType: expected, filename: filename)
            if fallback == .data {
                return candidateType == .data || candidateType.isDynamic
            }
            return candidateType == fallback
        }
        if candidateType.tags[.mimeType]?.contains(where: { $0.lowercased() == expected }) == true {
            return true
        }
        if let expectedType = UTType(mimeType: expected), !expectedType.isDynamic {
            return candidateType == expectedType
        }
        return false
    }

    /// Copies `source` into `dir` under `name` (or `name (2)…` if a different
    /// file already occupies that name), or reuses an existing file in `dir`
    /// when it already has the same name (or numbered variant), MIME type and
    /// SHA-256 digest (`ui.md`).
    ///
    /// Size and MIME type are checked before hashing, and `source` is hashed
    /// lazily at most once, so saving a new file performs zero hashing.
    static func copyOrReuse(from source: URL, into dir: URL, name: String, mimeType: String) throws -> SavedAttachment {
        let fm = FileManager.default
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        let sourceSize = (try fm.attributesOfItem(atPath: source.path)[.size] as? NSNumber)?.int64Value
        var sourceHash: SHA256Digest?

        let ext = (name as NSString).pathExtension
        let stem = (name as NSString).deletingPathExtension
        var n = 1
        while true {
            let candidateName = n == 1 ? name : (ext.isEmpty ? "\(stem) (\(n))" : "\(stem) (\(n)).\(ext)")
            let candidate = dir.appendingPathComponent(candidateName)
            if !fm.fileExists(atPath: candidate.path) {
                try fm.copyItem(at: source, to: candidate)
                // The core's copy is read-only; the user's is not. The
                // quarantine attribute is kept by the copy.
                try fm.setAttributes([.posixPermissions: 0o644], ofItemAtPath: candidate.path)
                writeMimeType(mimeType, to: candidate)
                return SavedAttachment(url: candidate, alreadyPresent: false)
            }
            if let attrs = try? fm.attributesOfItem(atPath: candidate.path),
               attrs[.type] as? FileAttributeType == .typeRegular,
               let candidateSize = (attrs[.size] as? NSNumber)?.int64Value,
               candidateSize == sourceSize,
               mimeTypeMatches(candidate: candidate, expectedMimeType: mimeType, filename: name) {
                let expectedHash: SHA256Digest
                if let cached = sourceHash {
                    expectedHash = cached
                } else {
                    expectedHash = try sha256(of: source)
                    sourceHash = expectedHash
                }
                if let candidateHash = try? sha256(of: candidate), candidateHash == expectedHash {
                    return SavedAttachment(url: candidate, alreadyPresent: true)
                }
            }
            n += 1
        }
    }
}
