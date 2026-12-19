import Foundation
import TrUAPIHost

/// Hands the core runtime the flag store this process opened, so both work on one core database.
protocol CoreFlagStoreProviding: AnyObject, Sendable {
    /// Throws the error the store failed to open with.
    func openedStore() throws -> CoreFlagStore
}

/// The process's one `CoreFlagStore`. When it did not open, every flag reads off and an override throws the
/// error the open failed with.
final class AppCoreFlagStore {
    static let shared = AppCoreFlagStore(
        databaseDirectory: Result { try coreDatabaseDirectory() },
        overrides: debugMenuOverrides,
        logger: Logger.shared
    )

    // The debug menu sets the overrides, and only these builds have it.
    #if TESTNET_FEATURE
        private static let debugMenuOverrides = FlagOverrides.accepted
    #else
        private static let debugMenuOverrides = FlagOverrides.ignored
    #endif

    private let opened: Result<CoreFlagStore, Error>

    init(databaseDirectory: Result<String, Error>, overrides: FlagOverrides, logger: LoggerProtocol) {
        opened = Result { try CoreFlagStore.open(databaseDirectory: databaseDirectory.get(), overrides: overrides) }

        if case let .failure(error) = opened {
            logger.error("[truapi] the core flag store did not open: \(error)")
        }
    }
}

extension AppCoreFlagStore: CoreFlagStoreProviding {
    func openedStore() throws -> CoreFlagStore {
        try opened.get()
    }
}

extension AppCoreFlagStore: CoreFlagStoreProtocol {
    func flag(flag: CoreFlag) -> Bool {
        (try? opened.get())?.flag(flag: flag) ?? false
    }

    func flags() -> [CoreFlagState] {
        (try? opened.get())?.flags() ?? []
    }

    func setRemoteFlags(flags: [RemoteFlag]) {
        (try? opened.get())?.setRemoteFlags(flags: flags)
    }

    func setFlagOverride(flag: CoreFlag, enabled: Bool) throws {
        try opened.get().setFlagOverride(flag: flag, enabled: enabled)
    }
}

private extension AppCoreFlagStore {
    /// The core database directory under Application Support, created if
    /// needed and excluded from backup: a durable-transaction ledger restored
    /// onto another device would act on transactions that already settled.
    static func coreDatabaseDirectory(fileManager: FileManager = .default) throws -> String {
        var directory = try fileManager
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("truapi", isDirectory: true)
        try fileManager.createDirectory(at: directory, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        return directory.path
    }
}
