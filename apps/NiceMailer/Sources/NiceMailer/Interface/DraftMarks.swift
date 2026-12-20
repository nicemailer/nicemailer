import Foundation

/// A draft in a conversation (`docs/thread-display.md`, "Drafts in a
/// conversation"): a reply or a forward not sent yet, whose copy in Drafts
/// joins the conversation of the mail it answers. Without a mark it looked
/// exactly like a mail the user sent, same header, same text; and nothing in
/// the conversation said how to go on with it. Three marks, decided here as
/// pure functions and drawn by the readers and the list:
///
/// - a **Draft** badge before the header of the message, folded or not, in
///   the alert colour of the theme (`Palette.error`);
/// - under the header of an unfolded draft, its **actions** as links,
///   `nm://draft/<message id>/<action>`, which both readers draw and
///   `InterfaceController.readerLink` runs;
/// - in the list, an icon before the subject of a conversation that holds
///   one (`ThreadSummary.hasDraft`), so that a reply started is not
///   forgotten: the icon of the folder Drafts for the user's, the AI icon
///   for an agent's (`draftByAgent`).
enum DraftMarks {
    /// What can be done with a draft from the conversation.
    ///
    /// Swift note: an enum with a `String` raw value; `rawValue` is the last
    /// part of the link (`nm://draft/12/resume`), `init(rawValue:)` reads
    /// it back, `nil` for an unknown word.
    enum Action: String, CaseIterable, Equatable {
        /// Opens the draft in the editor, as `r` on it does.
        case resume
        /// Abandons it, as ⌘⎋ in the editor; `z` restores it.
        case discard
    }

    /// The message is a draft: its copy in Drafts.
    static func isDraft(_ m: MessageView) -> Bool { m.folderRole == "drafts" }

    /// The badge before the header of a draft.
    static var badge: String { L("Draft") }

    /// The actions offered under the header of a draft, with their labels,
    /// in order. A draft an AI agent wrote is first to be read: its first
    /// action says so, "Review", instead of Continue.
    ///
    /// No button sends, nor says "send": every one only opens or abandons,
    /// and sending stays in the editor, where the text is seen (⌘↩, with
    /// its undo delay). A "Send…" that opened the editor then asked where
    /// the conversation goes did almost what Continue does, and a "Review
    /// and send" read as if it sent at once: both worried more than they
    /// helped.
    static func actions(_ m: MessageView) -> [(action: Action, label: String)] {
        guard isDraft(m) else { return [] }
        if m.draftByAgent == true {
            return [(.resume, L("Review")), (.discard, L("Discard"))]
        }
        return [(.resume, L("Continue")), (.discard, L("Discard"))]
    }

    /// The tooltip of an action: what it does, and the key that does the
    /// same, as shown (`⌘⎋`), left out when `key` is empty (no key runs it).
    /// Without a tooltip of its own, AppKit shows the address of the link,
    /// `nm://draft/…`.
    static func tip(_ action: Action, byAgent: Bool, key: String) -> String {
        let shortcut = key.isEmpty ? "" : " (\(key))"
        switch action {
        case .resume:
            return (byAgent ? L("Open the draft to read it and correct it before sending") : L("Open the draft to go on writing it"))
                + shortcut
        case .discard:
            return L("Delete this draft, which is not sent") + shortcut + " · " + L("z to restore it")
        }
    }

    /// What AppKit may show as a tooltip in the text reader: the address
    /// of a link of the app (`nm://fold/12`) says nothing to the user, and
    /// is left out; the address of a link of the mail shows.
    static func shownTooltip(_ proposed: String) -> String? {
        proposed.hasPrefix("nm://") ? nil : proposed
    }

    /// The link of an action, as both readers write it.
    static func link(_ action: Action, messageId: Int) -> String { "nm://draft/\(messageId)/\(action.rawValue)" }

    /// The action and the message of a link, `nil` for another link.
    static func parse(_ url: URL) -> (action: Action, messageId: Int)? {
        guard url.scheme == "nm", url.host == "draft" else { return nil }
        let parts = url.pathComponents.filter { $0 != "/" }
        guard parts.count == 2, let id = Int(parts[0]), let action = Action(rawValue: parts[1]) else { return nil }
        return (action, id)
    }

    /// The mark of a list row: the SF Symbol drawn before the subject and
    /// its label (tooltip, VoiceOver); `nil` when the conversation holds no
    /// draft (or the core is older and does not say).
    ///
    /// The user's draft has the icon of the folder Drafts (`FolderIcon`),
    /// so that it reads as that folder. An agent's has the icon the app
    /// gives to AI everywhere (`sparkles`): who wrote it is seen without
    /// opening it, and it is to be read before it leaves. A conversation
    /// with both shows the agent's, the one to review.
    static func listMark(_ t: ThreadSummary) -> (icon: String, label: String)? {
        guard t.hasDraft == true else { return nil }
        if t.draftByAgent == true { return (agentIcon, badge + " · " + L("Written by an AI agent")) }
        return (FolderIcon.symbol(forRole: "drafts"), badge)
    }

    /// The AI icon of the app (the toolbar, the commands of the agent).
    static let agentIcon = "sparkles"
}
