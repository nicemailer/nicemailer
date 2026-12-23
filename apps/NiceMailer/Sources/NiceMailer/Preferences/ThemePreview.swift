import AppKit
import SwiftUI

// The preview of Settings > Appearance (`specifications/themes.md`, section
// 12.7): a main window made small, drawn in the theme being edited.
//
// It is not a drawing that imitates the window: it is the window's own
// views (`WindowContent`, `KeyMenu`), fed with a fixed set of invented
// mails by a core that lives in the app (`ThemePreviewCore`), and drawn
// into a picture with the edited theme in effect for the moment of the
// drawing (`ThemeStore.drawing`). A change to a view of the window shows in
// the preview without anything to keep in step.

/// A core that answers from a fixed set of mails, in the app: four mails
/// in the Inbox, one unread, one flagged, one with a file. Nothing comes
/// from the user's mailbox, and nothing is written anywhere.
///
/// Swift note: `CoreCalling` is the protocol of the app's client of the
/// core; the model only knows it through it, which lets this class stand
/// in for the socket. `@unchecked Sendable`: the class holds no state.
final class ThemePreviewCore: CoreCalling, @unchecked Sendable {
    /// When the mails arrived: a fixed moment, so that a list never shows
    /// a different date from one drawing to the next.
    static let now = 1_796_000_000

    func call<R: Decodable>(_ method: String, _ params: [String: Any]) async throws -> R {
        guard let result = Self.answer(method, params) else {
            // Settings, keys, the theme, the accounts, the AI: the model keeps
            // its defaults, and the preview's model is given the keys and the
            // folder names of the app's (`ThemePreviewRenderer.load`).
            throw CoreClient.RPCError(code: -32601, message: "not in the preview")
        }
        let data = try JSONSerialization.data(withJSONObject: result, options: .fragmentsAllowed)
        return try CoreClient.decoder.decode(R.self, from: data)
    }

    func waitEvent(_ method: String) async -> CoreEvent? { nil }

    /// A link of the preview's mail opens nothing.
    func openExternally(_ url: URL) {}

    private static let position: [String: Any] = ["epoch": "preview", "seq": 0]

    static func answer(_ method: String, _ params: [String: Any]) -> Any? {
        switch method {
        case "list_folders": ["items": folders, "as_of": position]
        case "list_threads":
            ((params["folder_ids"] as? [Int]) ?? (params["folder_id"] as? Int).map { [$0] } ?? [1]).contains { $0 == 1 || $0 == 6 }
                ? ["items": (1...4).map(thread), "next_cursor": NSNull(), "as_of": position]
                : ["items": [[String: Any]](), "next_cursor": NSNull(), "as_of": position]
        case "get_thread": threadView(params["thread_id"] as? Int ?? 1)
        case "list_groups": ["items": [[String: Any]](), "as_of": position]
        // A mail shown is marked read after a moment: nothing to do here.
        case "set_thread_seen": NSNull()
        default: nil
        }
    }

    private static func folder(_ id: Int, _ role: String, _ name: String, unread: Int,
                               accountId: Int = 1, accountName: String = L("Personal"), color: String = "#3B82F6") -> [String: Any] {
        [
            "id": id, "role": role, "name": name, "letter": String(name.prefix(1)), "category": "work",
            "total_count": id == 1 || id == 6 ? 2 : 0, "unread_count": unread, "move_targets": ["todo", "waiting", "archive", "deleted"],
            "account_id": accountId, "account_name": accountName, "account_color": color, "account_kind": "imap",
        ]
    }

    private static let folders: [[String: Any]] = [
        folder(1, "inbox", "INBOX", unread: 1, accountId: 1, accountName: L("Personal"), color: "#3B82F6"),
        folder(2, "todo", "Todo", unread: 0, accountId: 1, accountName: L("Personal"), color: "#3B82F6"),
        folder(3, "waiting", "Waiting", unread: 0, accountId: 1, accountName: L("Personal"), color: "#3B82F6"),
        folder(4, "archive", "Archive", unread: 0, accountId: 1, accountName: L("Personal"), color: "#3B82F6"),
        folder(5, "deleted", "Deleted", unread: 0, accountId: 1, accountName: L("Personal"), color: "#3B82F6"),
        folder(6, "inbox", "INBOX", unread: 1, accountId: 2, accountName: L("Work"), color: "#10B981"),
    ]

    /// The senders: invented names.
    private static let senders = ["Nora Lindqvist", "Tomás Herrera", "Amara Okafor", "Kenji Morita"]

    /// The subjects, in the app's language.
    private static func subject(_ id: Int) -> String {
        switch id {
        case 1: L("Plans for the spring trip")
        case 2: L("Notes from Tuesday's meeting")
        case 3: L("Your order has shipped")
        default: L("Photos from the weekend")
        }
    }

    /// The text of the first mail, the one open in the reader.
    // Three phrases, not one key with its line breaks: the catalog holds
    // none, and the tests that compare it with the sources read the escapes
    // of a literal as written. The name is an invented one, not translated.
    private static var body: String {
        L("Hello,") + "\n\n"
            + L("Here is the program we talked about. Tell me what you think of the second day.")
            + "\n\n" + L("See you soon,") + "\nNora"
    }

    private static func address(_ id: Int) -> String {
        senders[id - 1].lowercased().folding(options: .diacriticInsensitive, locale: nil)
            .replacingOccurrences(of: " ", with: ".") + "@example.org"
    }

    /// A row of the list: mail 2 unread, mail 4 flagged, mail 1 with a file.
    private static func thread(_ id: Int) -> [String: Any] {
        [
            "id": id, "subject": subject(id), "participants": [senders[id - 1]], "correspondent": senders[id - 1],
            "last_is_mine": false,
            "snippet": id == 1 ? body.split(separator: "\n").dropFirst().first.map(String.init) ?? "" : "",
            "date_last_received": now - id * 2_400, "message_count": 1, "unread_count": id == 2 ? 1 : 0,
            "is_flagged": id == 4, "has_attachments": id == 1, "returned_from": NSNull(), "reply_target": NSNull(),
            "folder_id": id.isMultiple(of: 2) ? 6 : 1, "date_last_modified": now, "tags": [String](),
        ]
    }

    private static func threadView(_ id: Int) -> [String: Any] {
        let text = id == 1 ? body : subject(id)
        let message: [String: Any] = [
            "id": id * 10, "folder_id": 1, "folder_role": "inbox", "subject": subject(id),
            "from_name": senders[id - 1], "from_addr": address(id),
            "to": [["addr": "me@example.org", "name": NSNull()]], "cc": [],
            "date_sent": NSNull(), "date_received": now - id * 2_400, "body_text": text,
            "is_seen": id != 2, "is_flagged": id == 4, "is_answered": false, "has_attachments": id == 1,
            "auth_result": "pass", "body_html": NSNull(), "has_remote_content": false, "from_body_format": NSNull(),
            "segments": [["kind": "text", "text": text, "depth": 0, "hidden": false, "in_thread": false]],
            "only_quotes": false, "no_text": false, "expanded": true, "show_recipients": false,
            "attachments": id == 1
                ? [["id": 11, "filename": "program.pdf", "mime_type": "application/pdf", "size": 245_000, "readable": true]]
                : [[String: Any]](),
            "unsubscribe": NSNull(), "tracking_pixels": 0, "links": [[String: Any]](),
        ]
        return ["id": id, "subject": subject(id), "messages": [message], "tags": [String](),
                "correspondent": address(id), "correspondent_groups": [String](), "as_of": position]
    }
}

/// Draws the preview: a model and a controller of their own, on
/// `ThemePreviewCore`, whose window is drawn into a picture in the theme
/// being edited, then a menu open under it.
@MainActor
final class ThemePreviewRenderer {
    let model = AppModel()
    let controller: InterfaceController
    /// The size the window is drawn at, before it is made small: a window
    /// of a laptop's screen.
    static let windowSize = CGSize(width: 1_000, height: 640)

    /// A window that is never shown: the views are drawn in it, as SwiftUI
    /// lays out what a window holds.
    private let window = NSWindow(contentRect: CGRect(x: 0, y: 0, width: 1, height: 1),
                                  styleMask: [.borderless], backing: .buffered, defer: true)
    private(set) var loaded = false

    init() {
        // A store of its own: the preview's theme never becomes the app's.
        model.theme = ThemeStore()
        // A domain of its own, emptied: the columns and widths the preview
        // sets are not remembered as the user's.
        // (`AppDefaults.scenario`: one per scenario of the UI tests.)
        let defaults: UserDefaults
        if let own = AppDefaults.scenario("theme-preview") {
            defaults = own
        } else {
            defaults = UserDefaults(suiteName: "nicemailer.theme-preview") ?? .standard
            defaults.removePersistentDomain(forName: "nicemailer.theme-preview")
        }
        controller = InterfaceController(model: model, defaults: defaults)
        window.isReleasedWhenClosed = false
    }

    /// Loads the mails, with the keys and the folder names of the app, the
    /// first mail open and the third marked.
    func load(like app: AppModel) async {
        guard !loaded else { return }
        model.keymap = app.keymap
        model.folderNames = app.folderNames
        model.folderOrder = app.folderOrder
        await model.attach(ThemePreviewCore())
        controller.columns = 3
        model.selectedThreadId = 1
        model.marked = [3]
        // The reader shows the mail once `get_thread` answered.
        for _ in 0..<50 where model.openThread?.id != 1 {
            try? await Task.sleep(for: .milliseconds(10))
        }
        loaded = true
    }

    /// The window drawn in `theme`, in `appearance` (`nil`: the app's).
    func window(_ theme: ThemeView, appearance: NSAppearance?) -> NSImage? {
        prepare(theme)
        let root = WindowContent(controller: controller)
            .environment(model)
            .environment(\.recordsUITargets, false)
            .frame(width: Self.windowSize.width, height: Self.windowSize.height)
        return draw(theme, appearance: appearance, size: Self.windowSize, root)
    }

    /// The menu of the block Move open, as the window draws it.
    func menu(_ theme: ThemeView, appearance: NSAppearance?) -> NSImage? {
        prepare(theme)
        let root = KeyMenu.of(.move, controller: controller)
            .environment(model)
            .environment(\.recordsUITargets, false)
            .fixedSize()
            .padding(16)
        return draw(theme, appearance: appearance, size: nil, root)
    }

    /// The theme the preview's model and controller lay their views out
    /// with: the list's presentation and the bar are the theme's.
    private func prepare(_ theme: ThemeView) {
        model.theme.apply(theme)
        controller.applyThemeLayout()
        if controller.columns != 3 { controller.columns = 3 }
    }

    /// Draws `root` into a picture, `theme` in effect while it is laid out
    /// and drawn; `size` `nil`: the size the view asks for.
    private func draw<V: View>(_ theme: ThemeView, appearance: NSAppearance?, size: CGSize?, _ root: V) -> NSImage? {
        ThemeStore.drawing(theme) {
            let host = NSHostingView(rootView: root)
            host.appearance = appearance
            window.appearance = appearance
            window.contentView = host
            let fitting = size ?? host.fittingSize
            host.frame = CGRect(origin: .zero, size: fitting)
            window.setContentSize(fitting)
            host.layoutSubtreeIfNeeded()
            defer { window.contentView = nil }
            guard fitting.width > 0, fitting.height > 0,
                  let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) else { return nil }
            host.cacheDisplay(in: host.bounds, to: rep)
            let image = NSImage(size: fitting)
            image.addRepresentation(rep)
            return image
        }
    }
}
