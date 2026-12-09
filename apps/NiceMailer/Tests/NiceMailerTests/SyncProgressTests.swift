import Foundation
import Testing
@testable import NiceMailer

/// The synchronization in progress, said in the status bar
/// (`AppModel+Sync.swift`, `docs/sync.md`, "Progress").
@MainActor
struct SyncProgressTests {
    typealias Activity = AppModel.SyncActivity

    /// A `SyncProgress` as the core sends it: transient, without `seq`.
    static func event(account: Int = 1, folder: Int? = 1, stage: String = "headers", done: Int, total: Int) -> CoreClient.Event {
        var params: [String: JSONValue] = [
            "account_id": .int(account), "stage": .string(stage), "done": .int(done), "total": .int(total),
        ]
        params["folder_id"] = folder.map { .int($0) } ?? .other
        return CoreClient.Event(method: "SyncProgress", epoch: "e", seq: nil, params: params)
    }

    static func folder(_ id: Int, role: String, account: Int = 1, accountName: String = "perso", pending: Bool? = nil) throws -> FolderView {
        let p = pending.map { #", "first_sync_pending": \#($0)"# } ?? ""
        let json = #"{"id": \#(id), "role": "\#(role)", "name": "\#(role)", "letter": null, "category": null, "total_count": 0, "unread_count": 0, "move_targets": [], "account_id": \#(account), "account_name": "\#(accountName)", "account_kind": "imap"\#(p)}"#
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return try decoder.decode(FolderView.self, from: Data(json.utf8))
    }

    let t0 = ContinuousClock.now

    func activity(_ stage: Activity.Stage, folder: Int? = 1, done: Int, total: Int, account: Int = 1, after s: Int = 0) -> Activity {
        Activity(accountId: account, stage: stage, folderId: folder, done: done, total: total, at: t0 + .seconds(s))
    }

    // MARK: Reading the events

    @Test func anEventGivesItsActivity() {
        let a = AppModel.syncActivity(Self.event(done: 3, total: 10), now: t0)
        #expect(a == activity(.headers, done: 3, total: 10))
        // The bodies come without a folder.
        let b = AppModel.syncActivity(Self.event(folder: nil, stage: "bodies", done: 1, total: 2), now: t0)
        #expect(b?.stage == .bodies && b?.folderId == nil)
        // Another event, an unknown stage, a missing number: none.
        #expect(AppModel.syncActivity(CoreClient.Event(method: "AiProgress", epoch: "e", seq: nil, params: [:]), now: t0) == nil)
        #expect(AppModel.syncActivity(Self.event(stage: "flags", done: 1, total: 2), now: t0) == nil)
        var partial = Self.event(done: 1, total: 2)
        partial = CoreClient.Event(method: partial.method, epoch: "e", seq: nil, params: partial.params.filter { $0.key != "total" })
        #expect(AppModel.syncActivity(partial, now: t0) == nil)
    }

    /// An activity replaces the previous one of its account and stage, and
    /// its end removes it; the stages of an account are kept apart.
    @Test func anActivityEndsWhenItReachesItsTotal() {
        var all: [String: Activity] = [:]
        all = AppModel.applying(activity(.headers, done: 0, total: 10), to: all)
        all = AppModel.applying(activity(.bodies, folder: nil, done: 1, total: 5), to: all)
        all = AppModel.applying(activity(.headers, done: 4, total: 10), to: all)
        #expect(all.count == 2)
        #expect(all["1-headers"]?.done == 4)
        all = AppModel.applying(activity(.headers, done: 10, total: 10), to: all)
        #expect(all.keys.sorted() == ["1-bodies"])
        all = AppModel.applying(activity(.bodies, folder: nil, done: 5, total: 5), to: all)
        #expect(all.isEmpty)
    }

    /// The core sends no end when a pass is cut: an activity it no longer
    /// speaks of ends after `syncStale`.
    @Test func aSilentActivityEnds() {
        let all = ["1-headers": activity(.headers, done: 4, total: 10), "2-bodies": activity(.bodies, folder: nil, done: 1, total: 9, account: 2, after: 20)]
        #expect(AppModel.pruned(all, now: t0 + .seconds(29)).count == 2)
        #expect(AppModel.pruned(all, now: t0 + .seconds(31)).keys.sorted() == ["2-bodies"])
        #expect(AppModel.pruned(all, now: t0 + .seconds(51)).isEmpty)
    }

    // MARK: The line of the status bar

    @Test func theLineSaysTheHeadersFirstThenWhatIsLeftOfTheBodies() throws {
        let folders = [try Self.folder(1, role: "inbox")]
        let line = { (a: [Activity], names: FolderNames) in
            AppModel.syncLine(a, folders: folders, names: names, severalAccounts: false)
        }
        #expect(line([], .english) == nil)
        let headers = activity(.headers, done: 300, total: 829)
        let bodies = activity(.bodies, folder: nil, done: 100, total: 829, after: 1)
        #expect(line([headers], .english) == L("Importing %@: %@ of %@", "Inbox", AppModel.count(300), AppModel.count(829)))
        // The folder as `[folder_names]` names it.
        #expect(line([headers], FolderNames(byRole: ["inbox": "Réception"]))?.contains("Réception") == true)
        // Headers and bodies together: the headers, even older.
        #expect(line([bodies, headers], .english) == line([headers], .english))
        #expect(line([bodies], .english) == L("Downloading mails: %@ left", AppModel.count(729)))
        // A folder not listed yet.
        #expect(line([activity(.headers, folder: 99, done: 5, total: 10)], .english) == L("Importing mails: %@ of %@", "5", "10"))
    }

    @Test func withSeveralAccountsTheAccountComesFirst() throws {
        let folders = [try Self.folder(1, role: "inbox"), try Self.folder(13, role: "inbox", account: 2, accountName: "pro")]
        let a = activity(.headers, folder: 13, done: 1, total: 2, account: 2)
        #expect(AppModel.syncLine([a], folders: folders, names: .english, severalAccounts: true)?.hasPrefix("pro · ") == true)
        #expect(AppModel.syncLine([a], folders: folders, names: .english, severalAccounts: false)?.hasPrefix("pro") == false)
    }

    /// The archiving of the old mail comes after the headers and before
    /// the bodies, with the user's name of Archive.
    @Test func theLineSaysTheArchivingBeforeTheBodies() throws {
        let folders = [try Self.folder(1, role: "inbox")]
        let line = { (a: [Activity], names: FolderNames) in
            AppModel.syncLine(a, folders: folders, names: names, severalAccounts: false)
        }
        let archiving = activity(.archiving, folder: nil, done: 3000, total: 18000)
        let bodies = activity(.bodies, folder: nil, done: 1, total: 9, after: 1)
        let headers = activity(.headers, done: 1, total: 9)
        let said = L("Moving old mail to %@ on the server: %@ of %@", "Archive", AppModel.count(3000), AppModel.count(18000))
        #expect(line([archiving], .english) == said)
        #expect(line([bodies, archiving], .english) == said)
        #expect(line([archiving, headers], .english) == line([headers], .english))
        #expect(line([archiving], FolderNames(byRole: ["archive": "Classés"]))?.contains("Classés") == true)
        // Read from its event, without a folder.
        let e = AppModel.syncActivity(Self.event(folder: nil, stage: "archiving", done: 0, total: 5), now: t0)
        #expect(e?.stage == .archiving && e?.folderId == nil)
    }

    /// A batch of 1,000 moves may take a minute on a slow server: the
    /// archiving is not taken as ended after 30 s, but after 120.
    @Test func theArchivingWaitsLongerBeforeItIsTakenAsEnded() {
        let all = ["1-archiving": activity(.archiving, folder: nil, done: 1000, total: 18000),
                   "1-headers": activity(.headers, done: 4, total: 10)]
        #expect(AppModel.pruned(all, now: t0 + .seconds(31)).keys.sorted() == ["1-archiving"])
        #expect(AppModel.pruned(all, now: t0 + .seconds(119)).keys.sorted() == ["1-archiving"])
        #expect(AppModel.pruned(all, now: t0 + .seconds(121)).isEmpty)
    }

    // MARK: The empty list

    /// What an empty list says while a first synchronization fills it,
    /// rather than "No mail".
    @Test func anEmptyListSaysWhatItWaitsFor() throws {
        let inbox = try Self.folder(1, role: "inbox", pending: true)
        let archive = try Self.folder(3, role: "archive", pending: true)
        let text = { (listed: [FolderView], a: [Activity]) in
            AppModel.emptyListText(listed: listed, activities: a, names: .english)
        }
        // Nothing said yet by the core: waiting.
        #expect(text([inbox], [])?.title == L("Waiting for the first synchronization…"))
        // The archiving of its account: how far, and that the Inbox is next.
        let archiving = activity(.archiving, folder: nil, done: 2000, total: 18000)
        let w = text([inbox], [archiving])
        #expect(w?.title == L("Moving old mail to %@ on the server: %@ of %@", "Archive", AppModel.count(2000), AppModel.count(18000)))
        #expect(w?.detail == L("%@ is imported right after.", "Inbox"))
        // The archiving of another account says nothing of this Inbox, nor
        // to a list that is not an Inbox.
        #expect(text([inbox], [activity(.archiving, folder: nil, done: 1, total: 9, account: 2)])?.title == L("Waiting for the first synchronization…"))
        #expect(text([archive], [archiving])?.title == L("Waiting for the first synchronization…"))
        // The headers of the listed folder: how far, before anything else.
        let headers = activity(.headers, done: 300, total: 1200)
        #expect(text([inbox], [archiving, headers])?.title == L("Importing %@: %@ of %@", "Inbox", AppModel.count(300), AppModel.count(1200)))
        // The headers of another folder: not this list's.
        #expect(text([inbox], [activity(.headers, folder: 3, done: 1, total: 9)])?.title == L("Waiting for the first synchronization…"))
        // Synchronized (or a core that does not say): truly empty.
        let done = try Self.folder(1, role: "inbox", pending: false)
        #expect(text([done], []) == nil)
        #expect(text([try Self.folder(1, role: "inbox")], []) == nil)
        #expect(text([], []) == nil)
        // The bodies say nothing to a list: its rows come with the headers.
        #expect(text([done], [activity(.bodies, folder: nil, done: 1, total: 9)]) == nil)
    }

    /// The numbers follow the region: grouped as the reader writes them.
    @Test func theNumbersAreGroupedAsTheRegionWritesThem() {
        #expect(AppModel.count(44829, locale: Locale(identifier: "en_US")) == "44,829")
        // French groups with a narrow no-break space.
        let fr = AppModel.count(44829, locale: Locale(identifier: "fr_FR"))
        #expect(fr.filter(\.isNumber) == "44829" && fr.count == 6 && !fr.contains(","))
    }

    // MARK: Through the model

    /// The events reach the model as the stream gives them: transient,
    /// they reload nothing and take no place in the sequence.
    @Test func theModelFollowsTheEvents() {
        let model = AppModel()
        model.handle(Self.event(done: 0, total: 829))
        #expect(model.syncActivity["1-headers"]?.done == 0)
        #expect(model.syncLine?.contains("829") == true)
        model.handle(Self.event(done: 829, total: 829))
        #expect(model.syncActivity.isEmpty && model.syncLine == nil)
    }
}
