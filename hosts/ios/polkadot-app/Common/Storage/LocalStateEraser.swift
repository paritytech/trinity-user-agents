import Foundation

protocol LocalStateErasing {
    func eraseUserState()
}

/// Erases the UserDefaults values that belong to a wallet rather than to the device, so a wallet this
/// device cannot use (its entropy never left the device it was created on) leaves no identity or
/// progress behind for the wallet onboarded next, on any stack: every stack's wallet comes from that entropy.
/// Preferences, notification bookkeeping and the ids that
/// index self-healing Keychain items stay; databases and Keychain are not touched.
final class LocalStateEraser: LocalStateErasing {
    /// Identity the launch gates and claims read: the username gate would otherwise pass a new wallet
    /// under the old name.
    static let identityKeys: [SettingsKey] = [.username, .usernameClaimed]

    /// Progress bound to the old wallet that would misreport for a new one.
    static let walletProgressKeys: [SettingsKey] = [
        .backendSessionId,
        .nextSyncUpdateId,
        .deviceTransferCheckpoint,
        .deviceTransferCheckpointSender
    ]

    /// Not a `SettingsManager`, which cannot list the keys other stacks have.
    private let defaults: UserDefaults
    private let logger: LoggerProtocol

    init(defaults: UserDefaults = .standard, logger: LoggerProtocol) {
        self.defaults = defaults
        self.logger = logger
    }

    func eraseUserState() {
        let erased = Set((Self.identityKeys + Self.walletProgressKeys).map(\.rawValue))
        for key in defaults.dictionaryRepresentation().keys where erased.contains(StackStorage.unscoped(key)) {
            defaults.removeObject(forKey: key)
        }
        logger.info("Erased the previous wallet's identity and progress settings")
    }
}
