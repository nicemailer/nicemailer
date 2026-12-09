import Foundation
import Testing
@testable import NiceMailer

/// Help > NiceMailer Help (`OnlineHelp`): opens the documentation in the
/// user's default browser, in French for a French interface and in English
/// for every other language.
@MainActor
@Suite(.serialized)
struct OnlineHelpTests {
    @Test func frenchInterfacesOpenTheFrenchDocumentation() {
        for lang in ["fr", "fr-FR", "fr-CA", "fr_FR", "FR"] {
            #expect(OnlineHelp.url(forLanguage: lang).absoluteString == "https://nicemailer.org/fr/docs/", "\(lang)")
        }
    }

    @Test func everyOtherLanguageOpensTheEnglishDocumentation() {
        for lang in ["en", "en-US", "en-GB", "de", "es", "it", "ja", "pt-BR", "zh-Hans", ""] {
            #expect(OnlineHelp.url(forLanguage: lang).absoluteString == "https://nicemailer.org/docs/", "\(lang)")
        }
    }

    @Test func openDocumentationHandsTheMatchingURLToTheOpener() {
        let previous = OnlineHelp.open
        defer { OnlineHelp.open = previous }
        var opened: [URL] = []
        OnlineHelp.open = { opened.append($0) }

        OnlineHelp.openDocumentation(language: "en")
        OnlineHelp.openDocumentation(language: "fr")
        OnlineHelp.openDocumentation(language: "de")

        #expect(opened.map(\.absoluteString) == [
            "https://nicemailer.org/docs/",
            "https://nicemailer.org/fr/docs/",
            "https://nicemailer.org/docs/",
        ])
    }

    @Test func theMenuItemIsLocalized() {
        #expect(L(in: "en", "NiceMailer Help") == "NiceMailer Help")
        #expect(L(in: "fr", "NiceMailer Help") == "Aide NiceMailer")
        #expect(L(in: "de", "NiceMailer Help") == "NiceMailer-Hilfe")
    }
}
