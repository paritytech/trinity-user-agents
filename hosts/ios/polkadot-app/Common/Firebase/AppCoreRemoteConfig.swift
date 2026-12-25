import TrUAPIHost

extension CoreRemoteConfigStoreProtocol {
    /// Forwards the string `firebaseValue` answers for each key the core declares. A key it answers nil for
    /// is left out, so the core holds no Firebase value for it.
    func forwardRemoteValues(_ firebaseValue: (_ name: String) -> String?) {
        let values = states().compactMap { state in
            firebaseValue(state.name).map { CoreRemoteConfigRawValue(name: state.name, raw: $0) }
        }
        setRemoteValues(values: values)
    }

    func isOn(_ key: CoreRemoteConfig) -> Bool {
        if case let .bool(isOn) = value(key: key) { isOn } else { false }
    }

    func number(_ key: CoreRemoteConfig) -> Int64 {
        if case let .number(number) = value(key: key) { number } else { 0 }
    }

    func text(_ key: CoreRemoteConfig) -> String {
        if case let .text(text) = value(key: key) { text } else { "" }
    }
}

final class RemoteConfigChanges: NativeRemoteConfigObserver {
    let updates = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))

    func onChange() {
        updates.continuation.yield()
    }
}
