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

/// The size of the buttons of the title lines and their showing on hover
/// (`reader.title_button_size`, `reader.title_button_visibility`).
@MainActor
struct TitleButtonSizeTests {
    private func theme(size: String) -> ThemeView {
        var json = ThemeTests.themeJSON("regular")
        var reader = json["reader"] as! [String: Any]
        reader["title_button_size"] = size
        json["reader"] = reader
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try! decoder.decode(ThemeView.self, from: JSONSerialization.data(withJSONObject: json))
    }

    @Test func theBuiltInThemesHaveMediumButtonsAlwaysShown() {
        for name in ["geek", "clean", "regular", "minimal"] {
            let t = ThemeStore.builtins[name]!
            #expect(Look.titleButtonScale(t) == 1, "\(name)")
            #expect(t.reader.titleButtonVisibility == "always", "\(name)")
        }
    }

    @Test func smallAndLargeScaleTheButtons() {
        #expect(Look.titleButtonScale(theme(size: "small")) == 0.85)
        #expect(Look.titleButtonScale(theme(size: "large")) == 1.25)
    }

    @Test func awayFromTheTitleTheButtonsAreShownDimmedOrHidden() {
        #expect(TitleButtonPresence.of(visibility: "always", hovered: false) == .shown)
        #expect(TitleButtonPresence.of(visibility: "dimmed", hovered: false) == .dimmed)
        #expect(TitleButtonPresence.of(visibility: "on_hover", hovered: false) == .hidden)
        // An unknown value is the built-in themes' one.
        #expect(TitleButtonPresence.of(visibility: "blink", hovered: false) == .shown)
    }

    @Test func overTheTitleTheButtonsAreAlwaysInFull() {
        for visibility in ["always", "dimmed", "on_hover"] {
            #expect(TitleButtonPresence.of(visibility: visibility, hovered: true) == .shown)
        }
    }

    @Test func dimmedButtonsCanBeSeenHiddenOnesCannot() {
        #expect(TitleButtonPresence.shown.opacity == 1)
        #expect(TitleButtonPresence.dimmed.opacity > 0 && TitleButtonPresence.dimmed.opacity < 0.5)
        #expect(TitleButtonPresence.hidden.opacity == 0)
    }
}

/// The controls of the reader's title line follow the theme's list
/// (`reader.title_actions`, `specifications/themes.md`, section 6.6):
/// their order, and which ones the mail shown has an object for.
struct ReaderTitleActionsTests {
    /// The default of the built-in themes.
    static let all = ["folder_name", "show_all", "pixels", "unsubscribed", "move_todo", "move_waiting",
                      "move_archive", "|", "reply_all", "reply_sender", "forward", "unsubscribe", "flag",
                      "text_or_html"]
    /// The same without the moves and the gap: a mail whose folder allows
    /// no move.
    static let noMoves = all.filter { !$0.hasPrefix("move_") && $0 != "|" }

    /// A mail with everything: a folder (in Everything), T on, blocked
    /// pixels, an unsubscribe offer, a flag, an HTML part.
    static let full = ReaderTitleAction.Context(
        folderLabel: "Inbox", showAll: true, trackingPixels: 2, unsubscribedAt: nil,
        unsubscribeOffered: true, flagged: false, hasHtml: true, quarantine: false,
        moveTargets: ["todo", "waiting", "archive", "deleted"])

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
        #expect(ReaderTitleAction.shown(configured: Self.noMoves, empty).map(\.rawValue)
                == ["reply_all", "reply_sender", "forward", "flag"])
        // Unsubscribed: the offer is gone, the "unsubscribed on …" shows.
        let done = ReaderTitleAction.Context(unsubscribedAt: 1_700_000_000, flagged: true)
        #expect(ReaderTitleAction.shown(configured: Self.noMoves, done).map(\.rawValue)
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

    @Test func aMoveShowsWhenTheFolderOfTheMailAllowsIt() {
        // In the Inbox: Todo, Waiting and Archive, the default of the
        // built-in themes, then a gap before the answers.
        var c = ReaderTitleAction.Context(flagged: false, moveTargets: ["todo", "waiting", "archive", "deleted"])
        #expect(ReaderTitleAction.shown(configured: Self.all, c).map(\.rawValue)
                == ["move_todo", "move_waiting", "move_archive", "|", "reply_all", "reply_sender", "forward", "flag"])
        // In Todo, no move to Todo: the core does not offer it.
        c.moveTargets = ["inbox", "waiting", "archive"]
        #expect(!ReaderTitleAction.shown(configured: Self.all, c).map(\.rawValue).contains("move_todo"))
        // Each folder of the workflow has its name, and its role.
        for role in ["inbox", "todo", "waiting", "archive", "newsletter", "paperwork", "quarantine",
                     "deleted", "junk", "banned"] {
            #expect(ReaderTitleAction(rawValue: "move_\(role)")?.moveRole == role)
        }
        #expect(ReaderTitleAction.flag.moveRole == nil)
    }

    @Test func aGapIsKeptOnlyBetweenTwoControlsShown() {
        // No move allowed (the Files screen's preview): the gap after the
        // moves would open the line, it goes.
        let none = ReaderTitleAction.Context(flagged: false)
        #expect(ReaderTitleAction.shown(configured: Self.all, none).first == .replyAll)
        // Two gaps in a row are one; none at either end.
        let shown = ReaderTitleAction.shown(configured: ["|", "flag", "|", "|", "forward", "|"], none)
        #expect(shown.map(\.rawValue) == ["flag", "|", "forward"])
        // A gap around a hidden control is dropped with it.
        let lone = ReaderTitleAction.shown(configured: ["flag", "|", "unsubscribe"], none)
        #expect(lone.map(\.rawValue) == ["flag"])
    }

    @Test func theSpringIsKeptAndTheGapsAroundItGo() {
        let none = ReaderTitleAction.Context(flagged: false)
        // The folder's name after the subject, the buttons at the right end.
        let everything = ReaderTitleAction.Context(folderLabel: "Archive", flagged: false)
        #expect(ReaderTitleAction.shown(configured: ["folder_name", "->", "flag"], everything).map(\.rawValue)
                == ["folder_name", "->", "flag"])
        // A gap on either side of the spring sets nothing apart.
        #expect(ReaderTitleAction.shown(configured: ["flag", "|", "->", "|", "forward"], none).map(\.rawValue)
                == ["flag", "->", "forward"])
        // Kept with nothing before it (the folder's name hidden in a
        // folder): the buttons still end the line.
        #expect(ReaderTitleAction.shown(configured: ["folder_name", "->", "flag"], none).map(\.rawValue)
                == ["->", "flag"])
        // A second one, which the core refuses, is dropped.
        #expect(ReaderTitleAction.shown(configured: ["flag", "->", "forward", "->"], none).map(\.rawValue)
                == ["flag", "->", "forward"])
    }

    @Test func tIsAButtonWhenItWouldShowSomethingOrIsOn() {
        let names = { (c: ReaderTitleAction.Context) in
            ReaderTitleAction.shown(configured: ["show_all", "flag"], c).map(\.rawValue)
        }
        #expect(names(ReaderTitleAction.Context(flagged: false)) == ["flag"])
        #expect(names(ReaderTitleAction.Context(showAllOffered: true, flagged: false)) == ["show_all", "flag"])
        // On, it stays, so that it can be turned off.
        #expect(names(ReaderTitleAction.Context(showAll: true, flagged: false)) == ["show_all", "flag"])
    }

    @Test func anUnknownNameIsDropped() {
        #expect(ReaderTitleAction.shown(configured: ["reply_all", "weather", "flag"], Self.full).map(\.rawValue)
                == ["reply_all", "flag"])
    }
}

/// Which title takes the big line of the reader (`reader.title_text`,
/// `ReaderTitleBar.Titles`): the mail's subject by default, the private
/// title when the theme asks for it, never an empty line.
struct ReaderTitleTextTests {
    typealias Titles = ReaderTitleBar<EmptyView>.Titles

    @Test func theSubjectKeepsTheBigLineByDefault() {
        let t = Titles.of(subject: "Point sur la commande", privateTitle: "Payer la facture", titleText: "subject")
        #expect(t == Titles(main: "Point sur la commande", above: "Payer la facture", mainIsPrivate: false))
    }

    @Test func privateTitleSwapsTheTwoLines() {
        let t = Titles.of(subject: "Point sur la commande", privateTitle: "Payer la facture", titleText: "private_title")
        #expect(t == Titles(main: "Payer la facture", above: "Point sur la commande", mainIsPrivate: true))
    }

    @Test func withoutAPrivateTitleTheSubjectIsAlone() {
        for text in ["subject", "private_title"] {
            #expect(Titles.of(subject: "Point sur la commande", privateTitle: nil, titleText: text)
                    == Titles(main: "Point sur la commande", above: nil, mainIsPrivate: false), "\(text)")
        }
    }

    @MainActor
    @Test func theBuiltInThemesShowTheSubjectLarge() {
        for name in ["geek", "clean", "regular", "minimal"] {
            #expect(ThemeStore.builtins[name]!.reader.titleText == "subject", "\(name)")
        }
    }
}
