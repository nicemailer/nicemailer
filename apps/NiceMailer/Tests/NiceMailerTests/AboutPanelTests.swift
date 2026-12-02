import AppKit
import Testing
@testable import NiceMailer

/// The About panel (`AboutPanel`, `docs/app-bundle.md`, "About"): its
/// credits link to the website, in the app's language, and to the licence.
/// The icon, the version and the copyright come from Info.plist
/// (`scripts/make-bundle.sh`; the copyright: `scripts/tests/test_copyright.py`).
@MainActor
struct AboutPanelTests {
    static let website = URL(string: "https://nicemailer.org/")!
    static let frenchWebsite = URL(string: "https://nicemailer.org/fr/")!
    static let licence = URL(string: "https://github.com/nicemailer/nicemailer/blob/master/LICENSE")!

    @Test func theCreditsLinkToTheWebsiteThenTheLicence() {
        let credits = AboutPanel.credits(language: "en")
        #expect(credits.string == "nicemailer.org\nFree software under the GNU AGPL v3.")
        #expect(AboutPanel.links(in: credits) == [Self.website, Self.licence])
        // Each link covers its words exactly, not the whole line.
        #expect(AboutPanel.text(of: Self.website, in: credits) == "nicemailer.org")
        #expect(AboutPanel.text(of: Self.licence, in: credits) == "GNU AGPL v3")
    }

    @Test func frenchGoesToTheFrenchSiteWithATranslatedSentence() {
        let credits = AboutPanel.credits(language: "fr")
        #expect(credits.string == "nicemailer.org\nLogiciel libre sous licence GNU AGPL v3.")
        #expect(AboutPanel.links(in: credits) == [Self.frenchWebsite, Self.licence])
        // Every other language, translated or not, gets the English site.
        for language in ["de", "ja", "pt-BR", "en"] {
            #expect(AboutPanel.website(language: language) == Self.website)
        }
    }

    /// In every language the translation keeps the licence's name, so that
    /// its link is found wherever the sentence puts it (first in Japanese).
    @Test func everyTranslationLinksTheLicence() {
        for language in AppResources.bundle.localizations where language != "Base" {
            let credits = AboutPanel.credits(language: language)
            #expect(AboutPanel.text(of: Self.licence, in: credits) == "GNU AGPL v3", "\(language)")
        }
    }

    @Test func theCreditsAreCentredAndFollowTheAppearance() throws {
        let credits = AboutPanel.credits()
        let end = credits.length - 1
        for at in [0, end] {
            let style = try #require(credits.attribute(.paragraphStyle, at: at, effectiveRange: nil) as? NSParagraphStyle)
            #expect(style.alignment == .center)
        }
        // The plain words take the label colour, not a fixed black.
        #expect(credits.attribute(.foregroundColor, at: end, effectiveRange: nil) as? NSColor == .labelColor)
    }

    @Test func linksAreReadFromURLsAndStrings() {
        #expect(AboutPanel.links(in: NSAttributedString(string: "nicemailer.org")).isEmpty)
        #expect(AboutPanel.links(in: NSAttributedString()).isEmpty)
        let text = NSAttributedString(string: "x", attributes: [.link: "https://example.org/"])
        #expect(AboutPanel.links(in: text) == [URL(string: "https://example.org/")!])
        #expect(AboutPanel.text(of: URL(string: "https://example.org/")!, in: text) == "x")
        #expect(AboutPanel.text(of: Self.website, in: text) == nil)
    }

    /// The menu item has a translated title in every language of the app:
    /// replacing AppKit's item loses the one macOS gives it.
    @Test func theMenuTitleIsTranslated() throws {
        let entry = try #require(LocalizationTests.catalog()["About NiceMailer"])
        let localizations = try #require(entry["localizations"] as? [String: Any])
        for language in AppResources.bundle.localizations where language != "en" && language != "Base" {
            #expect(localizations[language] != nil, "no translation in \(language)")
        }
        #expect(L(in: "fr", "About NiceMailer") == "À propos de NiceMailer")
    }
}
