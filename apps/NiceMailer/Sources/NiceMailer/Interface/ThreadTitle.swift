import Foundation

/// The private title of a conversation (`ui.md`, "Titre privé d'une
/// conversation"): what `ctrl-r` does with the text typed in its panel, as
/// pure functions tested alone (`ThreadTitleTests`).
///
/// The title is a name for the lists of this Mac: the core stores it on
/// the thread and never writes it in a mail. The app shows it instead of
/// the subject in the lists, and small above the subject in the reader.
enum ThreadTitle {
    /// Most characters of a title: the core's limit
    /// (`nm_api::THREAD_TITLE_MAX_CHARS`), checked here first so that the
    /// panel says why rather than wait for the refusal.
    static let maxChars = 200

    /// What Return will do with the text typed.
    enum Plan: Equatable {
        /// Nothing to do: the title typed is the one in effect (or the
        /// subject, for a conversation without a title).
        case unchanged
        /// Too long, or on two lines: the core would refuse it.
        case invalid
        /// The new title.
        case set(String)
        /// Back to the subject: the title is taken away.
        case clear
    }

    /// The plan for `typed`, given the title in effect (`current`, nil
    /// without one) and the subject of the mail.
    ///
    /// Typing the subject again, or nothing, takes the title away: a title
    /// equal to the subject would only hide that the subject is shown.
    /// The length counts Unicode scalars, as the core does (Rust's
    /// `chars`), not the characters Swift sees: "é" written in two parts
    /// counts two on both sides.
    static func plan(typed: String, current: String?, subject: String) -> Plan {
        let t = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.unicodeScalars.contains(where: { CharacterSet.newlines.contains($0) }) || t.unicodeScalars.count > maxChars {
            return .invalid
        }
        if t.isEmpty || t == subject.trimmingCharacters(in: .whitespacesAndNewlines) {
            return current == nil ? .unchanged : .clear
        }
        return t == current ? .unchanged : .set(t)
    }

    /// The text the panel opens on: the title in effect, else the subject,
    /// all selected, so that typing replaces it and an arrow keeps it.
    static func initialText(current: String?, subject: String) -> String {
        current ?? subject
    }

    /// The status bar after a change.
    static func flash(_ plan: Plan, subject: String) -> String? {
        switch plan {
        case .set(let t): return L("Private title: %@ · z: undo", Format.flashSubject(t))
        case .clear: return L("Subject shown again: %@ · z: undo", Format.flashSubject(subject))
        case .unchanged, .invalid: return nil
        }
    }
}

import SwiftUI

/// The subject of a list row: the private title when the conversation has
/// one, after a small pencil that says so, else the subject of the mail
/// (`ui.md`, "Titre privé d'une conversation"). The pencil keeps the user
/// from forgetting that the mail's real subject is another one (when
/// looking for it at the correspondent's, for instance); the tooltip gives
/// that subject. Both list layouts draw it, so they cannot disagree.
///
/// Swift note: a `View` is a struct whose `body` describes what to draw;
/// SwiftUI draws it again whenever one of its inputs changes.
struct ThreadSubjectText: View {
    let thread: ThreadSummary
    /// The row is selected: the colors of a selected row.
    let on: Bool
    /// Text color when not overridden by a strong selection (e.g. account
    /// color in `text` style).
    var textColor: Color = Palette.text

    var body: some View {
        HStack(spacing: scaled(3)) {
            // A reply not sent yet, before the subject, in the alert colour
            // (`DraftMarks.listMark`): a reply started is not forgotten.
            // An icon, not the word: the word took a fifth of a narrow
            // subject column. The icon of the folder Drafts for the user's
            // draft, the AI icon for an agent's (`DraftMarks.listMark`); the
            // bare pencil of a private title is another symbol, grey and
            // smaller. The words stay for VoiceOver and the tooltip.
            if let mark = DraftMarks.listMark(thread) {
                Image(systemName: mark.icon)
                    .font(.system(size: scaled(11), weight: .semibold))
                    .foregroundStyle(Look.ink(Palette.error, selected: on))
                    .padding(.trailing, scaled(2))
                    .accessibilityLabel(mark.label)
                    .help(mark.label)
                    .uiTarget("draft-mark-\(thread.id)")
            }
            if thread.customSubject != nil {
                Image(systemName: "pencil")
                    .font(.system(size: scaled(10), weight: .semibold))
                    .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                    .accessibilityLabel(L("private title"))
            }
            Text(thread.shownSubject.isEmpty ? L("(no subject)") : thread.shownSubject)
                .foregroundStyle(Look.ink(textColor, selected: on))
        }
        .help(thread.customSubject == nil ? "" : L("Subject of the mail: %@", thread.subject))
        .uiTarget("subject-\(thread.id)")
    }
}
