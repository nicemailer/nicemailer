import SwiftUI

/// The same exchange in another account (`docs/thread-display.md`,
/// "Conversation continued in another account"; `ui.md`, "Conversation
/// suivie dans un autre compte").
///
/// The core never puts the mails of two accounts in one conversation
/// (`modele de donnees.md`, "Une conversation par compte"). When an
/// exchange moved from one account to another, typically an old mailbox
/// kept as an archive and the new one where the replies now arrive, it is
/// two conversations. `get_thread` names the other one (`related`, copies
/// left out), and the reader shows it as one line above the messages:
///
///     ↰ Earlier in hey · 9 mails · 10 Mar – 23 Jul
///     ↳ Continued in bertes · 2 mails · 21 Nov – 27 Nov
///
/// A click on the line, or Return on its row in the links panel `l`, opens
/// that conversation in its own account and folder, on its latest message.
///
/// The same lines link, in one account, a list's conversation and the
/// private replies taken out of it (`docs/thread-display.md`, "Private
/// replies to a list"): the list's names each exchange, each exchange
/// names the list's.
///
///     ↰ Private reply to a mail sent to Club · 3 mails · 10 Dec
///     ↳ Private exchange with Alice Martin · 4 mails · 10 Dec – 11 Dec
///
/// The texts are pure functions, tested alone (`RelatedThreadsTests`).
enum RelatedThreads {
    /// "Earlier in hey", "Continued in bertes": where the other part is, and
    /// on which side of this one. For a list's conversation and its private
    /// replies, who the other one is with.
    static func title(_ r: RelatedThread) -> String {
        // The list or the person; the subject if the core named neither.
        let with = r.with ?? r.customSubject ?? r.subject
        switch (r.kind ?? .account, r.position) {
        case (.list, _): return L("Private reply to a mail sent to %@", with)
        case (.private, _): return L("Private exchange with %@", with)
        case (.account, .earlier): return L("Earlier in %@", r.accountName)
        case (.account, .later): return L("Continued in %@", r.accountName)
        }
    }

    /// "9 mails · 10 Mar – 23 Jul": its size and the days it spans (a single
    /// day when it began and ended on the same one).
    static func detail(_ r: RelatedThread, in f: Format.Dates = Format.dates, now: Date = Date(),
                       calendar: Calendar = .current) -> String {
        let first = Format.day(r.dateFirst, in: f, now: now, calendar: calendar)
        let last = Format.day(r.dateLast, in: f, now: now, calendar: calendar)
        let days = first == last ? first : "\(first) – \(last)"
        return "\(L("%lld mails", r.messageCount)) · \(days)"
    }

    /// The whole line, as the reader shows it and the UI scripts read it.
    static func line(_ r: RelatedThread, in f: Format.Dates = Format.dates, now: Date = Date(),
                     calendar: Calendar = .current) -> String {
        "\(title(r)) · \(detail(r, in: f, now: now, calendar: calendar))"
    }

    /// The symbol of the line: an arrow up and back for the beginning, down
    /// and on for the continuation.
    static func symbol(_ r: RelatedThread) -> String {
        r.position == .earlier ? "arrow.turn.left.up" : "arrow.turn.down.right"
    }

    /// The tooltip, which names the subject there: it may differ ("Re: …",
    /// or a private title). The account only when it is another one.
    static func help(_ r: RelatedThread) -> String {
        let subject = r.customSubject ?? r.subject
        return (r.kind ?? .account) == .account
            ? L("Open the conversation “%@” of the account %@", subject, r.accountName)
            : L("Open the conversation “%@”", subject)
    }
}

/// The lines of the related conversations, under the reader's title, in
/// the column of the text (as `ReaderTitleBar`). Each one is clickable as a
/// whole, with the pointing hand of a link.
struct RelatedThreadsBar: View {
    let related: [RelatedThread]
    /// Room the reader's scroll bar takes on the right (`ReaderTitleBar`).
    var scrollerWidth: CGFloat = 0
    let open: (RelatedThread) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: scaled(2)) {
            // Swift note: `enumerated()` gives each element with its index;
            // `id: \.offset` names each row by that index for SwiftUI, which
            // is stable here (the list only changes with the thread).
            ForEach(Array(related.enumerated()), id: \.offset) { i, r in
                HStack(spacing: scaled(6)) {
                    Image(systemName: RelatedThreads.symbol(r))
                        .foregroundStyle(Palette.accentText)
                    Text(RelatedThreads.title(r)).foregroundStyle(Palette.accentText)
                    // The separator of `line`, so that the account's name
                    // does not run into the count.
                    Text("· \(RelatedThreads.detail(r))").foregroundStyle(Palette.muted)
                }
                .lineLimit(1)
                // The whole line takes the click, not only its glyphs.
                .contentShape(Rectangle())
                .onTapGesture { open(r) }
                .modifier(LinkPointer())
                .help(RelatedThreads.help(r))
                .accessibilityElement(children: .combine)
                .accessibilityAddTraits(.isLink)
                .uiTarget("reader-related-\(i)")
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, Look.readerSideMargin)
        .padding(.bottom, scaled(6))
        // The column of the text, centered, as the title above.
        .frame(maxWidth: Look.readerMaxWidth.map { $0 + 2 * Look.readerSideMargin } ?? .infinity)
        .frame(maxWidth: .infinity)
        .padding(.trailing, scrollerWidth)
    }
}

/// The pointing hand over a clickable line.
///
/// Swift note: `NSCursor.push()` / `pop()` keep a stack of cursors; the
/// hand is pushed when the pointer enters and popped when it leaves.
/// `pushed` remembers the push, so that a line that goes away under the
/// pointer (the click opens another thread) pops it in `onDisappear`, and
/// never pops a cursor it did not push. (`.pointerStyle(.link)` would do
/// this from macOS 15; the app runs on 14.)
private struct LinkPointer: ViewModifier {
    @State private var pushed = false

    func body(content: Content) -> some View {
        content
            .onHover { inside in
                if inside, !pushed {
                    NSCursor.pointingHand.push()
                    pushed = true
                } else if !inside, pushed {
                    NSCursor.pop()
                    pushed = false
                }
            }
            .onDisappear {
                if pushed {
                    NSCursor.pop()
                    pushed = false
                }
            }
    }
}
