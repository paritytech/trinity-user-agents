import Foundation
import SubstrateSdk

public enum OriginRestrictionPallet {}

public extension OriginRestrictionPallet {
    struct TransactionExtension: Codable {
        public let enabled: Bool

        public init(enabled: Bool) {
            self.enabled = enabled
        }

        public init(from decoder: any Decoder) throws {
            enabled = try Bool(from: decoder)
        }

        public func encode(to encoder: any Encoder) throws {
            try enabled.encode(to: encoder)
        }
    }
}

public extension Extrinsic.TransactionExtensionId {
    static let restrictOrigins = "RestrictOrigins"
}

extension OriginRestrictionPallet.TransactionExtension: OnlyExplicitTransactionExtending {
    public var txExtensionId: String { Extrinsic.TransactionExtensionId.restrictOrigins }
}
