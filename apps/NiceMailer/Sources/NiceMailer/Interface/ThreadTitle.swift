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
