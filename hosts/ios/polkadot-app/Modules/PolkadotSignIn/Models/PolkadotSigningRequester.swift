import enum TrUAPIHost.ImageReference

struct PolkadotSigningRequester {
    let name: String
    /// The requester's icon, which the core loads from Bulletin, or nil when it has none.
    let icon: ImageReference?
}
