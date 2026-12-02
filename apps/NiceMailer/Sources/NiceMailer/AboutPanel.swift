import AppKit

/// The app menu's "About NiceMailer": AppKit's standard About panel, with
/// a link to the website and the licence below the version.
///
/// What the panel shows, from top to bottom (`docs/app-bundle.md`, "About"):
/// - the icon, the name and the version, which AppKit reads from Info.plist
///   (`CFBundleIconFile`, `CFBundleName`, `CFBundleShortVersionString` and
///   `CFBundleVersion`, written by `scripts/make-bundle.sh`);
/// - the credits given here: the website, then the licence;
/// - the copyright, which AppKit reads from Info.plist too
///   (`NSHumanReadableCopyright`, taken by `make-bundle.sh` from the
///   README's licence section, the only place that names the holder).
///
/// Why not leave AppKit's own item: it shows the panel without options, and
/// the only way to add text to it is a `Credits.rtf` or `Credits.html` file
/// in the bundle. Such a file is missing from a `swift run` build, cannot
/// follow the app's language (the website in French when the app is in
/// French, the licence sentence translated) and cannot be checked by the
/// tests. So `NiceMailerApp` replaces the item
/// (`CommandGroup(replacing: .appInfo)`) with one that calls `show()`.
@MainActor
enum AboutPanel {
    /// The website: its French home when the app shows French, else the
    /// English one, as the guides of `AppPasswordProvider` do.
    ///
    /// Swift note: `nonisolated` lets this pure function be called off the
    /// main actor too (the enum as a whole is `@MainActor`).
    nonisolated static func website(language: String = appLanguage) -> URL {
        URL(string: language == "fr" ? "https://nicemailer.org/fr/" : "https://nicemailer.org/")!
    }

    /// The text of the website's link: the domain alone, the same in every
    /// language, so it needs no translation and says where a click goes.
    nonisolated static let websiteText = "nicemailer.org"

    /// The licence: the text of the repository's `LICENSE`, the same file
    /// as the one shipped in the bundle (`Contents/Resources/LICENSE`, which
    /// the AGPL asks to give with the program). A web page rather than that
    /// file: a file without extension opens in no app on a click.
    nonisolated static let licence = URL(string: "https://github.com/nicemailer/nicemailer/blob/master/LICENSE")!

    /// The licence's short name, left untranslated: it is a proper name,
    /// and the text it links to is the English original anyway.
    nonisolated static let licenceName = "GNU AGPL v3"

    /// The credits shown below the version, centred like the rest of the
    /// panel, in the small system font: the website on a line of its own,
    /// then "Free software under the GNU AGPL v3." in the app's language,
    /// with the licence's name as a link.
    ///
    /// The panel draws its credits in a non-editable text view: a `.link`
    /// attribute is clickable there and opens the URL in the browser, with
    /// no code of ours. The link colour comes from AppKit, so it follows the
    /// light and dark appearance; the rest of the text takes `labelColor`
    /// for the same reason (without a colour, it would stay black on the
    /// dark panel).
    static func credits(language: String = appLanguage) -> NSAttributedString {
        let paragraph = NSMutableParagraphStyle()
        paragraph.alignment = .center
        let base: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: NSFont.smallSystemFontSize),
            .foregroundColor: NSColor.labelColor,
            .paragraphStyle: paragraph,
        ]
        // The licence sentence, translated, then the range of the name in
        // it: the translation decides where the name goes.
        let sentence = L(in: language, "Free software under the %@.", licenceName)
        let text = NSMutableAttributedString(string: websiteText + "\n" + sentence, attributes: base)
        text.addAttribute(.link, value: website(language: language),
                          range: NSRange(location: 0, length: (websiteText as NSString).length))
        // Swift note: `NSString` counts in UTF-16 units, as `NSRange` does;
        // Swift's `String.count` counts characters, which may differ.
        let name = (text.string as NSString).range(of: licenceName)
        if name.location != NSNotFound {
            text.addAttribute(.link, value: licence, range: name)
        }
        return text
    }

    /// The links of some credits, in order: what the tests
    /// (`AboutPanelTests`, `Runner.state()`) read back, so that they check
    /// the text the panel is given rather than the constants.
    static func links(in credits: NSAttributedString) -> [URL] {
        var found: [URL] = []
        credits.enumerateAttribute(.link, in: NSRange(location: 0, length: credits.length)) { value, _, _ in
            // The attribute may be a URL or a string (both are allowed).
            if let url = (value as? URL) ?? (value as? String).flatMap(URL.init(string:)) {
                found.append(url)
            }
        }
        return found
    }

    /// The text a link of some credits covers, nil when no part links to it.
    static func text(of url: URL, in credits: NSAttributedString) -> String? {
        var found: String?
        credits.enumerateAttribute(.link, in: NSRange(location: 0, length: credits.length)) { value, range, stop in
            if (value as? URL) == url || (value as? String) == url.absoluteString {
                found = (credits.string as NSString).substring(with: range)
                stop.pointee = true
            }
        }
        return found
    }

    /// The title of the menu item, as macOS names its own ("À propos de
    /// NiceMailer" in French): replacing AppKit's item loses its title.
    static var menuTitle: String { L("About NiceMailer") }

    /// Shows the panel, in front: the app may not be active when the item
    /// is chosen from the menu bar of another space.
    static func show() {
        NSApp.activate(ignoringOtherApps: true)
        NSApp.orderFrontStandardAboutPanel(options: [.credits: credits()])
    }
}
