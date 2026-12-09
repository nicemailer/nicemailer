import AppKit

/// Online documentation opened by Help > NiceMailer Help (`docs/geek-ui.md`).
///
/// Replaces macOS's default Help Viewer item (the bundle ships no Apple Help
/// Book) with the documentation website in the user's default browser:
/// French (`https://nicemailer.org/fr/docs/`) when the interface runs in
/// French (`appLanguage`), English (`https://nicemailer.org/docs/`) for every
/// other language.
///
/// Swift note: `@MainActor` on the enum allows the mutable `open` closure to
/// be replaced safely by unit tests and UI scenarios (`UIScript`) so tests
/// never launch the user's browser.
@MainActor
enum OnlineHelp {
    /// English documentation (default for English and every non-French language).
    nonisolated static let englishURL = URL(string: "https://nicemailer.org/docs/")!
    /// French documentation (used when the interface runs in French).
    nonisolated static let frenchURL = URL(string: "https://nicemailer.org/fr/docs/")!

    /// Opens a URL in the user's default browser; replaced in unit tests and
    /// UI script mode (`UIScript`).
    static var open: (URL) -> Void = { NSWorkspace.shared.open($0) }

    /// Documentation URL for an interface language (`appLanguage`, e.g. `"fr"`,
    /// `"fr-FR"`, `"en"`, `"de"`): French gets `/fr/docs/`, every other
    /// language gets `/docs/`. Pure function, tested on its own.
    nonisolated static func url(forLanguage language: String) -> URL {
        let base = language.split(whereSeparator: { $0 == "-" || $0 == "_" }).first?.lowercased()
        return base == "fr" ? frenchURL : englishURL
    }

    /// Opens the documentation matching `language` (the app's interface
    /// language by default).
    static func openDocumentation(language: String = appLanguage) {
        open(url(forLanguage: language))
    }
}
