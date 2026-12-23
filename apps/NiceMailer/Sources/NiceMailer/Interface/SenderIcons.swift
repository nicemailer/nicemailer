import AppKit

// The icons at the end of the sender's line of an unfolded message, in the
// text reader and in the HTML reader alike (`ui.md`, "Expéditeur";
// `docs/geek-ui.md`, "Sender in Contacts"):
//
// 1. the address book: the sender is in Contacts (a click opens the card)
//    or not, struck out (a click creates the card); `ctrl-c` does the same;
// 2. an envelope: every mail of the sender (`ctrl-C`);
// 3. two sheets: the sender's address copied (`ctrl-y`);
// 4. a person or a gear wheel: who the sender is, a person or a robot
//    (`expediteurs.md`), as information only: not a link.
//
// Each clickable icon says in its tooltip what a click does and the key
// that does the same, as the commands of a reply do.

/// One icon of the sender's line.
struct SenderIcon: Equatable, Hashable {
    enum Role: String {
        case book, mails, copy, kind
    }

    let role: Role
    /// The SF Symbol drawn.
    let symbol: String
    /// A line drawn across the symbol: the book of a sender who is not in
    /// Contacts (SF Symbols has no struck-out book).
    var struck = false
    /// `nm://<role>/<message id>`, handled by `InterfaceController
    /// .readerLink`; nil for the person / robot icon, which is not a link.
    let link: String?
    /// The tooltip, and what VoiceOver reads.
    let label: String

    /// The keys the tooltips name, as the keymap shows them.
    struct Keys: Equatable {
        var card = "⌃C"
        var mails = "⌃⇧C"
        var copy = "⌃Y"
    }

    /// The icons of message `m`, in their order. None for the user's own
    /// messages (Sent, Drafts): there is nothing to look up about oneself.
    /// The book only once the address book was read (`book`, nil
    /// otherwise: better no icon than a wrong "not in Contacts"); the
    /// person / robot only once the core has a verdict (`fromKind`).
    static func icons(_ m: MessageView, book: SenderBook?, keys: Keys = Keys()) -> [SenderIcon] {
        guard m.folderRole != "sent", m.folderRole != "drafts",
              let addr = m.fromAddr, !addr.isEmpty else { return [] }
        var out: [SenderIcon] = []
        if let book {
            out.append(SenderIcon(role: .book, symbol: book.symbol, struck: book.struck,
                                  link: "nm://book/\(m.id)", label: book.label(key: keys.card)))
        }
        out.append(SenderIcon(role: .mails, symbol: "envelope", link: "nm://mails/\(m.id)",
                              label: L("Every mail of the sender (%@)", keys.mails)))
        out.append(SenderIcon(role: .copy, symbol: "doc.on.doc", link: "nm://copy/\(m.id)",
                              label: L("Copy the address (%@)", keys.copy)))
        switch m.fromKind {
        case "person":
            out.append(SenderIcon(role: .kind, symbol: "person.fill", link: nil, label: L("A person writes these mails")))
        case "robot":
            out.append(SenderIcon(role: .kind, symbol: "gearshape.fill", link: nil, label: L("A robot sends these mails")))
        default:
            break
        }
        return out
    }

    /// What UI scenarios read (`reader_sender_icons`): `book`, `book-struck`,
    /// `mails`, `copy`, `person`, `robot`.
    var name: String {
        switch role {
        case .book: struck ? "book-struck" : "book"
        case .kind: symbol == "person.fill" ? "person" : "robot"
        default: role.rawValue
        }
    }

    /// The symbol at `size` points in `color`, struck out when it says so:
    /// a diagonal from the bottom left to the top right, in the same color,
    /// over a thin line of the background so that it reads on the symbol.
    ///
    /// Kept once made: the same few icons are on every mail opened, and
    /// making them took a good part of the time to show one.
    @MainActor
    func image(size: CGFloat, color: NSColor, background: NSColor? = nil) -> NSImage? {
        let key = ImageKey(symbol: symbol, struck: struck, label: label, size: size, color: color, background: background)
        if let found = Self.images[key] { return found }
        let image = makeImage(size: size, color: color, background: background)
        // A color dragged in the theme editor makes one at each step.
        if Self.images.count > 200 { Self.images.removeAll() }
        Self.images[key] = image
        return image
    }

    private struct ImageKey: Hashable {
        let symbol: String
        let struck: Bool
        let label: String
        let size: CGFloat
        let color: NSColor
        let background: NSColor?
    }
    @MainActor private static var images: [ImageKey: NSImage] = [:]

    private func makeImage(size: CGFloat, color: NSColor, background: NSColor?) -> NSImage? {
        let config = NSImage.SymbolConfiguration(pointSize: size, weight: .regular)
            .applying(NSImage.SymbolConfiguration(paletteColors: [color]))
        guard let base = NSImage(systemSymbolName: symbol, accessibilityDescription: label)?.withSymbolConfiguration(config)
        else { return nil }
        guard struck else { return base }
        let side = base.size
        // AppKit note: `NSImage(size:flipped:drawingHandler:)` draws lazily,
        // at the resolution of the screen it is shown on.
        return NSImage(size: side, flipped: false) { rect in
            base.draw(in: rect)
            let from = NSPoint(x: rect.minX + side.width * 0.08, y: rect.minY + side.height * 0.08)
            let to = NSPoint(x: rect.maxX - side.width * 0.08, y: rect.maxY - side.height * 0.08)
            if let background {
                let gap = NSBezierPath()
                gap.move(to: from)
                gap.line(to: to)
                gap.lineWidth = max(1, size / 5)
                background.setStroke()
                gap.stroke()
            }
            let line = NSBezierPath()
            line.move(to: from)
            line.line(to: to)
            line.lineWidth = max(1, size / 10)
            line.lineCapStyle = .round
            color.setStroke()
            line.stroke()
            return true
        }
    }
}
