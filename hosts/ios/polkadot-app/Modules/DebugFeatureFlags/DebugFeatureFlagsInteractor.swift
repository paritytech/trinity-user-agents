import Foundation
import TrUAPIHost

final class DebugFeatureFlagsInteractor {
    weak var presenter: DebugFeatureFlagsInteractorOutputProtocol?

    private let coreRemoteConfig: CoreRemoteConfigStoreProtocol
    private let installationInfo: FirebaseInstallationInfoProviding
    private let logger: LoggerProtocol
    private let changes = RemoteConfigChanges()

    private var subscription: NativeSubscription?
    private var observationTask: Task<Void, Never>?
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
        subscription?.cancel()
        observationTask?.cancel()
        setupTask?.cancel()
        saveTask?.cancel()
    }
}

extension DebugFeatureFlagsInteractor: DebugFeatureFlagsInteractorInputProtocol {
    func setup() {
        guard observationTask == nil else { return }

        do {
            subscription = try coreRemoteConfig.observeChanges(observer: changes)
        } catch {
            logger.error("Remote Config updates unavailable: \(error)")
        }

        changes.onChange()
        observationTask = Task { [weak presenter, changes, coreRemoteConfig] in
            for await _ in changes.updates.stream {
                await presenter?.didReceive(states: coreRemoteConfig.states())
            }
        }

        setupTask = Task { [weak presenter, installationInfo, logger] in
            await presenter?.didReceive(environment: installationInfo.environment)

            do {
                let firebaseInstallationId = try await installationInfo.firebaseInstallationId()
                await presenter?.didReceive(firebaseInstallationId: firebaseInstallationId)
            } catch {
                logger.error("Firebase installation ID unavailable: \(error)")
            }
        }
    }

    func save(value: CoreRemoteConfigValue, for key: CoreRemoteConfig) {
        updateOverrides { try $0.setOverride(key: key, value: value) }
    }

    func clearOverrides() {
        updateOverrides { try $0.clearOverrides() }
    }
}

private extension DebugFeatureFlagsInteractor {
    func updateOverrides(_ update: @escaping @Sendable (CoreRemoteConfigStoreProtocol) throws -> Void) {
        let observing = subscription != nil
        saveTask = Task { [changes, coreRemoteConfig, logger, earlierSave = saveTask] in
            await earlierSave?.value
            do {
                try update(coreRemoteConfig)
                if !observing { changes.onChange() }
            } catch {
                logger.error("Failed to update Remote Config overrides: \(error)")
                changes.onChange()
            }
        }
    }
}

private final class RemoteConfigChanges: NativeRemoteConfigObserver {
    let updates = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))

    func onChange() {
        updates.continuation.yield()
    }
}
