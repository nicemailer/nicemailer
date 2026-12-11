import Foundation

/// The alias of the user a mail used (`ui.md`, "Alias"): the identity of
/// `accounts.toml` it was sent from or received on, when it is not a main
/// address. The core decides it (`alias.rs` in nm-store); the app only
/// words it, the same way in the list and in the reader.
///
/// Swift note: an `enum` without cases cannot be instantiated: it only
/// groups static functions, as a namespace.
enum AliasLabel {
    /// The part before the `@`: what tells one alias from another in a
    /// list row, where the whole address would push the subject away. The
    /// address itself when it has no `@` (never sent by the core).
    static func short(_ alias: String) -> String {
        guard let at = alias.lastIndex(of: "@"), at != alias.startIndex else { return alias }
        return String(alias[..<at])
    }

    /// The list's label, after the subject: "via billing".
    static func list(_ alias: String) -> String {
        L("via %@", short(alias))
    }

    /// The reader's, with the recipients: "via billing@perso.example". The
    /// whole address, where there is room for it; also what VoiceOver
    /// reads in the list.
    static func full(_ alias: String) -> String {
        L("via %@", alias)
    }
}
