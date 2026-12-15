import Foundation

/// One control of the reader's title line. Which ones are shown, and in
/// which order, is the theme's (`reader.title_actions`,
/// `specifications/themes.md`, section 6.6): first what the line says,
/// then what can be done. A control without an object for the mail shown
/// is hidden, but its key still works.
enum ReaderTitleAction: String, Identifiable, CaseIterable {
    /// The folder of the mail, in "Everything" (`reader-folder`).
    case folderName = "folder_name"
    /// `T` as a button: shows the whole conversation, or goes back to the
    /// simplified one; filled while on.
    case showAll = "show_all"
    /// The tracking pixels the core removed (`reader-pixels`).
    case pixels
    /// "unsubscribed on …", once it is done.
    case unsubscribed
    /// A move to a folder of the workflow, as `m i` … `m b`: the folder's
    /// icon (`FolderIcon`), shown when the folder of the mail allows the
    /// move (`move_targets`, `dossiers.md`).
    case moveInbox = "move_inbox"
    case moveTodo = "move_todo"
    case moveWaiting = "move_waiting"
    case moveArchive = "move_archive"
    case moveNewsletter = "move_newsletter"
    case movePaperwork = "move_paperwork"
    case moveQuarantine = "move_quarantine"
    case moveDeleted = "move_deleted"
    case moveJunk = "move_junk"
    case moveBanned = "move_banned"
    /// Answer everyone (`r`, `compose.reply_all`); hidden in Quarantine.
    case replyAll = "reply_all"
    /// Answer the sender only (`R`, `compose.reply_sender`); hidden in
    /// Quarantine.
    case replySender = "reply_sender"
    /// Forward (`F`, `compose.forward`); hidden in Quarantine.
    case forward
    /// Unsubscribe (`⌘U`), when the mail gives a way to.
    case unsubscribe
    /// The flag of the mail shown (`*`); also shown in Quarantine.
    case flag
    /// The `text | html | images` switch (`vh`, `vi`).
    case textOrHtml = "text_or_html"
    /// A gap between two groups of controls, as `|` in the bar
    /// (`themes.md`, section 6.1): it may come back, so it is no control
    /// of its own, and the view counts the controls by their place.
    case gap = "|"
    /// The spring, as `->` in the bar, once at most (the core refuses a
    /// second): what comes before it follows the subject, what comes after
    /// goes to the right end. With it, the folder's name can stay next to
    /// the subject while the buttons, hidden or dimmed away from the title
    /// (`reader.title_button_visibility`), keep the right end; without it
    /// the name would float alone in the middle of the line.
    case spring = "->"

    var id: String { rawValue }

    /// The folder role a move goes to (`todo` for `move_todo`), nil for
    /// the other controls.
    var moveRole: String? {
        rawValue.hasPrefix("move_") ? String(rawValue.dropFirst(5)) : nil
    }

    /// What the mail shown offers: each control appears only when this has
    /// an object for it.
    struct Context: Equatable {
        /// The folder of the mail, in "Everything"; nil in a folder.
        var folderLabel: String?
        /// `T` is on.
        var showAll = false
        /// A conversation that `T` would show more of
        /// (`ThreadDisplay.offersShowAll`).
        var showAllOffered = false
        /// Tracking pixels the core removed from the conversation.
        var trackingPixels = 0
        /// The sender was unsubscribed at this time (a timestamp).
        var unsubscribedAt: Int?
        /// The mail gives a way to unsubscribe, not done yet.
        var unsubscribeOffered = false
        /// The flag of the mail shown; nil when no mail is open.
        var flagged: Bool?
        /// The mail has an HTML part.
        var hasHtml = false
        /// The conversation has something for the images mode: remote
        /// images, or attached images and PDFs to preview. A text mail with
        /// a PDF gets the switch too, as `text | images`.
        var imagesOffered = false
        /// In Quarantine, answering and forwarding are refused
        /// (`raccourcis.md`), so their buttons are hidden.
        var quarantine = false
        /// The folders the mail shown can be moved to, from its own folder
        /// (`FolderView.moveTargets`, as the core gives them); empty where
        /// a move would not be the mail's (the Files screen's preview).
        var moveTargets: [String] = []
    }

    /// The controls to show, in the theme's order: `configured` filtered by
    /// what `c` offers. The core refuses an unknown name, so none can
    /// arrive; one is dropped here all the same rather than break the line.
    ///
    /// A gap is kept only between two controls shown: the controls around
    /// it hidden, two gaps in a row, one at an end or one next to the
    /// spring, would leave a hole that sets nothing apart. The spring is
    /// always kept: it says where the right end starts, even with nothing
    /// on one side.
    static func shown(configured: [String], _ c: Context) -> [ReaderTitleAction] {
        let kept = configured.compactMap { name -> ReaderTitleAction? in
            guard let action = ReaderTitleAction(rawValue: name) else { return nil }
            if let role = action.moveRole { return c.moveTargets.contains(role) ? action : nil }
            switch action {
            case .folderName: return c.folderLabel != nil ? action : nil
            // On, to turn it off; off, only if it would show something.
            case .showAll: return c.showAll || c.showAllOffered ? action : nil
            case .pixels: return c.trackingPixels > 0 ? action : nil
            case .unsubscribed: return c.unsubscribedAt != nil ? action : nil
            case .unsubscribe: return c.unsubscribeOffered ? action : nil
            case .replyAll, .replySender, .forward: return c.quarantine ? nil : action
            case .flag: return c.flagged != nil ? action : nil
            case .textOrHtml: return c.hasHtml || c.imagesOffered ? action : nil
            case .gap, .spring: return action
            default: return nil
            }
        }
        var out: [ReaderTitleAction] = []
        for action in kept {
            switch action {
            case .gap:
                // Only right after a control: not first, not after a gap
                // or the spring.
                if let last = out.last, last != .gap, last != .spring { out.append(action) }
            case .spring:
                if out.last == .gap { out.removeLast() }
                if !out.contains(.spring) { out.append(action) }
            default:
                out.append(action)
            }
        }
        if out.last == .gap { out.removeLast() }
        return out
    }
}
