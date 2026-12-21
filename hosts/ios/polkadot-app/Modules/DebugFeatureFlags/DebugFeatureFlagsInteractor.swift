import Foundation
import TrUAPIHost

final class DebugFeatureFlagsInteractor {
    weak var presenter: DebugFeatureFlagsInteractorOutputProtocol?

    private let coreRemoteConfig: CoreRemoteConfigStoreProtocol
    private let installationInfo: FirebaseInstallationInfoProviding
    private let logger: LoggerProtocol

    private var setupTask: Task<Void, Never>?
    private var saveTask: Task<Void, Never>?

    init(
        coreRemoteConfig: CoreRemoteConfigStoreProtocol,
        installationInfo: FirebaseInstallationInfoProviding,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.coreRemoteConfig = coreRemoteConfig
        self.installationInfo = installationInfo
        self.logger = logger
    }

    deinit {
        setupTask?.cancel()
        saveTask?.cancel()
    }
}

extension DebugFeatureFlagsInteractor: DebugFeatureFlagsInteractorInputProtocol {
    func setup() {
        setupTask = Task { [weak self, coreRemoteConfig, installationInfo, logger] in
            await self?.presenter?.didReceive(environment: installationInfo.environment)
            await self?.presenter?.didReceive(states: coreRemoteConfig.states())

            do {
                let firebaseInstallationId = try await installationInfo.firebaseInstallationId()
                await self?.presenter?.didReceive(firebaseInstallationId: firebaseInstallationId)
            } catch {
                logger.error("Firebase installation ID unavailable: \(error)")
            }
        }
    }

    func save(value: CoreRemoteConfigValue, for key: CoreRemoteConfig) {
        saveTask = Task { [weak self, coreRemoteConfig, logger, earlierSave = saveTask] in
            await earlierSave?.value
            do {
                try coreRemoteConfig.setOverride(key: key, value: value)
            } catch {
                logger.error("Remote Config override not set: \(error)")
            }

            await self?.presenter?.didReceive(states: coreRemoteConfig.states())
        }
    }
}
