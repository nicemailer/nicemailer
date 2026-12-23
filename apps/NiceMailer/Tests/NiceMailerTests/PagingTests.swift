import Foundation
import Testing
@testable import NiceMailer

/// A long list loaded page by page (`AppModel.loadNextPage`,
/// `prefetchIfNearEnd`, `reloadThreads(keepDepth:)`).
///
/// The bug these tests keep away: in a deep list (All Mail of every
/// account, a few thousand rows), `ctrl-d` stopped at some row for good. A
/// page asked for by the last row was lost when a reload of the list ran
/// at the same time (the core's events: a mail marked read, a sync), and
/// nothing asked again.
@MainActor
struct PagingTests {
    /// 300 threads in the Inbox, served by pages, the cursor being the
    /// offset after a generation number that changes with each list read
    /// from the top (a reload): a page asked with the cursor of an older
    /// generation is stale for the model, as with a list that changed.
    final class Paged: @unchecked Sendable {
        private let lock = NSLock()
        private var generation = 0
        var total = 300

        func answer(_ method: String, _ params: [String: Any]) -> Any {
            guard method == "list_threads" else { return Fixture.answer(method, params) }
            lock.lock()
            let start: Int
            if let cursor = params["cursor"] as? String, let offset = Int(cursor.split(separator: ":")[1]) {
                start = offset
            } else {
                generation += 1
                start = 0
            }
            let gen = generation
            lock.unlock()
            let limit = params["limit"] as? Int ?? 60
            let end = min(total, start + limit)
            let items = (start..<end).map { Fixture.thread($0 + 1) }
            let next: Any = end < total ? "\(gen):\(end)" : NSNull()
            return ["items": items, "next_cursor": next, "as_of": Fixture.position]
        }
    }

    let paged = Paged()
    let core: FakeCore
    let model = AppModel()

    init() async {
        let paged = self.paged
        core = FakeCore { paged.answer($0, $1) }
        await model.attach(core)
        _ = await eventually { model.threads.count == 60 }
    }

    /// A pure function: the next page is needed from half a page before
    /// the end of the loaded rows.
    @Test func theNextPageIsNeededNearTheEnd() {
        #expect(!AppModel.needsNextPage(selected: nil, count: 60))
        #expect(!AppModel.needsNextPage(selected: 0, count: 60))
        #expect(!AppModel.needsNextPage(selected: 60 - AppModel.prefetchMargin - 1, count: 60))
        #expect(AppModel.needsNextPage(selected: 60 - AppModel.prefetchMargin, count: 60))
        #expect(AppModel.needsNextPage(selected: 59, count: 60))
        // An empty list has nothing to select, but asks.
        #expect(AppModel.needsNextPage(selected: 0, count: 0))
    }

    /// Moving the cursor down the list, as `j` or `ctrl-d` do, loads the
    /// rows that follow without any row appearing on screen, up to the end
    /// of the list, each thread once.
    @Test func theCursorLoadsTheNextPages() async {
        #expect(model.threads.count == 60)
        model.selectNext(10)
        try? await Task.sleep(for: .milliseconds(50))
        #expect(model.threads.count == 60, "far from the end: nothing more")
        model.selectNext(25)
        #expect(await eventually { model.threads.count == 120 })
        for _ in 0..<30 {
            model.selectNext(20)
            _ = await eventually { !AppModel.needsNextPage(selected: model.threads.firstIndex { $0.id == model.selectedThreadId }, count: model.threads.count) || model.nextCursor == nil }
        }
        #expect(model.threads.count == paged.total)
        #expect(Set(model.threads.map(\.id)).count == paged.total)
        #expect(model.nextCursor == nil)
    }

    /// A page that arrives while a reload of the list runs: the reload
    /// loads it too instead of putting the list back to its depth of the
    /// start. Before, the list shrank back and the cursor stayed stuck.
    @Test func aReloadKeepsThePageLoadedMeanwhile() async {
        core.delays["list_threads"] = .milliseconds(100)
        // The cursor near the end asks for the next page…
        model.selectNext(50)
        try? await Task.sleep(for: .milliseconds(30))
        // …and a reload starts while it loads, and ends after it.
        await model.reloadThreads(keepDepth: true)
        #expect(model.threads.count == 120)
        try? await Task.sleep(for: .milliseconds(250))
        #expect(model.threads.count >= 120)
    }

    /// A page dropped because a reload replaced the cursor meanwhile is
    /// asked again with the new cursor.
    @Test func aDroppedPageIsAskedAgain() async {
        core.delays["list_threads"] = .milliseconds(100)
        // A reload starts first…
        let reload = Task { await model.reloadThreads(keepDepth: true) }
        try? await Task.sleep(for: .milliseconds(30))
        // …the page asked meanwhile comes back with a stale cursor.
        model.selectNext(50)
        await reload.value
        #expect(await eventually { model.threads.count == 120 })
        #expect(Set(model.threads.map(\.id)).count == 120)
    }

    // MARK: First and last mail (ctrl-shift-u, ctrl-shift-d)

    /// The last mail is the real one, not the last one loaded: the rest of
    /// the list is read, then the cursor moves, once.
    @Test func theLastMailIsTheEndOfTheList() async {
        core.delays["list_threads"] = .milliseconds(20)
        model.selectLast()
        #expect(model.selectedThreadId == 1, "the cursor waits for the rows")
        #expect(await eventually { model.selectedThreadId == 300 })
        #expect(model.threads.map(\.id) == Array(1...300), "each mail once, in order")
        #expect(model.nextCursor == nil)
        #expect(model.flash == nil)
        // Loaded: at once, both ways.
        let calls = core.calls("list_threads").count
        model.selectFirst()
        #expect(model.selectedThreadId == 1)
        model.selectLast()
        #expect(model.selectedThreadId == 300)
        #expect(core.calls("list_threads").count == calls)
    }

    /// ⇧⌘↓: the mails not loaded yet are marked too, once all are there.
    @Test func marksGoToTheEndOfTheList() async {
        core.delays["list_threads"] = .milliseconds(20)
        model.selectNext(9)
        model.markToLast()
        #expect(model.marked.isEmpty, "nothing marked while the rows are read")
        #expect(await eventually { model.selectedThreadId == 300 })
        #expect(model.marked == Set(10...300))
        #expect(model.targetThreads.count == 291)
        // A refresh keeps the marks.
        await model.reloadThreads(keepDepth: true)
        #expect(model.marked == Set(10...300))
        model.markToFirst()
        #expect(model.selectedThreadId == 1 && model.marked == Set(1...300))
    }

    /// Stopped on the way, it marks nothing; of two keys pressed during the
    /// wait, the last one decides.
    @Test func theLastKeyDecidesWhetherTheWayIsMarked() async {
        core.delays["list_threads"] = .milliseconds(50)
        model.markToLast()
        #expect(model.cancelListEnd())
        try? await Task.sleep(for: .milliseconds(150))
        #expect(model.marked.isEmpty && model.selectedThreadId == 1)
        model.markToLast()
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 300 })
        #expect(model.marked.isEmpty)
    }

    /// A list long to read says so; a key held does not start again.
    @Test func aLongWayToTheEndSaysSo() async {
        core.delays["list_threads"] = .milliseconds(400)
        model.selectLast()
        #expect(model.flash == nil)
        #expect(await eventually { model.flash == L("Loading the list to its end…") })
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 300 })
        #expect(core.calls("list_threads").filter { $0["cursor"] != nil }.count == 2, "300 rows, 60 loaded, 200 at most at once")
        #expect(model.flash == nil)
    }

    /// Choosing another mail stops the wait: the cursor stays on it.
    @Test func choosingAMailStopsTheWayToTheEnd() async {
        core.delays["list_threads"] = .milliseconds(50)
        model.selectLast()
        model.selectNext(1)
        #expect(!model.cancelListEnd(), "stopped already")
        try? await Task.sleep(for: .milliseconds(200))
        #expect(model.selectedThreadId == 2)
        #expect(model.threads.count == 60)
        // And it can start again.
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 300 })
    }

    /// Another list meanwhile: it is not given the rows of the one before.
    @Test func anotherListMeanwhileKeepsItsRows() async {
        core.delays["list_threads"] = .milliseconds(50)
        model.selectLast()
        model.sort = "modified"
        // Any call, not the last one: the two requests leave together, and
        // may reach the core in either order.
        #expect(await eventually { core.calls("list_threads").contains { $0["sort"] as? String == "modified" } })
        try? await Task.sleep(for: .milliseconds(250))
        #expect(model.threads.count == 60)
        #expect(model.selectedThreadId == 1)
    }

    /// The core fails on the way: the list and the cursor stay, and the key
    /// can be pressed again.
    @Test func aFailureOnTheWayLeavesTheListAsItWas() async {
        let answer = core.handler
        core.handler = { method, params in
            method == "list_threads" ? CoreClient.RPCError(code: 1, message: "no") : answer(method, params)
        }
        model.selectLast()
        #expect(await eventually { model.lastError != nil })
        #expect(model.selectedThreadId == 1 && model.threads.count == 60)
        core.handler = answer
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 300 })
    }

    /// Back at the top of a very long list, what was read to reach its end
    /// goes: a refresh reads again as many rows as are loaded.
    @Test func goingBackToTheTopOfAVeryLongListCutsIt() async {
        paged.total = 2500
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 2500 })
        model.selectFirst()
        #expect(model.selectedThreadId == 1)
        #expect(model.threads.map(\.id) == Array(1...60))
        // The next pages follow as before.
        model.selectNext(50)
        #expect(await eventually { model.threads.map(\.id) == Array(1...120) })
        // A refresh of the whole list under way, for the rows cut, does not
        // bring them back.
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 2500 })
        core.delays["list_threads"] = .milliseconds(20)
        let refresh = Task { await model.reloadThreads(keepDepth: true) }
        try? await Task.sleep(for: .milliseconds(70))
        model.selectFirst()
        await refresh.value
        #expect(model.threads.map(\.id) == Array(1...120) && model.selectedThreadId == 1)
        core.delays = [:]
        // Marks may be on the rows further down: the list stays then.
        model.selectLast()
        #expect(await eventually { model.selectedThreadId == 2500 })
        model.marked = [2400]
        model.selectFirst()
        #expect(model.threads.count == 2500 && model.marked == [2400])
    }
}
