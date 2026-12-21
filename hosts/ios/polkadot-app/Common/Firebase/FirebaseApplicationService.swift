import Foundation
import Operation_iOS
import FirebaseCore
import FirebaseInstallations
import FirebaseRemoteConfig
import Combine
import ChainRegistry
import Revive
import TrUAPIHost

protocol RemoteConfigDelegate: AnyObject {
    func remoteConfig(didFinishLoading result: Result<Void, Error>)
    func remoteConfig(appVersionDidChange result: Result<String, Error>)
}

extension RemoteConfigDelegate {
    func remoteConfig(didFinishLoading _: Result<Void, Error>) {}
    func remoteConfig(appVersionDidChange _: Result<String, Error>) {}
}

protocol FirebaseConfigSource {
    func setCustomSignals(_ customSignals: [String: CustomSignalValue?]) async throws
    func fetchAndActivate() async throws -> RemoteConfigFetchAndActivateStatus
    func activate() async throws -> Bool
    func stringValue(forKey key: String) -> String?
    func listenForUpdates(_ onUpdate: @escaping @Sendable () async -> Void) -> ConfigUpdateListenerRegistration
}

extension FirebaseRemoteConfig.RemoteConfig: FirebaseConfigSource {
    func stringValue(forKey key: String) -> String? {
        let value = self[key]
        return value.source == .static ? nil : value.stringValue
    }

    func listenForUpdates(_ onUpdate: @escaping @Sendable () async -> Void) -> ConfigUpdateListenerRegistration {
        addOnConfigUpdateListener { update, error in
            if let error {
                Logger.shared.warning("Remote Config update listener failed: \(error.localizedDescription)")
                return
            }
            guard update != nil else { return }
            Task { await onUpdate() }
        }
    }
}

final class FirebaseApplicationService: RemoteConfigManaging {
    static let shared = FirebaseApplicationService(
        coreRemoteConfig: .open(storage: overrideStorage),
        remoteConfig: makeRemoteConfig()
    )

    #if TESTNET_FEATURE
        private static let overrideStorage = CoreStorageBackend(storage: TrUAPILocalStorage.createCoreLocalStorage())
    #else
        private static let overrideStorage: HostCoreStorageBackend? = nil
    #endif

    // MARK: Properties

    private let remoteConfig: FirebaseConfigSource
    private var updateListener: ConfigUpdateListenerRegistration?

    weak var delegate: (any RemoteConfigDelegate)?
    private let logger: LoggerProtocol = Logger.shared
    let coreRemoteConfig: CoreRemoteConfigStore

    // MARK: Initial methods

    init(coreRemoteConfig: CoreRemoteConfigStore, remoteConfig: FirebaseConfigSource) {
        self.coreRemoteConfig = coreRemoteConfig
        self.remoteConfig = remoteConfig

        // Hosted unit tests build this from Swift Testing's thread pool while every other pool thread waits
        // for it. Firebase then gets no thread to finish loading its cache, and each read waits out its timeout.
        if !isUnitTesting {
            forwardRemoteValues()
        }
    }

    deinit {
        updateListener?.remove()
    }

    // MARK: Public methods

    func fetchRemoteConfigValues() {
        Task {
            do {
                try await fetchAndActivateRemoteConfig()
                delegate?.remoteConfig(didFinishLoading: .success(()))
            } catch {
                delegate?.remoteConfig(didFinishLoading: .failure(error))
            }
        }
    }

    func fetchAndActivateRemoteConfig() async throws {
        let signal: CustomSignal = .environment
        try await remoteConfig.setCustomSignals([signal.key: signal.value])
        let status = try await remoteConfig.fetchAndActivate()
        forwardRemoteValues()
        handleRemoteConfigStatus(status)
    }

    func asyncWaitChainsForRemoteConfigValues() -> CompoundOperationWrapper<[RemoteChainModel]> {
        asyncWaitForRemoteConfigValues(for: .chainsV2)
    }

    func syncedTxExtensionVersions() -> [ChainModel.Id: UInt8] {
        guard let json = jsonObject(for: .transactionExtensionVersions) else {
            return [:]
        }

        return json.reduce(into: [:]) { result, entry in
            guard let number = entry.value as? NSNumber else { return }
            result[entry.key] = number.uint8Value
        }
    }

    func syncedAppConfig() -> RemoteAppConfig {
        RemoteAppConfig(
            identityBackendUrl: url(for: .identityBackendUrl),
            ipfsGatewayUrl: url(for: .ipfsGatewayUrl),
            dotNsResolver: dotNsResolverAddress(),
            dotNsNameRegistry: dotNsNameRegistryAddress(),
            coinageInstanceId: coinageInstanceId(),
            accountDataStoreContract: accountDataStoreContractAddress(),
            paymentAsset: paymentAssetConfig(),
            appSharingUrl: url(for: .appSharingUrl),
            coinagePrivacyConfig: coinagePrivacyConfigData(),
            fundingProviders: fundingProviders(),
            appUpdate: AppUpdateBuilds(
                minimumBuild: coreRemoteConfig.number(.appUpdateMinimumBuildIos),
                latestBuild: coreRemoteConfig.number(.appUpdateLatestBuildIos),
                updateUrl: coreRemoteConfig.text(.appUpdateUrlIos)
            )
        )
    }

    func listenForUpdates(_ onUpdate: @escaping @Sendable () async -> Void) {
        guard updateListener == nil else { return }
        updateListener = remoteConfig.listenForUpdates(onUpdate)
    }

    func activateRemoteConfig() async throws -> Bool {
        guard try await remoteConfig.activate() else { return false }
        forwardRemoteValues()
        return true
    }

    func asyncWaitRemoteConfig() async throws -> RemoteAppConfig {
        syncedAppConfig()
    }

    func syncedIssueProxyConfiguration() throws -> IssueProxyConfiguration {
        try IssueProxyConfiguration(
            endpoint: coreRemoteConfig.text(.issueProxyUrl),
            apiKey: coreRemoteConfig.text(.issueProxyApiKey)
        )
    }
}

private extension FirebaseApplicationService {
    // MARK: Private methods

    static func makeRemoteConfig() -> FirebaseRemoteConfig.RemoteConfig {
        #if DEBUG
            var args = ProcessInfo.processInfo.arguments
            args.append("-FIRDebugEnabled")
            ProcessInfo.processInfo.setValue(args, forKey: "arguments")
            FirebaseConfiguration.shared.setLoggerLevel(.info)
        #else
            var args = ProcessInfo.processInfo.arguments
            args.append("-FIRDebugDisabled")
            ProcessInfo.processInfo.setValue(args, forKey: "arguments")
        #endif

        FirebaseApp.configure()
        let remoteConfig = FirebaseRemoteConfig.RemoteConfig.remoteConfig()
        let remoteConfigSettings = RemoteConfigSettings()
        remoteConfigSettings.minimumFetchInterval = .zero
        remoteConfigSettings.fetchTimeout = 10
        remoteConfig.configSettings = remoteConfigSettings
        return remoteConfig
    }

    private func handleRemoteConfigStatus(_ status: RemoteConfigFetchAndActivateStatus) {
        switch status {
        case .successFetchedFromRemote:
            logger.info("RemoteConfig fetched from remote and activated")
        case .successUsingPreFetchedData:
            logger.info("RemoteConfig activated using pre-fetched data")
        case .error:
            logger.error("Error during RemoteConfig activation")
        @unknown default:
            logger.error("Unknown status during RemoteConfig activation")
        }

        let appVersion = coreRemoteConfig.text(.latestIosVersion)
        guard !appVersion.isEmpty else {
            logger.error("App version not found in RemoteConfig")
            delegate?.remoteConfig(appVersionDidChange: .failure(RemoteConfigError.versionNotFound))
            return
        }
        logger.info("Fetched latest app version: \(appVersion)")
        delegate?.remoteConfig(appVersionDidChange: .success(appVersion))
    }

    func nonEmptyString(for key: CoreRemoteConfig) -> String? {
        let value = coreRemoteConfig.text(key)
        return value.isEmpty ? nil : value
    }

    func utf8Data(for key: CoreRemoteConfig) -> Data {
        Data(coreRemoteConfig.text(key).utf8)
    }

    func jsonObject(for key: CoreRemoteConfig) -> [String: Any]? {
        try? JSONSerialization.jsonObject(with: utf8Data(for: key)) as? [String: Any]
    }

    func payload<T: Decodable>(for key: CoreRemoteConfig) -> T? {
        let data = utf8Data(for: key)
        guard !data.isEmpty else { return nil }

        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            logger.error("Failed to decode remote config \(key): \(error)")
            return nil
        }
    }

    func url(for key: CoreRemoteConfig) -> URL? {
        guard let value = nonEmptyString(for: key) else { return nil }
        return URL(string: value)
    }

    /// An unusable address stalls registration just like a missing one; only the log tells them apart.
    func accountDataStoreContractAddress() -> EvmAddress? {
        let config: AccountDataStoreConfigPayload? = payload(for: .accountDataStoreConfig)
        guard let hex = config?.contractAddress, !hex.isEmpty else { return nil }

        guard let address = try? EvmAddressFormat.validate(Data(hexString: hex)) else {
            logger.error("Remote config carries an unusable AccountDataStore contract address: \(hex)")
            return nil
        }
        return address
    }

    func paymentAssetConfig() -> PaymentAssetConfig? {
        let config: PaymentAssetConfig.Payload? = payload(for: .paymentAssetConfig)
        return config.flatMap(PaymentAssetConfig.init(payload:))
    }

    func coinagePrivacyConfigData() -> Data? {
        let data = utf8Data(for: .coinagePrivacyConfig)
        return data.isEmpty ? nil : data
    }

    func fundingProviders() -> [String] {
        FundingConfig.providers(in: jsonObject(for: .fundingConfig), logger: logger)
    }

    /// The core keeps these values in memory only, so it gets them when the app starts, from what Firebase
    /// activated on an earlier launch, and again after each activation.
    func forwardRemoteValues() {
        coreRemoteConfig.forwardRemoteValues(remoteConfig.stringValue(forKey:))
    }

    func dotNsResolverAddress() -> String? {
        let config: DotNsConfigPayload? = payload(for: .dotNsConfig)
        return config?.resolverContractAddress
    }

    func dotNsNameRegistryAddress() -> String? {
        // Empty counts as absent: payloads published before manifest support carry no name
        // registry, and an empty address would read as a configured one.
        let config: DotNsConfigPayload? = payload(for: .dotNsConfig)
        guard let address = config?.registryContractAddress, !address.isEmpty else { return nil }
        return address
    }

    func coinageInstanceId() -> UInt32? {
        guard let value = nonEmptyString(for: .coinageInstanceId) else { return nil }
        return UInt32(value)
    }

    func asyncWaitForRemoteConfigValues<T: Decodable>(for key: CoreRemoteConfig) -> CompoundOperationWrapper<T> {
        CompoundOperationWrapper(targetOperation: AsyncClosureOperation<T>(
            operationClosure: { [logger, weak self] closure in
                guard let self else {
                    return
                }

                let data = utf8Data(for: key)
                do {
                    let models = try JSONDecoder().decode(T.self, from: data)

                    closure(.success(models))
                } catch {
                    logger.error("Failed to decode remote config: \(error) \(key)")
                    closure(.failure(error))
                }
            },
            cancelationClosure: {}
        ))
    }
}

private extension FirebaseApplicationService {
    enum CustomSignal {
        case environment

        var key: String {
            switch self {
            case .environment:
                "environment"
            }
        }

        var value: FirebaseRemoteConfig.CustomSignalValue {
            .string(name)
        }

        var name: String {
            switch self {
            case .environment:
                #if UNSTABLE
                    "unstable"
                #elseif SAFETYNET
                    "safetynet"
                #elseif NIGHTLY
                    "nightly"
                #else
                    "release"
                #endif
            }
        }
    }
}

extension FirebaseApplicationService: FirebaseInstallationInfoProviding {
    var environment: String {
        CustomSignal.environment.name
    }

    func firebaseInstallationId() async throws -> String {
        try await Installations.installations().installationID()
    }
}
