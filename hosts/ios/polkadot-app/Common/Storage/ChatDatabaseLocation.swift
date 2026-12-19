import Foundation

/// The directory of the Rust-owned chat database, in the shared app group container.
///
/// The file lives beside the Core Data store (`CoreData/UserDataModel_v3.sqlite`) and apart from the
/// core database (`ApplicationSupport/truapi/core.sqlite3`): the notification extension can open the
/// shared container but not the app-private Application Support directory. The directory is excluded
/// from backup by whoever creates it first, the same rule the Core Data directory follows.
enum ChatDatabaseLocation {
    static let directoryName = "ChatRust"
    static let databaseFileName = "chat.sqlite3"

    /// The shared container root both processes can reach. Pure: creates nothing.
    static var containerURL: URL {
        SharedContainerGroup.containerURL
    }

    static var databaseDirectoryURL: URL {
        databaseDirectoryURL(under: containerURL)
    }

    static var databaseURL: URL {
        databaseURL(under: containerURL)
    }

    static func databaseDirectoryURL(under containerURL: URL) -> URL {
        containerURL.appendingPathComponent(directoryName, isDirectory: true)
    }

    static func databaseURL(under containerURL: URL) -> URL {
        databaseDirectoryURL(under: containerURL).appendingPathComponent(databaseFileName)
    }

    /// Creates the directory if needed and excludes it from backup. Safe to call from either process;
    /// setting the flag again on an existing directory changes nothing.
    @discardableResult
    static func ensureDatabaseDirectory(
        under containerURL: URL = SharedContainerGroup.containerURL,
        fileManager: FileManager = .default
    ) throws -> URL {
        var directoryURL = databaseDirectoryURL(under: containerURL)
        try fileManager.createDirectory(at: directoryURL, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try directoryURL.setResourceValues(values)
        return directoryURL
    }

    /// Removes the chat database directory for a reset. A missing directory is success, not an
    /// error: a fresh install that never opened the store has none. Any other removal failure throws,
    /// so the caller aborts instead of reporting a reset the retained files would contradict.
    static func removeDatabaseDirectory(
        under containerURL: URL = SharedContainerGroup.containerURL,
        fileManager: FileManager = .default
    ) throws {
        let directoryURL = databaseDirectoryURL(under: containerURL)
        guard fileManager.fileExists(atPath: directoryURL.path) else { return }
        do {
            try fileManager.removeItem(at: directoryURL)
        } catch {
            if isMissing(error) { return }
            throw error
        }
    }

    private static func isMissing(_ error: Error) -> Bool {
        let nsError = error as NSError
        return (nsError.domain == NSCocoaErrorDomain && nsError.code == NSFileNoSuchFileError)
            || (nsError.domain == NSPOSIXErrorDomain && nsError.code == ENOENT)
    }
}
