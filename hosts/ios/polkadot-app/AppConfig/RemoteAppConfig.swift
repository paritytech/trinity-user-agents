import Foundation

// Built from individual Firebase RemoteConfig keys:
//   chains_v2, coinage_privacy_config, payment_asset_config { symbol, iconSquareUrl, iconWideUrl },
//   app_sharing_url, funding_config { providers }, materials_enabled
// Each field nil (or empty) if the corresponding key is missing or empty.
struct RemoteAppConfig {
    /// Whether `chains_v2`, the app's chain list, is set.
    let hasChains: Bool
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
    /// The app cannot start without its chain list. Its services and contracts come from the Trinity stack
    /// (`StackServicesStore`).
    var isValid: Bool {
        hasChains
    }
}
