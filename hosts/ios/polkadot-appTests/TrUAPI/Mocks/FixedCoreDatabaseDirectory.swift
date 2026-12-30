import Foundation
@testable import polkadot_app

/// A core database in a directory the test owns.
struct FixedCoreDatabaseDirectory: CoreDatabaseDirectoryProviding {
    let path: @Sendable () throws -> String

    init(path: String) {
        self.path = { path }
    }

    init(path: @escaping @Sendable () throws -> String) {
        self.path = path
    }

    func directory() throws -> String {
        try path()
    }

    func remove() throws {
        try FileManager.default.removeItem(atPath: path())
    }
}
