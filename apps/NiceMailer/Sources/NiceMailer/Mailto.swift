import Foundation

/// A `mailto:` link read (RFC 6068): what a new mail starts with when a
/// link is clicked in another app (NiceMailer declared as the mail app,
/// `docs/sending.md`, "The default mail app") or in a mail of the reader.
///
/// `mailto:alice@example.org,bob@example.org?cc=carol@example.org&subject=Devis&body=Bonjour`
///
/// Only the recipients, the subject and the text are taken. Every other
/// field is left out and named (`ignored`), above all `attach=`, which some
/// mail apps follow: a web page could otherwise attach a file of the Mac
/// (`~/.ssh/id_ed25519`) to a mail the user sends without looking. `from`,
/// `in-reply-to`, `references` and the like are left out too: the account
/// that sends is chosen by the app, never by a link.
///
/// A pure function of the URL, tested alone (`MailtoTests`).
struct MailtoLink: Equatable {
    /// The addresses as written, each list joined by ", ": the core reads
    /// them (`parse_addresses`, the rules of a recipient line), and gives
    /// back what is not an address to its line.
    var to = ""
    var cc = ""
    var bcc = ""
    var subject = ""
    var body = ""
    /// The names of the fields left out, lowercased, in order, once each.
    var ignored: [String] = []

    static let scheme = "mailto"

    /// The longest text taken from a link. A link is written by anyone (a
    /// web page): a megabyte of text would make the editor slow to open
    /// for nothing. Beyond, the text is cut.
    static let maxBody = 100_000
    /// The longest subject or address list taken.
    static let maxField = 2_000

    /// The link read, or nil when it is not a `mailto:` link. An empty one
    /// (`mailto:`) gives an empty mail, as a new mail (`c`).
    static func parse(_ url: URL) -> MailtoLink? {
        guard url.scheme?.lowercased() == scheme else { return nil }
        // `absoluteString`, not `URL`'s parts: `mailto:` has no "//", so
        // Foundation sees no host, and the addresses are in the path.
        let text = url.absoluteString.dropFirst(scheme.count + 1)
        let (path, query) = split(text)
        var link = MailtoLink()
        var to: [String] = []
        var cc: [String] = []
        var bcc: [String] = []
        let written = decode(path)
        if !written.isEmpty { to.append(written) }
        for field in query.split(separator: "&", omittingEmptySubsequences: true) {
            // Swift note: `split(maxSplits: 1)` cuts at the first "=" only:
            // a value may hold one ("body=a=b").
            let parts = field.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            guard let rawName = parts.first, case let name = decode(rawName).lowercased(), !name.isEmpty else { continue }
            let value = parts.count == 2 ? decode(parts[1]) : ""
            switch name {
            case "to": if !value.isEmpty { to.append(value) }
            case "cc": if !value.isEmpty { cc.append(value) }
            case "bcc": if !value.isEmpty { bcc.append(value) }
            // A header holds one line: a line break in a subject would let
            // a link write headers of its own (header injection).
            case "subject": link.subject = String(oneLine(value).prefix(maxField))
            // The text's line breaks are CRLF in the link (RFC 6068,
            // section 5): the editor uses LF.
            case "body":
                link.body = String(value.replacingOccurrences(of: "\r\n", with: "\n")
                    .replacingOccurrences(of: "\r", with: "\n").prefix(maxBody))
            default:
                if !link.ignored.contains(name) { link.ignored.append(name) }
            }
        }
        link.to = addresses(to)
        link.cc = addresses(cc)
        link.bcc = addresses(bcc)
        return link
    }

    /// The text before the first "?" (the addresses) and after it (the
    /// fields).
    private static func split(_ text: Substring) -> (Substring, Substring) {
        guard let q = text.firstIndex(of: "?") else { return (text, "") }
        return (text[..<q], text[text.index(after: q)...])
    }

    /// `%XX` decoded. In a `mailto:` a "+" is a "+", not a space (RFC 6068,
    /// section 2: unlike a web form); an address may hold one
    /// (`alice+devis@example.org`). Broken escapes (`%zz`, or bytes that
    /// are not UTF-8) are kept as written: the user sees them, and the core
    /// refuses an address that is not one.
    private static func decode(_ s: Substring) -> String {
        String(s).removingPercentEncoding ?? String(s)
    }

    /// A value on one line: its line breaks made spaces.
    private static func oneLine(_ s: String) -> String {
        s.components(separatedBy: .newlines).joined(separator: " ")
    }

    /// The lists of one field joined, on one line, cut if absurdly long.
    private static func addresses(_ lists: [String]) -> String {
        String(oneLine(lists.joined(separator: ", ")).prefix(maxField))
    }
}
