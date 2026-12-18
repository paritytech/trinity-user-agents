import Foundation

final class DebugFeatureFlagsInteractor {
    weak var presenter: DebugFeatureFlagsInteractorOutputProtocol?

    private let flagsManager: RemoteConfigFlagsManaging
    private let logger: LoggerProtocol

    private var setupTask: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?

    init(
        flagsManager: RemoteConfigFlagsManaging,
        logger: LoggerProtocol = Logger.shared
    ) {
        self.flagsManager = flagsManager
        self.logger = logger
    }

    deinit {
        setupTask?.cancel()
        refreshTask?.cancel()
    }
}

extension DebugFeatureFlagsInteractor: DebugFeatureFlagsInteractorInputProtocol {
    func setup() {
        setupTask = Task { [weak self, flagsManager, logger] in
            await self?.presenter?.didReceive(environment: flagsManager.environment)
            await self?.presenter?.didReceive(flags: flagsManager.flags())

            do {
                let firebaseInstallationId = try await flagsManager.firebaseInstallationId()
                await self?.presenter?.didReceive(firebaseInstallationId: firebaseInstallationId)
            } catch {
                logger.error("Firebase installation ID unavailable: \(error)")
            }
        }
    }

    func save(value: Bool, for flag: RemoteConfigFlag) {
        flagsManager.save(value: value, for: flag)

        refreshTask?.cancel()
        refreshTask = Task { [weak self, flagsManager] in
            let flags = flagsManager.flags()
            guard !Task.isCancelled else { return }

            await self?.presenter?.didReceive(flags: flags)
        }
    }
}
