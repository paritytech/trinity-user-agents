import Foundation
import CommonService
import Individuality
import os
import TrUAPIHost

/// Has the core serve the paired hosts while the app is interactive, and tells
/// the user's contacts of every host the core adds or removes.
final class PairedHostsCoordinator: @unchecked Sendable {
    private let runtimeProvider: any TrUAPIHostRuntimeProviding
    private let deviceMessageBroadcaster: DeviceMessageBroadcasting
    private let allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder>
    private let logger: LoggerProtocol
    private let serving = OSAllocatedUnfairLock<Task<Void, Never>?>(initialState: nil)

    init(
        runtimeProvider: any TrUAPIHostRuntimeProviding,
        deviceMessageBroadcaster: DeviceMessageBroadcasting,
        allowanceManager: any AllowanceManaging<StatementStoreAllowanceHolder>,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.runtimeProvider = runtimeProvider
        self.deviceMessageBroadcaster = deviceMessageBroadcaster
        self.allowanceManager = allowanceManager
        self.logger = logger
    }
}

extension PairedHostsCoordinator: AsyncApplicationServicing {
    func setup() async {
        serving.withLock { serving in
            guard serving == nil else { return }
            serving = Task { await self.serve() }
        }
    }

    func throttle() async {
        let stopped = serving.withLock { serving in
            defer { serving = nil }
            return serving
        }
        stopped?.cancel()
        await stopped?.value
    }
}

private extension PairedHostsCoordinator {
    /// The runtime is built on first use and can fail to build, so this waits
    /// and asks again rather than leaving the paired hosts unserved.
    func serve() async {
        var attempt = 0
        while !Task.isCancelled {
            do {
                let runtime = try runtimeProvider.sharedRuntime()
                let changes = runtime.servePairedHosts()
                attempt = 0

                await releaseSlotsOfUnpairedHosts(runtime)
                for try await change in changes {
                    await follow(change)
                }
            } catch {
                logger.warning("[paired hosts] not served, asking again: \(error)")
            }

            try? await Task.sleep(for: reopenDelay(after: attempt))
            attempt += 1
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
            logger.error("[paired hosts] contacts were not told of \(change): \(error)")
        }
    }

    /// A slot can outlive its host: one allocated for a pairing that was never
    /// stored, or for a host that the app paired before the core kept them.
    func releaseSlotsOfUnpairedHosts(_ runtime: TrUAPIHostRuntime) async {
        do {
            try await allowanceManager.release(with: .filter(UnpairedHostAllowanceFilter(runtime: runtime)))
        } catch {
            logger.warning("[paired hosts] slots of unpaired hosts were not released: \(error)")
        }
    }
}

private struct UnpairedHostAllowanceFilter: AllowanceReleaseFiltering {
    let runtime: TrUAPIHostRuntime

    func recordsToRelease(from records: [AllowanceRecord]) async throws -> [AllowanceRecord] {
        let deviceRecords = records.filter { $0.domain == .device }

        guard !deviceRecords.isEmpty else { return [] }

        let paired = try await Set(runtime.pairedHosts().map(\.peer.statementAccountId))

        return deviceRecords.filter { !paired.contains($0.accountId) }
    }
}
