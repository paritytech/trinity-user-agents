import Foundation
import TrUAPIHost

protocol DeviceTransferSenderCoreMaking {
    func makeSenderCore() throws -> DeviceTransferCore
}

protocol DeviceTransferReceiverCoreMaking: Sendable {
    func makeReceiverCore() async throws -> DeviceTransferCore
}

/// Uses the dashboard's runtime when this launch had one, because two cores must never run over one database.
struct DeviceTransferCoreFactory: Sendable {
    let statusStore: InstallationStatusStoring
    let logger: CoreEventLoggerProtocol
    var dashboardRuntimeProvider: @Sendable () -> TrUAPIHostRuntimeProviding? = {
        RootDependencyLocator.getDependency()
    }
}

extension DeviceTransferCoreFactory: DeviceTransferSenderCoreMaking {
    func makeSenderCore() throws -> DeviceTransferCore {
        guard let provider = dashboardRuntimeProvider() else {
            throw DeviceTransferCoreError.runtimeProviderMissing
        }
        return try RuntimeTransferCore(runtime: provider.sharedRuntime(), ownedConnections: nil)
    }
}

extension DeviceTransferCoreFactory: DeviceTransferReceiverCoreMaking {
    /// Detached because building a runtime opens the database and signs in, which would block the screen.
    func makeReceiverCore() async throws -> DeviceTransferCore {
        try await Task.detached { try makeCoreWithSavedStatus() }.value
    }
}

private extension DeviceTransferCoreFactory {
    func makeCoreWithSavedStatus() throws -> DeviceTransferCore {
        let savedStatus = statusStore.status

        guard let provider = dashboardRuntimeProvider() else {
            return try StandaloneTransferCoreFactory(logger: logger).makeCore(savedStatus: savedStatus)
        }

        let runtime = try provider.sharedRuntime()
        // The dashboard's forwarder can stop before it passes on that another phone took over.
        runtime.notifyInstallationStatusChanged(status: TrUAPIInstallationStatus(savedStatus))
        return RuntimeTransferCore(runtime: runtime, ownedConnections: nil)
    }
}
