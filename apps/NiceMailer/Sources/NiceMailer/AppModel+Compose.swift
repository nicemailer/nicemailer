import Foundation
import UniformTypeIdentifiers

// The reply, seen from the model (`specifications/reponse.md`): `r` asks
// the core what to open (`prepare_draft`, which writes nothing, so that the
// screen never waits for the database while an import writes to it), the
// draft is written at the first pause (`create_draft`, `ensureWritten`),
// the text typed is saved after each pause (`update_draft`), ⌘↩ queues it
// (`send_draft`), `z` cancels it during the undo delay (`cancel_send`),
// and the core's events say how it ended (`DraftSent`, `SendFailed`,
// `SendPartial`).

/// Error codes of the core the reply screen tells apart (`nm_api::error_code`).
enum ComposeError {
    static let revisionConflict = 1012
    static let draftSending = 1013
    static let sendStarted = 1014
    static let cannotSend = 1015
    static let bodyPending = 1016
}

extension AppModel {
    /// `r`: a reply to all to the mail under the reader's cursor
    /// (`Compose.replyTarget`), or the reply already started to it; `R` to
    /// its sender alone, `f` a forward of it.
    func startReply(current: Int?, kind: DraftKind = .replyAll) async {
        guard composer == nil else { return }
        guard let client = core, let thread = openThread, let m = Compose.replyTarget(thread, current: current) else {
            flash = kind == .forward ? L("No mail to forward") : L("No mail to answer")
            return
        }
        let header = kind == .forward ? Compose.forwardHeader(m) : Compose.quoteHeader(m)
        let mark = flashCount
        do {
            // A proposal, or the draft already started: nothing is written
            // until the user writes something (`ensureWritten`).
            let r: CreateDraftResult = try await client.call(
                "prepare_draft", ["kind": kind.rawValue, "reply_to": m.id, "quote_header": header])
            if r.draft.state == "sending" {
                // Already on its way: `z` cancels it while it can.
                flash = L("This reply is being sent · z to cancel")
                return
            }
            if r.draft.state == "awaiting_confirmation" {
                // An AI agent asked to send it: the user decides in its
                // window, which shows it as it would leave.
                flash = L("An AI agent asked to send this reply: send or refuse it in its window")
                return
            }
            let opened = await openComposer(r.draft, kind: kind, quoteHeader: header)
            if let w = r.warning {
                sayOpening(w, for: opened, since: mark)
            } else if r.reused {
                sayOpening(r.draft.kind == "forward" ? L("Forward resumed") : L("Reply resumed"), for: opened, since: mark)
            } else {
                // The mail's account cannot send (an archive, no SMTP): the
                // core chose another; the user is told, and how to change it.
                sayOpening(Compose.otherSenderFlash(r.draft, senders: senders, keymap: keymap), for: opened, since: mark)
            }
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// The params of a new mail: from the account of the view (in the view
    /// of all accounts, the one of the mail selected; else the core's
    /// default).
    private var newMailParams: [String: Any] {
        var params: [String: Any] = ["kind": DraftKind.new.rawValue]
        let folder = threads.first { $0.id == selectedThreadId }?.folderId
        let selected = folders.first { $0.id == folder }?.accountId
        if let account = scopeAccountId ?? selected { params["account"] = account }
        return params
    }

    /// `c`: a new mail, from the account of the view (`newMailParams`).
    func startNewMail() async {
        guard composer == nil, let client = core else { return }
        let params = newMailParams
        let mark = flashCount
        do {
            let r: CreateDraftResult = try await client.call("prepare_draft", params)
            let opened = await openComposer(r.draft, kind: .new)
            sayOpening(nil, for: opened, since: mark)
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// A `mailto:` link (`MailtoLink`): clicked in another app, macOS gives
    /// it to NiceMailer when it is the default mail app (`onOpenURL`); or
    /// clicked in a mail, or an unsubscribe by mail (`openLink`, never sent
    /// to the system: it would come back here, or open another app). A new
    /// mail opens with what the link gives. Received before the core
    /// answered (the app launched by the link itself): opened once
    /// connected, as a deep link.
    func openMailto(_ url: URL) {
        guard let link = MailtoLink.parse(url) else { return }
        guard case .connected = status, core != nil else {
            pendingMailto = link
            return
        }
        Task { await startMail(from: link) }
    }

    /// The new mail of a `mailto:` link: proposed by the core with the
    /// link's text (`prepare_draft`, written only at the first pause, as a
    /// mail started with `c`), then its recipients read by the core as if
    /// typed (`commitRecipients`: what is not an address stays in its line,
    /// to be corrected), and its subject. The keys go to the text when the
    /// mail has a recipient, else to the To line. `saying`: the message of
    /// the status bar once open (the unsubscribe's).
    func startMail(from link: MailtoLink, saying: String? = nil) async {
        guard let client = core else { return }
        // One mail is written at a time: the one open is not replaced by a
        // link clicked in another app.
        guard composer == nil else {
            flash = L("Finish or close the mail being written, then click the link again")
            return
        }
        var params = newMailParams
        if !link.body.isEmpty { params["body"] = link.body }
        let mark = flashCount
        do {
            let r: CreateDraftResult = try await client.call("prepare_draft", params)
            let opened = await openComposer(r.draft, kind: .new)
            guard composer?.opened == opened else { return }
            onMailStarted?()
            var read = true
            for (field, text) in [(ComposeField.to, link.to), (.cc, link.cc), (.bcc, link.bcc)] where !text.isEmpty {
                if field == .bcc { composer?.showsBcc = true }
                read = await commitRecipients(text, to: field) && read
                guard composer?.opened == opened else { return }
            }
            if !link.subject.isEmpty {
                composer?.headers.subject = link.subject
                composer?.subjectLine = LineEdit(link.subject)
            }
            if read, composer?.headers.to.isEmpty == false {
                composer?.focus = .body
                editor?.focus()
            }
            composerChanged()
            // The fields left out are said: an `attach=` refused must not
            // pass unseen. A recipient that is not an address was said
            // already (`commitRecipients`), and stays said.
            if read, !link.ignored.isEmpty {
                sayOpening(L("Left out of the link: %@", link.ignored.joined(separator: ", ")), for: opened, since: flashCount)
            } else if read {
                sayOpening(saying, for: opened, since: mark)
            }
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// Opens the reply on a draft, with the addresses it can be sent from
    /// (`list_senders`: the accounts that can send may change with
    /// `accounts.toml`, so they are asked again each time). The reply opens
    /// even if the list does not come: only the account's key and ⌥⌘F
    /// miss it.
    ///
    /// Returns which opening it is (`Composer.opened`): the caller's message
    /// in the status bar is for it only, not for a screen the user already
    /// left while the senders came.
    @discardableResult
    func openComposer(_ draft: DraftView, kind: DraftKind? = nil, quoteHeader: String = "") async -> UUID {
        let c = Composer(draft: draft, kind: kind, quoteHeader: quoteHeader)
        composer = c
        editorState = EditorStateView()
        loadEditor(c)
        guard let client = core else { return c.opened }
        if let r: ListSendersResult = try? await client.call("list_senders", [:]) {
            senders = r.items
        }
        return c.opened
    }

    /// The message of the reply screen `opened`, once it is open: said only
    /// if the user is still on that screen and nothing newer was said
    /// since `mark` (`flashCount` when the opening began). Escape pressed
    /// while the senders came says "kept" or "nothing written": that must
    /// stay, not be replaced by the opening's message arriving late.
    func sayOpening(_ text: String?, for opened: UUID, since mark: Int) {
        guard composer?.opened == opened, flashCount == mark else { return }
        flash = text
    }

    /// ⌥⌘F, or a click on the line "From": the choice of the address to
    /// send from, when there is one to make.
    var canChooseSender: Bool { senders.count > 1 }

    /// An address of "Send from" chosen: the account that sends, and the
    /// From, saved with the next pause like the other headers. The core
    /// checks it again (`update_draft`).
    ///
    /// Saved at once, not after the pause of typing: the core answers with
    /// the change of signature (the new address's in place of the old
    /// one's), which the editor applies while the text is still the one
    /// saved (`applySignature`).
    func chooseSender(_ s: SenderView) {
        guard composer != nil else { return }
        composer?.headers.from = AddressView(addr: s.addr, name: s.name)
        composer?.headers.sendAccountId = s.accountId
        flash = L("Sending from %@", Compose.senderLabel(s))
        composeSaveTask?.cancel()
        Task {
            // The last keys typed first: the change is measured on them.
            _ = await takeEditorContent()
            await saveComposer()
        }
    }

    /// The signature of the new sender put in the editor (`update_draft`'s
    /// `signature`), as one step of its undo, like a change of the AI:
    /// only if the editor still holds the text that was saved (`sent`), or
    /// has not changed since the draft was loaded (a proposal shown
    /// formatted holds HTML while the model holds its text). Otherwise the
    /// user typed meanwhile, the offsets may no longer fall where the
    /// signature is, and it is left as it was rather than broken. The
    /// editor reports the new text, saved at the next pause.
    func applySignature(_ change: TextChange, sent: String, opened: UUID) async {
        guard composer?.opened == opened, let editor, let now = await editor.flush() else { return }
        guard composer?.opened == opened, now.revision == 0 || now.content == sent else { return }
        editor.replaceRange(start: change.start, end: change.end, text: change.text, keepCursor: true)
    }

    /// A filing chosen on the line "Filing" (`reponse.md`, section 8):
    /// saved with the headers at once, not after the pause of typing, so
    /// that the draft has it even if the reply is left right away. ⌘↩
    /// applies it; ⇧⌘↩ still chooses and sends in one go.
    func chooseFiling(_ afterSend: String) {
        guard composer != nil else { return }
        composer?.headers.afterSend = afterSend
        composeSaveTask?.cancel()
        Task { await saveComposer() }
    }

    /// Opens the draft in the editor. A proposal of the core (written as
    /// text) opens in the formatted mode when `compose.format` says so,
    /// converted by the editor (`edition.md`, section 3): it stays a text
    /// draft until the user changes something, so that a proposal left as
    /// it was is still written nowhere.
    func loadEditor(_ c: Composer) {
        ensureEditor()
        let formatted = !c.isWritten && c.format == .text && composeFormats.defaultFormat == "html"
        editor?.load(mode: formatted ? .html : c.format, content: c.body, fromText: formatted, cursor: 0, focus: c.focus == .body, formats: composeFormats)
    }

    /// The editor reported its content, after its pause (`changed`): saved
    /// now, the pause being the editor's.
    func editorChanged(_ e: EditorContent) {
        guard var c = composer else { return }
        c.body = e.content
        c.format = e.mode
        composer = c
        composeSaveTask?.cancel()
        Task { await saveComposer() }
    }

    /// The content as the editor holds it now, the last key typed included
    /// (`flush`), into the model. False when the editor did not answer:
    /// the caller then does not send or close on an older text.
    func takeEditorContent() async -> Bool {
        guard let editor else { return true }
        guard let e = await editor.flush() else { return false }
        // Nothing changed in the editor since the draft was loaded: the
        // model's text is the draft's. (A proposal shown formatted is still
        // a text draft: left as it was, it is written nowhere.)
        guard e.revision > 0, var c = composer else { return true }
        c.body = e.content
        c.format = e.mode
        composer = c
        return true
    }

    /// ⇧⌘T: text only ↔ formatted (`edition.md`, section 3). To formatted,
    /// the editor converts the text. To text only, the core makes the text
    /// of the HTML (`html_to_text`, the text part of the mail sent); if the
    /// draft has formatting that would be lost, a first ⇧⌘T only says so,
    /// and a second one within five seconds converts.
    func toggleComposeFormat() async {
        guard composer != nil, let editor else { return }
        guard await takeEditorContent(), let c = composer else {
            flash = L("The text could not be read: try again")
            return
        }
        switch c.format {
        case .text:
            formatLossArmed = nil
            editor.setMode(.html, content: c.body)
            flash = L("Formatted text · %@ for text only", keymap.mention(.composeTogglePlain, in: Keymap.composeChain))
            await rememberComposeFormat(.html)
        case .html:
            guard let client = core else { return }
            do {
                let r: HtmlToTextResult = try await client.call("html_to_text", ["html": c.body])
                if r.formatted, (formatLossArmed.map { Date().timeIntervalSince($0) > 5 } ?? true) {
                    formatLossArmed = Date()
                    flash = L("The formatting will be lost · %@ again to convert", keymap.mention(.composeTogglePlain, in: Keymap.composeChain))
                    return
                }
                formatLossArmed = nil
                guard composer?.opened == c.opened else { return }
                editor.setMode(.text, content: r.text)
                flash = L("Text only · %@ for formatted text", keymap.mention(.composeTogglePlain, in: Keymap.composeChain))
                await rememberComposeFormat(.text)
            } catch {
                flash = Self.composeErrorFlash(error)
            }
        }
    }

    /// A conversion by ⇧⌘T makes `mode` the mode of the next mails: written
    /// in `compose.format` of `config.toml` by the core
    /// (`config_set_compose_format`, `edition.md`, section 3). Whoever
    /// formats one mail almost always wants the next one formatted too, and
    /// a setting to find in a file is not discovered.
    ///
    /// Only a conversion made calls it: the first ⇧⌘T that warns of lost
    /// formatting changes nothing. Nothing is written when the mode is
    /// already the default (a draft opened in the other mode and switched
    /// back). The draft has changed mode either way: when the file cannot
    /// be written (refused as it is), the status bar says so, and the
    /// default stays what it was.
    func rememberComposeFormat(_ mode: ComposeFormat) async {
        guard let client = core, composeFormats.defaultFormat != mode.rawValue else { return }
        do {
            let formats: ComposeFormats = try await client.call("config_set_compose_format", ["format": mode.rawValue])
            composeFormats = formats
        } catch {
            flash = L("The next mails keep their mode: %@", Self.composeErrorFlash(error))
        }
    }

    /// ⌥⇧⌘V: the text of the pasteboard, without its formatting, in place
    /// of the selection ("Paste and Match Style" of the Mac).
    func pastePlain(_ text: String) {
        guard composer != nil, !text.isEmpty else { return }
        editor?.replaceSelection(text: text)
    }

    /// The text typed changed: saved after `Compose.saveDelay` without
    /// typing.
    func composerChanged() {
        composeSaveTask?.cancel()
        composeSaveTask = Task {
            try? await Task.sleep(for: Compose.saveDelay)
            guard !Task.isCancelled else { return }
            await saveComposer()
        }
    }

    /// Saves the text if it changed. One save at a time, in order: each
    /// sends the revision the previous one got back.
    func saveComposer() async {
        let previous = composeSaving
        let task = Task { @MainActor in
            await previous?.value
            await self.performSave()
        }
        composeSaving = task
        await task.value
    }

    private func performSave() async {
        guard composer?.isDirty == true else { return }
        // A proposal is written first, with the text typed: often all
        // there is to save.
        guard await ensureWritten() else { return }
        guard let client = core, let c = composer, c.isDirty else { return }
        // What is sent: the text and the headers as they are now. Typing
        // may go on during the call; what is typed meanwhile stays dirty
        // and goes with the next save.
        let text = c.body, format = c.format, headers = c.headers
        do {
            let r: UpdateDraftResult = try await client.call("update_draft", Compose.saveParams(c))
            // The user may have left, or started another reply, meanwhile.
            if composer?.opened == c.opened {
                composer?.revision = r.revision
                composer?.saved = text
                composer?.savedFormat = format
                composer?.savedHeaders = headers
                if let change = r.signature { await applySignature(change, sent: text, opened: c.opened) }
            }
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// Writes the draft if it is only proposed (`prepare_draft`): with
    /// `create_draft`, the text typed as its body. True when the draft is
    /// written (now or before), false when it could not be (the flash says
    /// why) or the user left meanwhile.
    ///
    /// Called before anything that needs the draft's id: a save, a file
    /// attached or removed, the sending. One writing at a time: a second
    /// caller waits for the one in progress, so that a new mail, which the
    /// core cannot recognize as "the same", is never written twice.
    func ensureWritten() async -> Bool {
        guard let c = composer else { return false }
        if c.isWritten { return true }
        if let writing = composeWriting { return await writing.value }
        let task = Task { @MainActor in await self.write(c) }
        composeWriting = task
        let ok = await task.value
        composeWriting = nil
        return ok
    }

    private func write(_ c: Composer) async -> Bool {
        guard let client = core else { return false }
        do {
            let r: CreateDraftResult = try await client.call("create_draft", Compose.createParams(c))
            guard composer?.opened == c.opened else { return false }
            composer?.written(r.draft)
            if let w = r.warning { flash = w }
            return true
        } catch {
            flash = Self.composeErrorFlash(error)
            return false
        }
    }

    /// Takes the text typed in the focused recipient line, not yet made
    /// addresses, and empties the line: synchronously, before the focus
    /// moves, so that the text is read for the line it was typed in.
    func takePendingLine() -> (field: ComposeField, text: String)? {
        guard var c = composer, c.focus.isRecipients else { return nil }
        let text = c.line.text.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return nil }
        c.line = LineEdit()
        c.suggestions = []
        c.suggestionIndex = nil
        composer = c
        return (c.focus, text)
    }

    /// Makes addresses of a text typed in a recipient line (Return, `,`,
    /// Tab, leaving the line, sending): the core reads it (`parse_addresses`,
    /// the same rules for every client). What is not an address goes back
    /// to its line, which takes the focus again, for the user to correct.
    /// Returns false when some text could not be read.
    @discardableResult
    func commitRecipients(_ text: String, to field: ComposeField) async -> Bool {
        guard let client = core, let opened = composer?.opened else { return true }
        do {
            let r: ParseAddressesResult = try await client.call("parse_addresses", ["text": text])
            guard composer?.opened == opened else { return true }
            let already = composer?.add(r.addresses, to: field) ?? []
            if !r.invalid.isEmpty {
                giveBack(r.invalid.joined(separator: ", "), to: field)
                flash = L("Not an address: %@", r.invalid.joined(separator: ", "))
            } else if let first = already.first {
                flash = L("Already a recipient: %@", first.addr)
            }
            composerChanged()
            return r.invalid.isEmpty
        } catch {
            giveBack(text, to: field)
            flash = Self.composeErrorFlash(error)
            return false
        }
    }

    /// A text that did not become addresses goes back to its line, before
    /// what was typed there since.
    private func giveBack(_ text: String, to field: ComposeField) {
        guard var c = composer else { return }
        let typed = c.focus == field ? c.line.text : ""
        c.focus = field
        c.line = LineEdit(typed.isEmpty ? text : text + ", " + typed)
        composer = c
    }

    /// The pending text of the focused recipient line made addresses now
    /// (before sending or leaving). False when some of it is not one.
    @discardableResult
    func commitRecipientLine() async -> Bool {
        guard let (field, text) = takePendingLine() else { return true }
        return await commitRecipients(text, to: field)
    }

    /// ⇧⌘A: the open panel, then the files chosen are attached.
    func chooseAttachments() async {
        guard composer != nil else { return }
        let urls = await chooseFiles()
        await attach(urls)
    }

    /// Attaches files (the open panel, a drop, a paste): each is copied
    /// into `incoming.noindex` (a clone on APFS: instant, no space taken),
    /// then taken by the core (`add_draft_attachment`), which reads nothing
    /// outside its data directory. One file at a time, in the order of the
    /// saves, so that each call has the revision the previous one gave.
    func attach(_ urls: [URL]) async {
        let files = urls.filter { $0.isFileURL }
        guard !files.isEmpty, composer != nil else { return }
        let previous = composeSaving
        let task = Task { @MainActor in
            await previous?.value
            for url in files { await self.attachOne(url) }
        }
        composeSaving = task
        await task.value
    }

    private func attachOne(_ url: URL) async {
        guard let client = core, composer != nil else { return }
        let isDirectory = (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory ?? false
        if isDirectory {
            flash = L("A folder cannot be attached: %@", url.lastPathComponent)
            return
        }
        let staged = Compose.stagedName()
        let destination = incomingDirectory.appendingPathComponent(staged)
        let dir = incomingDirectory
        // Swift note: `Task.detached` runs the copy away from the main
        // actor, so that a big file does not freeze the window; `try await
        // ….value` waits for it and passes its error on.
        do {
            try await Task.detached {
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                try FileManager.default.copyItem(at: url, to: destination)
            }.value
        } catch {
            flash = L("Cannot attach %@: %@", url.lastPathComponent, error.localizedDescription)
            return
        }
        let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
        // The file goes into a draft written: a proposal is written first.
        guard await ensureWritten(), let c = composer else {
            try? FileManager.default.removeItem(at: destination)
            return
        }
        do {
            let r: AddDraftAttachmentResult = try await client.call(
                "add_draft_attachment",
                ["id": c.draft.id, "revision": c.revision, "staged": staged,
                 "filename": url.lastPathComponent, "mime_type": mime])
            guard composer?.opened == c.opened else { return }
            composer?.revision = r.revision
            composer?.attachments.append(r.attachment)
            flash = r.warning.map { L("Attached %@ · %@", r.attachment.filename, $0) } ?? L("Attached %@", r.attachment.filename)
        } catch {
            // Refused: the copy is no use; the core took nothing.
            try? FileManager.default.removeItem(at: destination)
            flash = Self.composeErrorFlash(error)
        }
    }

    /// ⌫ on a file of the line of attachments: it leaves the draft.
    func removeAttachment(_ id: Int) async {
        let previous = composeSaving
        let task = Task { @MainActor in
            await previous?.value
            guard let client = self.core, let before = self.composer else { return }
            // A file of a forward proposed (negative id) is in the draft
            // once written: the same place in the list, its real id.
            let index = before.attachments.firstIndex { $0.id == id }
            guard await self.ensureWritten(), let c = self.composer else { return }
            let target = before.isWritten ? id : index.flatMap { c.attachments.indices.contains($0) ? c.attachments[$0].id : nil }
            guard let target else { return }
            do {
                let r: UpdateDraftResult = try await client.call(
                    "remove_draft_attachment", ["id": c.draft.id, "revision": c.revision, "attachment_id": target])
                guard self.composer?.opened == c.opened else { return }
                self.composer?.revision = r.revision
                self.composer?.attachments.removeAll { $0.id == target }
                let left = self.composer?.attachments.count ?? 0
                if let i = self.composer?.attachmentIndex, i >= left { self.composer?.attachmentIndex = max(0, left - 1) }
                if left == 0 { self.composer?.focus = .body }
            } catch {
                self.flash = Self.composeErrorFlash(error)
            }
        }
        composeSaving = task
        await task.value
    }

    /// The addresses to suggest for the text typed in a recipient line,
    /// those the user writes to most first, without those already there.
    func suggestRecipients() {
        guard let client = core, let c = composer, c.focus.isRecipients else { return }
        let query = c.line.text.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else {
            composer?.suggestions = []
            composer?.suggestionIndex = nil
            return
        }
        Task {
            guard let r: SuggestRecipientsResult = try? await client.call("suggest_recipients", ["query": query, "limit": 8]) else { return }
            // Only for the text still typed: an older answer arriving late
            // is dropped.
            guard let now = composer, now.focus.isRecipients, now.line.text.trimmingCharacters(in: .whitespaces) == query else { return }
            let present = Set(now.headers.all.map { $0.addr.lowercased() })
            // Swift note: in `composer?.x = …`, the write to `composer`
            // starts before the right side is evaluated; reading `composer`
            // there is a conflict of access, a crash at run time. The
            // value is made first.
            let shown = r.items.filter { !present.contains($0.addr.lowercased()) }
            composer?.suggestions = shown
            composer?.suggestionIndex = shown.isEmpty ? nil : 0
        }
    }

    /// A suggestion chosen (Return, Tab or a click): it becomes an address
    /// of the focused line.
    func chooseSuggestion(_ index: Int) {
        guard var c = composer, c.focus.isRecipients, c.suggestions.indices.contains(index) else { return }
        // Swift note: `c.add(…, to: c.focus)` would read `c` while the
        // mutating call writes it, which Swift's exclusivity rule forbids
        // (a crash at run time): the values are read first.
        let field = c.focus, chosen = c.suggestions[index]
        c.add([chosen], to: field)
        c.line = LineEdit()
        c.suggestions = []
        c.suggestionIndex = nil
        composer = c
        composerChanged()
    }

    /// Escape: back to the mail; the draft is kept (saved now if needed)
    /// and closed: the core files it in Drafts, here and on the server
    /// (`brouillons.md`, section 4). The next `r` on the mail, or on the
    /// draft in Drafts, reopens it.
    func leaveComposer() {
        guard let c = composer else { return }
        composeSaveTask?.cancel()
        Task {
            // An address typed but not yet made one is kept; a text that is
            // not one keeps the draft open, to be corrected rather than lost.
            guard await commitRecipientLine() else { return }
            // The last keys typed, which the editor's pause has not reported.
            guard await takeEditorContent() else {
                flash = L("The text could not be read: try again")
                return
            }
            // Said now, with the text the editor gave: "nothing written"
            // only when nothing was.
            flash = Compose.keptFlash(composer ?? c)
            await saveComposer()
            // A proposal left as it was is written nowhere: nothing to close.
            let id = composer?.isWritten == true ? composer?.draft.id : nil
            composer = nil
            guard let client = core, let id else { return }
            do {
                let _: CommandResult = try await client.call("close_draft", ["id": id])
            } catch {
                flash = Self.composeErrorFlash(error)
            }
        }
    }

    /// ⌘⎋: the draft is abandoned; `z` gives it back with its text.
    func discardComposer() async {
        guard let client = core, composer != nil else { return }
        composeSaveTask?.cancel()
        _ = await takeEditorContent()
        await composeSaving?.value
        guard let c = composer else { return }
        do {
            // A proposal never written: nothing to discard in the core.
            if let written = composer, written.isWritten {
                let _: DraftView = try await client.call("discard_draft", ["id": written.draft.id])
            }
            composer = nil
            let kind: DraftKind = c.draft.kind == "forward" ? .forward : c.draft.kind == "new" ? .new : .replyAll
            if c.draft.replyTo != nil || c.draft.forwardOf != nil || kind == .new {
                // A new mail is in the account that sends it: the core
                // moved it there when its sender changed account
                // (`docs/sending.md`, "Where everything goes"); the draft
                // the screen opened with still names the first one.
                let account = kind == .new ? c.headers.sendAccountId : c.draft.accountId
                let gone = DiscardedDraft(replyTo: c.draft.replyTo ?? c.draft.forwardOf, body: c.body, kind: kind,
                                          format: c.format, account: account)
                pushUndo(UndoStep(tokens: [], label: L("reply abandoned"), restoreDraft: gone))
            }
            flash = L("Reply abandoned · z to restore it")
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// Discard on a draft of the conversation (`DraftMarks`): abandoned
    /// without opening the editor, as ⌘⎋ would once open; `z` restores it,
    /// as after ⌘⎋. The draft is found from its copy in Drafts, which
    /// `prepare_draft` gives back (`reused`), never a new proposal.
    func discardDraft(ofMessage id: Int) async {
        guard composer == nil, let client = core,
              let m = openThread?.messages.first(where: { $0.id == id }), DraftMarks.isDraft(m),
              discardingDrafts.insert(id).inserted else { return }
        defer { discardingDrafts.remove(id) }
        do {
            let r: CreateDraftResult = try await client.call(
                "prepare_draft", ["kind": DraftKind.replyAll.rawValue, "reply_to": id, "quote_header": ""])
            guard r.reused else {
                // A copy in Drafts without its draft (written by another
                // client, on the phone).
                await deleteDraftCopy(m, client: client)
                return
            }
            if r.draft.state == "sending" {
                flash = L("This reply is being sent · z to cancel")
                return
            }
            if r.draft.state == "awaiting_confirmation" {
                flash = L("An AI agent asked to send this reply: send or refuse it in its window")
                return
            }
            let _: DraftView = try await client.call("discard_draft", ["id": r.draft.id])
            let kind: DraftKind = r.draft.kind == "forward" ? .forward : r.draft.kind == "new" ? .new : .replyAll
            if r.draft.replyTo != nil || r.draft.forwardOf != nil || kind == .new {
                let gone = DiscardedDraft(replyTo: r.draft.replyTo ?? r.draft.forwardOf, body: r.draft.body, kind: kind,
                                          format: r.draft.bodyFormat == "html" ? .html : .text,
                                          account: kind == .new ? r.draft.sendAccountId : r.draft.accountId)
                pushUndo(UndoStep(tokens: [], label: L("reply abandoned"), restoreDraft: gone))
                flash = L("Reply abandoned · z to restore it")
            } else {
                flash = L("Reply abandoned")
            }
        } catch let e as CoreClient.RPCError where e.reason == "draft_cannot_be_answered"
            || e.code == ComposeError.cannotSend || e.code == ComposeError.bodyPending {
            // `prepare_draft` looks for the draft of NiceMailer first, and
            // gives it back whatever else is missing. These errors come
            // after, when it would start a reply (to a draft, without an
            // account that sends, without the text of the mail): there is no
            // draft of NiceMailer behind this copy.
            await deleteDraftCopy(m, client: client)
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// Discard on a draft NiceMailer has no row for (written on the phone,
    /// or brought back from Deleted by `z`): its mail goes to Deleted, as
    /// Delete in Drafts does, but alone; `z` brings it back.
    private func deleteDraftCopy(_ m: MessageView, client: any CoreCalling) async {
        let thread = openThread?.id
        do {
            let r: WorkflowResult = try await client.call("delete_draft_copy", ["message_id": m.id])
            if let undo = r.undo {
                pushUndo(UndoStep(tokens: [undo], label: L("move to %@", folderNames.name("deleted")),
                                  threads: thread.map { [$0] } ?? []))
            }
            flash = L("Draft deleted · z to restore it")
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// ⌘↩: the last text is sent with the draft; the mail leaves after the
    /// undo delay, which `z` can cancel. `afterSend`: the filing chosen with
    /// ⇧⌘↩ (`Compose.sendChoices`); nil keeps the one chosen earlier, else
    /// the core's preselection.
    func sendComposer(afterSend: String? = nil) async {
        guard let client = core, composer != nil else { return }
        // An address still typed in a line goes with the mail; a text that
        // is not one stops the sending, to be corrected.
        guard await commitRecipientLine() else { return }
        composeSaveTask?.cancel()
        // The very last key typed goes with the mail (`edition.md`,
        // section 8, "Envoi sans perte"): never an older text.
        guard await takeEditorContent() else {
            flash = L("Not sent: the text could not be read · try again")
            return
        }
        await composeSaving?.value
        // The headers are saved first: `send_draft` takes the body only.
        if composer.map({ $0.headers != $0.savedHeaders }) == true { await saveComposer() }
        guard let unsent = composer else { return }
        if unsent.headers.all.isEmpty {
            flash = L("Cannot send: %@", L("no recipient"))
            return
        }
        // A reply sent as proposed, without a word typed, is written now.
        guard await ensureWritten(), let c = composer else { return }
        do {
            var params: [String: Any] = ["id": c.draft.id, "revision": c.revision, "body": c.body, "body_format": c.format.rawValue]
            if let afterSend { params["after_send"] = afterSend }
            let r: SendDraftResult = try await client.call("send_draft", params)
            composer = nil
            sending[c.draft.id] = c.headers.subject
            pushUndo(UndoStep(tokens: [], label: L("sending of the reply"), cancelSend: c.draft.id))
            let seconds = max(0, r.sendAt - Int(Date().timeIntervalSince1970))
            flash = Compose.sendingFlash(seconds: seconds)
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// `z` during the undo delay: the mail does not leave, and the reply
    /// is open again with its text.
    func cancelSend(_ draftId: Int) async {
        guard let client = core else { return }
        let mark = flashCount
        do {
            let d: DraftView = try await client.call("cancel_send", ["id": draftId])
            sending[draftId] = nil
            let opened = await openComposer(d)
            sayOpening(L("Sending cancelled: the reply is open again"), for: opened, since: mark)
        } catch let e as CoreClient.RPCError where e.code == ComposeError.sendStarted {
            flash = L("Too late: the mail is leaving")
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// `z` after ⌘⌫: the reply starts again with its text.
    func restoreDraft(_ d: DiscardedDraft) async {
        guard let client = core else { return }
        do {
            var params: [String: Any] = ["kind": d.kind.rawValue, "body": d.body]
            if let replyTo = d.replyTo { params["reply_to"] = replyTo }
            if d.kind == .new, let account = d.account { params["account"] = account }
            // Proposed with its text, open at once, then written at the
            // pause like a text typed: the text given back is kept even if
            // the user leaves without typing.
            let mark = flashCount
            let r: CreateDraftResult = try await client.call("prepare_draft", params)
            let opened = await openComposer(r.draft, kind: d.kind)
            guard composer?.opened == opened, var c = composer else { return }
            // A formatted text: the core proposed it as text; it is given
            // back as it was, in its mode.
            if d.format == .html {
                c.body = d.body
                c.format = .html
                composer = c
                editor?.load(mode: .html, content: d.body, fromText: false, cursor: 0, focus: c.focus == .body, formats: composeFormats)
            }
            if composer?.isWritten == false {
                composer?.saved = ""
                composerChanged()
            }
            sayOpening(L("Reply restored"), for: opened, since: mark)
        } catch {
            flash = Self.composeErrorFlash(error)
        }
    }

    /// The events of a sending (`reponse.md`, section 11).
    func draftEvent(_ method: String, _ params: [String: JSONValue]) {
        guard let id = params["draft_id"]?.int else { return }
        switch method {
        case "DraftSent":
            sending[id] = nil
            // Its sending can no longer be cancelled; its filing can be.
            undoStack.removeAll { $0.cancelSend == id }
            let undo = params["undo"]?.string
            // `filing`: a new mail's own, which the core applies once the
            // copy in Sent is made (`reponse.md`, section 8, "Nouveau
            // mail"). It comes after this token, so `z` then undoes the
            // decisions taken on the recipients alone, and says so.
            let filing = params["filing"]?.string
            if let undo {
                pushUndo(UndoStep(tokens: [undo],
                                  label: filing == nil ? L("filing of the reply") : L("decisions of the sending"),
                                  threads: params["thread_id"]?.int.map { [$0] } ?? []))
            }
            flash = Compose.sentFlash(movedTo: params["moved_to"]?.string, filing: filing, undo: undo != nil, names: folderNames)
        case "SendFailed":
            sending[id] = nil
            undoStack.removeAll { $0.cancelSend == id }
            let why = CoreReason.text(why: params["why"]?.object, message: params["message"]?.string) ?? ""
            flash = L("Not sent: %@ · r on the mail to reopen the reply", why)
        case "SendPartial":
            let refused = params["refused"]?.strings ?? []
            flash = L("Sent, but the server refused: %@", refused.joined(separator: ", "))
        default:
            break
        }
    }

    /// The status bar for an error of the reply: what the user can do,
    /// in the app's language, for the errors the core gives a code to.
    nonisolated static func composeErrorFlash(_ error: Error) -> String {
        guard let e = error as? CoreClient.RPCError else { return error.localizedDescription }
        switch e.code {
        case ComposeError.bodyPending: return L("This mail is still downloading: try again in a moment")
        case ComposeError.revisionConflict: return L("This reply was changed elsewhere: close it and reopen it")
        case ComposeError.draftSending where e.reason == "draft_awaiting_confirmation": return CoreReason.text(e)
        case ComposeError.draftSending: return L("This reply is being sent · z to cancel")
        default: return e.localizedDescription
        }
    }
}
