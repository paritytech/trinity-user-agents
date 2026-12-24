import Foundation
import os
import TrUAPIHost

/// Tells the dashboard's core about each installation status the service settles on. The core starts with the
/// saved status, so an offline launch doesn't wait for the first one.
final class CoreInstallationStatusForwarder: Sendable {
    private let installationObserver: CurrentInstallationObserving
    private let reportToCore: @Sendable (TrUAPIInstallationStatus) -> Void
    private let logger: LoggerProtocol
    private let forwarding = OSAllocatedUnfairLock<Task<Void, Never>?>(initialState: nil)

    init(
        installationObserver: CurrentInstallationObserving,
        reportToCore: @escaping @Sendable (TrUAPIInstallationStatus) -> Void,
        logger: LoggerProtocol
    ) {
        self.installationObserver = installationObserver
        self.reportToCore = reportToCore
        self.logger = logger
    }

    deinit {
        throttle()
    }

    func setup() {
        replaceForwarding(with: makeForwardingTask())
    }

    func throttle() {
        replaceForwarding(with: nil)
    }
}

private extension CoreInstallationStatusForwarder {
    func makeForwardingTask() -> Task<Void, Never> {
        Task { [installationObserver, reportToCore, logger] in
            do {
                for try await status in await installationObserver.statusStream {
                    guard !Task.isCancelled else { return }
                    guard let settled = SavedInstallationStatus(status) else { continue }
                    reportToCore(TrUAPIInstallationStatus(settled))
                }
            } catch {
                logger.error("The core no longer follows the installation status: \(error)")
            }
        }
    }

    func replaceForwarding(with task: Task<Void, Never>?) {
        let replaced = forwarding.withLock { current in
            defer { current = task }
            return current
        }
        replaced?.cancel()
    }
}
