import Foundation
import os
import TrUAPIHost

protocol DeviceTransferCore: Sendable {
    /// Products' purse calls wait from here on, and `export` works.
    func reportHandingOver()
    func export(_ key: CoreDeviceTransferEntityKey) async throws -> CoreDeviceTransferBatch
    func apply(_ batch: CoreDeviceTransferBatch) async throws
    /// Call before the dashboard builds a core over the same database. `export` and `apply` fail afterwards.
    func release()
}

enum DeviceTransferCoreError: Error {
    case released
    case runtimeProviderMissing
}

/// Workaround until the app has one core for its whole life.
final class RuntimeTransferCore: DeviceTransferCore {
    private let runtime: OSAllocatedUnfairLock<TrUAPIHostRuntime?>
    private let ownedConnections: TrUAPIV2SpecConnectionPool?

    /// `ownedConnections` is nil for the dashboard's runtime, whose provider keeps it alive after `release()`.
    init(runtime: TrUAPIHostRuntime, ownedConnections: TrUAPIV2SpecConnectionPool?) {
        self.runtime = OSAllocatedUnfairLock(initialState: runtime)
        self.ownedConnections = ownedConnections
    }

    deinit {
        release()
    }

    func reportHandingOver() {
        runtime.withLock { $0 }?.notifyInstallationStatusChanged(status: .handingOver)
    }

    func export(_ key: CoreDeviceTransferEntityKey) async throws -> CoreDeviceTransferBatch {
        try await runningRuntime().exportDeviceTransferData(key: key)
    }

    func apply(_ batch: CoreDeviceTransferBatch) async throws {
        try await runningRuntime().applyDeviceTransferData(batch: batch)
    }

    /// A request that never gets an answer can keep the core's database open for 30 seconds, so the connections
    /// close first, while the runtime can still be told.
    func release() {
        ownedConnections?.closeAndReportAll()
        // Returned from the closure so that the runtime ends outside the lock.
        _ = runtime.withLock { current in
            defer { current = nil }
            return current
        }
    }
}

private extension RuntimeTransferCore {
    func runningRuntime() throws -> TrUAPIHostRuntime {
        guard let runtime = runtime.withLock({ $0 }) else {
            throw DeviceTransferCoreError.released
        }
        return runtime
    }
}
