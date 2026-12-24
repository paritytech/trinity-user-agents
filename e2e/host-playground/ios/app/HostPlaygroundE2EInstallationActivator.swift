#if targetEnvironment(simulator)
    import UIKit

    /// Activates this simulator whenever the app stops on the Device Transfer screen.
    ///
    /// Every run restores the same test account on a fresh install, so an earlier run's active installation record
    /// names another installation and the root gate routes here. The watcher takes the screen's own
    /// activate-without-transfer path, which publishes this installation's record and hands the root back to the
    /// dashboard, just as a person who gave up on the old phone would. It runs in every launch of this build because
    /// the native UI flows launch without the host-playground environment.
    @MainActor
    final class HostPlaygroundE2EInstallationActivator {
        private enum Timing {
            static let poll: Duration = .seconds(1)
            /// A failed activation leaves the screen up behind an error alert, so it is tried again after this.
            static let retry: Duration = .seconds(20)
        }

        private static var shared: HostPlaygroundE2EInstallationActivator?

        private weak var activatedScreen: DeviceTransferReceiverViewController?
        private var activatedAt: ContinuousClock.Instant?

        static func start() {
            guard shared == nil else {
                return
            }
            let activator = HostPlaygroundE2EInstallationActivator()
            shared = activator
            Task { await activator.run() }
        }

        private func run() async {
            while !Task.isCancelled {
                activateIfNeeded()
                try? await Task.sleep(for: Timing.poll)
            }
        }

        private func activateIfNeeded() {
            guard let screen = visibleScreen() else {
                return
            }

            if screen === activatedScreen, let activatedAt, ContinuousClock.now - activatedAt < Timing.retry {
                return
            }

            guard let presenter = screen.presenter as? DeviceTransferReceiverPresenter else {
                HostPlaygroundE2E.log.error("device transfer screen has an unexpected presenter")
                return
            }

            activatedScreen = screen
            activatedAt = .now
            HostPlaygroundE2E.log.info("device transfer screen shown, activating this installation")
            presenter.interactor.activateWithoutTransfer()
        }

        private func visibleScreen() -> DeviceTransferReceiverViewController? {
            UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .flatMap(\.windows)
                .lazy
                .compactMap { $0.rootViewController as? DeviceTransferReceiverViewController }
                .first
        }
    }
#endif
