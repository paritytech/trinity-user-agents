import Foundation
import TrUAPIHost

final class DebugFeatureFlagsInteractor {
    weak var presenter: DebugFeatureFlagsInteractorOutputProtocol?

    private let coreFlags: CoreFlagStoreProtocol
    private let installationInfo: FirebaseInstallationInfoProviding
    private let logger: LoggerProtocol

    private var setupTask: Task<Void, Never>?
    private var saveTask: Task<Void, Never>?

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
        saveTask?.cancel()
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
        saveTask = Task { [weak self, coreFlags, logger, earlierSave = saveTask] in
            await earlierSave?.value
            do {
                try coreFlags.setFlagOverride(flag: flag, enabled: value)
            } catch {
                logger.error("Feature flag override not set: \(error)")
            }

            await self?.presenter?.didReceive(flags: coreFlags.flags())
        }
    }
}
