import AppKit

/// NiceMailer as the Mac's mail app (`docs/sending.md`, "The default mail
/// app"): the app that `mailto:` links open, in every app.
///
/// The bundle declares the `mailto` scheme (`scripts/make-bundle.sh`), which
/// lists NiceMailer among the mail apps macOS offers; the choice itself is
/// the user's. The app's menu offers it ("Make NiceMailer the Default Mail
/// App…"): macOS then asks the user to confirm, in a dialog of its own; the
/// app can never choose by itself. The other place is Mail's settings
/// (General › Default email reader).
///
/// The two calls to macOS are closures, replaced by the tests and the UI
/// scenarios (`UIScript`): neither may change the default mail app of the
/// Mac they run on.
///
/// Swift note: `@MainActor` on the enum makes its static variables
/// readable and writable from the main thread only, which Swift 6 requires
/// of a global that can change.
@MainActor
enum DefaultMailApp {
    /// What a `mailto:` link opens now: the bundle identifier of that app,
    /// or nil when none does.
    static var current: () -> String? = {
        guard let url = URL(string: "mailto:"),
              let app = NSWorkspace.shared.urlForApplication(toOpen: url) else { return nil }
        return Bundle(url: app)?.bundleIdentifier
    }

    /// Asks macOS to make this app the one `mailto:` links open. macOS asks
    /// the user first; their refusal throws.
    static var set: () async throws -> Void = {
        try await NSWorkspace.shared.setDefaultApplication(at: Bundle.main.bundleURL, toOpenURLsWithScheme: MailtoLink.scheme)
    }

    /// The app runs from its bundle (`make bundle`): only a bundle declares
    /// the scheme. Not under `swift run`, a bare executable macOS cannot
    /// register.
    static var available: () -> Bool = { Bundle.main.bundleURL.pathExtension == "app" }

    /// This app's identifier (`eu.nicemailer.NiceMailer`).
    static var ownIdentifier: () -> String? = { Bundle.main.bundleIdentifier }

    /// Whether NiceMailer is the default mail app now.
    static var isDefault: Bool {
        guard let own = ownIdentifier(), let current = current() else { return false }
        return own.caseInsensitiveCompare(current) == .orderedSame
    }
}

extension AppModel {
    /// The item "Make NiceMailer the Default Mail App…" of the app's menu:
    /// macOS asks the user, then the status bar says what was chosen.
    func makeDefaultMailApp() async {
        guard DefaultMailApp.available() else {
            flash = L("Only the installed app can be the default mail app")
            return
        }
        guard !DefaultMailApp.isDefault else {
            flash = L("NiceMailer is already the default mail app")
            return
        }
        do {
            try await DefaultMailApp.set()
            // Read again rather than trusted: what counts is what a link
            // opens now.
            flash = DefaultMailApp.isDefault
                ? L("NiceMailer is now the default mail app")
                : L("The default mail app was not changed")
        } catch {
            // The user said no in macOS's dialog, or macOS refused.
            flash = L("The default mail app was not changed")
        }
    }
}
