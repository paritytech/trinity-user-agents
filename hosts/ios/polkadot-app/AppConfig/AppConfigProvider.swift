import Foundation

protocol AppConfigProviding: Sendable {
    /// Nil until a remote config has been applied.
    func getRemoteConfig() -> RemoteAppConfig?
}

final class AppConfigProvider: AppConfigProviding, @unchecked Sendable {
    static let shared = AppConfigProvider()
    private let lock = NSLock()
    private var remote: RemoteAppConfig?
    private init() {}

    func apply(_ config: RemoteAppConfig) {
        lock.lock()

        defer {
            lock.unlock()
        }

        remote = config
    }

    func getRemoteConfig() -> RemoteAppConfig? {
        lock.lock()

        defer {
            lock.unlock()
        }

        return remote
    }
}
