import Foundation
import Operation_iOS
import Combine
import AsyncExtensions
import ChainRegistry
import FoundationExt
import StructuredConcurrency
import FirebaseRemoteConfig

final class FirebaseFacade {
    private enum RemoteConfigOutcome {
        case valid(RemoteAppConfig)
        case invalid
    }

    private enum Constants {
        static let fetchMaxAttempts = 4
        static let fetchRetryInitialDelay: Duration = .seconds(1)
    }

    static let shared = FirebaseFacade()

    private let firebaseService: FirebaseApplicationService
    private let appConfigProvider: AppConfigProvider
    private let activationQueue = SerialOperationQueue()
    private let logger: LoggerProtocol?
    private var chainRegistry: ChainRegistryProtocol?
    private let pathMonitor: NetworkPathMonitoring

    private let remoteConfigSubject = AsyncCurrentValueSubject<RemoteConfigOutcome?>(nil)

    private let appStateStreamFactory = ApplicationStateStreamFactory()
    private let foregroundRefreshInterval: TimeInterval = .secondsInHour
    private var lastRemoteFetchAt: Date?
    private var foregroundTask: Task<Void, Never>?
    private var fetchTask: Task<Void, Never>?
    private var requiresFreshFetch = false

    init(
        firebaseService: FirebaseApplicationService = .shared,
        appConfigProvider: AppConfigProvider = .shared,
        logger: LoggerProtocol? = Logger.shared,
        pathMonitor: NetworkPathMonitoring = NetworkPathMonitor()
    ) {
        self.firebaseService = firebaseService
        self.appConfigProvider = appConfigProvider
        self.logger = logger
        self.pathMonitor = pathMonitor
        firebaseService.delegate = self

        startForegroundRefresh()
    }

    deinit {
        foregroundTask?.cancel()
    }

    func set(chainRegistry registry: ChainRegistryProtocol) {
        chainRegistry = registry
    }

    /// Waits for cached or fetched Remote Config before reading the reporting credentials.
    func asyncWaitIssueProxyConfiguration() async throws -> IssueProxyConfiguration {
        _ = try await asyncWaitRemoteConfig()
        return try firebaseService.syncedIssueProxyConfiguration()
    }
}

extension FirebaseFacade: RemoteConfigManaging, ChainRegistryConfiguring {
    func fetchRemoteConfigValues() {
        if requiresFreshFetch {
            clearPreviousFailure()
        } else {
            applyCachedConfigIfValid()
        }
        scheduleRemoteFetch()
    }

    func asyncWaitChainsForRemoteConfigValues() -> CompoundOperationWrapper<[RemoteChainModel]> {
        firebaseService.asyncWaitChainsForRemoteConfigValues()
    }

    func syncedTxExtensionVersions() -> [ChainModel.Id: UInt8] {
        firebaseService.syncedTxExtensionVersions()
    }

    func asyncWaitRemoteConfig() async throws -> RemoteAppConfig {
        for await outcome in remoteConfigSubject.compacted() {
            switch outcome {
            case let .valid(config):
                return config
            case .invalid:
                throw RemoteConfigError.invalidConfig
            }
        }

        throw CancellationError()
    }
}

extension FirebaseFacade: RemoteConfigObserving {
    func remoteConfigStream() -> AnyAsyncSequence<RemoteAppConfig> {
        // Invalid outcomes are dropped because they are never applied.
        remoteConfigSubject
            .compacted()
            .compactMap { outcome -> RemoteAppConfig? in
                guard case let .valid(config) = outcome else { return nil }
                return config
            }
            .eraseToAnyAsyncSequence()
    }
}

extension FirebaseFacade: AppliedConfigDiscarding {
    func discardAppliedConfig() {
        fetchTask?.cancel()
        fetchTask = nil
        requiresFreshFetch = true
        remoteConfigSubject.send(nil)
    }
}

extension FirebaseFacade: RemoteConfigDelegate {
    func remoteConfig(appVersionDidChange _: Result<String, Error>) {}
}

private extension FirebaseFacade {
    func applyCachedConfigIfValid() {
        let cached = firebaseService.syncedAppConfig()
        guard cached.isValid else {
            clearPreviousFailure()
            return
        }
        applyConfig(cached)
    }

    /// A retry must wait for the new fetch instead of replaying the previous failure.
    func clearPreviousFailure() {
        if case .invalid = remoteConfigSubject.value {
            remoteConfigSubject.send(nil)
        }
    }

    /// A failed fetch keeps an already applied config; without one, waiters would hang until their deadline.
    func publishInvalidUnlessApplied() {
        if case .valid = remoteConfigSubject.value { return }
        remoteConfigSubject.send(.invalid)
    }

    func scheduleRemoteFetch() {
        guard fetchTask == nil else { return }

        lastRemoteFetchAt = Date()

        fetchTask = Task { @MainActor [self] in
            do {
                try await withRetry(
                    maxAttempts: Constants.fetchMaxAttempts,
                    initialDelay: Constants.fetchRetryInitialDelay,
                    shouldRetry: { !$0.isRemoteConfigThrottled },
                    operation: { [self] in try await performFetchAttempt() }
                )
                try Task.checkCancellation()
                handleFetchSuccess()
            } catch {
                guard !Task.isCancelled else { return }
                handleFetchFailure(error)
            }
            fetchTask = nil
        }
    }

    func startForegroundRefresh() {
        let foregroundEvents = appStateStreamFactory.stream(for: .willEnterForeground)

        foregroundTask = Task { @MainActor [weak self] in
            for await _ in foregroundEvents {
                self?.refreshRemoteConfigOnForeground()
            }
        }
    }

    func refreshRemoteConfigOnForeground() {
        guard shouldRefreshOnForeground else { return }
        scheduleRemoteFetch()
    }

    var shouldRefreshOnForeground: Bool {
        guard let lastRemoteFetchAt else { return true }
        return Date().timeIntervalSince(lastRemoteFetchAt) >= foregroundRefreshInterval
    }

    func applyConfig(_ config: RemoteAppConfig, syncChains: Bool = true) {
        appConfigProvider.apply(config)
        if syncChains { chainRegistry?.syncUp() }
        remoteConfigSubject.send(.valid(config))
    }

    @MainActor
    func activateUpdate() async {
        guard !requiresFreshFetch else { return }
        let store = firebaseService.coreRemoteConfig
        let previousChains = store.text(.chainsV2)
        do {
            guard try await firebaseService.activateRemoteConfig(), !requiresFreshFetch else { return }
        } catch {
            logger?.warning("Remote Config activation failed: \(error.localizedDescription)")
            return
        }

        let config = firebaseService.syncedAppConfig()
        guard case let .valid(applied) = remoteConfigSubject.value else {
            if config.isValid { applyConfig(config) }
            return
        }
        if previousChains != store.text(.chainsV2) {
            chainRegistry?.syncUp()
        }
        if config.isValid, config != applied {
            applyConfig(config, syncChains: false)
        }
    }

    func performFetchAttempt() async throws {
        try await waitUntilPathSatisfied()
        try Task.checkCancellation()

        do {
            try await activationQueue.run { [firebaseService] in
                try await firebaseService.fetchAndActivateRemoteConfig()
            }
        } catch {
            logger?.warning("Remote config fetch attempt failed: \(error.localizedDescription)")
            throw error
        }
    }

    func handleFetchSuccess() {
        requiresFreshFetch = false
        firebaseService.listenForUpdates { [weak self] in
            guard let self else { return }
            await activationQueue.run { await self.activateUpdate() }
        }

        let config = firebaseService.syncedAppConfig()
        if config.isValid {
            applyConfig(config)
        } else {
            remoteConfigSubject.send(.invalid)
        }
    }

    func handleFetchFailure(_ error: Error) {
        logger?.error(error.localizedDescription)
        publishInvalidUnlessApplied()
    }

    func waitUntilPathSatisfied() async throws {
        for try await isSatisfied in pathMonitor.pathStream() where isSatisfied {
            return
        }
    }
}

private extension Error {
    var isRemoteConfigThrottled: Bool {
        guard case FirebaseRemoteConfig.RemoteConfigError.throttled = self else { return false }
        return true
    }
}
