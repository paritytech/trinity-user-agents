import Foundation
import KeyDerivation
import TrUAPIHost

extension ServiceCoordinator {
    static func createActiveInstallationService(logger: LoggerProtocol) -> ActiveInstallationServicing {
        ActiveInstallationServiceFactory(statusStore: InstallationStatusStore(logger: logger), logger: logger)
            .makeService()
    }

    static func createCoreInstallationStatusForwarder(
        installationObserver: CurrentInstallationObserving,
        runtimeProvider: TrUAPIHostRuntimeProviding,
        logger: LoggerProtocol
    ) -> CoreInstallationStatusForwarder {
        CoreInstallationStatusForwarder(
            installationObserver: installationObserver,
            reportToCore: { status in
                do {
                    try runtimeProvider.sharedRuntime().notifyInstallationStatusChanged(status: status)
                } catch {
                    // A runtime built later starts with the saved status.
                    logger.error("The core doesn't know the installation status: \(error)")
                }
            },
            logger: logger
        )
    }

    /// Follows transfer requests only while this phone is active, which the installation service decides.
    static func createDeviceTransferRequestListener(
        installationObserver: CurrentInstallationObserving,
        logger: LoggerProtocol
    ) -> DeviceTransferRequestListening {
        DeviceTransferRequestListener(
            keyScheduleFactory: DeviceTransferKeyScheduleFactory(entropyManager: RootEntropyManager.shared),
            processedStore: DeviceTransferProcessedCoreDataStore(storageFacade: UserDataStorageFacade.shared),
            installationObserver: installationObserver,
            settings: DeviceTransferRequestListenerSettings(
                stopDiagnostic: DeviceTransferIssueDiagnostics.makeDefault().listenerStopped
            ),
            logger: logger
        )
    }

    func setupDeviceTransferServices() async {
        do {
            let configuration = try ActiveInstallationServiceFactory(
                statusStore: InstallationStatusStore(logger: logger),
                logger: logger
            ).makeConfiguration()
            await activeInstallationService.setup(configuration: configuration)
            await deviceTransferRequestListener.setup(connection: configuration.connection)
        } catch {
            logger.error("Failed to set up device transfer services: \(error)")
        }
    }
}
