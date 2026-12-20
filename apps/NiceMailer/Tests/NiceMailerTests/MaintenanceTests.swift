import Foundation
import Sparkle
import Testing
@testable import NiceMailer

/// The core in maintenance (`CoreMaintenance`, `docs/updates.md`): the
/// error read as the core sends it, what the app says, and the wait.
@MainActor
struct MaintenanceTests {
    /// An error line of the core, as `CoreClient` reads it.
    func error(_ data: [String: Any], code: Int = 1003) -> CoreClient.RPCError {
        CoreClient.rpcError(["code": code, "message": "m", "data": data])
    }

    @Test func theErrorIsReadAsTheCoreSendsIt() throws {
        // As `nm_api::Maintenance` serializes it.
        let m = try #require(CoreMaintenance(error: error(["reason": "migration", "from": 9, "to": 13, "at": 11, "since": 1000])))
        #expect(m == CoreMaintenance(reason: .migration, from: 9, to: 13, at: 11, since: 1000))
        #expect(m.isTransient)
        #expect(CoreMaintenance(error: error(["reason": "newer_schema", "from": 14, "to": 13, "since": 1]))?.reason == .newerSchema)
        let failed = try #require(CoreMaintenance(error: error(["reason": "migration_failed", "since": 1, "message": "disque plein"])))
        #expect(failed.reason == .migrationFailed && !failed.isTransient && failed.message == "disque plein")
        // Another error, or a maintenance without its data: not one.
        #expect(CoreMaintenance(error: error(["reason": "update", "since": 1], code: 1001)) == nil)
        #expect(CoreMaintenance(error: CoreClient.rpcError(["code": 1003, "message": "m"])) == nil)
        #expect(CoreMaintenance(error: CoreClient.ConnectionError.closed) == nil)
    }

    @Test func eachMaintenanceSaysWhatHappensAndWhatToDo() {
        let now = Date(timeIntervalSince1970: 1075)
        let migration = CoreMaintenance(reason: .migration, from: 9, to: 13, at: 11, since: 1000)
        let text = migration.text(now: now)
        #expect(text.contains("13") && text.contains("9") && text.contains("11"))
        #expect(text.contains(L("%lld min %lld s", 1, 15)))
        #expect(CoreMaintenance(reason: .migration, from: 9, to: 13, since: 1042).text(now: now).contains(L("%lld s", 33)))
        #expect(CoreMaintenance(reason: .update, since: 1).text(now: now) == L("NiceMailer is being updated. It opens again as soon as the new version is installed."))
        #expect(CoreMaintenance(reason: .newerSchema, from: 14, to: 13, since: 1).text().contains("14"))
        #expect(CoreMaintenance(reason: .migrationFailed, since: 1, message: "disque plein").text().contains("disque plein"))
        #expect(CoreMaintenance(reason: .update, since: 1).shortText == L("updating NiceMailer…"))
        #expect(migration.shortText == L("upgrading the mailbox…"))
    }

    /// An update, then a migration (the new core upgrading the mailbox),
    /// then served: the screen follows each answer of the probe, then the
    /// wait ends.
    @Test func theAppWaitsWhileTheMaintenanceEndsByItself() async {
        let model = AppModel()
        var answers: [CoreMaintenance?] = [CoreMaintenance(reason: .migration, from: 9, to: 13, at: 9, since: 1), nil]
        var shown: [String] = []
        let served = await model.waitOutMaintenance(CoreMaintenance(reason: .update, since: 1), every: .milliseconds(1)) {
            if case .maintenance(_, let short) = model.status { shown.append(short) }
            return answers.removeFirst()
        }
        #expect(served)
        #expect(shown == [L("updating NiceMailer…"), L("upgrading the mailbox…")])
        #expect(model.lastMaintenance == nil)
    }

    /// A maintenance only the user can end: not waited for, its reason
    /// shown, kept for "Try Again" and the core's log.
    @Test func aMaintenanceOnlyTheUserCanEndIsShown() async {
        let model = AppModel()
        var probes = 0
        let failed = CoreMaintenance(reason: .migrationFailed, from: 9, to: 13, since: 1, message: "disque plein")
        let served = await model.waitOutMaintenance(CoreMaintenance(reason: .migration, from: 9, to: 13, since: 1),
                                                    every: .milliseconds(1)) {
            probes += 1
            return failed
        }
        #expect(!served)
        #expect(probes == 1)
        #expect(model.status == .failed(failed.text()))
        #expect(model.lastMaintenance == failed)
    }

    /// The core of another version than the app (the one launched before
    /// the update) is restarted, once, and only the agent's.
    @Test func aCoreOfAnotherVersionIsRestartedOnce() {
        let restart = AppModel.coreNeedsRestart
        #expect(restart("0.1.0", "0.2.0", .enabled, false))
        #expect(!restart("0.2.0", "0.2.0", .enabled, false))
        #expect(!restart("0.1.0", "0.2.0", .enabled, true), "once a launch")
        #expect(!restart("0.1.0", "0.2.0", .notBundled, false), "a core started by hand")
        #expect(!restart("0.1.0", nil, .enabled, false), "no version: swift run")
    }

    /// A core refused by the check of its signature is restarted only when
    /// its program was replaced on disk (NiceMailer.app replaced by hand
    /// while its core ran), only the agent's, and once a launch.
    @Test func aCoreWhoseProgramWasReplacedIsRestartedOnce() {
        let restart = AppModel.refusedCoreNeedsRestart
        #expect(restart(true, .enabled, false))
        #expect(!restart(false, .enabled, false), "another program on the socket")
        #expect(!restart(true, .enabled, true), "once a launch")
        #expect(!restart(true, .notBundled, false), "a core started by hand")
        #expect(!restart(true, .requiresApproval, false))
    }

    /// The app, refused by the core still running the program of the
    /// version replaced: restarted once, saying so while the new core
    /// starts; refused again, the error and "Try Again", which restarts
    /// it; another program: the error with its path, never a restart.
    @Test func aRefusedCoreIsRestartedThenShown() async {
        let model = AppModel()
        var restarts = 0
        let replaced = CoreSignature.Refusal(why: "signature refused (-67034)", programReplaced: true)
        await model.handleRefusedCore(socket: "/tmp/nm/core.sock", refusal: replaced, agent: .enabled) { restarts += 1 }
        #expect(restarts == 1)
        #expect(model.startupPhase == .restartingCore)
        #expect(model.startupPhase.message == L("Restarting the core on the new version…"))
        #expect(!model.refusedReplacedCore)

        await model.handleRefusedCore(socket: "/tmp/nm/core.sock", refusal: replaced, agent: .enabled) { restarts += 1 }
        #expect(restarts == 1)
        #expect(model.refusedReplacedCore)
        #expect(model.status == .failed(L("The core still running is the one of the version of NiceMailer that was replaced: the app does not talk to it. Try Again restarts it on the new version.")))

        let other = CoreSignature.Refusal(why: "signature refused (-67050)", programReplaced: false, program: "/tmp/other")
        await model.handleRefusedCore(socket: "/tmp/nm/core.sock", refusal: other, agent: .enabled) { restarts += 1 }
        #expect(restarts == 1)
        #expect(!model.refusedReplacedCore)
        #expect(model.status == .failed(L("The program at %@ is not NiceMailer's core (%@): the app does not talk to it.", "/tmp/nm/core.sock", "/tmp/other")))
    }

    /// Without the agent (a core started by hand), a core whose program was
    /// replaced is not restarted: the error says so.
    @Test func aRefusedCoreWithoutTheAgentIsShown() async {
        let model = AppModel()
        var restarts = 0
        let replaced = CoreSignature.Refusal(why: "no code for the peer", programReplaced: true)
        await model.handleRefusedCore(socket: "/tmp/nm/core.sock", refusal: replaced, agent: .notBundled) { restarts += 1 }
        #expect(restarts == 0)
        #expect(model.refusedReplacedCore)
        if case .failed = model.status {} else { Issue.record("not failed: \(model.status)") }
    }

    /// The words of each refusal; without the path of the peer's program,
    /// the sentence of before.
    @Test func eachRefusalSaysWhatHappened() {
        let socket = "/tmp/nm/core.sock"
        typealias E = CoreClient.ConnectionError
        let replaced = E.notOurCore(socket: socket, refusal: .init(why: "x", programReplaced: true)).localizedDescription
        #expect(replaced.contains(L("Try Again")))
        let unknown = E.notOurCore(socket: socket, refusal: .init(why: "x", programReplaced: false)).localizedDescription
        #expect(unknown == L("The program at %@ is not NiceMailer's core: the app does not talk to it.", socket))
        let named = E.notOurCore(socket: socket, refusal: .init(why: "x", programReplaced: false, program: "/tmp/p")).localizedDescription
        #expect(named.contains("/tmp/p") && named.contains(socket))
    }

    /// Sparkle starts only in a bundle that names its feed and key, never
    /// in a UI scenario.
    @Test func updatesNeedABundleAFeedAndAKey() {
        let app = URL(fileURLWithPath: "/Applications/NiceMailer.app")
        let info: [String: Any] = ["SUFeedURL": "https://example.org/appcast.xml", "SUPublicEDKey": "abc="]
        #expect(Updater.isConfigured(info: info, bundleURL: app, scripted: false))
        #expect(!Updater.isConfigured(info: info, bundleURL: app, scripted: true))
        #expect(!Updater.isConfigured(info: info, bundleURL: URL(fileURLWithPath: "/tmp/debug"), scripted: false))
        #expect(!Updater.isConfigured(info: ["SUFeedURL": "https://example.org/appcast.xml"], bundleURL: app, scripted: false))
        #expect(!Updater.isConfigured(info: ["SUFeedURL": "", "SUPublicEDKey": "abc="], bundleURL: app, scripted: false))
        #expect(!Updater.isConfigured(info: nil, bundleURL: app, scripted: false))
    }

    /// A daily silent check that finds no newer version (`SUNoUpdateError`) is
    /// distinguished from real update errors so it is not logged as a failure.
    @Test func noUpdateErrorIsRecognized() {
        let upToDate = NSError(domain: SUSparkleErrorDomain, code: Int(SUError.noUpdateError.rawValue))
        let canceled = NSError(domain: SUSparkleErrorDomain, code: Int(SUError.installationCanceledError.rawValue))
        let downloadFailed = NSError(domain: SUSparkleErrorDomain, code: Int(SUError.downloadError.rawValue))
        let otherDomain = NSError(domain: NSCocoaErrorDomain, code: Int(SUError.noUpdateError.rawValue))
        #expect(Updater.isNoUpdateError(upToDate))
        #expect(Updater.isNoUpdateError(canceled))
        #expect(!Updater.isNoUpdateError(downloadFailed))
        #expect(!Updater.isNoUpdateError(otherDomain))
    }

    /// A model without a core: preparing an update does not wait for an
    /// answer that cannot come, and cancelling only acts after preparing.
    @Test func preparingWithoutACoreGoesOn() async {
        let model = AppModel()
        await model.prepareUpdate(limit: .milliseconds(10))
        #expect(model.installingUpdate)
        let fresh = AppModel()
        await fresh.cancelUpdate()
        #expect(!fresh.installingUpdate)
    }
}
