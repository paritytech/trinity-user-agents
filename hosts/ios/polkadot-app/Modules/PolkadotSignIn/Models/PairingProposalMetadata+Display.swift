import Foundation
import FoundationExt
import TrUAPIHost

extension PairingProposalMetadata {
    var platformName: String? {
        [platformType, platformVersion].compactMap { $0?.nilIfEmpty }.joined(separator: " ").nilIfEmpty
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
