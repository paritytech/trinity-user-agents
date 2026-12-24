import Foundation

struct RemoteConfigFlag: Equatable {
    let key: String
    let remoteValue: Bool
    let override: Bool?

    var value: Bool {
        override ?? remoteValue
    }
}

extension RemoteConfigFlag {
    static func flags(remoteValues: [String: String], overrides: [String: Bool]) -> [RemoteConfigFlag] {
        remoteValues
            .compactMap { key, rawValue in
                Bool(rawValue).map { RemoteConfigFlag(key: key, remoteValue: $0, override: overrides[key]) }
            }
            .sorted { $0.key < $1.key }
    }
}
