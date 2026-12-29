import Foundation
import TrUAPIHost

extension PairingProposalMetadata {
    var platformName: String? {
        let parts = [platformType, platformVersion].compactMap { $0?.isEmpty == false ? $0 : nil }

        return parts.isEmpty ? nil : parts.joined(separator: " ")
    }

    var displayDeviceName: String {
        platformName ?? String(localized: .linkedDevicesDeviceDetailsUnknownDevice)
    }

    var displayHostName: String {
        let name = hostName ?? String(localized: .linkedDevicesDeviceDetailsUnknownDevice)
        if let version = hostVersion {
            return "\(name) v.\(version)"
        }
        return name
    }

    var supportsDeviceSyncSession: Bool {
        hostName == "Polkadot Desktop"
    }
}
