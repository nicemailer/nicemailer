// The words of Settings > Shortcuts for what `keymap.toml` names in its
// own terms (`raccourcis.md`, section 12.2): a table (`mail`, `menu.save`)
// said as the place it works, a key with the symbols of the Mac, an action
// by its label. Shared with `CoreReason`, whose refusals of `keymap_set`
// name a table, a key and an action.

import Foundation

enum ShortcutNames {
    /// Where the keys of a table work, in the user's language: `mail` is
    /// "Mail screen". A table the app does not know (a menu of the user)
    /// keeps its name as the file writes it.
    static func table(_ name: String) -> String {
        switch name {
        case "everywhere": L("Everywhere")
        case "normal": L("All screens")
        case "mail": L("Mail screen")
        case "screen": L("Contacts, Tags, Groups, History and Files screens")
        case "contacts": L("Contacts screen")
        case "tags": L("Tags screen")
        case "groups": L("Groups screen")
        case "history": L("History screen")
        case "files": L("Files screen")
        case "menu_navigation": L("In a menu")
        case "picker": L("In a picker")
        case "contact_filter": L("Contacts filter")
        case "line_edit": L("In a line of text")
        case "choice": L("In a question")
        case "ai_panel": L("AI panel")
        case "compose": L("In a reply")
        case "menu.goto": L("Go to menu")
        case "menu.move": L("Move menu")
        case "menu.save": L("Save menu")
        case "menu.view": L("Show menu")
        default: name
        }
    }

    /// A key as the app shows it everywhere: `ctrl-shift-c` is `⌃⇧C`.
    static func key(_ spelling: String) -> String {
        KeyChord.display(spelling)
    }

    /// An action by its label (`mail.archive`: "done (archive)"); one the
    /// app does not know by its name.
    static func action(_ id: String) -> String {
        KeyAction(rawValue: id)?.label ?? id
    }
}
