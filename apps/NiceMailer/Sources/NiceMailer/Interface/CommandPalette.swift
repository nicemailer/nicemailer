import Foundation

// The unified command palette (`⌘K`, `picker.commands`, `raccourcis.md`):
// every action that applies to the mail currently shown (reading) or to the
// draft currently written (composing), never account/folder navigation nor
// window-level display settings.
//
// Hierarchy and search:
// - With an empty query, level 1 shows concise, titled groups (Reply, Sort,
//   Status & organization, Mail display, Content & sender, AI in reading;
//   Send & draft, Headers & attachments, Format & paste, AI in composing),
//   with each row's live keyboard shortcut from `keymap.toml` aligned on
//   the right. Multi-choice families (`Move`, `Save`, `Sender`, `AI`, and
//   compose sub-choices) appear as a single row with a chevron (`›`) that
//   refreshes the palette with its sub-level; Escape steps back one level.
// - Specialized pickers that carry their own layout or free-text creation
//   (`Tags`, `Groups`, `Private title`, `Links & attachments`) hand off to
//   their dedicated picker panel.
// - As soon as the user types, the palette flattens and searches across all
//   deeper command levels (e.g. typing "pdf" finds "Save · As PDF", typing
//   "french" finds "AI · Translate · Into French"), ranked by `PickerMatch`.

/// One level in the navigation stack of the unified command palette (`⌘K`).
///
/// Swift note: an `enum` with associated values lets `.aiVariants` carry the
/// prompt whose variants are being listed while keeping `Equatable` synthesis.
enum CommandPaletteLevel: Equatable {
    case root
    case move
    case save
    case sender
    case ai
    case aiVariants(AIPromptView)
    case composeSendThen
    case composeFiling
    case composeFrom
    case composeRemoveAttachment
}

/// Pure formatting helpers for the unified command palette, unit-tested on
/// their own (`CommandPaletteTests`).
enum CommandPalette {
    /// Breadcrumb title shown at the left of the palette header: `"Actions"`
    /// at root, `"Actions › Save"`, `"Actions › AI › Translate"` deeper down.
    static func title(for level: CommandPaletteLevel) -> String {
        let root = L("Actions")
        switch level {
        case .root: return root
        case .move: return "\(root) › \(L("Move"))"
        case .save: return "\(root) › \(L("Save"))"
        case .sender: return "\(root) › \(L("Sender"))"
        case .ai: return "\(root) › \(L("AI"))"
        case .aiVariants(let prompt): return "\(root) › \(L("AI")) › \(prompt.label)"
        case .composeSendThen: return "\(root) › \(L("Send then…"))"
        case .composeFiling: return "\(root) › \(L("Filing"))"
        case .composeFrom: return "\(root) › \(L("Send from"))"
        case .composeRemoveAttachment: return "\(root) › \(L("Remove attachment"))"
        }
    }

    /// Joins a prefix key (`m`, `s`) and a menu row key (`t`, `p`) into a
    /// two-key shortcut reminder (`"m t"`, `"s p"`). Returns `nil` when
    /// either key is absent so an unbound menu never shows a half-shortcut.
    static func chordSequence(prefix: String, key: String) -> String? {
        guard !prefix.isEmpty, !key.isEmpty else { return nil }
        return "\(prefix) \(key)"
    }
}

extension InterfaceController {
    /// The level currently shown inside the command palette.
    var commandPaletteLevel: CommandPaletteLevel {
        commandPalettePath.last ?? .root
    }

    /// Opens the unified command palette (`⌘K`), or closes it when it is
    /// already open (toggle). Only runs on the mail screen, on the current
    /// mail or the draft being written.
    func openCommandPalette() {
        if overlay == .picker(.commands) {
            closeCommandPalette()
            return
        }
        guard screen == .mail, activeChoice == nil, model.aiRun == nil else { return }
        let composing = model.composer != nil
        if !composing, model.openThread == nil, model.selectedThread == nil {
            model.flash = L("No mail")
            return
        }
        // In compose, capture the current text selection right away (as `⌃I`
        // does) so AI prompts run on the selected passage if there is one.
        let passage: NSRange? = composing
            ? model.editorState.textRange.flatMap { $0.end > $0.start ? NSRange(location: $0.start, length: $0.end - $0.start) : nil }
            : nil
        model.aiPassage = passage
        commandPalettePath = [.root]
        aiPrompts = []
        aiAttachments = []
        aiVariantsOf = nil
        openPicker(.commands)
        loadCommandPaletteAI(composing: composing, passage: passage)
    }

    /// Closes the command palette and resets its navigation stack.
    func closeCommandPalette() {
        commandPalettePath = [.root]
        if overlay == .picker(.commands) { overlay = .none }
    }

    /// Steps into a sub-level of the command palette, clearing the search
    /// line so the sub-level opens cleanly on its first row.
    func pushCommandLevel(_ level: CommandPaletteLevel) {
        commandPalettePath.append(level)
        pickerQuery = ""
        pickerIndex = 0
        overlay = .picker(.commands)
    }

    /// Steps back one level on Escape; returns `false` at root so the caller
    /// closes the palette.
    func popCommandLevel() -> Bool {
        guard commandPalettePath.count > 1 else { return false }
        commandPalettePath.removeLast()
        pickerQuery = ""
        pickerIndex = 0
        return true
    }

    /// Loads the AI prompts available for the current mail or draft in the
    /// background, without flashing an error when the AI is turned off: the
    /// palette opens immediately and adds the AI group as soon as the core
    /// answers (typically a couple of milliseconds over the local socket).
    private func loadCommandPaletteAI(composing: Bool, passage: NSRange?) {
        commandPaletteRequest += 1
        let request = commandPaletteRequest
        let screenName = passage != nil ? "compose-selection" : Self.aiScreen(compose: composing, marked: model.marked.count)
        let folder = composing ? nil : model.currentRole
        let thread = Self.aiThread(marked: model.marked, open: model.openThread?.id, cursor: model.selectedThreadId)
        let files = !composing && screenName == "mail" && thread != nil && thread == model.openThread?.id
            ? AI.readableAttachments(model.openThread?.messages ?? []) : []
        Task {
            guard var prompts = await model.aiPrompts(screen: screenName, folder: folder, silent: true) else { return }
            if !files.isEmpty, let more = await model.aiPrompts(screen: "attachment", folder: folder, silent: true) {
                prompts += more
            }
            // Drop stale answers if the palette was closed or reopened meanwhile.
            guard commandPaletteRequest == request, overlay == .picker(.commands) else { return }
            keepingCommandHighlight {
                aiAttachments = files
                aiPrompts = prompts
            }
        }
    }

    /// Runs `update`, which changes the rows of the palette, and keeps the
    /// highlight on the same row. The AI rows arrive after the palette has
    /// opened: once something is typed they are ranked among the others by
    /// `PickerMatch`, and may land above the highlighted row. Kept by index,
    /// Return would then run a command the user never saw highlighted
    /// (e.g. "AI · Translate…" instead of "Move · Trash"). Kept by label,
    /// it runs the row the user was looking at; a row that is gone falls
    /// back to the first one.
    ///
    /// Swift note: `update` is a non-escaping closure: it runs before this
    /// function returns, so it may touch `self` without `[weak self]`.
    func keepingCommandHighlight(_ update: () -> Void) {
        let before = pickerEntries(.commands)
        let kept = before.indices.contains(pickerIndex) ? before[pickerIndex].label : nil
        update()
        guard let kept else { return }
        pickerIndex = pickerEntries(.commands).firstIndex { $0.label == kept } ?? 0
    }

    /// Hint shown in the input line of the command palette while nothing is typed.
    func commandPaletteHint() -> String {
        let ok = keymap.mention(.pickerChoose, in: Keymap.pickerChain)
        switch commandPaletteLevel {
        case .root:
            return L("type to filter · %@ run · esc close", ok)
        case .save:
            let alt = keymap.mention(.pickerChooseAlt, in: Keymap.pickerChain)
            return L("type to filter · %@ save · %@ save and open · esc back", ok, alt)
        default:
            return L("type to filter · %@ choose · esc back", ok)
        }
    }

    /// All candidate entries for the active command palette level, before
    /// `PickerMatch.filter` ranks them against `pickerQuery`.
    func commandPaletteEntries() -> [Entry] {
        let searching = !pickerQuery.trimmingCharacters(in: .whitespaces).isEmpty
        if model.composer != nil {
            return composeCommandPaletteEntries(level: commandPaletteLevel, includeChildren: searching)
        }
        return readingCommandPaletteEntries(level: commandPaletteLevel, includeChildren: searching)
    }

    // MARK: - Reading palette

    private func readingCommandPaletteEntries(level: CommandPaletteLevel, includeChildren: Bool) -> [Entry] {
        switch level {
        case .root:
            var out = readingRootEntries()
            if includeChildren { out += readingSearchChildren() }
            return out
        case .move:
            return readingMoveEntries()
        case .save:
            return readingSaveEntries()
        case .sender:
            return readingSenderEntries()
        case .ai:
            return commandAIEntries(includeVariants: includeChildren)
        case .aiVariants(let prompt):
            return commandAIVariantEntries(for: prompt)
        default:
            return []
        }
    }

    /// Level 1 of the reading command palette, grouped into titled blocks.
    private func readingRootEntries() -> [Entry] {
        let inQuarantine = quarantineListed
        let shown = commandMailShown
        let inDrafts = model.currentRole == "drafts"
        let targets = currentMoveTargets
        let moveSub = readingMoveEntries()
        var out: [Entry] = []

        // 1. Reply (or Draft when in Drafts); hidden in Quarantine, and
        // without a mail shown (`commandMailShown`).
        if !inQuarantine, shown {
            if inDrafts {
                appendSection(L("Draft"), to: &out, entries: [
                    commandEntry(L("Edit the draft"), icon: "pencil", shortcut: optMailKey(.mailOpen)) { [weak self] in
                        self?.startReply()
                    },
                ])
            } else {
                appendSection(L("Reply"), to: &out, entries: [
                    commandEntry(L("Reply to all"), icon: "arrowshape.turn.up.left.2", shortcut: optMailKey(.composeReplyAll)) { [weak self] in
                        self?.startReply()
                    },
                    commandEntry(L("Reply to sender"), icon: "arrowshape.turn.up.left", shortcut: optMailKey(.composeReplySender)) { [weak self] in
                        self?.startReply(kind: .replySender)
                    },
                    commandEntry(L("Forward"), icon: "arrowshape.turn.up.right", shortcut: optMailKey(.composeForward)) { [weak self] in
                        self?.startReply(kind: .forward)
                    },
                ])
            }
        }

        // 2. Sort (archive, move submenu, delete, AI suggestion).
        var sortEntries: [Entry] = []
        if !inQuarantine, !inDrafts, targets.contains("archive") {
            sortEntries.append(commandEntry(L("Archive"), icon: "archivebox", shortcut: optMailKey(.mailArchive)) { [weak self] in
                self?.model.moveTargets(to: "archive")
            })
        }
        if !moveSub.isEmpty, !(inDrafts && moveSub.count == 1 && targets == ["deleted"]) {
            sortEntries.append(commandEntry(L("Move"), icon: "arrowshape.turn.up.right",
                                            shortcut: inQuarantine ? nil : optMailKey(.menuMove),
                                            hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.move)
            })
        }
        if targets.contains("deleted") {
            let deleteKey = inQuarantine ? optMailKey(.moveDeleted) : optMailKey(.mailDelete)
            sortEntries.append(commandEntry(L("Delete"), icon: "trash", shortcut: deleteKey) { [weak self] in
                self?.model.moveTargets(to: "deleted")
            })
        }
        if let suggestion = model.selectedSuggestion {
            let folderName = model.folderNames.name(suggestion.target)
            sortEntries.append(commandEntry(L("Accept AI suggestion: %@", folderName), icon: "sparkles",
                                            shortcut: optMailKey(.mailOpen), keywords: [folderName, L("AI")]) { [weak self] in
                _ = self?.model.acceptSuggestion()
            })
        }
        appendSection(L("Sort"), to: &out, entries: sortEntries)

        // 3. Status & organization (read/unread, flag, tags, groups, private title, unsubscribe).
        var statusEntries: [Entry] = []
        if !inQuarantine {
            let hasUnread = model.targetThreads.contains { $0.unreadCount > 0 }
            statusEntries.append(commandEntry(hasUnread ? L("Mark as read") : L("Mark as unread"),
                                              icon: hasUnread ? "envelope.open" : "envelope.badge",
                                              shortcut: optMailKey(.mailToggleSeen),
                                              keywords: [L("Mark as read"), L("Mark as unread")]) { [weak self] in
                self?.model.toggleSeenTargets()
            })
        }
        let willFlag = model.targetThreads.contains { !$0.isFlagged }
        statusEntries.append(commandEntry(willFlag ? L("Add flag") : L("Remove flag"),
                                          icon: willFlag ? "flag" : "flag.slash",
                                          shortcut: optMailKey(.mailToggleFlag),
                                          keywords: [L("Add flag"), L("Remove flag"), L("flag")]) { [weak self] in
            self?.model.toggleFlagTargets()
        })
        if !inQuarantine {
            statusEntries.append(commandEntry(L("Tags"), icon: "tag", shortcut: optMailKey(.pickerTag), hasSubmenu: true) { [weak self] in
                self?.openPicker(.tag)
            })
            statusEntries.append(commandEntry(L("Groups"), icon: "person.2", shortcut: optMailKey(.pickerGroup), hasSubmenu: true) { [weak self] in
                self?.openPicker(.group)
            })
        }
        if model.marked.isEmpty {
            statusEntries.append(commandEntry(L("Private title"), icon: "pencil.line", shortcut: optMailKey(.mailRename), hasSubmenu: true) { [weak self] in
                self?.openRetitle()
            })
        }
        if let offer = model.unsubscribeOffer, offer.senderUnsubscribedAt == nil {
            statusEntries.append(commandEntry(L("Unsubscribe"), icon: "xmark.circle", shortcut: optMailKey(.mailUnsubscribe)) { [weak self] in
                self?.model.unsubscribe()
            })
        }
        appendSection(L("Status & organization"), to: &out, entries: statusEntries)

        // 4. Mail display (only the mail shown, never window columns/sort/theme).
        var displayEntries: [Entry] = []
        if shown, model.latestReceived?.bodyHtml != nil {
            let isText = model.bodyFormat == "text"
            displayEntries.append(commandEntry(isText ? L("Show as HTML") : L("Show as text"),
                                               icon: isText ? "doc.richtext" : "doc.plaintext",
                                               shortcut: optMailKey(.viewToggleHtml),
                                               keywords: ["html", "text", L("Show as HTML"), L("Show as text")]) { [weak self] in
                self?.model.toggleBodyFormat()
            })
        }
        if shown, model.imagesOffered, !RemoteImages.blockedRoles.contains(model.latestReceived?.folderRole ?? "") {
            let showingImages = model.bodyFormat == "images"
            displayEntries.append(commandEntry(showingImages ? L("Hide images") : L("Show images"),
                                               icon: "photo",
                                               shortcut: optMailKey(.viewToggleRemoteImages),
                                               keywords: ["images", L("Show images"), L("Hide images")]) { [weak self] in
                if self?.model.toggleRemoteImages() == "images" { self?.unfoldImageMessages() }
            })
        }
        if shown {
            let showingAll = readerState.showAll
            displayEntries.append(commandEntry(showingAll ? L("Simplified view") : L("Show full conversation"),
                                               icon: "text.alignleft",
                                               shortcut: optMailKey(.readerToggleAll),
                                               keywords: [L("Show full conversation"), L("Simplified view")]) { [weak self] in
                self?.toggleShowAll()
            })
        }
        appendSection(L("Mail display"), to: &out, entries: displayEntries)

        // 5. Content & sender (links/attachments picker, save submenu, sender submenu).
        var contentEntries: [Entry] = []
        if shown {
            contentEntries.append(commandEntry(L("Links & attachments"), icon: "link", shortcut: optMailKey(.pickerLinks), hasSubmenu: true) { [weak self] in
                self?.openPicker(.links)
            })
        }
        if !inQuarantine {
            contentEntries.append(commandEntry(L("Save"), icon: "square.and.arrow.down", shortcut: optMailKey(.menuSave), hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.save)
            })
        }
        if hasActiveSender {
            contentEntries.append(commandEntry(L("Sender"), icon: "person.crop.circle", hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.sender)
            })
        }
        appendSection(L("Content & sender"), to: &out, entries: contentEntries)

        // 6. AI (shown only when the core returned prompts for this context).
        if !aiPrompts.isEmpty {
            appendSection(L("AI"), to: &out, entries: [
                commandEntry(L("AI"), icon: "sparkles", shortcut: optMailKey(.aiMenu), hasSubmenu: true) { [weak self] in
                    self?.pushCommandLevel(.ai)
                },
            ])
        }

        return out
    }

    /// Flattened sub-level entries included when the user types at level 1
    /// in reading mode so typing "pdf", "todo" or "translate" finds them directly.
    private func readingSearchChildren() -> [Entry] {
        var out: [Entry] = []
        let inQuarantine = quarantineListed
        let inDrafts = model.currentRole == "drafts"
        let moveSub = readingMoveEntries()
        if !moveSub.isEmpty, !(inDrafts && moveSub.count == 1 && currentMoveTargets == ["deleted"]) {
            out += flatten(moveSub, under: L("Move"))
        }
        if !inQuarantine {
            out += flatten(readingSaveEntries(), under: L("Save"))
        }
        if hasActiveSender {
            out += flatten(readingSenderEntries(), under: L("Sender"))
        }
        if !aiPrompts.isEmpty {
            out += flatten(commandAIEntries(includeVariants: true, includeSubmenuRows: false), under: L("AI"))
        }
        return out
    }

    private var currentMoveTargets: [String] {
        let folderId = model.selectedThread?.folderId ?? model.selectedFolderId
        return model.folders.first { $0.id == folderId }?.moveTargets ?? []
    }

    /// Whether the open thread is the one under the cursor. Reply, Forward,
    /// the display rows, Links & attachments and Sender act on the open
    /// thread (`model.openThread`, `readerState`), while the other rows act
    /// on the selection (`model.targetThreads`). Right after `j`/`k` the
    /// cursor's thread is still loading, and a `get_thread` that fails
    /// keeps the previous one: those rows would then answer a mail the
    /// user is no longer on, so they are left out until it is shown.
    private var commandMailShown: Bool {
        guard let open = model.openThread else { return false }
        return open.id == model.selectedThreadId
    }

    private var hasActiveSender: Bool {
        guard commandMailShown else { return false }
        guard let addr = senderMessage?.fromAddr else { return false }
        return !addr.isEmpty
    }

    private func readingMoveEntries() -> [Entry] {
        let prefix = quarantineListed ? "" : keymap.label(.menuMove, in: mailChain)
        return menuEntries(.move).map { e in
            let shortcut: String? = quarantineListed
                ? (e.key.isEmpty ? nil : e.key)
                : CommandPalette.chordSequence(prefix: prefix, key: e.key)
            return Entry(key: "", label: e.label, disabled: e.disabled, shortcut: shortcut,
                         icon: "folder", keywords: [e.label], action: e.action)
        }
    }

    private func readingSaveEntries() -> [Entry] {
        let prefix = keymap.label(.menuSave, in: mailChain)
        let alt = keymap.mention(.pickerChooseAlt, in: Keymap.pickerChain)
        return menuEntries(.save).map { e in
            let detail = e.commandAction != nil ? L("%@: and open", alt) : nil
            return Entry(key: "", label: e.label, disabled: e.disabled,
                         shortcut: CommandPalette.chordSequence(prefix: prefix, key: e.key),
                         detail: detail, detailStyle: .info, icon: "square.and.arrow.down",
                         commandAction: e.commandAction, keywords: [e.label], action: e.action)
        }
    }

    private func readingSenderEntries() -> [Entry] {
        [
            commandEntry(L("Open or create card in Contacts"), icon: "person.crop.rectangle", shortcut: optMailKey(.senderCard)) { [weak self] in
                Task { await self?.openOrCreateCard() }
            },
            commandEntry(L("Copy sender's address"), icon: "doc.on.doc", shortcut: optMailKey(.senderCopy)) { [weak self] in
                self?.copySenderAddress()
            },
            commandEntry(L("Show all mails from sender"), icon: "envelope", shortcut: optMailKey(.senderMails)) { [weak self] in
                Task { await self?.listSenderMails() }
            },
        ]
    }

    // MARK: - Compose palette

    private func composeCommandPaletteEntries(level: CommandPaletteLevel, includeChildren: Bool) -> [Entry] {
        switch level {
        case .root:
            var out = composeRootEntries()
            if includeChildren { out += composeSearchChildren() }
            return out
        case .composeSendThen:
            return composeSendThenEntries()
        case .composeFiling:
            return composeFilingEntries()
        case .composeFrom:
            return composeFromEntries()
        case .composeRemoveAttachment:
            return composeRemoveAttachmentEntries()
        case .ai:
            return commandAIEntries(includeVariants: includeChildren)
        case .aiVariants(let prompt):
            return commandAIVariantEntries(for: prompt)
        default:
            return []
        }
    }

    /// Level 1 of the compose command palette: mail & AI actions only (no
    /// HTML formatting controls).
    private func composeRootEntries() -> [Entry] {
        guard let c = model.composer else { return [] }
        var out: [Entry] = []

        // 1. Send & draft
        var sendEntries: [Entry] = [
            commandEntry(L("Send the mail"), icon: "paperplane", shortcut: optComposeKey(.composeSend)) { [weak self] in
                self?.runComposeCommand(.send)
            },
        ]
        if Compose.offersFiling(c.draft) {
            sendEntries.append(commandEntry(L("Send then…"), icon: "tray.and.arrow.down",
                                            shortcut: optComposeKey(.composeFileAndSend), hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.composeSendThen)
            })
        }
        sendEntries.append(commandEntry(L("Keep in Drafts"), icon: "arrow.uturn.backward",
                                        shortcut: KeyChord.display("esc")) { [weak self] in
            self?.runComposeCommand(.keep)
        })
        sendEntries.append(commandEntry(L("Abandon draft"), icon: "trash", shortcut: optComposeKey(.composeAbandon)) { [weak self] in
            self?.runComposeCommand(.abandon)
        })
        appendSection(L("Send & draft"), to: &out, entries: sendEntries)

        // 2. Headers & attachments
        var headerEntries: [Entry] = [
            commandEntry(L("Attach files"), icon: "paperclip", shortcut: optComposeKey(.composeAttach)) { [weak self] in
                self?.runComposeCommand(.attach)
            },
        ]
        if !c.attachments.isEmpty {
            headerEntries.append(commandEntry(L("Remove attachment"), icon: "minus.circle", hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.composeRemoveAttachment)
            })
        }
        if model.canChooseSender {
            headerEntries.append(commandEntry(L("Send from"), icon: "person.crop.circle",
                                              shortcut: optComposeKey(.composeFrom), hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.composeFrom)
            })
        }
        if Compose.offersFiling(c.draft) {
            headerEntries.append(commandEntry(L("Filing"), icon: "folder",
                                              shortcut: optComposeKey(.composeFiling), hasSubmenu: true) { [weak self] in
                self?.pushCommandLevel(.composeFiling)
            })
        }
        if !c.showsBcc {
            headerEntries.append(commandEntry(L("Show Bcc"), icon: "eye", shortcut: optComposeKey(.composeBcc),
                                              keywords: ["bcc", "cci", L("Show Bcc")]) { [weak self] in
                self?.focusCompose(.bcc)
            })
        } else if c.canHideBcc {
            headerEntries.append(commandEntry(L("Hide Bcc"), icon: "eye.slash",
                                              keywords: ["bcc", "cci", L("Hide Bcc")]) { [weak self] in
                self?.toggleBcc()
            })
        }
        appendSection(L("Headers & attachments"), to: &out, entries: headerEntries)

        // 3. Format & paste
        let isPlain = c.format == .text
        var formatEntries: [Entry] = [
            commandEntry(isPlain ? L("Switch to formatted text") : L("Switch to text only"),
                         icon: "textformat", shortcut: optComposeKey(.composeTogglePlain),
                         keywords: ["html", "text", L("Switch to formatted text"), L("Switch to text only")]) { [weak self] in
                self?.runComposeCommand(.format)
            },
        ]
        if c.focus == .body {
            formatEntries.append(commandEntry(L("Paste without formatting"), icon: "doc.on.clipboard",
                                              shortcut: optComposeKey(.composePastePlain)) { [weak self] in
                _ = self?.pasteInBody(plain: true)
            })
        }
        appendSection(L("Format & paste"), to: &out, entries: formatEntries)

        // 4. AI
        if !aiPrompts.isEmpty {
            appendSection(L("AI"), to: &out, entries: [
                commandEntry(L("AI"), icon: "sparkles", shortcut: optComposeKey(.aiComposeMenu), hasSubmenu: true) { [weak self] in
                    self?.pushCommandLevel(.ai)
                },
            ])
        }

        return out
    }

    /// Flattened sub-level entries included when searching from level 1 in compose mode.
    private func composeSearchChildren() -> [Entry] {
        guard let c = model.composer else { return [] }
        var out: [Entry] = []
        if Compose.offersFiling(c.draft) {
            out += flatten(composeSendThenEntries(), under: L("Send then…"))
            out += flatten(composeFilingEntries(), under: L("Filing"))
        }
        if model.canChooseSender {
            out += flatten(composeFromEntries(), under: L("Send from"))
        }
        if !c.attachments.isEmpty {
            out += flatten(composeRemoveAttachmentEntries(), under: L("Remove attachment"))
        }
        if !aiPrompts.isEmpty {
            out += flatten(commandAIEntries(includeVariants: true, includeSubmenuRows: false), under: L("AI"))
        }
        return out
    }

    private func composeSendThenEntries() -> [Entry] {
        guard let c = model.composer else { return [] }
        return filingChoices(c.draft, chosen: c.headers.afterSend).map { choice in
            Entry(key: "", label: choice.label, detail: choice.current ? "•" : nil, detailStyle: .info,
                  icon: "tray.and.arrow.down", keywords: [choice.label]) { [model] in
                Task { await model.sendComposer(afterSend: choice.afterSend) }
            }
        }
    }

    private func composeFilingEntries() -> [Entry] {
        guard let c = model.composer else { return [] }
        return filingChoices(c.draft, chosen: c.headers.afterSend).map { choice in
            Entry(key: "", label: choice.label, detail: choice.current ? "•" : nil, detailStyle: .info,
                  icon: "folder", keywords: [choice.label]) { [model] in
                model.chooseFiling(choice.afterSend)
            }
        }
    }

    private func composeFromEntries() -> [Entry] {
        guard let h = model.composer?.headers else { return [] }
        return Compose.senderChoices(model.senders, current: h).map { choice in
            Entry(key: "", label: choice.label, detail: choice.current ? "•" : nil, detailStyle: .info,
                  icon: "person.crop.circle", keywords: [choice.label, choice.sender.addr, choice.sender.account]) { [model] in
                model.chooseSender(choice.sender)
            }
        }
    }

    private func composeRemoveAttachmentEntries() -> [Entry] {
        guard let c = model.composer else { return [] }
        return c.attachments.map { a in
            let label = Compose.attachmentLabel(a)
            return Entry(key: "", label: label, icon: "paperclip", keywords: [a.filename, label]) { [model] in
                Task { await model.removeAttachment(a.id) }
            }
        }
    }

    // MARK: - AI sub-level inside the command palette

    /// Prompts for the `.ai` sub-level of the command palette. When
    /// `includeVariants` is true (search active), each variant is also listed
    /// directly as `"Prompt · Variant"`.
    private func commandAIEntries(includeVariants: Bool, includeSubmenuRows: Bool = true) -> [Entry] {
        aiPrompts.flatMap { p -> [Entry] in
            let notYet = p.available ? nil : L("not yet")
            if p.scope == "attachment" {
                return aiAttachments.map { pair in
                    let a = pair.file
                    let name = AttachmentDisplay.name(a)
                    return Entry(key: "", label: "\(p.label) · \(name)", disabled: !p.available,
                                 detail: notYet, detailStyle: .info,
                                 icon: AttachmentDisplay.symbol(mimeType: a.mimeType, filename: a.filename),
                                 keywords: [p.key, p.label, name]) { [weak self] in
                        self?.chooseAttachmentAI(p, pair.file, message: pair.message)
                    }
                }
            }
            guard !p.variants.isEmpty else {
                return [Entry(key: "", label: p.label, disabled: !p.available, detail: notYet, detailStyle: .info,
                              icon: "sparkles", keywords: [p.key, p.label]) { [weak self] in
                    self?.chooseAI(p, variant: nil)
                }]
            }
            let submenu = Entry(key: "", label: p.label, disabled: !p.available, hasSubmenu: true,
                                detail: notYet, detailStyle: .info, icon: "sparkles",
                                keywords: [p.key, p.label]) { [weak self] in
                guard p.available else {
                    self?.model.flash = L("Not available yet: %@", p.label)
                    return
                }
                self?.pushCommandLevel(.aiVariants(p))
            }
            guard includeVariants else { return [submenu] }
            let variants = p.variants.map { v in
                Entry(key: "", label: AI.title(p, variant: v), disabled: !p.available,
                      detail: notYet, detailStyle: .info, icon: "sparkles",
                      keywords: [p.key + v.key, p.label, v.label]) { [weak self] in
                    self?.chooseAI(p, variant: v)
                }
            }
            return includeSubmenuRows ? [submenu] + variants : variants
        }
    }

    private func commandAIVariantEntries(for prompt: AIPromptView) -> [Entry] {
        prompt.variants.map { v in
            Entry(key: "", label: v.label, icon: "sparkles", keywords: [v.key, v.label]) { [weak self] in
                self?.chooseAI(prompt, variant: v)
            }
        }
    }

    // MARK: - Helpers

    /// Appends a non-empty group of entries, tagging the first one with
    /// `section` so `PickerPopup` draws a subtle divider and title above it.
    private func appendSection(_ title: String, to out: inout [Entry], entries: [Entry]) {
        guard !entries.isEmpty else { return }
        var group = entries
        group[0].section = title
        out += group
    }

    /// Prefixes child entries with `"Parent · "` for cross-level search while
    /// keeping the child's own label in `keywords` so typing `"pdf"` or
    /// `"todo"` ranks as a keyword prefix match.
    private func flatten(_ entries: [Entry], under parent: String) -> [Entry] {
        entries.map { e in
            var copy = e
            copy.section = nil
            copy.gapBefore = false
            copy.keywords = [e.label, parent] + e.keywords
            copy.label = "\(parent) · \(e.label)"
            return copy
        }
    }

    private func commandEntry(_ label: String, icon: String? = nil, shortcut: String? = nil,
                              hasSubmenu: Bool = false, keywords: [String] = [],
                              action: @escaping @MainActor () -> Void) -> Entry {
        Entry(key: "", label: label, shortcut: shortcut, hasSubmenu: hasSubmenu,
              icon: icon, keywords: keywords, action: action)
    }

    private func optMailKey(_ action: KeyAction) -> String? {
        let k = keyLabel(action)
        return k.isEmpty ? nil : k
    }

    private func optComposeKey(_ action: KeyAction) -> String? {
        let k = keymap.label(action, in: Keymap.composeChain)
        return k.isEmpty ? nil : k
    }
}
