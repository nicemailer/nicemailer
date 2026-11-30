import AppKit
import SwiftUI
import Testing
@testable import NiceMailer

/// The title line of the reader (`ReaderTitleBar`): one line when the
/// whole subject fits beside the controls, two otherwise.
@MainActor
struct ReaderTitleBarTests {
    private let subject = "Ce soir, on parle d’École avec Édouard Philippe"

    /// The controls of a newsletter: unsubscribe, blocked pixels, switch.
    private func bar(_ subject: String) -> some View {
        ReaderTitleBar(subject: subject) {
            Text("unsubscribe")
            HStack { Image(systemName: "eye.slash"); Text("2") }
            Text(" text  html  images ")
        }
        .font(.interface())
    }

    /// Height the title line takes in a reader `width` points wide.
    ///
    /// Swift note: `NSHostingController` hosts a SwiftUI view in AppKit;
    /// `sizeThatFits(in:)` asks it the size it wants for a given width.
    private func height(_ view: some View, width: CGFloat) -> CGFloat {
        NSHostingController(rootView: view).sizeThatFits(in: CGSize(width: width, height: 10_000)).height
    }

    @Test func aWideReaderKeepsOneLine() {
        #expect(height(bar(subject), width: 1400) < scaled(30))
    }

    @Test func aNarrowReaderPutsTheControlsOnASecondLine() {
        let narrow = height(bar(subject), width: 600)
        #expect(narrow > scaled(40))
        // A short subject still fits on one line at the same width.
        #expect(height(bar("Devis"), width: 600) < scaled(30))
    }

    @Test func theChoiceFollowsTheLengthOfTheSubject() {
        // The width from which the subject fits whole beside the controls.
        let widths = stride(from: 300, through: 1600, by: 20).map { CGFloat($0) }
        let short = widths.first { height(bar("Devis"), width: $0) < scaled(30) }
        let long = widths.first { height(bar(subject), width: $0) < scaled(30) }
        #expect(short != nil && long != nil)
        #expect(long! > short!)
    }
}

/// The room around the subject of the reader follows the theme
/// (`layout.reader_title_padding`, `Look.readerTitleInsets`).
@MainActor
struct ReaderTitleInsetsTests {
    @Test func cleanGivesTheSubjectRoomAboveAndBelow() {
        // clean draws no line under the title: 12 above and below, at the
        // reference text size; on the sides, the column's margin alone.
        let theme = ThemeStore.builtins["clean"]!
        #expect(theme.layout.readerTitlePadding == 12)
        let pad = scaled(12)
        #expect(Look.readerTitleInsets(theme) == EdgeInsets(top: pad, leading: 12, bottom: pad, trailing: 12))
    }

    @Test func thePaddingNeverMovesTheSidesOfTheTitle() {
        // Whatever the padding (0 to 32), the subject starts and the
        // controls end at the column's margin, where the text does.
        var json = ThemeTests.themeJSON("clean")
        var layout = json["layout"] as! [String: Any]
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        for padding in [0, 12, 28, 32] {
            layout["reader_title_padding"] = padding
            json["layout"] = layout
            let theme = try! decoder.decode(ThemeView.self, from: JSONSerialization.data(withJSONObject: json))
            let insets = Look.readerTitleInsets(theme)
            #expect(insets.leading == Look.readerSideMargin, "\(padding)")
            #expect(insets.trailing == Look.readerSideMargin, "\(padding)")
            #expect(insets.top == scaled(CGFloat(padding)), "\(padding)")
        }
    }

    @Test func theTwoLinesOfTheTitleGrowApartWithThePadding() {
        // Half the padding: none in geek, 6 in clean, 16 at the largest.
        #expect(Look.readerTitleLineGap(ThemeStore.builtins["geek"]!) == 0)
        #expect(Look.readerTitleLineGap(ThemeStore.builtins["clean"]!) == scaled(6))
        var json = ThemeTests.themeJSON("clean")
        var layout = json["layout"] as! [String: Any]
        layout["reader_title_padding"] = 32
        json["layout"] = layout
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let wide = try! decoder.decode(ThemeView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(Look.readerTitleLineGap(wide) == scaled(16))
    }

    @Test func theButtonsOfTheTitleAreRoundedAsTheRowsForTheirSize() {
        // row_radius over row_height, brought to a 16 pt button.
        #expect(Look.titleControlRadius(ThemeStore.builtins["geek"]!) == 0)
        #expect(abs(Look.titleControlRadius(ThemeStore.builtins["clean"]!) - scaled(16.0 * 8 / 30)) < 0.001)
        #expect(abs(Look.titleControlRadius(ThemeStore.builtins["regular"]!) - scaled(4)) < 0.001)
    }

    @Test func aThemeWithLinesKeepsItsSideMarginsAlone() {
        // geek and regular: a line under the title already sets it apart.
        for name in ["geek", "regular"] {
            let insets = Look.readerTitleInsets(ThemeStore.builtins[name]!)
            #expect(insets == EdgeInsets(top: 0, leading: 12, bottom: 0, trailing: 12), "\(name)")
        }
    }
}

/// The title, the text reader and the HTML page share one column
/// (`Look.readerColumnSide`, `layout.reader_max_width`).
@MainActor
struct ReaderColumnTests {
    @Test func withoutABoundTheColumnKeepsTheMargin() {
        #expect(Look.readerColumnSide(width: 300, maxWidth: nil) == 12)
        #expect(Look.readerColumnSide(width: 2000, maxWidth: nil) == 12)
    }

    @Test func aBoundedColumnIsCenteredInAWiderReader() {
        // 1000 wide, a column of 560: 220 on each side.
        #expect(Look.readerColumnSide(width: 1000, maxWidth: 560) == 220)
        // Narrower than the column and its margins: the margin alone.
        #expect(Look.readerColumnSide(width: 580, maxWidth: 560) == 12)
        #expect(Look.readerColumnSide(width: 400, maxWidth: 560) == 12)
    }

    @Test func theTitleFrameGivesTheSameMarginAsTheText() {
        // ReaderTitleBar caps itself at maxWidth plus two margins, centered
        // in the reader: its margin, for any width, is the text's.
        for width in [300.0, 584, 600, 1000, 1700] as [CGFloat] {
            for bound in [nil, 320, 560, 1200] as [CGFloat?] {
                let capped = min(width, bound.map { $0 + 2 * Look.readerSideMargin } ?? width)
                let title = (width - capped) / 2 + Look.readerSideMargin
                #expect(abs(title - Look.readerColumnSide(width: width, maxWidth: bound)) < 0.001, "\(width) \(String(describing: bound))")
            }
        }
    }

    @Test func theHTMLPageGetsTheSameColumn() {
        // No bound: 12 px on the sides, the whole width.
        #expect(Look.readerColumnCSS(maxWidth: nil, vertical: 16) == "body { margin: 16px 0; padding: 0 12.00px; }")
        // A bound: the body at most the column and its padding, centered.
        let css = Look.readerColumnCSS(maxWidth: 560, vertical: 16)
        #expect(css.contains("box-sizing: border-box"))
        #expect(css.contains("max-width: 584.00px"))
        #expect(css.contains("margin: 16px auto"))
        #expect(css.contains("padding: 0 12.00px"))
        // A bound scaled with the text keeps its fraction.
        #expect(Look.readerColumnCSS(maxWidth: 560.5, vertical: 16).contains("max-width: 584.50px"))
    }

    @Test func theZoomedPageKeepsTheColumnOfTheTitle() {
        // At 16 pt the page is zoomed by 4/3: its CSS lengths are the
        // points divided by the zoom, so that once zoomed they are the
        // title's (12 pt of margin, a column of 560 × 4/3 pt).
        let zoom: CGFloat = 16.0 / 12
        let css = Look.readerColumnCSS(maxWidth: 560 * zoom, vertical: 16, zoom: zoom)
        #expect(css.contains("padding: 0 9.00px"))
        #expect(css.contains("max-width: 578.00px"))
        #expect(Look.readerColumnCSS(maxWidth: nil, vertical: 16, zoom: zoom) == "body { margin: 16px 0; padding: 0 9.00px; }")
    }
}

/// The smallest text of a mail in HTML (`reader.html_min_font_size`,
/// `Look.htmlMinFontSize`).
@MainActor
struct HTMLMinFontSizeTests {
    @Test func theBuiltInThemesKeepMailTextAtLeastAt11() {
        for name in ["geek", "clean", "regular"] {
            #expect(Look.htmlMinFontSize(ThemeStore.builtins[name]!) == 11, "\(name)")
        }
    }

    @Test func zeroTurnsTheMinimumOff() {
        var json = ThemeTests.themeJSON("clean")
        var reader = json["reader"] as! [String: Any]
        reader["html_min_font_size"] = 0
        json["reader"] = reader
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        let theme = try! decoder.decode(ThemeView.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(Look.htmlMinFontSize(theme) == nil)
    }
}

/// The controls of the reader's title line follow the theme's list
/// (`reader.title_actions`, `specifications/themes.md`, section 6.6):
/// their order, and which ones the mail shown has an object for.
struct ReaderTitleActionsTests {
    /// The default of the built-in themes.
    static let all = ["folder_name", "show_all", "pixels", "unsubscribed",
                      "reply_all", "reply_sender", "forward", "unsubscribe", "flag", "text_or_html"]

    /// A mail with everything: a folder (in Everything), T on, blocked
    /// pixels, an unsubscribe offer, a flag, an HTML part.
    static let full = ReaderTitleAction.Context(
        folderLabel: "Inbox", showAll: true, trackingPixels: 2, unsubscribedAt: nil,
        unsubscribeOffered: true, flagged: false, hasHtml: true, quarantine: false)

    @Test func theBuiltInThemesListEveryControl() {
        for name in ["geek", "clean", "regular", "minimal"] {
            #expect(ThemeStore.builtins[name]?.reader.titleActions == Self.all, "\(name)")
        }
    }

    @Test func theThemeOrderIsKept() {
        let shuffled = ["flag", "forward", "text_or_html", "reply_all", "folder_name", "reply_sender"]
        #expect(ReaderTitleAction.shown(configured: shuffled, Self.full).map(\.rawValue) == shuffled)
    }

    @Test func aControlWithoutAnObjectForTheMailIsHidden() {
        // A mail, nothing else: no folder, T off, no pixel, no offer, no
        // HTML. The actions stay: a mail is open, it can be answered.
        let empty = ReaderTitleAction.Context(flagged: true)
        #expect(ReaderTitleAction.shown(configured: Self.all, empty).map(\.rawValue)
                == ["reply_all", "reply_sender", "forward", "flag"])
        // Unsubscribed: the offer is gone, the "unsubscribed on …" shows.
        let done = ReaderTitleAction.Context(unsubscribedAt: 1_700_000_000, flagged: true)
        #expect(ReaderTitleAction.shown(configured: Self.all, done).map(\.rawValue)
                == ["unsubscribed", "reply_all", "reply_sender", "forward", "flag"])
    }

    @Test func aTextMailWithFilesToPreviewHasTheSwitch() {
        // No HTML, but a PDF or a photo for the images mode: the switch
        // shows (`text | images`).
        let preview = ReaderTitleAction.Context(flagged: true, imagesOffered: true)
        #expect(ReaderTitleAction.shown(configured: Self.all, preview).map(\.rawValue).last == "text_or_html")
    }

    @Test func quarantineHidesReplyAndForwardButNotTheFlag() {
        var c = Self.full
        c.quarantine = true
        let shown = ReaderTitleAction.shown(configured: Self.all, c).map(\.rawValue)
        #expect(!shown.contains("reply_all") && !shown.contains("reply_sender") && !shown.contains("forward"))
        #expect(shown.contains("flag"))
    }

    @Test func anUnknownNameIsDropped() {
        #expect(ReaderTitleAction.shown(configured: ["reply_all", "weather", "flag"], Self.full).map(\.rawValue)
                == ["reply_all", "flag"])
    }
}
