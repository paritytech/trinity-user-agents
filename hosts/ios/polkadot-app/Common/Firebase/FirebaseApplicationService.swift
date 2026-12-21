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

final class FirebaseApplicationService: RemoteConfigManaging {
    static let shared = FirebaseApplicationService()

    // MARK: Properties

    private let remoteConfig: FirebaseRemoteConfig.RemoteConfig
    private var appUpdateListener: ConfigUpdateListenerRegistration?

    weak var delegate: (any RemoteConfigDelegate)?
    private let logger: LoggerProtocol = Logger.shared
    private let flagOverrideStore = RemoteConfigFlagOverrideStore()

    // MARK: Initial methods

    private init() {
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
        remoteConfig = FirebaseRemoteConfig.RemoteConfig.remoteConfig()

        configurationRemoteConfigSettings()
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
        handleRemoteConfigStatus(status)
    }

    func asyncWaitChainsForRemoteConfigValues() -> CompoundOperationWrapper<[RemoteChainModel]> {
        asyncWaitForRemoteConfigValues(for: .chains)
    }

    func asyncWaitW3sMerchants<T: Decodable>() -> CompoundOperationWrapper<T> {
        asyncWaitForRemoteConfigValues(for: .w3sMerchants)
    }

    func syncedCollectiblesEnabled() -> Bool {
        flagValue(for: .collectiblesEnabled)
    }

    func syncedTxExtensionVersions() -> [ChainModel.Id: UInt8] {
        guard let json = remoteConfig[.txExtensionVersions].jsonValue as? [String: Any] else {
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
            materialsEnabled: materialsEnabled(),
            scriptWorkersEnabled: flagValue(for: .scriptWorkersEnabled),
            appUpdate: AppUpdateBuilds(
                minimumBuild: remoteConfig[.appUpdateMinimumBuild].stringValue,
                latestBuild: remoteConfig[.appUpdateLatestBuild].stringValue,
                updateUrl: remoteConfig[.appUpdateUrl].stringValue
            )
        )
    }

    /// Remote Config pushes template changes to running apps, so a lowered minimum unblocks testers without a
    /// restart.
    func listenForAppUpdateChanges(_ onChange: @escaping @Sendable () -> Void) {
        let keys: Set<String> = [.appUpdateMinimumBuild, .appUpdateLatestBuild, .appUpdateUrl]
        appUpdateListener = remoteConfig.addOnConfigUpdateListener { [logger] update, error in
            if let error {
                logger.warning("Remote Config update listener failed: \(error.localizedDescription)")
                return
            }
            guard let update, !update.updatedKeys.isDisjoint(with: keys) else { return }
            onChange()
        }
    }

    func asyncWaitRemoteConfig() async throws -> RemoteAppConfig {
        syncedAppConfig()
    }

    func syncedIssueProxyConfiguration() throws -> IssueProxyConfiguration {
        try IssueProxyConfiguration(
            endpoint: remoteConfig[.issueProxyUrl].stringValue,
            apiKey: remoteConfig[.issueProxyApiKey].stringValue
        )
    }
}

private extension FirebaseApplicationService {
    // MARK: Private methods

    private func configurationRemoteConfigSettings() {
        let remoteConfigSettings = RemoteConfigSettings()
        remoteConfigSettings.minimumFetchInterval = .zero
        remoteConfigSettings.fetchTimeout = 10
        remoteConfig.configSettings = remoteConfigSettings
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

        let appVersion = remoteConfig[.latestAppVersion].stringValue
        guard !appVersion.isEmpty else {
            logger.error("App version not found in RemoteConfig")
            delegate?.remoteConfig(appVersionDidChange: .failure(RemoteConfigError.versionNotFound))
            return
        }
        logger.info("Fetched latest app version: \(appVersion)")
        delegate?.remoteConfig(appVersionDidChange: .success(appVersion))
    }

    func nonEmptyString(for key: String) -> String? {
        let value = remoteConfig[key].stringValue
        return value.isEmpty ? nil : value
    }

    func payload<T: Decodable>(for key: String) -> T? {
        let data = remoteConfig[key].dataValue
        guard !data.isEmpty else { return nil }

        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            logger.error("Failed to decode remote config \(key): \(error)")
            return nil
        }
    }

    func url(for key: String) -> URL? {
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
        let data = remoteConfig[.coinagePrivacyConfig].dataValue
        return data.isEmpty ? nil : data
    }

    func fundingProviders() -> [String] {
        FundingConfig.providers(in: remoteConfig[.fundingConfig].jsonValue as? [String: Any], logger: logger)
    }

    func materialsEnabled() -> Bool {
        flagValue(for: .materialsEnabled)
    }

    func flagValue(for key: String) -> Bool {
        #if TESTNET_FEATURE
            if let override = flagOverrideStore.overrides()[key] {
                return override
            }
        #endif

        return remoteConfig[key].boolValue
    }

    func dotNsResolverAddress() -> String? {
        let config: DotNsConfigPayload? = payload(for: .dotNsResolver)
        return config?.resolverContractAddress
    }

    func dotNsNameRegistryAddress() -> String? {
        // Empty counts as absent: payloads published before manifest support carry no name
        // registry, and an empty address would read as a configured one.
        let config: DotNsConfigPayload? = payload(for: .dotNsResolver)
        guard let address = config?.registryContractAddress, !address.isEmpty else { return nil }
        return address
    }

    func coinageInstanceId() -> UInt32? {
        guard let value = nonEmptyString(for: .coinageInstanceId) else { return nil }
        return UInt32(value)
    }

    func asyncWaitForRemoteConfigValues<T: Decodable>(for key: String) -> CompoundOperationWrapper<T> {
        CompoundOperationWrapper(targetOperation: AsyncClosureOperation<T>(
            operationClosure: { [logger, weak self] closure in
                guard let self else {
                    return
                }

                let data = remoteConfig[key].dataValue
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

extension FirebaseApplicationService: RemoteConfigFlagsManaging {
    var environment: String {
        CustomSignal.environment.name
    }

    func flags() -> [RemoteConfigFlag] {
        let keys = Set(remoteConfig.allKeys(from: .remote) + remoteConfig.allKeys(from: .default))
        let remoteValues = Dictionary(uniqueKeysWithValues: keys.map { ($0, remoteConfig[$0].stringValue) })

        return RemoteConfigFlag.flags(remoteValues: remoteValues, overrides: flagOverrideStore.overrides())
    }

    func save(value: Bool, for flag: RemoteConfigFlag) {
        flagOverrideStore.save(value: value, for: flag)
    }

    func firebaseInstallationId() async throws -> String {
        try await Installations.installations().installationID()
    }
}

// MARK: - Constants

// These keys have no bundled defaults: values come from Firebase Remote Config at runtime.
// See README, "Centralised dependencies" (#414).
private extension String {
    static let latestAppVersion = "latest_ios_version"
    static let chains = "chains_v2"
    static let w3sMerchants = "w3s_merchants"
    static let collectiblesEnabled = "collectibles_enabled"
    static let txExtensionVersions = "transaction_extension_versions"
    static let identityBackendUrl = "identity_backend_url"
    static let ipfsGatewayUrl = "ipfs_gateway_url"
    static let dotNsResolver = "dot_ns_config"
    static let coinageInstanceId = "coinage_instance_id"
    static let fundingConfig = "funding_config"
    static let accountDataStoreConfig = "account_data_store_config"
    static let paymentAssetConfig = "payment_asset_config"
    static let coinagePrivacyConfig = "coinage_privacy_config"
    static let appSharingUrl = "app_sharing_url"
    static let materialsEnabled = "materials_enabled"
    static let scriptWorkersEnabled = "script_workers_enabled"
    static let appUpdateMinimumBuild = "app_update_minimum_build_ios"
    static let appUpdateLatestBuild = "app_update_latest_build_ios"
    static let appUpdateUrl = "app_update_url_ios"
    static let issueProxyUrl = "issue_proxy_url"
    static let issueProxyApiKey = "issue_proxy_api_key"
}
