import AppKit
import os
import Sparkle

/// The updates of NiceMailer, by Sparkle (`docs/updates.md`,
/// `specifications/mise-a-jour.md`).
///
/// Sparkle reads the feed of the releases (`SUFeedURL` of Info.plist, an
/// `appcast.xml` signed with the EdDSA key whose public half is
/// `SUPublicEDKey`), checks once a day without prompting
/// (`SUEnableAutomaticChecks`), silently downloads a newer version in the
/// background (`SUAutomaticallyUpdate`), verifies its signature, and installs
/// it when the app quits (reminding the user after a week if the app has
/// stayed open). What NiceMailer adds is the core: it runs on its own (a
/// launch agent), from the bundle being replaced, and serves other clients
/// (the CLI, an AI agent). So just before Sparkle installs, the app calls
/// `prepare_update` (`AppModel.prepareUpdate`): the core stops serving and
/// syncing, and stays alive in maintenance until it sees its program
/// replaced, then leaves for launchd to start the new one.
///
/// Two moments Sparkle installs at, two hooks:
/// - "Install and Relaunch": Sparkle asks whether to postpone the relaunch
///   (`shouldPostponeRelaunchForUpdate`); the app prepares the core, then
///   lets Sparkle go on.
/// - "Install on quit" (an update downloaded in the background, installed
///   when the app quits): Sparkle says so in advance
///   (`willInstallUpdateOnQuit`); at quit, the app delays its termination
///   the time to prepare the core (`AppDelegate.applicationShouldTerminate`).
///
/// An update that fails after the preparation (`didAbortWithError`):
/// `cancel_update`, and the core serves again. If the app dies in between,
/// the core leaves the maintenance after `core.update_timeout_secs`, or at
/// the next launch of the app (`AppModel.connect`).
///
/// Swift note: `SPUUpdaterDelegate` is `@MainActor` (`NS_SWIFT_UI_ACTOR` in
/// Sparkle 2), so Sparkle invokes every delegate method on the main actor;
/// pure helpers tested off-actor are marked `nonisolated`.
@MainActor
final class Updater: NSObject, SPUUpdaterDelegate {
    /// The one updater of the app.
    static let shared = Updater()

    /// The model, to prepare the core; set by `start`.
    private(set) weak var model: AppModel?
    private var controller: SPUStandardUpdaterController?
    /// Sparkle will install the update downloaded when the app quits.
    private(set) var installsOnQuit = false

    /// Whether "Check for Updates…" can be used: Sparkle started.
    var canCheck: Bool { controller != nil }

    /// Whether this app can update itself: an app bundle (not `swift run`)
    /// whose Info.plist names a feed and the public key that signs it, and
    /// not a UI scenario, which must never touch the network or replace the
    /// app. A development build made without the key has no updates
    /// (`scripts/make-bundle.sh`). A pure function, tested.
    nonisolated static func isConfigured(info: [String: Any]?, bundleURL: URL, scripted: Bool) -> Bool {
        guard !scripted, bundleURL.pathExtension == "app" else { return false }
        let feed = info?["SUFeedURL"] as? String ?? ""
        let key = info?["SUPublicEDKey"] as? String ?? ""
        return !feed.isEmpty && !key.isEmpty
    }

    /// Starts Sparkle once: it checks for updates once a day in the
    /// background (`SUEnableAutomaticChecks`), downloads a newer version
    /// silently (`SUAutomaticallyUpdate`), and installs it when the app
    /// quits.
    func start(model: AppModel) {
        self.model = model
        guard controller == nil,
              Self.isConfigured(info: Bundle.main.infoDictionary, bundleURL: Bundle.main.bundleURL, scripted: UIScript.isActive)
        else { return }
        controller = SPUStandardUpdaterController(startingUpdater: true, updaterDelegate: self, userDriverDelegate: nil)
    }

    /// The menu "Check for Updates…".
    func checkForUpdates() {
        controller?.checkForUpdates(nil)
    }

    /// Whether a Sparkle error only means the app is already up to date (or
    /// the user canceled admin authorization): Sparkle reports `noUpdateError`
    /// through `didAbortWithError` after a silent check finds no newer
    /// version, which is not a failure. Pure function, tested.
    nonisolated static func isNoUpdateError(_ error: Error) -> Bool {
        let nsError = error as NSError
        guard nsError.domain == SUSparkleErrorDomain else { return false }
        return nsError.code == Int(SUError.noUpdateError.rawValue)
            || nsError.code == Int(SUError.installationCanceledError.rawValue)
    }

    // MARK: - SPUUpdaterDelegate

    /// "Install and Relaunch": the core is prepared before Sparkle replaces
    /// the bundle and relaunches the app. Returning true postpones the
    /// relaunch until `installHandler` is called.
    func updater(_ updater: SPUUpdater, shouldPostponeRelaunchForUpdate item: SUAppcastItem,
                 untilInvokingBlock installHandler: @escaping () -> Void) -> Bool {
        Task {
            await self.model?.prepareUpdate()
            installHandler()
        }
        return true
    }

    /// An update downloaded silently in the background will be installed when
    /// the app quits: noted synchronously for `AppDelegate.applicationShouldTerminate`.
    /// False: Sparkle installs it at quit by itself and still reminds the
    /// user after a week (`SUScheduledImpatientCheckInterval`) if the app
    /// stays open.
    func updater(_ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
                 immediateInstallationBlock immediateInstallHandler: @escaping () -> Void) -> Bool {
        installsOnQuit = true
        let version = item.displayVersionString
        UpdaterLog.log.info("update \(version, privacy: .public) ready to install on quit")
        return false
    }

    /// The update failed (download, signature, installation): if the core
    /// was prepared, it serves again. A daily background check that finds no
    /// newer version (`SUNoUpdateError`) is ignored for logging.
    func updater(_ updater: SPUUpdater, didAbortWithError error: Error) {
        if !Self.isNoUpdateError(error) {
            UpdaterLog.log.error("update aborted: \(error.localizedDescription, privacy: .public)")
        }
        Task {
            await self.model?.cancelUpdate()
        }
    }
}

/// The log of the updates, in the system log (`subsystem ==
/// "eu.nicemailer.app" AND category == "update"`).
enum UpdaterLog {
    static let log = Logger(subsystem: "eu.nicemailer.app", category: "update")
}
