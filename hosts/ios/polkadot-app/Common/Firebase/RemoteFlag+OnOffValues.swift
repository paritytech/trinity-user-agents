import TrUAPIHost

extension RemoteFlag {
    /// The on/off values among Remote Config's raw values: the ones written exactly as `true` or `false`.
    static func onOffValues(in remoteValues: [String: String]) -> [RemoteFlag] {
        remoteValues.compactMap { key, rawValue in
            Bool(rawValue).map { RemoteFlag(key: key, enabled: $0) }
        }
    }
}
