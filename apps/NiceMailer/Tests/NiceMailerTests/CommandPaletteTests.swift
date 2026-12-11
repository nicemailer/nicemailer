import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The unified hierarchical command palette (`⌘K`, `CommandPalette.swift`):
/// pure helpers, level-1 grouped actions in reading and composing modes,
/// sub-level navigation with Escape back-stepping, cross-level search,
/// Quarantine restrictions, silent AI loading, and live shortcut reminders.
@MainActor
struct CommandPaletteTests {
    /// Sample AI prompts for reading and composing (including a prompt with
    /// variants to verify three-level navigation and cross-level search).
    static let readingPrompts: [[String: Any]] = [
        ["id": "summarize-thread", "key": "r", "label": "Summarize", "scope": "thread",
         "output": "summary", "variants": [] as [[String: Any]], "source": "builtin", "available": true],
        ["id": "translate-message", "key": "t", "label": "Translate this mail into my language", "scope": "message",
         "output": "panel", "variants": [] as [[String: Any]], "source": "builtin", "available": true],
    ]

    static let composePrompts: [[String: Any]] = [
        ["id": "proofread", "key": "c", "label": "Proofread", "scope": "draft",
         "output": "replace", "variants": [] as [[String: Any]], "source": "builtin", "available": true],
        ["id": "translate-draft", "key": "t", "label": "Translate", "scope": "draft",
         "output": "replace", "variants": [
             ["key": "e", "label": "Into English"],
             ["key": "f", "label": "Into French"],
         ], "source": "builtin", "available": true],
    ]

    static let senders: [[String: Any]] = [
        ["account_id": 1, "account": "perso", "addr": "me@example.org", "name": "Me"],
        ["account_id": 2, "account": "work", "addr": "me@work.example.org", "name": "Me Work"],
    ]

    let core: FakeCore
    let model = AppModel()
    let controller: InterfaceController

    /// `failingThread`: a thread whose `get_thread` fails, so the reader
    /// keeps the previously open thread while the cursor is on it.
    init(aiEnabled: Bool = true, withHtml: Bool = true, withUnsubscribe: Bool = false,
         failingThread: Int? = nil) async {
        core = FakeCore { method, params in
            switch method {
            case "list_folders":
                var folders = Fixture.folders
                folders.append(Fixture.folder(5, "quarantine", "Quarantine", "Q",
                                              targets: ["inbox", "newsletter", "paperwork", "junk", "banned", "deleted"]))
                return ["items": folders, "as_of": Fixture.position]
            case "list_threads":
                let folder = (params["folder_ids"] as? [Int])?.first ?? params["folder_id"] as? Int ?? 1
                if folder == 5 {
                    var t = Fixture.thread(51, folder: 5)
                    t["unread_count"] = 1
                    return ["items": [t], "next_cursor": NSNull(), "as_of": Fixture.position]
                }
                return Fixture.answer(method, params)
            case "get_thread":
                if let failingThread, params["thread_id"] as? Int == failingThread {
                    return CoreClient.RPCError(code: -32603, message: "unreadable thread", data: [:])
                }
                var view = Fixture.threadView(params["thread_id"] as? Int ?? 1)
                var messages = view["messages"] as! [[String: Any]]
                if withHtml { messages[0]["body_html"] = "<p>Hello</p>" }
                if withUnsubscribe {
                    messages[0]["unsubscribe"] = [
                        "method": "one_click", "source": "header",
                        "url": "https://list.example.org/unsub", "mailto": NSNull(),
                        "sender_unsubscribed_at": NSNull(),
                    ]
                }
                view["messages"] = messages
                return view
            case "ai_status":
                return ["enabled": aiEnabled, "ready": aiEnabled, "reason": NSNull()]
            case "ai_list_prompts":
                let screen = params["screen"] as? String ?? "mail"
                if screen.hasPrefix("compose") { return Self.composePrompts }
                if screen == "attachment" { return [] as [[String: Any]] }
                return Self.readingPrompts
            case "list_senders":
                return ["items": Self.senders]
            case "prepare_draft":
                return [
                    "draft": [
                        "id": 10, "account_id": 1, "send_account_id": 1,
                        "from": ["addr": "me@example.org", "name": "Me"],
                        "to": [["addr": "alice@example.org", "name": "Alice"]],
                        "cc": [] as [[String: Any]], "bcc": [] as [[String: Any]],
                        "subject": "Re: Subject 1", "body": "Hello", "body_format": "text",
                        "attachments": [
                            ["id": 7, "filename": "quote.pdf", "mime_type": "application/pdf", "size": 4096],
                        ],
                        "revision": 1, "state": "editing", "kind": "reply",
                        "reply_to": 101, "forward_of": NSNull(), "thread_id": 1,
                        "after_send_target": "archive", "after_send": NSNull(), "send_at": NSNull(),
                    ],
                    "reused": false, "warning": NSNull(),
                ]
            default:
                return Fixture.answer(method, params)
            }
        }
        let defaults = TestDefaults.make()
        controller = InterfaceController(model: model, defaults: defaults, textSize: TextSize())
        let model = self.model
        model.makeEditor = { FakeEditor(model: model) }
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
    }

    func press(_ key: String, mods: NSEvent.ModifierFlags = []) {
        var chars = key
        var code: UInt16 = 0
        switch key {
        case "ret": chars = "\r"; code = KeyCode.returnKey
        case "esc": chars = "\u{1b}"; code = KeyCode.escape
        case "down": chars = ""; code = KeyCode.down
        case "up": chars = ""; code = KeyCode.up
        default: break
        }
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil,
            characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        _ = controller.handle(event)
    }

    func typeText(_ text: String) {
        for c in text { press(String(c)) }
    }

    // MARK: Pure helpers

    @Test func breadcrumbTitlesAndChordSequences() {
        #expect(CommandPalette.title(for: .root) == L("Actions"))
        #expect(CommandPalette.title(for: .save) == "\(L("Actions")) › \(L("Save"))")
        #expect(CommandPalette.title(for: .move) == "\(L("Actions")) › \(L("Move"))")
        #expect(CommandPalette.title(for: .sender) == "\(L("Actions")) › \(L("Sender"))")
        #expect(CommandPalette.title(for: .ai) == "\(L("Actions")) › \(L("AI"))")
        let p = AIPromptView(id: "t", key: "t", label: "Translate", scope: "draft", output: "replace",
                             variants: [], source: "builtin", available: true)
        #expect(CommandPalette.title(for: .aiVariants(p)) == "\(L("Actions")) › \(L("AI")) › Translate")
        #expect(CommandPalette.chordSequence(prefix: "s", key: "p") == "s p")
        #expect(CommandPalette.chordSequence(prefix: "", key: "p") == nil)
        #expect(CommandPalette.chordSequence(prefix: "s", key: "") == nil)
    }

    // MARK: Reading palette

    @Test func cmdKTogglesReadingPaletteAndIgnoresOtherScreens() async {
        // Non-mail screens do not open the palette.
        controller.open(.contacts)
        press("k", mods: .command)
        #expect(controller.overlay == .none)

        // Mail screen: ⌘K opens it, ⌘K again closes it.
        controller.open(.mail)
        press("k", mods: .command)
        #expect(controller.overlay == .picker(.commands))
        #expect(controller.commandPaletteLevel == .root)
        press("k", mods: .command)
        #expect(controller.overlay == .none)
    }

    @Test func readingLevel1GroupsExcludesNavigationAndShowsShortcuts() async {
        press("k", mods: .command)
        _ = await eventually { !controller.aiPrompts.isEmpty }
        let entries = controller.pickerEntries(.commands)
        let sections = entries.compactMap(\.section)
        #expect(sections == [
            L("Reply"),
            L("Sort"),
            L("Status & organization"),
            L("Mail display"),
            L("Content & sender"),
            L("AI"),
        ])

        // Verify live shortcut reminders on level-1 rows.
        let replyAll = entries.first { $0.label == L("Reply to all") }
        #expect(replyAll?.shortcut == "r")
        let move = entries.first { $0.label == L("Move") }
        #expect(move?.shortcut == "m" && move?.hasSubmenu == true)
        let save = entries.first { $0.label == L("Save") }
        #expect(save?.shortcut == "s" && save?.hasSubmenu == true)
        let html = entries.first { $0.label == L("Show as HTML") }
        #expect(html?.shortcut == "h")

        // Navigation, new mail, undo and window view commands are never listed.
        let labels = Set(entries.map(\.label))
        #expect(!labels.contains(L("write a new mail")))
        #expect(!labels.contains(L("undo the last move or decision")))
        #expect(!labels.contains(L("one column")))
        #expect(!labels.contains(L("go to an account")))
    }

    @Test func readingHierarchyStepsIntoSaveAndSenderAndStepsBackOnEscape() async {
        press("k", mods: .command)
        // Enter Save sub-level.
        typeText(L("Save"))
        #expect(controller.pickerEntries(.commands).first?.label == L("Save"))
        press("ret")
        #expect(controller.overlay == .picker(.commands))
        #expect(controller.commandPaletteLevel == .save)
        #expect(controller.pickerQuery.isEmpty)
        let saveRows = controller.pickerEntries(.commands)
        let pdf = saveRows.first { $0.label == controller.label(of: .savePdf) }
        #expect(pdf?.shortcut == "s p")
        #expect(pdf?.commandAction != nil)

        // Escape goes back to root, not closing the palette.
        press("esc")
        #expect(controller.overlay == .picker(.commands))
        #expect(controller.commandPaletteLevel == .root)

        // Enter Sender sub-level: all three sender actions including "all mails from sender".
        typeText(L("Sender"))
        press("ret")
        #expect(controller.commandPaletteLevel == .sender)
        let senderRows = controller.pickerEntries(.commands)
        #expect(senderRows.map(\.label) == [
            L("Open or create card in Contacts"),
            L("Copy sender's address"),
            L("Show all mails from sender"),
        ])
        #expect(senderRows.map(\.shortcut) == ["⌃C", "⌃Y", "⌃⇧C"])

        // Two Escapes: back to root, then closed.
        press("esc")
        #expect(controller.commandPaletteLevel == .root)
        press("esc")
        #expect(controller.overlay == .none)
    }

    @Test func readingCrossLevelSearchFindsDeeperCommandsAndStripsSections() async throws {
        press("k", mods: .command)
        _ = await eventually { !controller.aiPrompts.isEmpty }

        // Typing "pdf" finds Save · As PDF directly from level 1.
        typeText("pdf")
        let matches = controller.pickerEntries(.commands)
        #expect(matches.allSatisfy { $0.section == nil })
        let first = try #require(matches.first)
        #expect(first.label.contains(L("Save")))
        #expect(first.label.localizedCaseInsensitiveContains("PDF"))
        #expect(first.commandAction != nil)

        // Typing "summarize" finds AI · Summarize directly from level 1.
        press("esc")
        press("k", mods: .command)
        _ = await eventually { !controller.aiPrompts.isEmpty }
        typeText("summarize")
        #expect(controller.pickerEntries(.commands).first?.label == "\(L("AI")) · Summarize")
    }

    @Test func lateAIRowsKeepTheHighlightedRow() async throws {
        // The AI prompts answer after the user has typed: the rows they add
        // are ranked among the others, and must not take the highlight.
        core.delays["ai_list_prompts"] = .milliseconds(300)
        press("k", mods: .command)
        typeText("tr")
        #expect(controller.aiPrompts.isEmpty)
        // The user goes down to the last row, so that the AI rows rank above it.
        let count = controller.pickerEntries(.commands).count
        for _ in 1..<count { press("down") }
        let before = controller.pickerEntries(.commands)
        #expect(controller.pickerIndex == count - 1)
        let highlighted = try #require(before.indices.contains(controller.pickerIndex) ? before[controller.pickerIndex].label : nil)
        _ = await eventually { !controller.aiPrompts.isEmpty }
        let after = controller.pickerEntries(.commands)
        // The scenario of the bug: an AI row now ranks above the highlighted one.
        let aiRow = try #require(after.firstIndex { $0.label.hasPrefix("\(L("AI")) · ") })
        let kept = try #require(after.firstIndex { $0.label == highlighted })
        #expect(aiRow < kept)
        #expect(controller.pickerIndex == kept)
        #expect(after[controller.pickerIndex].label == highlighted)
    }

    @Test func rowsOfTheOpenMailWaitUntilTheCursorsMailIsShown() async throws {
        // Thread 2 cannot be read: on it, the reader still holds thread 1.
        let suite = await CommandPaletteTests(failingThread: 2)
        suite.press("j")
        #expect(await eventually { suite.model.selectedThreadId == 2 && suite.model.threadFailure != nil })
        #expect(suite.model.openThread?.id == 1)
        suite.press("k", mods: .command)
        #expect(suite.controller.overlay == .picker(.commands))
        let entries = suite.controller.pickerEntries(.commands)
        let labels = Set(entries.map(\.label))
        // Rows that act on the open thread would answer the wrong mail.
        #expect(!labels.contains(L("Reply to all")))
        #expect(!labels.contains(L("Forward")))
        #expect(!labels.contains(L("Show full conversation")))
        #expect(!labels.contains(L("Show as HTML")))
        #expect(!labels.contains(L("Links & attachments")))
        #expect(!labels.contains(L("Sender")))
        #expect(!entries.compactMap(\.section).contains(L("Reply")))
        // Rows that act on the selection stay.
        #expect(labels.contains(L("Add flag")))
        #expect(labels.contains(L("Save")))
        #expect(labels.contains(L("Move")))
        // Searching does not reach them either.
        suite.typeText("reply")
        #expect(!suite.controller.pickerEntries(.commands).contains { $0.label == L("Reply to all") })
    }

    @Test func readingSpecializedPickersHandOffCleanly() async {
        press("k", mods: .command)
        typeText(L("Tags"))
        press("ret")
        #expect(controller.overlay == .picker(.tag))
        press("esc")

        press("k", mods: .command)
        typeText(L("Links & attachments"))
        press("ret")
        #expect(controller.overlay == .picker(.links))
    }

    @Test func quarantineOmitsRefusedActionsAndShowsDirectMoveKeys() async {
        press(";")
        press("q")
        _ = await eventually { model.currentRole == "quarantine" && model.openThread?.id == 51 }
        press("k", mods: .command)
        let entries = controller.pickerEntries(.commands)
        let labels = Set(entries.map(\.label))
        #expect(!labels.contains(L("Reply to all")))
        #expect(!labels.contains(L("Archive")))
        #expect(!labels.contains(L("Save")))
        #expect(!labels.contains(L("Tags")))
        #expect(!labels.contains(L("Groups")))
        #expect(!labels.contains(L("Mark as read")))
        #expect(labels.contains(L("Move")))
        #expect(labels.contains(L("Add flag")))

        // Inside Move in Quarantine, shortcuts are the single direct keys (`i`, `n`…).
        typeText(L("Move"))
        press("ret")
        #expect(controller.commandPaletteLevel == .move)
        let inbox = controller.pickerEntries(.commands).first { $0.label == "Inbox" }
        #expect(inbox?.shortcut == "i")
    }

    @Test func disabledAIOmitsSectionWithoutFlashingError() async {
        let suite = await CommandPaletteTests(aiEnabled: false)
        suite.press("k", mods: .command)
        try? await Task.sleep(for: .milliseconds(50))
        let sections = suite.controller.pickerEntries(.commands).compactMap(\.section)
        #expect(!sections.contains(L("AI")))
        #expect(suite.model.flash == nil)
    }

    @Test func unsubscribeAppearsOnlyWhenOffered() async {
        let withUnsub = await CommandPaletteTests(withUnsubscribe: true)
        withUnsub.press("k", mods: .command)
        #expect(withUnsub.controller.pickerEntries(.commands).contains { $0.label == L("Unsubscribe") })

        press("k", mods: .command)
        #expect(!controller.pickerEntries(.commands).contains { $0.label == L("Unsubscribe") })
    }

    // MARK: Compose palette

    @Test func composePaletteShowsMailAndAIGroupsWithoutFormattingAndSearchesVariants() async {
        controller.startReply()
        _ = await eventually { model.composer != nil && model.senders.count == 2 }

        press("k", mods: .command)
        _ = await eventually { !controller.aiPrompts.isEmpty }
        #expect(controller.overlay == .picker(.commands))

        let entries = controller.pickerEntries(.commands)
        let sections = entries.compactMap(\.section)
        #expect(sections == [
            L("Send & draft"),
            L("Headers & attachments"),
            L("Format & paste"),
            L("AI"),
        ])

        let labels = Set(entries.map(\.label))
        #expect(labels.contains(L("Send the mail")))
        #expect(labels.contains(L("Send then…")))
        #expect(labels.contains(L("Keep in Drafts")))
        #expect(labels.contains(L("Abandon draft")))
        #expect(labels.contains(L("Attach files")))
        #expect(labels.contains(L("Remove attachment")))
        #expect(labels.contains(L("Send from")))
        #expect(labels.contains(L("Filing")))
        #expect(labels.contains(L("Show Bcc")))
        #expect(labels.contains(L("Switch to formatted text")))
        #expect(labels.contains(L("Paste without formatting")))
        // HTML formatting controls are excluded.
        #expect(!labels.contains("Bold") && !labels.contains("Italic"))

        // Three-level AI navigation: root -> AI -> Translate -> variants, Escape steps back cleanly.
        typeText(L("AI"))
        press("ret")
        #expect(controller.commandPaletteLevel == .ai)
        typeText("translate")
        press("ret")
        if case .aiVariants(let p) = controller.commandPaletteLevel {
            #expect(p.id == "translate-draft")
        } else {
            Issue.record("expected .aiVariants, got \(controller.commandPaletteLevel)")
        }
        press("esc")
        #expect(controller.commandPaletteLevel == .ai)
        press("esc")
        #expect(controller.commandPaletteLevel == .root)

        // Cross-level search from level 1 finds a level-3 AI variant directly!
        typeText("french")
        #expect(controller.pickerEntries(.commands).first?.label == "\(L("AI")) · Translate · Into French")

        // Cross-level search finds an attached file to remove.
        press("esc")
        press("k", mods: .command)
        typeText("quote.pdf")
        #expect(controller.pickerEntries(.commands).first?.label.contains("quote.pdf") == true)
    }

    @Test func customKeymapUpdatesShortcutReminders() async {
        model.keymap = Keymap.defaults
            .binding("d", to: "none", in: .mail)
            .binding("e", to: "mail.archive", in: .mail)
        press("k", mods: .command)
        let archive = controller.pickerEntries(.commands).first { $0.label == L("Archive") }
        #expect(archive?.shortcut == "e")
    }
}
