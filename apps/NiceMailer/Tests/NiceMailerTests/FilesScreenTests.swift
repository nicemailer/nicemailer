import AppKit
import Foundation
import Testing
@testable import NiceMailer

/// The Files screen (`specifications/fichiers.md`), against a fake core
/// (`FakeCore`): the perimeter frozen at entry, the pastilles, the
/// navigation and marks, the actions (↩, ⌘↩, `o`), the sorts, the reading
/// column and the reload after an event. `files-*.uiscript` plays them
/// with real keys.
@MainActor
struct FilesScreenTests {
    let core = FakeCore(handler: Fixture.answer)
    let model = AppModel()
    let defaults: UserDefaults
    let textSize: TextSize
    let controller: InterfaceController
    let saveDir: URL

    init() async {
        defaults = TestDefaults.make()
        textSize = TextSize()
        controller = InterfaceController(model: model, defaults: defaults, textSize: textSize)
        // A pasteboard of its own: a test that copies never overwrites
        // what the user copied.
        controller.pasteboard = NSPasteboard(name: NSPasteboard.Name("NiceMailerFilesTests-\(UUID().uuidString)"))
        // Saves go to a directory of the test, never to the user's
        // Téléchargements.
        saveDir = FileManager.default.temporaryDirectory.appendingPathComponent("nicemailer-files-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: saveDir, withIntermediateDirectories: true)
        model.exportDirectory = saveDir.path
        // Never launch an app from the tests.
        model.openFile = { _ in }
        // Never read the user's address book.
        model.addressBook = FixtureAddressBook(cards: [:])
        // Never put a Quick Look panel in front of the user's work.
        controller.showsQuickLookPanel = false
        await model.attach(core)
        _ = await eventually { model.threads.count == 8 && model.openThread != nil }
    }

    /// Sends one key: a character, `esc`, `ret`, `down`, `up`, `ctrl-X`…
    func press(_ name: String) {
        var chars = name
        var code: UInt16 = 0
        var mods: NSEvent.ModifierFlags = []
        switch name {
        case "esc": chars = "\u{1b}"; code = KeyCode.escape
        case "ret": chars = "\r"; code = KeyCode.returnKey
        case "down": chars = "\u{F701}"; code = KeyCode.down
        case "up": chars = "\u{F700}"; code = KeyCode.up
        case "shift-down": chars = "\u{F701}"; code = KeyCode.down; mods = .shift
        case "cmd-ret": chars = "\r"; code = KeyCode.returnKey; mods = .command
        case "shift-cmd-up": chars = "\u{F700}"; code = KeyCode.up; mods = [.function, .shift, .command]
        case "shift-cmd-down": chars = "\u{F701}"; code = KeyCode.down; mods = [.function, .shift, .command]
        default:
            if name.hasPrefix("ctrl-") { mods = .control; chars = String(name.dropFirst(5)) }
            if name.hasPrefix("cmd-") { mods = .command; chars = String(name.dropFirst(4)) }
        }
        let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: mods, timestamp: 0, windowNumber: 0, context: nil,
            characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        #expect(controller.handle(event))
    }

    func type(_ text: String) {
        for c in text { press(String(c)) }
    }

    func saved() -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: saveDir.path)) ?? []).sorted()
    }

    /// Opens the Files screen and waits for the call of this entry (not
    /// an older one, when the screen is re-entered).
    func openFiles() async {
        let before = core.calls("list_attachments").count
        press(";"); press("F")
        #expect(controller.screen == .files)
        _ = await eventually { core.calls("list_attachments").count > before && !controller.files.isEmpty }
    }

    /// A `list_attachments` answer of 230 rows in pages of 20, one per
    /// thread, so that the cursor's row and its mail differ from row to
    /// row. The first load of the screen wants 200 rows: it stops at the
    /// tenth page, with a cursor left.
    func pagedHandler(_ params: [String: Any]) -> [String: Any] {
        let all = (1...230).map {
            Fixture.attachmentRow(1000 + $0, message: $0 * 10, thread: $0, filename: "file-\($0).pdf",
                                  mime: "application/pdf", kind: "pdf", size: $0 * 100,
                                  date: 1_790_000_000 - $0, sender: "Sender \($0)", subject: "Subject \($0)")
        }
        // Already sorted by date, newest first: the default sort.
        let start = (params["cursor"] as? String).flatMap { Int($0.dropFirst(4)) } ?? 0
        let items = Array(all[start..<min(start + 20, all.count)])
        let next: Any = start + items.count < all.count ? "page\(start + 20)" : NSNull()
        // The count of the hidden small images comes with the first page
        // only, as the core sends it.
        var page: [String: Any] = ["items": items, "next_cursor": next, "as_of": Fixture.position]
        if params["cursor"] == nil { page["hidden_small_images"] = 37 }
        return page
    }

    // MARK: The perimeter frozen at entry

    /// The ids of a scope parameter, whatever integer type it carries.
    func ints(_ v: Any?) -> [Int] {
        (v as? [Any])?.compactMap { ($0 as? NSNumber)?.intValue } ?? []
    }

    @Test func semicolonFFromArchiveWithSearchAndAttributesFreezesThePerimeter() async {
        press(";"); press("a") // Archive
        // The folder switch clears the marks and reloads the list; wait
        // for the selection to be back before marking.
        _ = await eventually { !model.threads.isEmpty && model.selectedThreadId != nil }
        press("J") // a mark in the mail list
        #expect(!model.marked.isEmpty)
        model.attributes.contains = "devis" // the search (`/`)
        model.attributes.from = ["alice"] // an attribute (`f`)
        press(";"); press("F")
        #expect(controller.screen == .files)
        #expect(await eventually { !core.calls("list_attachments").isEmpty })
        let p = core.calls("list_attachments").last!
        // The view and the folder of the list, the search, the attributes.
        #expect(ints(p["folder_ids"]) == [3])
        let f = p["filter"] as? [String: Any]
        #expect(f?["contains"] as? String == "devis")
        #expect(f?["from"] as? [String] == ["alice"])
        // The marks of the list are not sent: Files is for looking, not
        // for acting on marked mails (section 2).
        #expect(p.keys.allSatisfy { !$0.contains("mark") })
        // The pastilles say the perimeter: the folder, the attribute, the
        // search.
        #expect(controller.filesChips.map(\.id) == ["scope", "attr:from:0", "attr:contains"])
        // Escape comes back to the list as it was: same folder, same
        // search, same attribute, the mark still there.
        press("esc")
        #expect(controller.screen == .mail)
        #expect(model.listedFolderIds == [3])
        #expect(model.attributes.contains == "devis" && model.attributes.from == ["alice"])
        #expect(!model.marked.isEmpty)
    }

    @Test func removingAPastilleWidensFilesOnlyAndTheNextEntryRecomputes() async {
        press(";"); press("a")
        await openFiles()
        #expect(core.calls("list_attachments").last?["folder_ids"] as? [Int] == [3])
        // The `/` filter of the screen, then removed with its pastille.
        press("/"); type("devis"); press("ret")
        #expect(await eventually { core.calls("list_attachments").last?["name"] as? String == "devis" })
        controller.removeFilesChip("name")
        #expect(await eventually { core.calls("list_attachments").last?["name"] == nil })
        // Removing the folder pastille widens to All Mail of the view,
        // not Everything (section 2, choices).
        controller.removeFilesChip("scope")
        #expect(await eventually {
            ((core.calls("list_attachments").last?["everything"] as? [String: Any])?["all_mail"] as? Bool) == true
        })
        // The mail list is untouched: still Archive.
        #expect(model.listedFolderIds == [3] && controller.screen == .files)
        press("esc")
        #expect(controller.screen == .mail && model.listedFolderIds == [3])
        // The next entry recomputes the perimeter from the list of the
        // moment, and the `/` filter starts empty again (section 2).
        await openFiles()
        let q = core.calls("list_attachments").last!
        #expect(ints(q["folder_ids"]) == [3])
        #expect(q["name"] == nil)
    }

    // MARK: Navigation and marks

    /// The first and the last file; the pages not loaded are read first.
    @Test func theFirstAndTheLastFile() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        await openFiles()
        #expect(await eventually { controller.files.count == 200 })
        press("ctrl-D")
        #expect(await eventually { controller.filesIndex == 229 })
        #expect(Set(controller.files.map(\.attachmentId)).count == 230 && controller.files.count == 230)
        #expect(controller.filesCursor == nil)
        press("ctrl-U")
        #expect(controller.filesIndex == 0)
        // Loaded: at once.
        press("ctrl-D")
        #expect(controller.filesIndex == 229)
    }

    /// ⇧⌘↓ marks from the cursor to the last file, not loaded yet; ⇧⌘↑ to
    /// the first one, and the marks add up.
    @Test func marksGoToTheFirstAndTheLastFile() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        await openFiles()
        #expect(await eventually { controller.files.count == 200 })
        press("j"); press("j")
        press("shift-cmd-down")
        #expect(await eventually { controller.filesIndex == 229 })
        #expect(controller.filesMarked == Set(controller.files[2...].map(\.attachmentId)))
        // Without Shift, the same way marks nothing more.
        press("ctrl-U")
        #expect(controller.filesMarked.count == 228)
        press("esc")
        press("j")
        press("shift-cmd-up")
        #expect(controller.filesIndex == 0 && controller.filesTargets.count == 2)
        press("shift-cmd-down")
        #expect(controller.filesTargets.count == 230)
    }

    @Test func halfPagesAndMarksWalkThePages() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        controller.screenVisibleRows = 5 // half a page is 2 rows
        await openFiles()
        // The first load stops at 200 rows, with a cursor left.
        #expect(await eventually { controller.files.count == 200 && controller.filesCursor != nil })
        press("j")
        #expect(controller.filesIndex == 1)
        press("down")
        #expect(controller.filesIndex == 2)
        press("k")
        #expect(controller.filesIndex == 1)
        press("up")
        #expect(controller.filesIndex == 0)
        // ctrl-d: half of the visible rows; ctrl-u back.
        press("ctrl-d")
        #expect(controller.filesIndex == 2)
        press("ctrl-d")
        #expect(controller.filesIndex == 4)
        press("ctrl-u")
        #expect(controller.filesIndex == 2)
        // J marks the row and moves; K marks and moves back.
        press("J")
        #expect(controller.filesMarked == [1003] && controller.filesIndex == 3)
        press("K")
        #expect(controller.filesMarked == [1003, 1004] && controller.filesIndex == 2)
        // A row near the end of what is loaded asks for the next page
        // before the cursor gets there (section 6).
        #expect(controller.filesHiddenSmall == 37)
        controller.filesRowAppeared(195)
        #expect(await eventually { controller.files.count == 230 && controller.filesCursor == nil })
        // The next pages carry no count of the hidden small images: the
        // one of the first page stays.
        #expect(controller.filesHiddenSmall == 37)
        // Escape drops the marks, a second one goes back to the list.
        press("esc")
        #expect(controller.filesMarked.isEmpty && controller.screen == .files)
        press("esc")
        #expect(controller.screen == .mail)
    }

    // MARK: Saving

    @Test func returnSavesTheMarkedRowsAndSaysHowMany() async throws {
        await openFiles()
        // The small image is hidden, and counted (section 3).
        #expect(controller.files.count == 4 && controller.filesHiddenSmall == 1)
        press("J"); press("J") // marks devis.pdf and photo.jpg
        press("ret")
        #expect(await eventually { saved() == ["devis.pdf", "photo.jpg"] })
        #expect(await eventually { model.flash == L("%lld files saved to %@", 2, saveDir.lastPathComponent) })
        // Saving the same file again does not duplicate it and says so.
        press("esc"); press("esc") // marks gone, back to the list
        await openFiles()
        press("ret")
        #expect(await eventually { model.flash == L("%@ is already downloaded in %@", "devis.pdf", saveDir.lastPathComponent) })
        #expect(saved() == ["devis.pdf", "photo.jpg"])
        // A different file with the same name is never overwritten: "devis (2).pdf".
        try Data("other content".utf8).write(to: saveDir.appendingPathComponent("devis.pdf"))
        press("ret")
        #expect(await eventually { saved().contains("devis (2).pdf") })
        #expect(await eventually { model.flash == L("%@ saved to %@", "devis (2).pdf", saveDir.lastPathComponent) })
    }

    @Test func commandReturnBeyondFiveSavesWithoutOpening() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        var opened = 0
        model.openFile = { _ in opened += 1 }
        await openFiles()
        for _ in 0..<6 { press("J") } // six rows marked
        #expect(controller.filesMarked.count == 6)
        press("cmd-ret")
        #expect(await eventually { saved().count == 6 })
        // More than five: saved, not opened, and the status bar says so.
        #expect(await eventually {
            model.flash == L("%lld files saved to %@, not opened: more than %lld", 6, saveDir.lastPathComponent, 5)
        })
        #expect(opened == 0)
        // Five or less: opened with the default app (reusing the copies already downloaded above).
        press("esc"); press("esc")
        await openFiles()
        press("J"); press("J")
        press("cmd-ret")
        #expect(await eventually { opened == 2 })
        #expect(await eventually {
            model.flash == L("%lld files opened from %@", 2, saveDir.lastPathComponent)
        })
        #expect(saved().count == 6)
    }

    /// The save directory is `ui.export_directory` (`configuration.md`),
    /// here a path with `~`: the Files screen saves into it once the tilde is
    /// expanded (`saveDirectory`).
    @Test func savingExpandsTheTildeOfTheConfiguredExportDirectory() async throws {
        let leaf = "nicemailer-tilde-\(UUID().uuidString)"
        model.exportDirectory = "~/" + leaf
        let dir = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(leaf)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        #expect(model.saveDirectory.path == dir.path)
        await openFiles()
        press("ret")
        #expect(await eventually { FileManager.default.fileExists(atPath: dir.appendingPathComponent("devis.pdf").path) })
    }

    // MARK: The Save menu (`s`): the selected files, or as a zip

    @Test func theSaveMenuOnFilesOffersOnlyTheTwoFilesRows() async {
        await openFiles()
        // Without marks, the menu targets the current row alone: one file
        // (the singular form of the count).
        press("s")
        #expect(controller.overlay == .menu(.save))
        #expect(controller.menuEntries(.save)[0].label == ThreadFilter.capitalizedFirst(L("the %lld selected files", 1)))
        press("esc")
        press("J"); press("J") // two rows marked
        #expect(controller.filesMarked.count == 2)
        press("s")
        #expect(controller.overlay == .menu(.save))
        // The same menu as on the mail list (same prefix, same key, same
        // icon in the status bar), but its rows are the files' ones
        // (section 7): the mail's save entries never show here.
        let entries = controller.menuEntries(.save)
        #expect(entries.map(\.key) == ["f", "z"])
        // The first row says how many files it saves, in its label ("The 2
        // selected files"); the zip row keeps its plain label, no count.
        #expect(entries[0].label == ThreadFilter.capitalizedFirst(L("the %lld selected files", 2)))
        #expect(entries[1].label == ThreadFilter.capitalizedFirst(L("as a zip archive")))
        #expect(entries[1].detail == nil)
        // On the mail list, the other way round: no files row there.
        press("esc") // closes the menu
        press("esc"); press("esc") // marks gone, back to the list
        #expect(controller.screen == .mail)
        press("s")
        #expect(controller.overlay == .menu(.save))
        #expect(controller.menuEntries(.save).allSatisfy { !$0.id.contains("files") })
        #expect(!controller.menuEntries(.save).isEmpty)
        press("esc")
    }

    @Test func sThenFOnFilesSavesEveryMarkedRow() async {
        await openFiles()
        press("J"); press("J") // devis.pdf and photo.jpg
        press("s"); press("f")
        #expect(controller.overlay == .none)
        #expect(await eventually { saved() == ["devis.pdf", "photo.jpg"] })
        #expect(await eventually { model.flash == L("%lld files saved to %@", 2, saveDir.lastPathComponent) })
        // Saving the same rows again reuses the existing copies without duplicating them.
        press("s"); press("f")
        #expect(await eventually { model.flash == L("%lld files already downloaded in %@", 2, saveDir.lastPathComponent) })
        #expect(saved() == ["devis.pdf", "photo.jpg"])
    }

    @Test func sThenZOnFilesZipsTheMarkedRowsAndNumbersTheArchive() async {
        await openFiles()
        press("J"); press("J") // two rows marked
        press("s"); press("z")
        #expect(controller.overlay == .none)
        // The archive's name is localized ("Attachments.zip" in English,
        // « Pièces jointes.zip » in French).
        let zipName = L("Attachments") + ".zip"
        #expect(await eventually { saved() == [zipName] })
        #expect(await eventually {
            model.flash == L("%@ saved to %@ (%lld files)", zipName, saveDir.lastPathComponent, 2)
        })
        // The archive holds the two files, under their names.
        let listing = Self.unzipListing(saveDir.appendingPathComponent(zipName))
        #expect(listing.contains("devis.pdf") && listing.contains("photo.jpg"))
        // Zipping again does not overwrite the archive already there:
        // « Attachments (2).zip ».
        let second = L("Attachments") + " (2).zip"
        press("s"); press("z")
        #expect(await eventually { saved() == [second, zipName] })
    }

    /// `unzip -l` on `archive`, its output (the names of the files inside).
    static func unzipListing(_ archive: URL) -> String {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/unzip")
        p.arguments = ["-l", archive.path]
        let pipe = Pipe()
        p.standardOutput = pipe
        p.standardError = FileHandle.nullDevice
        guard (try? p.run()) != nil else { return "" }
        let data = pipe.fileHandleForReading.readDataToEndOfFile()
        p.waitUntilExit()
        return String(decoding: data, as: UTF8.self)
    }

    // MARK: Going to the mail

    @Test func oOpensTheMailOfTheRowAndEscapeComesBackThenToTheList() async {
        await openFiles()
        press("J") // a mark: `o` still targets the current row only
        press("o")
        #expect(await eventually { controller.screen == .mail && model.selectedThreadId == 4 })
        #expect(core.calls("locate_message").last?["message_id"] as? Int == 40)
        #expect(controller.returnsToFiles)
        press("esc")
        // Back on the Files screen, same row, same mark, perimeter kept
        // (the page is reloaded, so wait for it).
        #expect(controller.screen == .files)
        #expect(await eventually { controller.filesIndex == 1 && controller.filesMarked == [41] })
        #expect(ints(core.calls("list_attachments").last?["folder_ids"]) == [1])
        press("esc") // marks first, then the list: two escapes here
        #expect(controller.filesMarked.isEmpty && controller.screen == .files)
        press("esc")
        #expect(controller.screen == .mail)
    }

    // MARK: Sorts

    @Test func aHeaderClickAndTheViewMenuSortAndReverse() async {
        await openFiles()
        #expect(await eventually { core.calls("list_attachments").last?["sort"] as? String == "date" })
        #expect(core.calls("list_attachments").last?["ascending"] as? Bool == false)
        // A click on a header (FilesScreen.swift:455) sorts by the column.
        controller.setFilesSort(.size)
        #expect(controller.filesSort == .size && !controller.filesAscending)
        #expect(await eventually { core.calls("list_attachments").last?["sort"] as? String == "size" })
        // A second click reverses.
        controller.setFilesSort(.size)
        #expect(controller.filesAscending)
        #expect(await eventually { core.calls("list_attachments").last?["ascending"] as? Bool == true })
        // The keyboard: on Files, the sort block of `v` lists the columns.
        press("v"); press("k") // files.sort_kind
        #expect(controller.filesSort == .kind && !controller.filesAscending)
        #expect(await eventually { core.calls("list_attachments").last?["sort"] as? String == "kind" })
        press("v"); press("k") // the current sort: reversed
        #expect(controller.filesAscending)
        // On the mail list, the files sorts are not offered.
        press("esc"); press("esc")
        #expect(controller.menuEntries(.view).allSatisfy { !$0.key.contains("files") })
        #expect(controller.menuEntries(.view).contains { $0.key == "c" })
    }

    // MARK: Reading column

    @Test func theReadingColumnWaitsForTheCursorAndMarksNothingRead() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        press("v"); press("2") // two columns
        await openFiles()
        let before = core.calls("get_thread").count
        // Two moves in a row: the 150 ms anti-bounce sends one `get_thread`
        // only, for the row the cursor finally rests on (section 8).
        controller.moveFilesCursor(1)
        controller.moveFilesCursor(1)
        #expect(await eventually { model.previewThread?.id == 3 && model.previewMessageId == 30 })
        let calls = core.calls("get_thread")
        #expect(calls.count == before + 1)
        #expect(calls.last?["thread_id"] as? Int == 3)
        // Browsing files does not mark the mail read.
        #expect(core.calls("set_thread_seen").isEmpty)
    }

    /// The list reloads after every event of a synchronization; the reader
    /// still follows the cursor. A regression: each reload asked the
    /// preview again, which put off the one waiting by another 150 ms;
    /// with events closer than that, the reader never changed.
    @Test func theReadingColumnFollowsTheCursorWhileTheListKeepsReloading() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        press("v"); press("2")
        await openFiles()
        controller.moveFilesCursor(2)
        // Reloads every 50 ms, as the events of a sync bring them, for
        // 1.5 s: the preview of the row arrives meanwhile.
        var shown = false
        for _ in 0..<30 {
            await controller.loadFiles(reset: true, keep: true)
            if model.previewThread?.id == 3 && model.previewMessageId == 30 { shown = true; break }
            try? await Task.sleep(for: .milliseconds(50))
        }
        #expect(shown, "the reader shows the mail of the cursor's row while the list reloads")
        // And the reloads ask nothing more for the row already shown.
        let calls = core.calls("get_thread").count
        for _ in 0..<5 { await controller.loadFiles(reset: true, keep: true) }
        try? await Task.sleep(for: .milliseconds(300))
        #expect(core.calls("get_thread").count == calls)
    }

    // MARK: Received and sent (section 3)

    /// A file the user sent shows "→" and its first recipient in the From /
    /// To column; Received and Sent of the selector keep one direction,
    /// replace each other, show a chip, and "clear" removes them.
    @Test func receivedAndSentFilterTheDirectionAndTheColumnShowsTheRecipient() async {
        await openFiles()
        let notes = controller.files.first { $0.filename == "notes.txt" }
        #expect(notes?.isSent == true)
        #expect(notes.map { $0.displaySender.arrow } == true && notes?.displaySender.name == "Helen Martin")
        let devis = controller.files.first { $0.filename == "devis.pdf" }
        #expect(devis.map { $0.displaySender.arrow } == false && devis?.displaySender.name == "Sender 4")
        // The selector has the pair on Files.
        press("f")
        let labels = controller.pickerEntries(.attributes).map(\.label)
        #expect(labels.contains(ThreadFilter.capitalizedFirst(L("received"))) && labels.contains(ThreadFilter.capitalizedFirst(L("sent"))))
        press("esc")
        controller.toggleFilesDirection(.sent)
        #expect(await eventually { core.calls("list_attachments").last?["direction"] as? String == "sent" })
        #expect(await eventually { controller.files.map(\.attachmentId) == [61] })
        #expect(controller.filesChips.contains { $0.id == "direction" && $0.label == L("sent") })
        // The other one replaces it.
        controller.toggleFilesDirection(.received)
        #expect(controller.filesDirection == .received)
        #expect(await eventually { !controller.files.isEmpty && controller.files.allSatisfy { !$0.isSent } })
        // Its chip removes it: both directions again.
        controller.removeFilesChip("direction")
        #expect(controller.filesDirection == nil)
        #expect(await eventually { core.calls("list_attachments").last?["direction"] == nil })
        // A new entry starts without it.
        controller.toggleFilesDirection(.sent)
        press("esc"); press("esc")
        await openFiles()
        #expect(controller.filesDirection == nil)
    }

    // MARK: Events

    /// A change event reloads the page of the Files screen, as for the
    /// mail list (`fichiers.md`, section 9): the cursor stays on the same
    /// attachment.
    @Test func anEventKeepsTheCursorOnTheSameAttachment() async {
        await openFiles()
        press("j") // cursor on attachment 42
        #expect(controller.filesCurrent?.attachmentId == 42)
        let before = core.calls("list_attachments").count
        model.handle(CoreClient.Event(method: "FolderChanged", epoch: "e_test", seq: 1,
                                      params: ["folder_id": .int(1)]))
        #expect(await eventually {
            core.calls("list_attachments").count > before
                && controller.filesIndex == 1 && controller.filesCurrent?.attachmentId == 42
        })
    }

    /// The attachment of the cursor left the perimeter: the cursor goes
    /// to the row that follows it (section 9).
    @Test func anEventPutsTheCursorOnTheNextRowWhenTheAttachmentLeft() async {
        await openFiles()
        press("j") // cursor on attachment 42
        #expect(controller.filesCurrent?.attachmentId == 42)
        let answer = core.handler
        core.handler = { method, params in
            guard method == "list_attachments", var page = answer(method, params) as? [String: Any] else {
                return answer(method, params)
            }
            page["items"] = (page["items"] as? [[String: Any]] ?? []).filter { $0["attachment_id"] as? Int != 42 }
            return page
        }
        model.handle(CoreClient.Event(method: "FolderChanged", epoch: "e_test", seq: 1,
                                      params: ["folder_id": .int(1)]))
        #expect(await eventually { controller.filesIndex == 1 && controller.filesCurrent?.attachmentId == 43 })
    }

    // MARK: Quick Look

    /// The attachment ids `get_attachment` was asked for, in order.
    func extracted() -> [Int] {
        core.calls("get_attachment").compactMap { ($0["attachment_id"] as? NSNumber)?.intValue }
    }

    /// Space without marks: the file of the current row, then the preview
    /// follows the cursor, one file at a time; space closes it (section 7).
    /// A regression: the panel was given the current file only and stayed
    /// on it whatever the cursor did.
    @Test func quickLookFollowsTheCursorAndSpaceClosesIt() async {
        await openFiles()
        let first = controller.files[0].attachmentId, second = controller.files[1].attachmentId
        press(" ")
        #expect(await eventually { controller.filesQuickLook?.shownURL != nil })
        #expect(controller.filesQuickLook?.selection.shown == first)
        #expect(extracted() == [first], "one file extracted, not every loaded row")
        press("j")
        #expect(controller.filesQuickLook?.selection.shown == second)
        #expect(await eventually { extracted() == [first, second] })
        // Space again closes it; Escape then goes on with its own work.
        press(" ")
        #expect(controller.filesQuickLook == nil)
        press("j")
        #expect(extracted() == [first, second], "closed: the cursor extracts nothing more")
    }

    /// Space with marks: the panel walks the marked rows, as in the Finder;
    /// the cursor moving onto one of them shows it, onto another row
    /// changes nothing. Escape closes it before it drops the marks.
    @Test func quickLookWalksTheMarkedRowsAndEscapeClosesItFirst() async {
        await openFiles()
        let ids = controller.files.map(\.attachmentId)
        press("J"); press("j"); press("J") // marks rows 0 and 2, cursor on row 3
        #expect(controller.filesMarked == [ids[0], ids[2]] && controller.filesIndex == 3)
        press("k") // cursor on row 2, marked
        press(" ")
        #expect(await eventually { extracted().sorted() == [ids[0], ids[2]].sorted() })
        #expect(controller.filesQuickLook?.selection.shown == ids[2])
        press("k") // row 1, not marked: the panel stays where it is
        #expect(controller.filesQuickLook?.selection.shown == ids[2])
        press("k") // row 0, marked
        #expect(controller.filesQuickLook?.selection.shown == ids[0])
        press("esc")
        #expect(controller.filesQuickLook == nil && controller.filesMarked.count == 2, "the panel first")
        press("esc")
        #expect(controller.filesMarked.isEmpty && controller.screen == .files)
    }

    /// The rules of the selection, alone.
    @Test func quickLookSelectionRules() {
        // Swift note: `follow` is `mutating`; `#expect` cannot call it on
        // the variable, so its result is read first.
        var alone = QuickLookSelection(marked: [], current: 7)
        #expect(!alone.walksMarks && alone.shown == 7)
        var changed = alone.follow(8)
        #expect(changed && alone.shown == 8 && alone.ids == [8])
        changed = alone.follow(8)
        #expect(!changed, "the same row: nothing to change")
        var marks = QuickLookSelection(marked: [3, 5, 9], current: 5)
        #expect(marks.walksMarks && marks.shown == 5)
        changed = marks.follow(4)
        #expect(!changed && marks.shown == 5, "a row not marked")
        changed = marks.follow(9)
        #expect(changed && marks.shown == 9 && marks.ids == [3, 5, 9])
        // The cursor on a row not marked when space is pressed: the first
        // marked row is shown.
        #expect(QuickLookSelection(marked: [3, 5], current: 4).shown == 3)
    }

    // MARK: Context menu and row icons

    /// The context menu acts on the row right-clicked, never on the
    /// cursor's (a right click does not move it): that row alone when it is
    /// not marked, the marked rows when it is. A regression: Save and
    /// Preview acted on the cursor's row or on the marks.
    @Test func theContextMenuActsOnTheRowClicked() async {
        await openFiles()
        let rows = controller.files
        #expect(rows.count >= 3 && controller.filesIndex == 0)
        // No marks: the row clicked, not the cursor's.
        #expect(controller.filesMenuTargets(rows[2]).map(\.attachmentId) == [rows[2].attachmentId])
        // Marks on rows 0 and 1: a menu on row 2 still aims at row 2 only;
        // on row 1, at the marked rows.
        press("J"); press("J")
        #expect(controller.filesMarked.count == 2)
        #expect(controller.filesMenuTargets(rows[2]).map(\.attachmentId) == [rows[2].attachmentId])
        #expect(controller.filesMenuTargets(rows[1]).map(\.attachmentId) == [rows[0].attachmentId, rows[1].attachmentId])
        // Save on row 2: one file saved.
        controller.filesMenuItems(rows[2]).first { $0.id == "save" }?.action()
        #expect(await eventually { saved().count == 1 })
        // Preview on row 2: that file alone; on row 1: the marked rows.
        controller.filesMenuItems(rows[2]).first { $0.id == "preview" }?.action()
        #expect(controller.filesQuickLook?.selection.ids == [rows[2].attachmentId])
        controller.filesMenuItems(rows[1]).first { $0.id == "preview" }?.action()
        #expect(controller.filesQuickLook?.selection.ids == [rows[0].attachmentId, rows[1].attachmentId])
        #expect(controller.filesQuickLook?.selection.shown == rows[1].attachmentId)
        controller.closeFilesQuickLook()
        // Go to the mail of row 2: the cursor goes there, the marks stay
        // for the way back.
        controller.filesMenuItems(rows[2]).first { $0.id == "open-mail" }?.action()
        #expect(await eventually { controller.screen == .mail })
        press("esc")
        #expect(controller.screen == .files)
        #expect(await eventually { controller.filesIndex == 2 && controller.filesMarked.count == 2 })
        #expect(controller.filesMenuItems(rows[0]).map(\.label)
                == [L("Save"), L("Save and open"), L("Preview"), L("Go to the mail")])
    }

    /// The icons at the end of a row act on that row: save saves its file
    /// alone, marks or not, and the cursor goes to it.
    @Test func theRowIconsActOnTheirRow() async {
        await openFiles()
        let rows = controller.files
        press("J") // row 0 marked, cursor on row 1
        controller.filesIconSave(rows[2])
        #expect(controller.filesIndex == 2)
        #expect(await eventually { saved().count == 1 })
        #expect(controller.filesMarked == [rows[0].attachmentId], "the marks are left as they were")
        controller.filesIconOpenMail(rows[1])
        #expect(await eventually { controller.screen == .mail })
        press("esc")
        #expect(await eventually { controller.screen == .files && controller.filesIndex == 1 })
    }

    // MARK: Column widths

    /// The columns fit in the list at every width (section 4, « Largeur »):
    /// the subject shrinks and leaves first, then the sender; the name keeps
    /// 12 characters; Date, Size and Type keep their width. A regression:
    /// beside the reader, the row was wider than the list and was clipped,
    /// hiding Size, Type and the row's icons.
    @Test func theColumnsFitAndShrinkInTheOrderOfTheSpec() {
        let wide = FilesLayout(width: 1200)
        #expect(FilesColumn.allCases.allSatisfy(wide.shows))
        #expect(abs(wide.used - 1200) < 0.5, "a wide list is filled")
        // Beside the reader: no room for the subject.
        let beside = FilesLayout(width: 448)
        #expect(!beside.shows(.subject) && beside.shows(.sender) && beside.shows(.kind))
        #expect(beside.used <= 448)
        // Narrower: the sender goes too; the name keeps its floor.
        let narrow = FilesLayout(width: 345)
        #expect(!narrow.shows(.subject) && !narrow.shows(.sender))
        #expect(narrow.width(of: .name) >= FilesLayout.nameFloor && narrow.used <= 345)
        // Every width from 340 (the fixed columns, the name's floor and
        // their gaps: nothing narrower can fit) to 1600: it fits, the fixed
        // columns keep their width, and the subject never outlives the
        // sender.
        let smallest = FilesLayout.smallest
        #expect(smallest == 340)
        for w in stride(from: smallest, through: 1600, by: 7) {
            let l = FilesLayout(width: w)
            #expect(l.used <= w + 0.001, "width \(w)")
            #expect(l.width(of: .date) == FilesLayout.dateW && l.width(of: .kind) == FilesLayout.kindW)
            #expect(!l.shows(.subject) || l.shows(.sender), "width \(w): the subject leaves first")
        }
    }

    /// The separator between the list and the reader: the widths it gives
    /// (`FilesSplit`). A regression: the Files screen had no handle, so the
    /// list kept the mail list's width.
    @Test func theSeparatorSharesTheWidthWithinTheLimits() {
        // Two thirds of a window of 1,200 points by default, a third for
        // the mail.
        #expect(abs(FilesSplit.listWidth(total: 1200, fraction: FilesSplit.standardFraction) - 800) < 0.001)
        // The list never gets narrower than its columns need, even when
        // the window is too narrow for the reader's minimum too.
        // (`listMinimum` is a sum of fractional widths: compared to 0.001.)
        #expect(abs(FilesSplit.listWidth(total: 1400, fraction: 0.05) - FilesSplit.listMinimum) < 0.001)
        #expect(abs(FilesSplit.listWidth(total: 500, fraction: 0.5) - FilesSplit.listMinimum) < 0.001)
        // Nor wider than what leaves the reader its 260 points.
        #expect(FilesSplit.listWidth(total: 1400, fraction: 0.95) == 1140)
        // A drag stores the width it draws: past a limit, the limit.
        #expect(FilesSplit.fraction(dragTo: 560, total: 1400) == 0.4)
        #expect(FilesSplit.fraction(dragTo: 10, total: 1400) == Double(FilesSplit.listMinimum / 1400))
        #expect(FilesSplit.fraction(dragTo: 1390, total: 1400) == Double(1140.0 / 1400))
        #expect(FilesSplit.fraction(dragTo: 100, total: 0) == FilesSplit.standardFraction)
    }

    /// The Files list keeps its own width, apart from the mail list's,
    /// remembered by a new window; `v` `r` on Files puts back its standard
    /// width only.
    @Test func theFilesListKeepsItsOwnWidthAndVRResetsIt() async {
        #expect(controller.filesListFraction == 2.0 / 3.0)
        let mailWidth = controller.listFraction
        await openFiles()
        // At the standard width, `v` offers no reset: it would do nothing.
        #expect(!controller.menuEntries(.view).contains { $0.key == "r" })
        controller.filesListFraction = 0.62
        #expect(controller.listFraction == mailWidth, "the mail list keeps its width")
        let again = InterfaceController(model: AppModel(), defaults: defaults, textSize: textSize)
        #expect(again.filesListFraction == 0.62, "remembered")
        #expect(controller.menuEntries(.view).contains { $0.key == "r" })
        press("v"); press("r")
        #expect(controller.filesListFraction == FilesSplit.standardFraction)
        #expect(defaults.double(forKey: FilesSplit.fractionKey) == FilesSplit.standardFraction)
        #expect(controller.listFraction == mailWidth)
    }

    // MARK: Loading the next pages

    /// The rows coming into view and the keys both ask for the next page:
    /// it is loaded once. A regression: each had its own flag, both started
    /// from the same cursor, and the page was appended twice.
    @Test func theNextPageIsLoadedOnceWhateverAsksForIt() async {
        core.handler = { method, params in
            method == "list_attachments" ? self.pagedHandler(params) : Fixture.answer(method, params)
        }
        await openFiles()
        #expect(await eventually { controller.files.count == 200 && controller.filesCursor != nil })
        controller.filesIndex = 194
        controller.screenIndex = 194
        controller.filesRowAppeared(195)
        press("j") // near the end: the keys ask too
        #expect(await eventually { controller.files.count == 230 && controller.filesCursor == nil })
        try? await Task.sleep(for: .milliseconds(100))
        let ids = controller.files.map(\.attachmentId)
        #expect(ids.count == 230 && Set(ids).count == 230, "no row twice")
        #expect(core.calls("list_attachments").filter { $0["cursor"] as? String == "page200" }.count == 1)
    }

    /// A sort changed while pages are loaded: no next page starts from the
    /// cursor of the old sort. A regression: a next page asked while the new
    /// first page loaded used the old cursor, the core refused it ("cursor
    /// of another sort"), and the screen showed the error.
    @Test func aNewSortForgetsTheCursorOfTheOldOne() async {
        // As the core: a cursor names its sort, and another sort refuses it.
        core.handler = { method, params in
            guard method == "list_attachments" else { return Fixture.answer(method, params) }
            let sort = params["sort"] as? String ?? "date"
            if let cursor = params["cursor"] as? String, !cursor.hasPrefix(sort + ":") {
                return CoreClient.RPCError(code: -32602, message: "cursor of another sort: \(cursor)", data: [:])
            }
            var p = params
            p["cursor"] = (params["cursor"] as? String).map { String($0.dropFirst(sort.count + 1)) }
            var page = self.pagedHandler(p)
            if let next = page["next_cursor"] as? String { page["next_cursor"] = sort + ":" + next }
            return page
        }
        await openFiles()
        #expect(await eventually { controller.filesCursor == "date:page200" })
        let before = core.calls("list_attachments").count
        controller.setFilesSort(.name)
        controller.filesRowAppeared(199) // while the new first page loads
        #expect(await eventually { controller.filesCursor == "name:page200" })
        try? await Task.sleep(for: .milliseconds(100))
        let after = core.calls("list_attachments").dropFirst(before)
        #expect(!after.contains { $0["sort"] as? String == "name" && $0["cursor"] as? String == "date:page200" })
        #expect(model.lastError == nil, "no error shown")
    }

    // MARK: Smaller rules

    /// A category the app does not know (a newer core) reads as a plain
    /// file; the page is not lost.
    @Test func anUnknownCategoryReadsAsAFile() async {
        core.handler = { method, params in
            guard method == "list_attachments", var page = Fixture.answer(method, params) as? [String: Any] else {
                return Fixture.answer(method, params)
            }
            var items = page["items"] as? [[String: Any]] ?? []
            items[0]["kind"] = "hologram"
            page["items"] = items
            return page
        }
        await openFiles()
        #expect(controller.files.count == 4)
        #expect(controller.files[0].kind == .file)
    }

    /// "Small images" in the selector lists again with them, from the top,
    /// in one request.
    @Test func theSmallImagesAttributeListsAgainOnce() async {
        await openFiles()
        press("j")
        let before = core.calls("list_attachments").count
        controller.toggleFilesSmallImages()
        #expect(await eventually { controller.files.count == 5 })
        let calls = core.calls("list_attachments").dropFirst(before)
        #expect(calls.count == 1 && calls.first?["small_images"] as? Bool == true)
        #expect(controller.filesIndex == 0)
        #expect(controller.filesChips.map(\.id).contains("small"))
    }

    /// The sorts of Files act on that screen only: bound to a key on the
    /// mail list, they let the key go and load nothing.
    @Test func theFilesSortsDoNothingOnTheMailList() async {
        let before = core.calls("list_attachments").count
        #expect(controller.screen == .mail)
        #expect(!controller.perform(.filesSortName))
        #expect(core.calls("list_attachments").count == before && controller.filesSort == .date)
    }

    /// After `o`, going to another folder forgets the way back: Escape is
    /// the list's own again, not a jump back to Files.
    @Test func escapeComesBackToFilesOnlyFromTheMailsList() async {
        await openFiles()
        press("o")
        #expect(await eventually { controller.screen == .mail && model.selectedThreadId == 4 })
        press(";"); press("a") // Archive
        #expect(await eventually { model.currentFolderName == "Archive" })
        press("esc")
        #expect(controller.screen == .mail && !controller.returnsToFiles)
    }

    /// `f` opens the attribute selector on Files too (section 2), on the
    /// screen's copy of the attributes. A regression: the key was bound in
    /// the mail list's context only, and did nothing on Files.
    @Test func fOpensTheAttributeSelectorOnFiles() async {
        await openFiles()
        press("f")
        #expect(controller.overlay == .picker(.attributes))
        #expect(controller.pickerEntries(.attributes).contains { $0.label == ThreadFilter.capitalizedFirst(L("Small images")) })
    }

    /// The Filter block of the status bar or the toolbar does what `f`
    /// does on Files. A regression: the click went back to the mail list.
    @Test func theFilterButtonStaysOnFiles() async {
        await openFiles()
        controller.openPickerFromStatusBar(.attributes)
        #expect(controller.screen == .files)
        #expect(controller.overlay == .picker(.attributes))
        #expect(controller.pickerEntries(.attributes).contains { $0.label == ThreadFilter.capitalizedFirst(L("Small images")) })
        // A second click closes it, still on Files.
        controller.openPickerFromStatusBar(.attributes)
        #expect(controller.screen == .files && controller.overlay == .none)
        // Another picker belongs to the mail list.
        controller.openPickerFromStatusBar(.accounts)
        #expect(controller.screen == .mail)
    }
}
