import Foundation

protocol CoreDatabaseDirectoryProviding: Sendable {
    /// The directory the core keeps its database in, created if needed.
    func directory() throws -> String

    /// Deletes the directory with the database in it. No core may be running on it.
    func remove() throws
}

/// The core database directory under Application Support, excluded from backup: a durable-transaction
/// ledger restored onto another device would act on transactions that already settled.
struct CoreDatabaseDirectory: CoreDatabaseDirectoryProviding {
    func directory() throws -> String {
        var directory = try location()
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directory.setResourceValues(values)
        return directory.path
    }

    func remove() throws {
        let directory = try location()
        guard FileManager.default.fileExists(atPath: directory.path) else { return }

        try FileManager.default.removeItem(at: directory)
    }
}

private extension CoreDatabaseDirectory {
    func location() throws -> URL {
        try FileManager.default
            .url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            .appendingPathComponent("truapi", isDirectory: true)
    }
}
