import Foundation
import TrUAPIHost

protocol ExtrinsicVersionChoosing {
    func extrinsicVersion(for transaction: HostTransaction, metadata: Data) throws -> ExtrinsicVersion
}

struct CoreExtrinsicVersionChooser: ExtrinsicVersionChoosing {
    func extrinsicVersion(for transaction: HostTransaction, metadata: Data) throws -> ExtrinsicVersion {
        try transaction.extrinsicVersion(metadata: metadata)
    }
}
