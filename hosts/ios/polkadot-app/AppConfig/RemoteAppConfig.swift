import Foundation

// Built from individual Firebase RemoteConfig keys:
//   identity_backend_url, ipfs_gateway_url, dot_ns_config, coinage_instance_id, coinage_privacy_config,
//   account_data_store_config { contractAddress }, payment_asset_config {
//   symbol, iconSquareUrl, iconWideUrl }, app_sharing_url, funding_config { providers }, materials_enabled
// Each field nil (or empty) if the corresponding key is missing or empty.
struct RemoteAppConfig {
    let identityBackendUrl: URL?
    let ipfsGatewayUrl: URL?
    let dotNsResolver: String?
    /// Absent in payloads published before manifest support, which disables manifest
    /// resolution and leaves legacy resolution working.
    let dotNsNameRegistry: String?
    let coinageInstanceId: UInt32?
    /// The `AccountDataStore` contract on Asset Hub from the `account_data_store_config` remote object,
    /// already checked to be an EVM address by `FirebaseApplicationService`
    let accountDataStoreContract: Data?
    /// The payment asset's symbol and logo URLs from the `payment_asset_config` remote object.
    let paymentAsset: PaymentAssetConfig?
    let appSharingUrl: URL?
    /// Raw `coinage_privacy_config` JSON; parsed app-side so this file stays free of Coinage (it compiles into
    /// the NSE). Not part of `isValid`.
    let coinagePrivacyConfig: Data?
    /// The dotNS names of the funding providers from the `funding_config`
    /// remote object, the only published ones the overlay offers. Empty when
    /// none are configured.
    var fundingProviders: [String] = []
    /// The `materials_enabled` remote switch. A missing key turns Materials off.
    var materialsEnabled = false
}

extension RemoteAppConfig {
    var isValid: Bool {
        let result = identityBackendUrl != nil
            && ipfsGatewayUrl != nil
            && dotNsResolver != nil
            && coinageInstanceId != nil

        return result
    }
}
