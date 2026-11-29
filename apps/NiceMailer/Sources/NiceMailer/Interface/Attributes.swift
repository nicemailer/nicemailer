import Foundation

/// Attributes narrowing the mail list (`ui.md`, attribute selector, key
/// `f`): the app's mirror of the core's `ThreadFilter`. The core does the
/// filtering; this holds the user's choices, turns them into request
/// parameters and into the chips of the status bar.
///
/// Pure value type, tested without any view
/// (`Tests/NiceMailerTests/AttributesTests.swift`).
struct ThreadFilter: Equatable {
    var seen: Bool?
    var flagged: Bool?
    var attachments: Bool?
    var answered: Bool?
    var conversation: Bool?
    /// Written by a person (true) or by a machine (false): a mail of the
    /// conversation is a person's, or none is (`expediteurs.md`, section 8).
    var human: Bool?
    /// Who wrote the latest mail (`ui.md`, "Dernier mot"): the user (true,
    /// My last word, the list's arrow) or someone else (false).
    var lastWordMine: Bool?
    /// From one of these (OR-ed); a value starting with `@` is a domain
    /// (the core matches it with its subdomains).
    var from: [String] = []
    /// From none of these (`ui.md`, "Négation").
    var notFrom: [String] = []
    /// To or Cc one of these.
    var to: [String] = []
    /// To or Cc none of these.
    var notTo: [String] = []
    /// From one of these or to one of them (To, Cc), OR-ed: the mails
    /// exchanged with a person, both ways (`ui.md`, "Avec…"). On the Files
    /// screen, the files received from them and those sent to them.
    var with: [String] = []
    /// Neither from nor to any of these.
    var notWith: [String] = []
    /// Of the members of one of these groups (OR-ed): Group… of the
    /// selector, or a group clicked in the folder column (`ui.md`,
    /// "Groupes dans la colonne des dossiers"). A group is kept with its
    /// name, which its chip shows, and sent by its id.
    var groups: [GroupRef] = []
    /// Of the members of none of these groups (`ui.md`, "Négation").
    var notGroups: [GroupRef] = []
    /// Tagged with one of these tags (OR-ed): Tag… of the selector. Names,
    /// as the core reads them: the tags of that name in every account.
    var tags: [String] = []
    /// Tagged with none of these (`ui.md`, "Négation").
    var notTags: [String] = []
    /// "without tag" of Tag…: no mail of the conversation has a tag.
    var noTag = false
    /// "without group" of Group…: no mail of the conversation is from or
    /// to a member of a group.
    var noGroup = false
    /// Words anywhere, addresses included: the `/` search, the widest one.
    var contains: String?
    /// Words of the subject or body (Text…); `-word` excludes a word.
    var text: String?
    /// Words of the subject only (Subject…).
    var subject: String?
    /// The two bounds of Conversation date…, the date of the thread's
    /// latest mail, independent of each other so that they make an
    /// interval (`ui.md`, "Deux critères de date"): "after" is the lower
    /// bound (included), "before" the upper one (excluded).
    var after: Int?
    var before: Int?
    /// How each bound is shown ("last 7 days", "after 2026-10-01").
    var afterLabel: String?
    var beforeLabel: String?
    /// The two bounds of Mail date…: a mail of the thread received in the
    /// interval (a thread from 2016 to 2026 is "before 2020"). Heavier for
    /// the core, hence a criterion of its own.
    var mailAfter: Int?
    var mailBefore: Int?
    var mailAfterLabel: String?
    var mailBeforeLabel: String?

    var isEmpty: Bool { self == ThreadFilter() }

    /// A group chosen as an attribute: its id for the core, its name for the
    /// chip (the group list may not be loaded when the chip is drawn).
    struct GroupRef: Equatable, Hashable {
        let id: Int
        let name: String
    }

    /// Adds `group` to the wanted groups (`excluded`: to the excluded ones),
    /// or removes it when it is already there: a group is chosen and
    /// unchosen by the same row, as a yes / no attribute. A group is wanted
    /// or excluded, never both: the last choice wins, as for From… and To….
    mutating func toggleGroup(_ group: GroupRef, excluded: Bool = false) {
        func flip(_ wanted: inout [GroupRef], _ other: inout [GroupRef]) {
            other.removeAll { $0.id == group.id }
            if let i = wanted.firstIndex(where: { $0.id == group.id }) {
                wanted.remove(at: i)
            } else {
                wanted.append(group)
            }
        }
        if excluded { flip(&notGroups, &groups) } else { flip(&groups, &notGroups); noGroup = false }
    }

    /// Chooses or unchooses "without group". With it, a wanted group would
    /// leave the list empty: it goes, as "without group" goes when a group
    /// is wanted (`toggleGroup`). Excluded groups stay: they say nothing
    /// more, and keep the choice made.
    mutating func toggleNoGroup() {
        noGroup.toggle()
        if noGroup { groups = [] }
    }

    /// `toggleNoGroup` for "without tag".
    mutating func toggleNoTag() {
        noTag.toggle()
        if noTag { tags = [] }
    }

    /// `toggleGroup` for a tag, by its name, compared without case as the
    /// core does ("urgent" and "Urgent" are one tag).
    mutating func toggleTag(_ name: String, excluded: Bool = false) {
        func same(_ s: String) -> Bool { s.caseInsensitiveCompare(name) == .orderedSame }
        func flip(_ wanted: inout [String], _ other: inout [String]) {
            other.removeAll(where: same)
            if let i = wanted.firstIndex(where: same) {
                wanted.remove(at: i)
            } else {
                wanted.append(name)
            }
        }
        if excluded { flip(&notTags, &tags) } else { flip(&tags, &notTags); noTag = false }
    }

    /// A tag renamed on the Tags screen (`ui.md`, "Écrans Tags et
    /// Groupes"): the attributes naming it follow, since the core finds a
    /// tag by its name. `new == nil`: the tag was deleted, its attributes go.
    mutating func renameTag(_ old: String, to new: String?) {
        func follow(_ list: inout [String]) {
            guard let i = list.firstIndex(where: { $0.caseInsensitiveCompare(old) == .orderedSame }) else { return }
            if let new { list[i] = new } else { list.remove(at: i) }
        }
        follow(&tags)
        follow(&notTags)
    }

    /// The same for a group, found by its id (the core's key): renamed, its
    /// chip shows the new name; deleted (`new == nil`), it leaves.
    mutating func renameGroup(_ id: Int, to new: String?) {
        func follow(_ list: inout [GroupRef]) {
            guard let i = list.firstIndex(where: { $0.id == id }) else { return }
            if let new { list[i] = GroupRef(id: id, name: new) } else { list.remove(at: i) }
        }
        follow(&groups)
        follow(&notGroups)
    }

    /// Whether the tag `name` is wanted (`true`), excluded (`false`) or not
    /// an attribute (`nil`).
    func tagChoice(_ name: String) -> Bool? {
        func same(_ s: String) -> Bool { s.caseInsensitiveCompare(name) == .orderedSame }
        if tags.contains(where: same) { return true }
        if notTags.contains(where: same) { return false }
        return nil
    }

    /// Whether the group with this id is wanted (`true`), excluded
    /// (`false`) or not an attribute (`nil`).
    func groupChoice(_ id: Int) -> Bool? {
        if groups.contains(where: { $0.id == id }) { return true }
        if notGroups.contains(where: { $0.id == id }) { return false }
        return nil
    }

    /// The yes / no attributes. `human` comes last so that the letters
    /// reaching the others do not change (`r` stays "répondus" in French);
    /// the last word (added on 27 November 2026) after it. The raw value is
    /// the core's parameter.
    enum Flag: String, CaseIterable {
        case seen, flagged, attachments, answered, conversation, human
        case lastWordMine = "last_word_mine"
    }

    func value(_ flag: Flag) -> Bool? {
        switch flag {
        case .seen: seen
        case .flagged: flagged
        case .attachments: attachments
        case .answered: answered
        case .conversation: conversation
        case .human: human
        case .lastWordMine: lastWordMine
        }
    }

    /// Sets `flag` to `value`, or clears it if it already has that value
    /// (choosing an active attribute again removes it). Choosing the
    /// opposite value replaces it ("read" after "unread").
    mutating func toggle(_ flag: Flag, _ value: Bool) {
        let new: Bool? = self.value(flag) == value ? nil : value
        switch flag {
        case .seen: seen = new
        case .flagged: flagged = new
        case .attachments: attachments = new
        case .answered: answered = new
        case .conversation: conversation = new
        case .human: human = new
        case .lastWordMine: lastWordMine = new
        }
    }

    /// Name of a yes / no attribute with its value, as in the selector and
    /// the chips.
    static func label(_ flag: Flag, _ value: Bool) -> String {
        switch (flag, value) {
        case (.seen, false): L("unread")
        case (.seen, true): L("read")
        case (.flagged, true): L("flagged")
        case (.flagged, false): L("not flagged")
        case (.attachments, true): L("with attachments")
        case (.attachments, false): L("without attachments")
        // "with my reply", not "answered": what counts is a reply of the
        // user, which "answered" did not say (`ui.md`, "Sélecteur
        // d'attributs").
        case (.answered, true): L("with my reply")
        case (.answered, false): L("without my reply")
        case (.conversation, true): L("conversation")
        case (.conversation, false): L("single mail")
        case (.human, true): L("human")
        case (.human, false): L("robot")
        // Who wrote last (`ui.md`, "Dernier mot"); `mo` and `le` reach
        // them in French.
        case (.lastWordMine, true): L("my last word")
        case (.lastWordMine, false): L("their last word")
        }
    }

    /// One row of the attribute selector (`f`): a value of a yes / no
    /// attribute, or an attribute with a value, whose panel opens.
    enum SelectorRow: Equatable {
        case flag(Flag, Bool)
        case field(AttributeField)
    }

    /// The rows of the attribute selector, in pairs that go together (an
    /// attribute and its opposite, or two of a kind: From… and To…), each
    /// pair apart from the next by a thin line (`ui.md`, "Sélecteur
    /// d'attributs"). Before (November 2026), the yes / no attributes came
    /// first, then those with a value, in one block: the user did not see
    /// which rows were the two sides of one attribute.
    static let selectorLayout: [[SelectorRow]] = [
        [.flag(.seen, false), .flag(.seen, true)],
        [.flag(.flagged, true), .flag(.flagged, false)],
        // The three ways to name a person, the only trio (`ui.md`).
        [.field(.from), .field(.to), .field(.with)],
        [.field(.subject), .field(.text)],
        [.field(.date), .field(.mailDate)],
        [.field(.group), .field(.tag)],
        [.flag(.human, true), .flag(.human, false)],
        [.flag(.attachments, true), .flag(.attachments, false)],
        // The conversation, then the user's part in it: their reply, then
        // who wrote last. In that order, `m` keeps "mails seuls" in French
        // (listed before "mon dernier mot", which `mo` reaches).
        [.flag(.conversation, true), .flag(.conversation, false)],
        [.flag(.answered, true), .flag(.answered, false)],
        [.flag(.lastWordMine, true), .flag(.lastWordMine, false)],
    ]

    /// `s` with its first letter in capitals, as every row of the selector
    /// starts ("Non lus"); the chips keep the label as it is ("non lus").
    static func capitalizedFirst(_ s: String) -> String {
        guard let first = s.first else { return s }
        return first.uppercased() + s.dropFirst()
    }

    /// Hidden words that also find a yes / no value in the selector, like
    /// `AttributeField.keywords`: "person" reaches "human". Localized, one
    /// string of words separated by spaces.
    static func keywords(_ flag: Flag, _ value: Bool) -> [String] {
        let words: String = switch (flag, value) {
        case (.human, true): L("person people")
        case (.human, false): L("machine automatic bulk")
        // The former label still finds the row.
        case (.answered, true): L("answered replied")
        case (.answered, false): L("unanswered")
        // In English, "co" now reaches Conversation date… first (its pair
        // comes earlier): "thread" reaches the conversations.
        case (.conversation, true): L("thread several")
        default: ""
        }
        return words.split(separator: " ").map(String.init)
    }

    /// Request parameters (`ThreadFilter` of the core, snake_case keys).
    var parameters: [String: Any] {
        var p: [String: Any] = [:]
        for flag in Flag.allCases {
            if let v = value(flag) { p[flag.rawValue] = v }
        }
        if !from.isEmpty { p["from"] = from }
        if !notFrom.isEmpty { p["not_from"] = notFrom }
        if !to.isEmpty { p["to"] = to }
        if !notTo.isEmpty { p["not_to"] = notTo }
        if !with.isEmpty { p["with"] = with }
        if !notWith.isEmpty { p["not_with"] = notWith }
        if !groups.isEmpty { p["group_ids"] = groups.map(\.id) }
        if !notGroups.isEmpty { p["not_group_ids"] = notGroups.map(\.id) }
        if !tags.isEmpty { p["tags"] = tags }
        if !notTags.isEmpty { p["not_tags"] = notTags }
        if noTag { p["no_tag"] = true }
        if noGroup { p["no_group"] = true }
        if let contains, !contains.isEmpty { p["contains"] = contains }
        if let text, !text.isEmpty { p["text"] = text }
        if let subject, !subject.isEmpty { p["subject"] = subject }
        if let after { p["after"] = after }
        if let before { p["before"] = before }
        if let mailAfter { p["mail_after"] = mailAfter }
        if let mailBefore { p["mail_before"] = mailBefore }
        return p
    }

    /// One removable chip of the status bar.
    struct Chip: Identifiable, Equatable {
        let id: String
        let label: String
    }

    var chips: [Chip] {
        var out: [Chip] = []
        for flag in Flag.allCases {
            if let v = value(flag) { out.append(Chip(id: flag.rawValue, label: Self.label(flag, v))) }
        }
        for (i, v) in from.enumerated() { out.append(Chip(id: "from:\(i)", label: L("from: %@", v))) }
        for (i, v) in notFrom.enumerated() { out.append(Chip(id: "not_from:\(i)", label: L("not from: %@", v))) }
        for (i, v) in to.enumerated() { out.append(Chip(id: "to:\(i)", label: L("to: %@", v))) }
        for (i, v) in notTo.enumerated() { out.append(Chip(id: "not_to:\(i)", label: L("not to: %@", v))) }
        for (i, v) in with.enumerated() { out.append(Chip(id: "with:\(i)", label: L("with: %@", v))) }
        for (i, v) in notWith.enumerated() { out.append(Chip(id: "not_with:\(i)", label: L("not with: %@", v))) }
        // By the group's id: a rename cannot make a chip remove another one.
        for g in groups { out.append(Chip(id: "group:\(g.id)", label: L("group: %@", g.name))) }
        for g in notGroups { out.append(Chip(id: "not_group:\(g.id)", label: L("not group: %@", g.name))) }
        if noGroup { out.append(Chip(id: "no_group", label: L("without group"))) }
        // By the name, which may hold a ":": `remove` keeps all after the
        // first one.
        for t in tags { out.append(Chip(id: "tag:\(t)", label: L("tag: %@", t))) }
        for t in notTags { out.append(Chip(id: "not_tag:\(t)", label: L("not tag: %@", t))) }
        if noTag { out.append(Chip(id: "no_tag", label: L("without tag"))) }
        // Excluded words keep their dash: "text: renouvellement -facture".
        if let text { out.append(Chip(id: "text", label: L("text: %@", text))) }
        if let subject { out.append(Chip(id: "subject", label: L("subject: %@", subject))) }
        if let contains { out.append(Chip(id: "contains", label: L("anywhere: %@", contains))) }
        // One chip per bound, so that either can be removed alone.
        if after != nil { out.append(Chip(id: "after", label: afterLabel ?? L("date"))) }
        if before != nil { out.append(Chip(id: "before", label: beforeLabel ?? L("date"))) }
        // Mail date…'s chips say so: "mail: last 7 days".
        if mailAfter != nil { out.append(Chip(id: "mail_after", label: L("mail: %@", mailAfterLabel ?? L("date")))) }
        if mailBefore != nil { out.append(Chip(id: "mail_before", label: L("mail: %@", mailBeforeLabel ?? L("date")))) }
        return out
    }

    /// Removes the criterion of a chip.
    mutating func remove(_ chip: String) {
        if let flag = Flag(rawValue: chip) {
            if let v = value(flag) { toggle(flag, v) }
            return
        }
        let parts = chip.split(separator: ":").map(String.init)
        // Swift note: `maxSplits: 1` cuts at the first ":" only, so a
        // tag named "a:b" comes back whole.
        let rest = chip.split(separator: ":", maxSplits: 1).dropFirst().first.map(String.init) ?? ""
        switch parts.first {
        case "no_tag": noTag = false
        case "no_group": noGroup = false
        case "tag": tags.removeAll { $0 == rest }
        case "not_tag": notTags.removeAll { $0 == rest }
        case "from": if let i = parts.last.flatMap(Int.init), from.indices.contains(i) { from.remove(at: i) }
        case "not_from": if let i = parts.last.flatMap(Int.init), notFrom.indices.contains(i) { notFrom.remove(at: i) }
        case "to": if let i = parts.last.flatMap(Int.init), to.indices.contains(i) { to.remove(at: i) }
        case "not_to": if let i = parts.last.flatMap(Int.init), notTo.indices.contains(i) { notTo.remove(at: i) }
        case "with": if let i = parts.last.flatMap(Int.init), with.indices.contains(i) { with.remove(at: i) }
        case "not_with": if let i = parts.last.flatMap(Int.init), notWith.indices.contains(i) { notWith.remove(at: i) }
        case "group": if let id = parts.last.flatMap(Int.init) { groups.removeAll { $0.id == id } }
        case "not_group": if let id = parts.last.flatMap(Int.init) { notGroups.removeAll { $0.id == id } }
        case "contains": contains = nil
        case "text": text = nil
        case "subject": subject = nil
        case "after": after = nil; afterLabel = nil
        case "before": before = nil; beforeLabel = nil
        case "mail_after": mailAfter = nil; mailAfterLabel = nil
        case "mail_before": mailBefore = nil; mailBeforeLabel = nil
        default: break
        }
    }

    /// What was typed in a value panel: the value, and whether it is
    /// excluded (typed with a leading `-`, `ui.md`, "Négation"). A lone
    /// `-` is an empty value.
    static func parse(_ typed: String) -> (value: String, excluded: Bool) {
        let t = typed.trimmingCharacters(in: .whitespaces)
        guard t.hasPrefix("-") else { return (t, false) }
        return (String(t.dropFirst()).trimmingCharacters(in: .whitespaces), true)
    }

    /// Adds a value to an attribute; `excluded` (or a value typed `-x`)
    /// adds it to the values left out.
    ///
    /// - From / To: a value is kept once, and is either wanted or excluded:
    ///   adding it to one side removes it from the other.
    /// - Text / Subject: the words replace those already there, each
    ///   excluded word written `-word`, as the core reads it, and a word is
    ///   not repeated. The panel opens on the current words, selected
    ///   (`LineEdit.selectedAll`): typing replaces them, and an arrow lets
    ///   the user edit them, for instance to add `-word` after the fact
    ///   (`ui.md`, "Négation"). Adding to words the user could not see made
    ///   a second Subject… search silently narrow the first one.
    mutating func add(_ field: AttributeField, _ value: String, excluded: Bool = false) {
        let parsed = Self.parse(value)
        let v = parsed.value
        let out = excluded || parsed.excluded
        guard !v.isEmpty else { return }
        // Swift note: an `inout` parameter lets a nested function change the array
        // it is given, here one side or the other of From / To.
        func put(_ v: String, into wanted: inout [String], _ left: inout [String]) {
            left.removeAll { $0 == v }
            if !wanted.contains(v) { wanted.append(v) }
        }
        func words() -> String {
            var all: [String] = []
            for w in v.split(separator: " ").map(String.init) {
                let word = out && !w.hasPrefix("-") ? "-" + w : w
                if !all.contains(word) { all.append(word) }
            }
            return all.joined(separator: " ")
        }
        switch field {
        case .from: if out { put(v, into: &notFrom, &from) } else { put(v, into: &from, &notFrom) }
        case .to: if out { put(v, into: &notTo, &to) } else { put(v, into: &to, &notTo) }
        case .with: if out { put(v, into: &notWith, &with) } else { put(v, into: &with, &notWith) }
        case .text: text = words()
        case .subject: subject = words()
        // Groups and tags are chosen from a list (`toggleGroup`,
        // `toggleTag`), not typed.
        case .group, .tag, .date, .mailDate, .filesType: break
        }
    }

    /// Applies a choice of a date panel (`field`: Conversation date… or
    /// Mail date…): it sets the bound it has and keeps the other one, so
    /// "after 1 January" then "before 1 July" is the first half of the
    /// year. Choosing a bound again replaces it.
    mutating func setDate(_ p: DateChoice.Preset, on field: AttributeField = .date) {
        if field == .mailDate {
            if let a = p.after { mailAfter = a; mailAfterLabel = p.label }
            if let b = p.before { mailBefore = b; mailBeforeLabel = p.label }
        } else {
            if let a = p.after { after = a; afterLabel = p.label }
            if let b = p.before { before = b; beforeLabel = p.label }
        }
    }

    /// Whether `p` would leave no day between the two bounds of `field`:
    /// its lower bound at or past the current upper one, or the reverse.
    /// The panel says so on the row rather than refusing it.
    func dateIsEmpty(with p: DateChoice.Preset, on field: AttributeField = .date) -> Bool {
        let (lo0, hi0) = field == .mailDate ? (mailAfter, mailBefore) : (after, before)
        guard let lo = p.after ?? lo0, let hi = p.before ?? hi0 else { return false }
        return lo >= hi
    }

    /// The current words of Text… or Subject…, which their panel opens on
    /// (`nil` for the other attributes, whose values are added one by one).
    func words(of field: AttributeField) -> String? {
        switch field {
        case .text: text
        case .subject: subject
        case .from, .to, .with, .group, .tag, .date, .mailDate, .filesType: nil
        }
    }

    /// Removes the criterion of Text… or Subject… (its panel emptied).
    mutating func clearWords(of field: AttributeField) {
        switch field {
        case .text: text = nil
        case .subject: subject = nil
        case .from, .to, .with, .group, .tag, .date, .mailDate, .filesType: break
        }
    }

    /// Whether `field` has a value (marked "•" in the selector).
    func isActive(_ field: AttributeField) -> Bool {
        switch field {
        case .from: !from.isEmpty || !notFrom.isEmpty
        case .to: !to.isEmpty || !notTo.isEmpty
        case .with: !with.isEmpty || !notWith.isEmpty
        case .group: !groups.isEmpty || !notGroups.isEmpty || noGroup
        case .tag: !tags.isEmpty || !notTags.isEmpty || noTag
        case .text: text != nil
        case .subject: subject != nil
        case .date: after != nil || before != nil
        case .mailDate: mailAfter != nil || mailBefore != nil
        case .filesType: false // the categories are kept by the controller
        }
    }
}

/// The attributes whose value is chosen in the expanded panel ("…").
/// `date` is Conversation date…, the frequent one, listed first so that
/// `da` reaches it; `mailDate` is Mail date… (`ui.md`, "Deux critères de
/// date"). `group` (Group…) follows To…: the three attributes about people
/// come together. `tag` (Tag…, added in November 2026) follows them: like
/// Group…, a list to choose from. `with` (With…, added on 27 November
/// 2026): From… or To…, one value for both ways (`ui.md`, "Avec…").
enum AttributeField: String, CaseIterable {
    case from, to, with, group, tag, text, subject, date, mailDate
    /// Type… of the Files screen (`fichiers.md`, section 2): the
    /// categories wanted or excluded. Not in `selectorLayout`: the row is
    /// added by the controller, on that screen only.
    case filesType

    /// Name in the selector, with "…" since a value follows.
    var title: String {
        switch self {
        case .from: L("From…")
        case .to: L("To…")
        case .with: L("With…")
        case .group: L("Group…")
        case .tag: L("Tag…")
        case .text: L("Text…")
        case .subject: L("Subject…")
        case .date: L("Conversation date…")
        case .mailDate: L("Mail date…")
        case .filesType: L("Type…")
        }
    }

    /// Hidden words that also find the attribute in the selector, so that
    /// the word one thinks of reaches it even when it is not the label
    /// (`cc`, or "destinataire" in French, for "À…"). One localized string
    /// per attribute, its words separated by spaces: each language has its
    /// own synonyms, and the English one (the key) is the fallback.
    var keywords: [String] {
        let words: String = switch self {
        case .from: L("sender")
        case .to: L("recipient cc")
        case .with: L("correspondent exchange")
        case .group: L("members contacts vip team family")
        case .tag: L("label keyword")
        case .text: L("text words body")
        case .subject: L("title")
        case .date: L("when day period")
        case .mailDate: L("message")
        case .filesType: L("kind category file")
        }
        return words.split(separator: " ").map(String.init)
    }
}

/// Dates of the panels of Conversation date… and Mail date….
enum DateChoice {
    /// A choice: label, and the bound it sets (one of the two).
    struct Preset: Equatable {
        let label: String
        let after: Int?
        let before: Int?
        /// Shown at the right of the row: how six digits were read, when
        /// they make two dates ("dd mm yy" or "yy mm dd").
        var detail: String? = nil
    }

    /// Presets relative to `now`: today, last 7 days, last 30 days, this
    /// year, older than a year.
    static func presets(now: Date = Date(), calendar: Calendar = .current) -> [Preset] {
        let ts = { (d: Date) in Int(d.timeIntervalSince1970) }
        let today = calendar.startOfDay(for: now)
        let year = calendar.date(from: calendar.dateComponents([.year], from: now)) ?? today
        return [
            Preset(label: L("today"), after: ts(today), before: nil),
            Preset(label: L("last 7 days"), after: ts(today) - 6 * 86_400, before: nil),
            Preset(label: L("last 30 days"), after: ts(today) - 29 * 86_400, before: nil),
            Preset(label: L("this year"), after: ts(year), before: nil),
            Preset(label: L("older than a year"), after: nil, before: ts(now) - 365 * 86_400),
        ]
    }

    /// The order in which the Mac's region writes a date
    /// (`localisation.md`, section 3.4): France and most of Europe day
    /// first, the United States month first, Japan, China and Korea year
    /// first. A date typed with slashes or dots, and six digits, are read
    /// in that order.
    enum Order: Equatable {
        case dayFirst, monthFirst, yearFirst

        /// The order of `locale`: where the short date of its region
        /// ("dd/MM/y", "M/d/yy", "y/MM/dd") puts the day, the month and the
        /// year; the date column of the geek lists uses the same
        /// (`Format.shortPattern`), so that what is typed is read as what is
        /// shown.
        static func of(_ locale: Locale) -> Order {
            let p = Format.shortPattern(locale)
            guard let d = p.firstIndex(of: "d"), let m = p.firstIndex(of: "M") else { return .dayFirst }
            if let y = p.firstIndex(of: "y"), y < d, y < m { return .yearFirst }
            return m < d ? .monthFirst : .dayFirst
        }

        /// The order of the interface (`uiLocale`).
        static let ui = of(uiLocale)

        /// The patterns of a date typed with separators, in this order;
        /// `yyyy-MM-dd` is always understood.
        var patterns: [String] {
            switch self {
            case .dayFirst: ["d/M/yyyy", "d/M/yy", "d.M.yyyy", "d.M.yy"]
            case .monthFirst: ["M/d/yyyy", "M/d/yy", "M.d.yyyy"]
            case .yearFirst: ["yyyy/M/d", "yyyy.M.d", "yy/M/d"]
            }
        }

        /// Examples for the hint of the panel: a date with separators and
        /// six digits, both 1 October 2026.
        var examples: String {
            switch self {
            case .dayFirst: "1/10/2026, 011026"
            case .monthFirst: "10/1/2026, 100126"
            case .yearFirst: "2026/10/1, 261001"
            }
        }
    }

    /// A typed date: `2026-10-01`, or with slashes or dots in the region's
    /// order (`1/10/2026` in France, `10/1/2026` in the United States).
    /// `nil` if it is not one.
    static func parse(_ text: String, calendar: Calendar = .current, order: Order = .ui) -> Date? {
        let t = text.trimmingCharacters(in: .whitespaces)
        for format in ["yyyy-MM-dd"] + order.patterns {
            let f = DateFormatter()
            f.calendar = calendar
            f.timeZone = calendar.timeZone
            f.locale = Locale(identifier: "en_US_POSIX")
            f.dateFormat = format
            f.isLenient = false
            if let d = f.date(from: t), (1970...2100).contains(calendar.component(.year, from: d)) {
                return calendar.startOfDay(for: d)
            }
        }
        return nil
    }

    /// The dates six digits can be (`ui.md`, "Sélecteur d'attributs"): in
    /// the region's order first (`ddmmyy` in France, `mmddyy` in the United
    /// States, `yymmdd` in Japan), then `yymmdd` (`ddmmyy` for a region that
    /// puts the year first), each kept when it is a real day (`310299` is
    /// no `ddmmyy` date: no 31 February). The two readings giving the same
    /// day (`111111`) count once. The year `yy` is 20yy below 70, 19yy from
    /// 70 (no mail before 1970).
    static func sixDigits(_ text: String, calendar: Calendar = .current, order: Order = .ui) -> [(date: Date, reading: String)] {
        let t = text.trimmingCharacters(in: .whitespaces)
        guard t.count == 6, t.allSatisfy(\.isASCII), t.allSatisfy(\.isNumber) else { return [] }
        let n = t.map { Int(String($0))! }
        let pair = { (i: Int) in n[i] * 10 + n[i + 1] }
        let year = { (yy: Int) in yy < 70 ? 2000 + yy : 1900 + yy }
        // A day exists when the calendar gives back the same day, month
        // and year (`date(from:)` alone turns 31 February into 3 March).
        func day(_ d: Int, _ m: Int, _ y: Int) -> Date? {
            guard (1...12).contains(m), (1...31).contains(d) else { return nil }
            let c = DateComponents(year: y, month: m, day: d)
            guard let date = calendar.date(from: c) else { return nil }
            let back = calendar.dateComponents([.year, .month, .day], from: date)
            return back.year == y && back.month == m && back.day == d ? calendar.startOfDay(for: date) : nil
        }
        // Each reading: the day, the month and the year it takes, and how
        // the row says it.
        let ddmmyy = { day(pair(0), pair(2), year(pair(4))).map { ($0, L("dd mm yy")) } }
        let mmddyy = { day(pair(2), pair(0), year(pair(4))).map { ($0, L("mm dd yy")) } }
        let yymmdd = { day(pair(4), pair(2), year(pair(0))).map { ($0, L("yy mm dd")) } }
        let readings = switch order {
        case .dayFirst: [ddmmyy, yymmdd]
        case .monthFirst: [mmddyy, yymmdd]
        case .yearFirst: [yymmdd, ddmmyy]
        }
        var out: [(date: Date, reading: String)] = []
        for read in readings {
            if let (d, label) = read(), !out.contains(where: { $0.date == d }) { out.append((d, label)) }
        }
        return out
    }

    /// Every date the text can be: one for `2026-10-01` or `1/10/2026`,
    /// one or two for six digits.
    static func candidates(_ text: String, calendar: Calendar = .current, order: Order = .ui) -> [(date: Date, reading: String?)] {
        if let d = parse(text, calendar: calendar, order: order) { return [(d, nil)] }
        return sixDigits(text, calendar: calendar, order: order).map { ($0.date, $0.reading) }
    }

    /// The unit of a typed duration, by its first letter in English or in
    /// French, or its whole word in either language, accents ignored:
    /// `d`/`j` day, `w`/`s` week, `m` month, `y`/`a` year. Both languages
    /// are always understood, whatever the app's language: the letters do
    /// not collide (`s` is no English unit, `d` no French one).
    private static let units: [String: Calendar.Component] = {
        var u: [String: Calendar.Component] = [:]
        for w in ["d", "j", "day", "days", "jour", "jours"] { u[w] = .day }
        for w in ["w", "s", "week", "weeks", "sem", "semaine", "semaines"] { u[w] = .weekOfYear }
        for w in ["m", "month", "months", "mois"] { u[w] = .month }
        for w in ["y", "a", "year", "years", "an", "ans", "annee", "annees"] { u[w] = .year }
        return u
    }()

    /// A typed duration (`ui.md`, "Sélecteur d'attributs"): a number, then a unit
    /// (`10j`, `3 s`, `8w`, `2 years`); no number means 1 (`m` is a
    /// month). `nil` if it is not one. The count is capped at 9999 so that
    /// the date arithmetic cannot overflow; past 1970 it finds every mail
    /// anyway.
    static func duration(_ text: String) -> (count: Int, unit: Calendar.Component)? {
        let t = text.folding(options: [.caseInsensitive, .diacriticInsensitive], locale: nil)
            .trimmingCharacters(in: .whitespaces)
        let digits = t.prefix(while: { $0.isASCII && $0.isNumber })
        let word = t.dropFirst(digits.count).trimmingCharacters(in: .whitespaces)
        guard let unit = units[word] else { return nil }
        let count = digits.isEmpty ? 1 : Int(digits) ?? 0
        guard (1...9999).contains(count) else { return nil }
        return (count, unit)
    }

    /// "1 day", "3 weeks": a duration as words, for the row labels. One
    /// key per unit, whose plural variations in the catalog give "1 day"
    /// and "3 days" (`docs/localization.md`, "Plurals").
    static func amount(_ count: Int, _ unit: Calendar.Component) -> String {
        switch unit {
        case .day: L("%lld days", count)
        case .weekOfYear: L("%lld weeks", count)
        case .month: L("%lld months", count)
        default: L("%lld years", count)
        }
    }

    /// The two rows of a typed duration: newer than it (lower bound) and
    /// older than it (upper bound). Every unit counts back from `now` by
    /// the calendar: `1d` is this time yesterday, `1m` this day last month
    /// (the same rule for all four, so that `7d` and `1w` agree). The date
    /// it gives is the row's detail.
    static func durationRows(_ text: String, now: Date = Date(), calendar: Calendar = .current) -> [Preset] {
        guard let d = duration(text),
              let start = calendar.date(byAdding: d.unit, value: -d.count, to: now) else { return [] }
        let ts = Int(start.timeIntervalSince1970)
        let shown = ISO8601DateFormatter.string(from: start, timeZone: calendar.timeZone, formatOptions: [.withFullDate])
        let span = amount(d.count, d.unit)
        return [
            Preset(label: L("newer than %@", span), after: ts, before: nil, detail: shown),
            Preset(label: L("older than %@", span), after: nil, before: ts, detail: shown),
        ]
    }

    /// "after" and "before" choices for a typed date: two rows per date it
    /// can be, so four when six digits make two dates; each row then says
    /// how the digits were read.
    /// A typed duration gives its two rows instead.
    static func typed(_ text: String, now: Date = Date(), calendar: Calendar = .current, order: Order = .ui) -> [Preset] {
        let durations = durationRows(text, now: now, calendar: calendar)
        if !durations.isEmpty { return durations }
        let all = candidates(text, calendar: calendar, order: order)
        return all.flatMap { c -> [Preset] in
            let day = Int(c.date.timeIntervalSince1970)
            let shown = ISO8601DateFormatter.string(from: c.date, timeZone: calendar.timeZone, formatOptions: [.withFullDate])
            let detail = all.count > 1 ? c.reading : nil
            return [
                Preset(label: L("after %@", shown), after: day, before: nil, detail: detail),
                Preset(label: L("before %@", shown), after: nil, before: day, detail: detail),
            ]
        }
    }
}
