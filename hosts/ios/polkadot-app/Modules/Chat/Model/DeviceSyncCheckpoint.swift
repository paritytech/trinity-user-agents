import Foundation
import Operation_iOS
import SubstrateSdk

extension Chat {
    /// How far device sync got with one paired host.
    struct DeviceSyncCheckpoint: Equatable {
        let statementAccountId: Data
        var outgoingUpdateTime: UInt64?
        var lastSyncOfferId: String?
    }
}

extension Chat.DeviceSyncCheckpoint: Identifiable {
    var identifier: String {
        statementAccountId.toHex()
    }
}
