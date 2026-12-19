import Foundation
import TrUAPIHost

final class DebugFeatureFlagsInteractor {
    weak var presenter: DebugFeatureFlagsInteractorOutputProtocol?

    private let coreFlags: CoreFlagStoreProtocol
    private let installationInfo: FirebaseInstallationInfoProviding
    private let logger: LoggerProtocol

    private var setupTask: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?

    init(
        coreFlags: CoreFlagStoreProtocol,
        installationInfo: FirebaseInstallationInfoProviding,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.coreFlags = coreFlags
        self.installationInfo = installationInfo
        self.logger = logger
    }

    deinit {
        setupTask?.cancel()
        refreshTask?.cancel()
    }
}

extension DebugFeatureFlagsInteractor: DebugFeatureFlagsInteractorInputProtocol {
    func setup() {
        setupTask = Task { [weak self, coreFlags, installationInfo, logger] in
            await self?.presenter?.didReceive(environment: installationInfo.environment)
            await self?.presenter?.didReceive(flags: coreFlags.flags())

            do {
                let firebaseInstallationId = try await installationInfo.firebaseInstallationId()
                await self?.presenter?.didReceive(firebaseInstallationId: firebaseInstallationId)
            } catch {
                logger.error("Firebase installation ID unavailable: \(error)")
            }
        }
    }

    func save(value: Bool, for flag: CoreFlag) {
        do {
            try coreFlags.setFlagOverride(flag: flag, enabled: value)
        } catch {
            logger.error("Feature flag override not set: \(error)")
        }

        refreshTask?.cancel()
        refreshTask = Task { [weak self, coreFlags] in
            let flags = coreFlags.flags()
            guard !Task.isCancelled else { return }

            await self?.presenter?.didReceive(flags: flags)
        }
    }
}
