import Foundation

// Built from individual Firebase RemoteConfig keys:
//   coinage_privacy_config, payment_asset_config { symbol, iconSquareUrl, iconWideUrl }, app_sharing_url,
//   funding_config { providers }, materials_enabled, app_update_minimum_build_ios,
//   app_update_latest_build_ios, app_update_url_ios
// Each field nil (or empty) if the corresponding key is missing or empty.
struct RemoteAppConfig {
    /// Whether a fetch has given this install any values.
    let isFetched: Bool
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
    /// The builds the update prompt compares this app with, see docs/app-update-prompt.md.
    var appUpdate = AppUpdateBuilds()
}

/// A value that is missing or not a whole number is no threshold, so a bad configuration never blocks the app.
struct AppUpdateBuilds: Equatable {
    var minimumBuild: UInt64 = 0
    var latestBuild: UInt64 = 0
    var updateUrl: URL?
}

extension AppUpdateBuilds {
    init(minimumBuild: String, latestBuild: String, updateUrl: String) {
        self.minimumBuild = Self.buildNumber(minimumBuild)
        self.latestBuild = Self.buildNumber(latestBuild)
        self.updateUrl = Self.webLink(updateUrl)
    }

    private static func buildNumber(_ text: String) -> UInt64 {
        UInt64(text.trimmingCharacters(in: .whitespaces)) ?? 0
    }

    private static func webLink(_ text: String) -> URL? {
        guard
            let url = URL(string: text.trimmingCharacters(in: .whitespaces)),
            ["https", "http"].contains(url.scheme),
            url.host?.isEmpty == false
        else {
            return nil
        }
        return url
    }
}

extension RemoteAppConfig {
    /// No key is required, but a new install waits for its first values, or its features would start without them.
    /// Chains, services and contracts come from `TrUAPIBundledStack`.
    var isValid: Bool {
        isFetched
    }
}
