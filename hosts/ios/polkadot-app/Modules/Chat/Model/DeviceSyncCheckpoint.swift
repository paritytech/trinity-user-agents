import Operation_iOS

extension Chat {
    /// How far device sync got with one paired host.
    struct DeviceSyncCheckpoint: Equatable, Identifiable {
        let identifier: String
        let outgoingUpdateTime: UInt64?
        let lastSyncOfferId: String?
    }
}
