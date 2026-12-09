import AppKit
import SwiftUI
import Quartz

// MARK: - State and logic of the Files screen

/// The Files screen (`specifications/fichiers.md`): the attachments of the
/// current mail list, frozen at entry — the view, the folder or virtual
/// folder, a tag, group or contact list, the search and the attributes —
/// listed one row per file, to save it, preview it or open its mail.
///
/// The perimeter is **frozen** at entry (`openFiles`): what changes on this
/// screen (a pastille removed, an attribute added, the `/` filter) does not
/// touch the mail list, and the list is as it was when the screen is left.
/// At each entry the perimeter is recomputed from the list of the moment,
/// and the `/` filter starts empty (section 2).
extension InterfaceController {
    // MARK: Files state


    /// The row under the cursor, if any.
    var filesCurrent: AttachmentRow? {
        files.indices.contains(filesIndex) ? files[filesIndex] : nil
    }

    /// The rows the actions apply to: the marked ones, else the current one
    /// (section 7). `o` is the exception: the current row only.
    var filesTargets: [AttachmentRow] {
        let marked = files.filter { filesMarked.contains($0.attachmentId) }
        return marked.isEmpty ? (filesCurrent.map { [$0] } ?? []) : marked
    }

    // MARK: Entry

    /// Opens the Files screen (`;F`): the perimeter is what the mail list
    /// shows now, frozen; the `/` filter starts empty; the marks of the
    /// list are ignored (section 2).
    func openFiles() {
        filesScope = AppModel.listScope(everything: model.everything, virtual: model.virtual,
                                        folderIds: model.listedFolderIds, listFilter: model.listFilter)
        filesAttributes = model.attributes
        filesListFilter = model.listFilter
        filesScopeLabel = switch model.listFilter {
        case .tag(let t): L("tag: %@", t.name)
        case .group(let g): L("group: %@", g.name)
        case .contact(let c): L("contact: %@", c.addr)
        case nil: model.currentFolderName
        }
        filesName = nil
        filesKinds = []
        filesNotKinds = []
        filesSmallImages = false
        filesDirection = nil
        filesIndex = 0
        filesMarked = []
        filesSavedState = nil
        closeFilesQuickLook()
        model.previewThread = nil
        model.previewMessageId = nil
        filesPreviewFor = nil
        screen = .files
        screenIndex = 0
        Task { await loadFiles(reset: true) }
    }

    /// The `filter` parameter of `list_attachments`: the frozen attributes,
    /// plus the criterion of a tag, group or contact list — the same as the
    /// list's (`AppModel.filterParameters`).
    var filesFilterParams: [String: Any]? {
        AppModel.filterParameters(filesAttributes, listFilter: filesListFilter)
    }

    /// The parameters of a page of `list_attachments`.
    func filesParams(cursor: String?, limit: Int) -> [String: Any] {
        var p = filesScope
        if let f = filesFilterParams { p["filter"] = f }
        if let name = filesName, !name.isEmpty { p["name"] = name }
        if !filesKinds.isEmpty { p["kinds"] = filesKinds.map(\.rawValue) }
        if !filesNotKinds.isEmpty { p["not_kinds"] = filesNotKinds.map(\.rawValue) }
        if filesSmallImages { p["small_images"] = true }
        if let filesDirection { p["direction"] = filesDirection.rawValue }
        p["sort"] = filesSort.rawValue
        p["ascending"] = filesAscending
        p["limit"] = limit
        if let cursor { p["cursor"] = cursor }
        return p
    }

    /// Loads a page of the Files screen: the first one (`reset`), the next
    /// one, or the pages up to the row of the cursor again (`keep`), after
    /// an event changed the list (section 9: the cursor stays on the same
    /// attachment; if it left the perimeter, it goes to the next one).
    func loadFiles(reset: Bool, keep: Bool = false) async {
        guard let client = model.core else { return }
        if reset {
            filesRequest += 1
            // The cursor of the loaded pages belongs to the old parameters
            // (another sort, filter or scope): forgotten at once, so that no
            // next page starts from it while this load runs — the core
            // would refuse a cursor of another sort.
            filesCursor = nil
        }
        let request = filesRequest
        let keepId = keep ? filesCurrent?.attachmentId : nil
        let wanted = keep ? max(files.count, 200) : 200
        var items: [AttachmentRow] = []
        // A next page continues where the loaded ones stopped; a reset
        // starts from the beginning.
        var cursor: String? = reset ? nil : filesCursor
        // A next page with nothing to continue from: nothing to load.
        if !reset && cursor == nil { return }
        // The count of the hidden small images comes with the first page
        // only (`hidden_small_images`): a next page keeps the one shown.
        var hidden: Int?
        do {
            repeat {
                let page: AttachmentPage = try await client.call("list_attachments", filesParams(cursor: cursor, limit: min(500, max(200, wanted - items.count))))
                items += page.items
                if let h = page.hiddenSmallImages { hidden = h }
                cursor = page.nextCursor
                // With `keep`, stop once the row of the cursor is back.
                if let keepId, items.contains(where: { $0.attachmentId == keepId }) { break }
            } while cursor != nil && items.count < wanted
            guard request == filesRequest else { return }
            files = reset ? items : files + items
            filesCursor = cursor
            if let hidden { filesHiddenSmall = hidden }
            if reset {
                if keep, let keepId, let i = items.firstIndex(where: { $0.attachmentId == keepId }) {
                    // After an event, the cursor stays on the same
                    // attachment (section 9).
                    filesIndex = i
                } else if keep {
                    // It left the perimeter: the cursor goes to the row
                    // that follows it, clamped to the last one.
                    filesIndex = min(filesIndex, max(0, items.count - 1))
                } else {
                    filesIndex = 0
                    filesMarked = []
                }
                if keep {
                    // The marks of the rows still in the list stay (the
                    // return from a mail opened with `o` keeps them,
                    // section 7).
                    filesMarked = filesMarked.filter { id in items.contains { $0.attachmentId == id } }
                }
            }
            filesIndex = max(0, min(filesIndex, max(0, files.count - 1)))
            screenIndex = filesIndex
            updateFilesPreview()
        } catch {
            // An answer to a load that a newer one replaced says nothing
            // about the list shown.
            guard request == filesRequest else { return }
            model.report(error)
        }
    }

    /// A row of the list came into view: load the next page before the
    /// cursor reaches the end of what is loaded (section 6).
    func filesRowAppeared(_ index: Int) {
        guard index >= files.count - 10 else { return }
        loadMoreFiles()
    }

    /// Loads the next page, unless one is loading: the one way to do it,
    /// for the rows coming into view and for the keys (`loadMoreIfNeeded`).
    /// Two ways with a flag each could both start from the same cursor, and
    /// the page was appended twice.
    func loadMoreFiles() {
        guard filesCursor != nil, !filesLoadingMore else { return }
        filesLoadingMore = true
        Task {
            await loadFiles(reset: false)
            filesLoadingMore = false
        }
    }


    // MARK: Pastilles

    /// The pastilles of the perimeter in the status bar, each removable by a
    /// click (or its `×`), in the order of the spec: the folder, the tag,
    /// group or contact listed, then the search and the attributes, then the
    /// screen's own filters (section 2).
    struct FilesChip: Identifiable, Equatable {
        let id: String
        let label: String
    }

    var filesChips: [FilesChip] {
        var out: [FilesChip] = [FilesChip(id: "scope", label: filesScopeLabel)]
        for chip in filesAttributes.chips { out.append(FilesChip(id: "attr:\(chip.id)", label: chip.label)) }
        if let name = filesName, !name.isEmpty { out.append(FilesChip(id: "name", label: "/" + name)) }
        for k in filesKinds { out.append(FilesChip(id: "kind:\(k.rawValue)", label: L("type: %@", k.label))) }
        for k in filesNotKinds { out.append(FilesChip(id: "notkind:\(k.rawValue)", label: L("not type: %@", k.label))) }
        if filesSmallImages { out.append(FilesChip(id: "small", label: L("small images"))) }
        if let filesDirection { out.append(FilesChip(id: "direction", label: filesDirection.label)) }
        return out
    }

    /// A click on a pastille removes it and widens the list (section 2).
    /// Removing the folder's pastille goes to All Mail of the view —
    /// Everything would bring back Deleted, Junk and Banned.
    func removeFilesChip(_ id: String) {
        switch id {
        case "scope":
            var e: [String: Any] = ["all_mail": true]
            if let a = model.scopeAccountId { e["account_id"] = a }
            filesScope = ["everything": e]
            filesListFilter = nil
            filesScopeLabel = model.folderNames.name(of: .allMail)
        case "name":
            filesName = nil
        case "small":
            filesSmallImages = false
        case "direction":
            filesDirection = nil
        case let s where s.hasPrefix("kind:"):
            filesKinds.removeAll { $0.rawValue == s.dropFirst("kind:".count) }
        case let s where s.hasPrefix("notkind:"):
            filesNotKinds.removeAll { $0.rawValue == s.dropFirst("notkind:".count) }
        case let s where s.hasPrefix("attr:"):
            filesAttributes.remove(String(s.dropFirst("attr:".count)))
        default: return
        }
        filesIndex = 0
        filesMarked = []
        Task { await loadFiles(reset: true) }
    }

    /// The "Small images" attribute of the selector: shows or hides the
    /// images under 20 Ko (section 2), and lists again from the top.
    func toggleFilesSmallImages() {
        filesSmallImages.toggle()
        filesIndex = 0
        filesMarked = []
        Task { await loadFiles(reset: true) }
    }

    /// Received / Sent of the attribute selector (section 2): keeps the
    /// files of one direction; choosing the other one replaces it (both
    /// would leave the list empty), choosing the same one again removes it.
    func toggleFilesDirection(_ direction: AttachmentDirection) {
        filesDirection = filesDirection == direction ? nil : direction
        filesIndex = 0
        filesMarked = []
        Task { await loadFiles(reset: true) }
    }

    // MARK: Sort

    /// Sorts by `sort`: choosing the current sort reverses its direction
    /// (section 5). The sort is per window and lasts until the app is
    /// relaunched.
    func setFilesSort(_ sort: AttachmentSort) {
        if filesSort == sort {
            filesAscending.toggle()
        } else {
            filesSort = sort
            filesAscending = false
        }
        filesIndex = 0
        filesMarked = []
        Task { await loadFiles(reset: true) }
    }

    // MARK: Navigation

    /// j / k and the arrows move the cursor; ctrl-d / ctrl-u by half of
    /// the rows that fit (section 6).
    func moveFilesCursor(_ delta: Int) {
        guard !files.isEmpty else { return }
        filesIndex = max(0, min(files.count - 1, filesIndex + delta))
        screenIndex = filesIndex
        filesQuickLookFollow()
        updateFilesPreview()
    }

    /// J / K and ⇧-arrows: mark the row and move (section 6).
    func markFilesAndMove(_ delta: Int) {
        guard let row = filesCurrent else { return }
        filesMarked.insert(row.attachmentId)
        moveFilesCursor(delta)
    }

    /// A click: select the row and clear the marks; ⌘-click toggles the
    /// mark; ⇧-click marks the range from the cursor (section 7). A
    /// double-click saves, as ↩ does.
    func clickFilesRow(_ index: Int, _ mods: ClickModifiers) {
        guard files.indices.contains(index) else { return }
        if isDoubleClick("files-\(index)") {
            filesIndex = index
            screenIndex = index
            saveFiles(open: false)
            return
        }
        // The anchor of a ⇧-click's range is the row the cursor was on
        // before the click, so it is read before the cursor moves.
        let anchor = filesCurrent?.attachmentId
        filesIndex = index
        screenIndex = index
        if mods == .command {
            let id = files[index].attachmentId
            if filesMarked.contains(id) { filesMarked.remove(id) } else { filesMarked.insert(id) }
        } else if mods == .shift, let anchor {
            let ids = files.map(\.attachmentId)
            if let a = ids.firstIndex(of: anchor), let b = ids.firstIndex(of: files[index].attachmentId) {
                for i in min(a, b)...max(a, b) { filesMarked.insert(ids[i]) }
            }
        } else {
            filesMarked = []
        }
        filesQuickLookFollow()
        updateFilesPreview()
    }

    // MARK: Actions

    /// ↩ saves the files of the marked rows, or of the current one, to
    /// Téléchargements (section 7).
    func saveFiles(open: Bool) {
        let ids = filesTargets.map(\.attachmentId)
        guard !ids.isEmpty else { return }
        model.saveAttachmentFiles(ids, open: open)
    }

    /// `s` `z` (the Save menu on this screen, section 7): the files of the
    /// marked rows, or of the current one, as one zip archive in
    /// Téléchargements.
    func saveFilesZip() {
        let ids = filesTargets.map(\.attachmentId)
        guard !ids.isEmpty else { return }
        model.saveAttachmentFilesZip(ids)
    }

    /// `o`: goes to the mail that carries the file of the current row only,
    /// even when rows are marked (section 7): the same rules as a deep link
    /// `nicemailer://m/<key>` (`locate_message`). Escape comes back to the
    /// Files screen, on the same row, with the same perimeter, marks and
    /// scroll; a second Escape goes back to the mail list.
    func openFilesMail() async {
        guard let row = filesCurrent else { return }
        guard let place = await model.reveal(.id(row.messageId)) else { return }
        filesSavedState = (filesIndex, filesMarked)
        returnsToFiles = true
        showDeepLinkedMail(place)
        filesReturnList = currentListScope
    }

    /// The scope of the mail list shown now, comparable (`NSDictionary`
    /// compares its values, a Swift `[String: Any]` cannot).
    private var currentListScope: NSDictionary {
        AppModel.listScope(everything: model.everything, virtual: model.virtual,
                           folderIds: model.listedFolderIds, listFilter: model.listFilter) as NSDictionary
    }

    /// Whether Escape on the mail list comes back to Files: a mail was
    /// opened with `o`, and its list is still the one shown. Once the user
    /// went to another folder or list, Escape is the list's own again, and
    /// the way back is forgotten: coming back to Files from somewhere else
    /// would surprise.
    func returnsToFilesFromHere() -> Bool {
        guard returnsToFiles, let list = filesReturnList, list == currentListScope else {
            returnsToFiles = false
            return false
        }
        return true
    }

    /// Back from a mail opened with `o`: the Files screen, with the state
    /// saved when it left.
    func returnToFiles() {
        returnsToFiles = false
        reading = false
        screen = .files
        if let saved = filesSavedState {
            filesIndex = saved.index
            filesMarked = saved.marked
            screenIndex = filesIndex
        }
        Task { await loadFiles(reset: true, keep: true) }
    }

    /// Escape on the Files screen: a panel closes first (handled above),
    /// then the marks go, then the screen returns to the mail list as it
    /// was (section 6).
    func filesEscape() {
        // A panel the user closed by its own button no longer counts.
        if let ql = filesQuickLook, ql.isOpen {
            closeFilesQuickLook()
        } else if !filesMarked.isEmpty {
            filesMarked = []
        } else {
            leaveFiles()
            screen = .mail
        }
    }

    /// Space: Quick Look (section 7), or closes it when it is open ("Espace
    /// ou échap le ferme"). With marked rows, the panel walks them, as in the
    /// Finder; without, it shows the file of the current row and follows the
    /// cursor (`filesQuickLookFollow`). Each file is extracted in the core's
    /// cache (`get_attachment`), never in Téléchargements.
    func previewFiles() {
        if let ql = filesQuickLook, ql.isOpen {
            closeFilesQuickLook()
            return
        }
        guard let current = filesCurrent else { return }
        let marked = files.filter { filesMarked.contains($0.attachmentId) }.map(\.attachmentId)
        startQuickLook(QuickLookSelection(marked: marked, current: current.attachmentId))
    }

    /// Opens Quick Look on `selection`, closing the one open.
    func startQuickLook(_ selection: QuickLookSelection) {
        closeFilesQuickLook()
        guard let client = model.core else { return }
        let ql = QuickLook(selection: selection, showsPanel: showsQuickLookPanel) { id in
            guard let file: AttachmentFileView = try? await client.call("get_attachment", ["attachment_id": id]) else { return nil }
            return URL(fileURLWithPath: file.path)
        }
        filesQuickLook = ql
        Task { await ql.open() }
    }

    /// The cursor moved while Quick Look is open: the preview follows it
    /// (section 7) — onto the new row's file, or, when it walks the marked
    /// rows, onto the row if it is one of them. A panel the user closed
    /// (its own close button) is forgotten here.
    func filesQuickLookFollow() {
        guard let ql = filesQuickLook else { return }
        guard ql.isOpen else { filesQuickLook = nil; return }
        if let id = filesCurrent?.attachmentId { ql.follow(id) }
    }

    /// Closes Quick Look, if it is open.
    func closeFilesQuickLook() {
        filesQuickLook?.close()
        filesQuickLook = nil
    }

    // MARK: Row icons and context menu

    /// The save icon at the end of a row (section 7): saves that row's file.
    /// The icon is drawn on one row and acts on it, marks or not; the cursor
    /// goes to it, as a click on the row would.
    func filesIconSave(_ row: AttachmentRow) {
        moveFilesCursor(to: row)
        model.saveAttachmentFiles([row.attachmentId], open: false)
    }

    /// The mail icon at the end of a row: goes to that row's mail, as `o`.
    func filesIconOpenMail(_ row: AttachmentRow) {
        moveFilesCursor(to: row)
        Task { await openFilesMail() }
    }

    /// Puts the cursor on `row`, marks untouched.
    private func moveFilesCursor(to row: AttachmentRow) {
        guard let i = files.firstIndex(where: { $0.attachmentId == row.attachmentId }) else { return }
        filesIndex = i
        screenIndex = i
        filesQuickLookFollow()
        updateFilesPreview()
    }

    /// The rows the context menu of `row` acts on (section 7): the marked
    /// rows when it opens on a marked one, else that row alone — never the
    /// row under the cursor, which a right click does not move.
    func filesMenuTargets(_ row: AttachmentRow) -> [AttachmentRow] {
        guard filesMarked.contains(row.attachmentId) else { return [row] }
        return files.filter { filesMarked.contains($0.attachmentId) }
    }

    /// An entry of a row's context menu: its id (for the UI scripts), its
    /// label and what it does.
    struct FilesMenuItem: Identifiable {
        let id: String
        let label: String
        let action: () -> Void
    }

    /// The context menu of `row` (section 7): Save, Save and open, Preview,
    /// Go to the mail. The first three act on `filesMenuTargets`; Go to the
    /// mail on the row itself, marks or not.
    func filesMenuItems(_ row: AttachmentRow) -> [FilesMenuItem] {
        let targets = filesMenuTargets(row)
        let ids = targets.map(\.attachmentId)
        let walksMarks = filesMarked.contains(row.attachmentId)
        return [
            FilesMenuItem(id: "save", label: L("Save")) { [weak self] in
                self?.model.saveAttachmentFiles(ids, open: false)
            },
            FilesMenuItem(id: "save-open", label: L("Save and open")) { [weak self] in
                self?.model.saveAttachmentFiles(ids, open: true)
            },
            FilesMenuItem(id: "preview", label: L("Preview")) { [weak self] in
                self?.startQuickLook(QuickLookSelection(marked: walksMarks ? ids : [], current: row.attachmentId))
            },
            FilesMenuItem(id: "open-mail", label: L("Go to the mail")) { [weak self] in
                self?.filesIconOpenMail(row)
            },
        ]
    }

    // MARK: Reading column (v2, v3)

    /// The reading column shows the message that carries the file of the
    /// current row, unfolded — but not marked read, unlike a selection in
    /// the mail list (section 8). The read waits 150 ms without a move of
    /// the cursor (anti-bounce), so that a held ctrl-d / j does not send a
    /// `get_thread` per row. In one column, nothing: `o` leads to the mail.
    ///
    /// The list reloads after each event (`loadFiles`, `keep`), which calls
    /// this again: when the cursor is still on the row shown or being read
    /// (`filesPreviewFor`), nothing is asked. A regression: every reload
    /// started the read over, put off by another 150 ms; during a
    /// synchronization, whose events come closer than that, the reader
    /// never left the mail it showed.
    func updateFilesPreview() {
        guard screen == .files, columns > 1, let row = filesCurrent, let threadId = row.threadId else {
            if screen == .files { model.previewThread = nil; model.previewMessageId = nil }
            filesPreviewFor = nil
            return
        }
        if filesPreviewFor == row.attachmentId { return }
        filesPreviewFor = row.attachmentId
        filesPreviewRequest += 1
        let request = filesPreviewRequest
        let messageId = row.messageId
        Task {
            try? await Task.sleep(for: .milliseconds(150))
            guard request == filesPreviewRequest, screen == .files else { return }
            // A read that does not reach the reader lets the next call ask
            // again, rather than leave the row marked as shown.
            guard let client = model.core,
                  let thread: ThreadView = try? await client.call("get_thread", ["thread_id": threadId]) else {
                if request == filesPreviewRequest { filesPreviewFor = nil }
                return
            }
            guard request == filesPreviewRequest, screen == .files else { return }
            // The message of the file becomes the current one, unfolded.
            var state = ThreadDisplay.State()
            state.folding[messageId] = true
            state.current = messageId
            filesReaderState = state
            model.previewThread = thread
            model.previewMessageId = messageId
        }
    }


    /// Clears the preview when the screen is left.
    func leaveFiles() {
        closeFilesQuickLook()
        model.previewThread = nil
        model.previewMessageId = nil
        filesPreviewRequest += 1
        filesPreviewFor = nil
    }
}

// MARK: - Quick Look

/// What Quick Look shows on the Files screen, apart from the panel itself:
/// the attachments it walks and the one shown (`fichiers.md`, section 7).
/// A value type with no AppKit in it, so the tests check the rules.
///
/// - With marked rows, the panel walks them, as in the Finder: the cursor
///   moving onto one of them shows it, onto another row changes nothing.
/// - Without marks, it shows the file of the current row and follows the
///   cursor: one file at a time, fetched when the cursor gets there, rather
///   than every loaded row extracted up front.
struct QuickLookSelection: Equatable {
    /// The attachments the panel walks, in the order of the list.
    private(set) var ids: [Int]
    /// The place of the one shown in `ids`.
    private(set) var index: Int
    /// Walks the marked rows (true), or follows the cursor (false).
    let walksMarks: Bool

    init(marked: [Int], current: Int) {
        walksMarks = !marked.isEmpty
        ids = walksMarks ? marked : [current]
        index = ids.firstIndex(of: current) ?? 0
    }

    /// The attachment shown.
    var shown: Int? { ids.indices.contains(index) ? ids[index] : nil }

    /// The cursor is on `current` now. Returns whether what is shown changed.
    mutating func follow(_ current: Int) -> Bool {
        if walksMarks {
            guard let i = ids.firstIndex(of: current), i != index else { return false }
            index = i
            return true
        }
        guard ids != [current] else { return false }
        ids = [current]
        index = 0
        return true
    }
}

/// A Quick Look panel (`QLPreviewPanel`) on files extracted by the core in
/// its cache of attachments (`get_attachment`), never in Téléchargements
/// (`fichiers.md`, section 7).
///
/// The panel is put in front **without becoming the key window**: the keys
/// keep reaching the main window, whose key monitor only handles its own
/// events (`KeyRouting`), so `j` / `k` move the cursor and the preview
/// follows, and space or Escape close it. A key panel would take them.
///
/// `showsPanel` is false in the UI scripts and the tests: the app must not
/// put a window in front of the user's work there; everything else (the
/// selection, the files fetched) happens the same.
@MainActor
final class QuickLook: NSObject, @preconcurrency QLPreviewPanelDataSource {
    // The panel calls its data source on the main thread, where the class
    // lives; `@preconcurrency` says the ObjC protocol predates actor
    // isolation.
    private(set) var selection: QuickLookSelection
    /// The files fetched so far, by attachment id.
    private(set) var urls: [Int: URL] = [:]
    private let fetch: (Int) async -> URL?
    private let showsPanel: Bool
    /// Set by `close`: a headless panel is open until then.
    private var closed = false

    init(selection: QuickLookSelection, showsPanel: Bool, fetch: @escaping (Int) async -> URL?) {
        self.selection = selection
        self.showsPanel = showsPanel
        self.fetch = fetch
    }

    /// Whether the panel is still open: closed here, or by the user (its own
    /// close button), it is not.
    var isOpen: Bool {
        guard !closed else { return false }
        guard showsPanel else { return true }
        guard let panel = QLPreviewPanel.shared() else { return false }
        return panel.isVisible && panel.dataSource === self
    }

    /// The URL of the file shown, once fetched (for the scripts and tests).
    var shownURL: URL? { selection.shown.flatMap { urls[$0] } }

    /// Fetches the files to walk, then shows the panel.
    func open() async {
        await fetchMissing()
        guard !closed, showsPanel, let panel = QLPreviewPanel.shared() else { return }
        panel.dataSource = self
        panel.reloadData()
        panel.currentPreviewItemIndex = shownItemIndex
        if !panel.isVisible { panel.orderFront(nil) }
    }

    /// The cursor is on `id`: show its file, when the selection says so.
    func follow(_ id: Int) {
        guard selection.follow(id) else { return }
        Task {
            await fetchMissing()
            guard isOpen, showsPanel, let panel = QLPreviewPanel.shared() else { return }
            panel.reloadData()
            panel.currentPreviewItemIndex = shownItemIndex
        }
    }

    func close() {
        closed = true
        if showsPanel, let panel = QLPreviewPanel.shared(), panel.isVisible, panel.dataSource === self {
            panel.dataSource = nil
            panel.orderOut(nil)
        }
    }

    /// The files of the selection not fetched yet, one after the other.
    private func fetchMissing() async {
        for id in selection.ids where urls[id] == nil {
            if let url = await fetch(id) { urls[id] = url }
        }
    }

    /// The items the panel walks: the fetched files, in the selection's
    /// order (a file the core could not give is left out).
    private var items: [URL] { selection.ids.compactMap { urls[$0] } }

    /// The place of the shown file among `items`.
    private var shownItemIndex: Int {
        guard let shown = selection.shown, let url = urls[shown] else { return 0 }
        return items.firstIndex(of: url) ?? 0
    }

    // MARK: QLPreviewPanelDataSource

    func numberOfPreviewItems(in panel: QLPreviewPanel!) -> Int { items.count }

    func previewPanel(_ panel: QLPreviewPanel!, previewItemAt index: Int) -> QLPreviewItem! {
        let all = items
        guard all.indices.contains(index) else { return nil }
        return all[index] as NSURL
    }
}

// MARK: - Views

/// The Files screen: a header line with the clickable columns, then one row
/// per attachment (`fichiers.md`, sections 4 to 7). In two or three
/// columns, the reader beside it shows the message that carries the file of
/// the current row (section 8).
struct FilesScreen: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        GeometryReader { geo in
            let layout = FilesLayout(width: geo.size.width - 20)
            VStack(alignment: .leading, spacing: 0) {
                header(layout: layout)
                Palette.separator.frame(height: 1)
                rows(layout: layout, height: geo.size.height - 25)
            }
            .onAppear { controller.filesLayoutWidth = layout.width }
            .onChange(of: geo.size.width) { _, w in controller.filesLayoutWidth = w - 20 }
        }
        .background(Palette.list)
    }

    /// The column headers, clickable: a click sorts by the column, a second
    /// reverses the order; an arrow shows the column and the direction
    /// (section 5). At their right, the screen's help line (section 7), and
    /// while small images are hidden, how many (`hidden_small_images`).
    private func header(layout: FilesLayout) -> some View {
        HStack(spacing: 8) {
            ForEach(FilesColumn.allCases.filter(layout.shows)) { col in
                let sorted = controller.filesSort == col.sort && col != .subject
                // `.onClick`, not a `Button`: the click acts at once, without
                // waiting for a possible double-click (as on the other
                // screens), and the UI scripts can play it.
                HStack(spacing: 2) {
                    Text(col.title)
                    if sorted {
                        Image(systemName: controller.filesAscending ? "arrow.up" : "arrow.down")
                            .font(.system(size: 9))
                    }
                }
                .foregroundStyle(sorted ? Palette.text : Palette.muted)
                .frame(width: layout.width(of: col), alignment: col.alignment)
                .contentShape(Rectangle())
                .onClick { _ in controller.setFilesSort(col.sort) }
                .uiTarget("files-header-\(col.rawValue)")
            }
            Spacer(minLength: 0)
            Text(hint).foregroundStyle(Palette.muted).lineLimit(1).font(.interface(11))
        }
        .padding(.horizontal, 10)
        .frame(height: scaled(24))
        .font(.interface(12, weight: .bold))
    }

    /// The help line of the screen (section 7): the keys, and while small
    /// images are hidden, their number ("999+" beyond 999).
    private var hint: String {
        var parts: [String] = [
            L("%@ save · %@ save and open · %@ go to the mail · %@ preview · %@ name · %@ filter",
              controller.screenKey(.filesSave), controller.keyLabel(.filesSaveOpen),
              controller.screenKey(.filesOpenMail), controller.screenKey(.filesPreview),
              controller.screenKey(.filesFilterName), controller.screenKey(.pickerAttributes)),
            // The Save menu (`s`), whose rows on this screen save the
            // selected files, or as a zip (section 7).
            L("%@: save menu", controller.screenKey(.menuSave)),
        ]
        if controller.filesHiddenSmall > 0 {
            let n = controller.filesHiddenSmall > 999 ? L("999+") : "\(controller.filesHiddenSmall)"
            parts.append(L("%@ small images hidden · %@ to show them", n, controller.screenKey(.pickerAttributes)))
        }
        return parts.joined(separator: " · ")
    }

    private func rows(layout: FilesLayout, height: CGFloat) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(Array(controller.files.enumerated()), id: \.element.attachmentId) { i, row in
                        // A marked row gets the same background fill as in the
                        // mail list (`Palette.marked`), not a recolored text.
                        let marked = controller.filesMarked.contains(row.attachmentId)
                        FilesRow(controller: controller, row: row, layout: layout,
                                 cursor: i == controller.filesIndex, hovered: i == controller.filesHover)
                            .padding(.horizontal, 10)
                            .frame(height: Look.rowHeight)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .rowFill(i == controller.filesIndex ? Palette.cursor : (marked ? Palette.marked : nil), index: i)
                            .contentShape(Rectangle())
                            // The trailing icons have gestures of their own
                            // (`FilesRow`): SwiftUI gives a click to the
                            // innermost view with a gesture, so a click on an
                            // icon never reaches the row, and the row needs
                            // not guess from the click's place which icon
                            // was meant.
                            .onClick { mods in controller.clickFilesRow(i, mods) }
                            .onHover { inside in controller.filesHover = inside ? i : (controller.filesHover == i ? nil : controller.filesHover) }
                            .contextMenu { FilesContextMenu(controller: controller, row: row) }
                            .uiTarget("files-\(row.attachmentId)")
                            .id(row.attachmentId)
                            .task { controller.filesRowAppeared(i) }
                    }
                }
            }
            .scrollIndicators(Look.scrollIndicators)
            .onChange(of: controller.filesIndex) { _, i in
                if controller.files.indices.contains(i) { proxy.scrollTo(controller.files[i].attachmentId) }
            }
            .onAppear {
                if let id = controller.filesCurrent?.attachmentId { proxy.scrollTo(id) }
            }
            .onGeometryChange(for: CGFloat.self, of: { $0.size.height }, action: { controller.screenHeightChanged($0) })
            .overlay {
                if controller.files.isEmpty {
                    Text(L("No attachment")).foregroundStyle(Palette.muted)
                }
            }
        }
    }
}

/// The columns of the Files screen, in order (section 4).
enum FilesColumn: String, CaseIterable, Identifiable {
    var id: String { rawValue }
    case date, name, sender, subject, size, kind

    var title: String {
        switch self {
        case .date: L("Date")
        case .name: L("Name")
        // The column names the sender of a file received, the recipient
        // of a file sent (section 4).
        case .sender: L("From / To")
        case .subject: L("Mail subject")
        case .size: L("Size")
        case .kind: L("Type")
        }
    }

    var sort: AttachmentSort {
        switch self {
        case .date: .date
        case .name: .name
        case .sender: .sender
        case .size: .size
        case .kind: .kind
        case .subject: .date // the subject column is not a sort key
        }
    }

    var alignment: Alignment {
        self == .size ? .trailing : .leading
    }
}

/// The widths of the columns in `width` points (section 4, « Largeur »):
/// Date, Size and Type keep theirs; in a narrow window the mail subject
/// shrinks first, then the sender, then the name, never below 12
/// characters. A column that would be narrower than `minShown` is not drawn
/// at all (width 0, and its gap goes back to the name), rather than a
/// sliver of "…".
///
/// The columns always fit in `width` while it holds the fixed columns and
/// the name's floor: the list beside the reader (`v2`, `v3`) is often under
/// 500 points, and a row wider than its column was clipped, hiding Size,
/// Type and the row's icons.
struct FilesLayout: Equatable {
    let width: CGFloat
    let name: CGFloat
    let sender: CGFloat
    let subject: CGFloat

    static let dateW = 76.0, sizeW = 64.0, kindW = 92.0, gap = 8.0
    /// Width of a character of the rows' font, for the name's floor.
    static let char = 7.0
    static let nameFloor = 12 * char
    /// Under this, a shrinking column is hidden rather than drawn.
    static let minShown = 40.0
    /// The narrowest width the columns fit in: Date, Size, Type, the name's
    /// floor and their three gaps (340 points).
    static let smallest = dateW + sizeW + kindW + nameFloor + 3 * gap

    init(width: CGFloat) {
        self.width = width
        let fixed = Self.dateW + Self.sizeW + Self.kindW
        var subject = max(60, width * 0.28)
        var sender = max(80, min(160, width * 0.18))
        // Five gaps between six columns; a hidden column takes one away.
        var gaps = 5.0
        func nameLeft() -> CGFloat { width - fixed - gaps * Self.gap - subject - sender }
        // The mail subject shrinks first, then the sender; each is hidden
        // when it would be narrower than `minShown`. (Written out rather than
        // with an `inout` helper: Swift forbids reading a variable — here in
        // `nameLeft` — while it is passed `inout`.)
        if nameLeft() < Self.nameFloor {
            subject = max(Self.minShown, subject - (Self.nameFloor - nameLeft()))
            if nameLeft() < Self.nameFloor { subject = 0; gaps -= 1 }
        }
        if nameLeft() < Self.nameFloor {
            sender = max(Self.minShown, sender - (Self.nameFloor - nameLeft()))
            if nameLeft() < Self.nameFloor { sender = 0; gaps -= 1 }
        }
        self.subject = subject
        self.sender = sender
        self.name = max(Self.nameFloor, nameLeft()) // then the name, down to its floor.
    }

    func width(of col: FilesColumn) -> CGFloat {
        switch col {
        case .date: Self.dateW
        case .size: Self.sizeW
        case .kind: Self.kindW
        case .subject: subject
        case .sender: sender
        case .name: name
        }
    }

    /// Whether the column is drawn (its width is not 0).
    func shows(_ col: FilesColumn) -> Bool { width(of: col) > 0 }

    /// The width the drawn columns and their gaps take.
    var used: CGFloat {
        let shown = FilesColumn.allCases.filter(shows)
        return shown.map(width(of:)).reduce(0, +) + CGFloat(shown.count - 1) * Self.gap
    }
}

/// One row of the Files screen: date, name (cut in the middle, extension
/// kept, as the tiles), sender, subject, size, type with its icon
/// (section 4). At the end of the hovered and current rows, two icons drawn
/// over the end of the Type column, so that no row reserves room for them:
/// save, and go to the mail (section 7).
extension AttachmentRow {
    /// The From / To column: the name, after a muted arrow for a file the
    /// user sent (`displaySender`).
    ///
    /// Swift note: an `AttributedString` carries styles on ranges of its
    /// text; a `Text` built from it draws each range in its own style.
    var fromTo: AttributedString {
        let (arrow, name) = displaySender
        guard arrow else { return AttributedString(name) }
        var mark = AttributedString("\(SenderColumn.mark) ")
        mark.foregroundColor = Palette.muted
        return mark + AttributedString(name)
    }
}

private struct FilesRow: View {
    let controller: InterfaceController
    let row: AttachmentRow
    let layout: FilesLayout
    let cursor: Bool
    let hovered: Bool
    // Whether the row is marked is read where the fill is drawn (`rows`):
    // a marked row gets a background there, its text keeps its color.

    var body: some View {
        let on = cursor
        HStack(spacing: 8) {
            Text(Format.geekListDate(row.date))
                .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                .frame(width: layout.width(of: .date), alignment: .leading)
            Text(AttachmentDisplay.middleTruncated(row.displayName, max: 60))
                .foregroundStyle(Look.ink(Palette.text, selected: on))
                .frame(width: layout.width(of: .name), alignment: .leading)
                .lineLimit(1)
                .truncationMode(.middle)
            // Sender and subject are left out in a narrow list
            // (`FilesLayout`): no view, so no gap either.
            if layout.shows(.sender) {
                // A file the user sent: the muted arrow, then whom it went
                // to (`fichiers.md`, section 4), as the mail list's sender
                // column marks the user's last word (`SenderColumn`). One
                // `Text`, so a long name is cut, never the arrow.
                Text(row.fromTo)
                    .foregroundStyle(Look.ink(Palette.text, selected: on))
                    .frame(width: layout.width(of: .sender), alignment: .leading)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            if layout.shows(.subject) {
                // The private title of the conversation, if it has one, as
                // the mail list names it.
                Text(row.shownSubject)
                    .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                    .frame(width: layout.width(of: .subject), alignment: .leading)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            Text(Format.bytes(row.size))
                .foregroundStyle(Look.ink(Palette.muted, selected: on, faint: true))
                .frame(width: layout.width(of: .size), alignment: .trailing)
            // The Type column ends the row. On the hovered and current
            // rows, its two icons are drawn over the end of the column
            // (section 7), reserving no width on the other rows; the
            // category's symbol stays at its start, so the type of the
            // current row is still seen (its name comes back when the
            // cursor leaves). Each icon takes its own click.
            HStack(spacing: 4) {
                Text(Image(systemName: row.kind.symbol)).font(.system(size: 11))
                if cursor || hovered {
                    Spacer(minLength: 0)
                    FilesRowIcon(symbol: "arrow.down.circle", help: L("Save to Downloads"),
                                 target: "files-save-\(row.attachmentId)") {
                        controller.filesIconSave(row)
                    }
                    FilesRowIcon(symbol: "envelope.circle", help: L("Go to the mail"),
                                 target: "files-mail-\(row.attachmentId)") {
                        controller.filesIconOpenMail(row)
                    }
                } else {
                    Text(row.kind.label)
                    Spacer(minLength: 0)
                }
            }
            .foregroundStyle(Look.ink(Palette.accentText, selected: on))
            .frame(width: layout.width(of: .kind), alignment: .leading)
            .lineLimit(1)
        }
        .font(.interface(12))
    }
}

/// One of the two icons at the end of a hovered or current Files row: save,
/// go to the mail (section 7). It has its own click, so a click on it acts
/// on its row whatever the row's own gesture does, and its own UI target.
private struct FilesRowIcon: View {
    let symbol: String
    let help: String
    let target: String
    let action: () -> Void

    var body: some View {
        Image(systemName: symbol)
            .font(.system(size: 13))
            .frame(width: 16, height: 16)
            .contentShape(Rectangle())
            .onClick { _ in action() }
            .help(help)
            .uiTarget(target)
    }
}

/// The context menu of a row (right click): the entries of
/// `filesMenuItems` (section 7), built from the row clicked, not from the
/// cursor, which a right click does not move.
private struct FilesContextMenu: View {
    let controller: InterfaceController
    let row: AttachmentRow

    var body: some View {
        ForEach(controller.filesMenuItems(row)) { item in
            Button(item.label, action: item.action)
        }
    }
}

extension InterfaceController {
    /// The `/` input line of the Files screen: it filters on the file name,
    /// without case or accents (the core folds both, `fichiers.md` section
    /// 2). Return closes the line and keeps the filter, shown as a pastille;
    /// Escape closes it and drops the filter.
    func handleFilesFilterInput(event: NSEvent, key: String, action: KeyAction?, mods: NSEvent.ModifierFlags) {
        if let change = editLine(&filesLine, event: event, key: key) {
            if change == .text {
                filesName = filesLine.text.isEmpty ? nil : filesLine.text
                Task { await loadFiles(reset: true) }
            }
            return
        }
        // Return closes the line and keeps the filter (its pastille says
        // so); the action of the line is `contact_filter.close`.
        if action == .contactFilterClose || event.keyCode == KeyCode.returnKey {
            overlay = .none
            return
        }
        if let action, perform(action) { return }
        if event.keyCode == KeyCode.escape {
            overlay = .none
            filesName = nil
            Task { await loadFiles(reset: true) }
        } else {
            guard !mods.contains(.control), !mods.contains(.command), let text = event.characters,
                  LineEdit.isTypable(text) else { return }
            filesLine.insert(text)
            filesName = filesLine.text.isEmpty ? nil : filesLine.text
            Task { await loadFiles(reset: true) }
        }
    }

    /// The attributes the open selector edits: those of the mail list, or
    /// the Files screen's frozen copy — what changes on Files does not
    /// touch the list (`fichiers.md`, section 2).
    var editedAttributes: ThreadFilter {
        get { screen == .files ? filesAttributes : model.attributes }
        set {
            if screen == .files { filesAttributes = newValue } else { model.attributes = newValue }
        }
    }

    /// Applies `change` to the attributes of the current screen, and reloads
    /// what it narrows: the mail list, or the Files screen.
    func editAttributes(_ change: (inout ThreadFilter) -> Void) {
        if screen == .files {
            change(&filesAttributes)
            filesIndex = 0
            filesMarked = []
            Task { await loadFiles(reset: true) }
        } else {
            change(&model.attributes) // its didSet reloads the list
        }
    }
}

/// How the width beside the reader is shared between the Files list and
/// the reader (`fichiers.md`, section 8): pure functions, tested on their
/// own (`FilesScreenTests`).
///
/// The Files list keeps a width of its own, apart from the mail list's
/// (`InterfaceController.listFraction`): its six columns want more room
/// than a list of mails in three lines, and dragging the separator on one
/// screen must not move it on the other.
enum FilesSplit {
    /// Where the width is remembered (`AppDefaults.store`), next to
    /// `geek.listFraction`.
    static let fractionKey = "geek.filesListFraction"
    /// Two thirds of the window for the list, one for the mail, until the
    /// user drags the separator: the files are what one came for, the mail
    /// only shows where one comes from. Also the width `v` `r` puts back
    /// (`view.reset_columns_width`).
    static let standardFraction = 2.0 / 3.0
    /// The narrowest list: what its columns need (`FilesLayout.smallest`)
    /// plus the rows' padding. A narrower list would clip Size, Type and
    /// the row icons (section 4, « Largeur »).
    static let listMinimum = FilesLayout.smallest + 20
    /// The narrowest reader, as beside the mail list (`MailColumns`).
    static let readerMinimum: CGFloat = 260

    /// Width of the list in a window `total` points wide. The list's
    /// minimum wins over the reader's when the window cannot hold both.
    static func listWidth(total: CGFloat, fraction: Double) -> CGFloat {
        max(listMinimum, min(total - readerMinimum, total * CGFloat(fraction)))
    }

    /// The fraction a drag of the separator to `x` (from the left edge of
    /// the columns) gives: the width it would draw, so that a drag past a
    /// limit stores the limit, not a width that would come back when the
    /// window gets wider.
    static func fraction(dragTo x: CGFloat, total: CGFloat) -> Double {
        guard total > 0 else { return standardFraction }
        let width = max(listMinimum, min(total - readerMinimum, x))
        return Double(width / total)
    }
}

/// The Files screen laid out in columns: the list alone in one column; with
/// two or three, the reading column beside it shows the message that
/// carries the file of the current row (`fichiers.md`, section 8). The
/// separator between them can be dragged, as beside the mail list.
struct FilesColumns: View {
    @Environment(AppModel.self) private var model
    let controller: InterfaceController

    var body: some View {
        GeometryReader { geo in
            if controller.columns > 1 {
                let listWidth = FilesSplit.listWidth(total: geo.size.width, fraction: controller.filesListFraction)
                HStack(spacing: 0) {
                    FilesScreen(controller: controller).frame(width: listWidth).clipped()
                    Look.separator.frame(width: 1)
                        // A wider invisible zone makes the line easy to
                        // grab, with the resize cursor over it.
                        .overlay(Color.clear.frame(width: 7).contentShape(Rectangle())
                            .onHover { inside in
                                if inside { NSCursor.resizeLeftRight.push() } else { NSCursor.pop() }
                            }
                            .uiTarget("split-files"))
                        .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .named("files-columns")).onChanged { g in
                            controller.filesListFraction = FilesSplit.fraction(dragTo: g.location.x, total: geo.size.width)
                        })
                    ReaderColumn(controller: controller)
                }
            } else {
                FilesScreen(controller: controller)
            }
        }
        // The drag is measured from the left edge of the columns, whatever
        // the view under the pointer.
        .coordinateSpace(name: "files-columns")
    }
}

extension InterfaceController {
    /// The chain of keys the help lists, for the screen on: the Files
    /// screen gets its own group ("Files", `fichiers.md`, section 7).
    var helpChain: [KeyContext] {
        switch screen {
        case .files: return [.files, .screen, .normal, .everywhere]
        default: return quarantineListed ? [.quarantine, .mail, .normal, .everywhere] : [.mail, .normal, .everywhere]
        }
    }
}
