import Foundation

protocol InstallationStatusSettling {
    func settle() async
}

/// Reads this phone's installation status as the installation check screen does, while the screen before it still
/// shows the account being made, so root goes on without that screen. If it cannot be read here, root shows it.
struct InstallationStatusSettler: InstallationStatusSettling {
    let logger: LoggerProtocol

    func settle() async {
        let factory = ActiveInstallationServiceFactory(
            statusStore: InstallationStatusStore(logger: logger),
            logger: logger
        )
        let configuration: ActiveInstallationConfiguration
        do {
            configuration = try factory.makeConfiguration()
        } catch {
            logger.error("Could not start the installation check: \(error)")
            return
        }
        let service = factory.makeService()
        defer { Task { await service.throttle() } }
        await service.setup(configuration: configuration)
        do {
            for try await status in await service.statusStream where status != .unknown {
                return
            }
        } catch {
            logger.error("Installation status stream failed: \(error)")
        }
    }
}
