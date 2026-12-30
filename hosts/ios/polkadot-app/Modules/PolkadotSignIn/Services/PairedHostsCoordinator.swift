import Foundation
import CommonService
import os
import StructuredConcurrency
import TrUAPIHost

/// Has the core serve the paired hosts while the app is interactive, and tells
/// the user's contacts of every host the core adds or removes.
final class PairedHostsCoordinator: @unchecked Sendable {
    private let runtimeProvider: any TrUAPIHostRuntimeProviding
    private let deviceMessageBroadcaster: DeviceMessageBroadcasting
    private let slots: PairedHostSlots
    private let logger: LoggerProtocol
    private let retry: PairedHostsRetry
    private let serving = OSAllocatedUnfairLock<Task<Void, Never>?>(initialState: nil)

    init(
        runtimeProvider: any TrUAPIHostRuntimeProviding,
        deviceMessageBroadcaster: DeviceMessageBroadcasting,
        slots: PairedHostSlots,
        logger: LoggerProtocol = Logger.shared,
        clock: any Clock<Duration> = ContinuousClock()
    ) {
        self.runtimeProvider = runtimeProvider
        self.deviceMessageBroadcaster = deviceMessageBroadcaster
        self.slots = slots
        self.logger = logger
        retry = PairedHostsRetry(logger: logger, clock: clock)
    }
}

extension PairedHostsCoordinator: ApplicationServiceProtocol {
    func setup() {
        serving.withLock { current in
            if let current, !current.isCancelled { return }

            current = Task { [previous = current] in
                // Ending any serving stream stops the core, including a stream from a previous foreground run.
                await previous?.value
                guard !Task.isCancelled else { return }
                await self.serve()
            }
        }
    }

    func throttle() {
        serving.withLock { $0?.cancel() }
    }
}

private extension PairedHostsCoordinator {
    func serve() async {
        try? await withRetry(strategy: retry) {
            let runtime = try runtimeProvider.sharedRuntime()
            try Task.checkCancellation()
            let changes = runtime.servePairedHosts()
            await slots.releaseUnused(in: runtime)
            for try await change in changes {
                await follow(change)
            }
        }
    }

    func follow(_ change: PairedHostChange) async {
        do {
            switch change {
            case let .added(host):
                try await deviceMessageBroadcaster.broadcastDeviceAdded(
                    statementAccountId: host.peer.statementAccountId,
                    encryptionPublicKey: host.peer.encryptionPublicKey
                )
            case let .removed(peer, _):
                try await deviceMessageBroadcaster.broadcastDeviceRemoved(
                    statementAccountId: peer.statementAccountId
                )
            }
        } catch {
            logger.error("[paired hosts] failed to notify contacts: \(error)")
        }
    }
}
