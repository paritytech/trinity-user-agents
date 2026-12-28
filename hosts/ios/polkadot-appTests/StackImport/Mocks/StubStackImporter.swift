import Foundation
import TrUAPIHost

@testable import polkadot_app

final class StubStackImporter: StackImporting {
    private(set) var databaseDirectories: [String] = []
    private let answer: () async throws -> StackImport

    init(answer: @escaping () async throws -> StackImport) {
        self.answer = answer
    }

    func hasFiles(ofImport index: Int) -> Bool {
        FileManager.default.fileExists(atPath: databaseDirectories[index])
    }

    func importStack(_: BundledStack, databaseDirectory: String) async throws -> StackImport {
        databaseDirectories.append(databaseDirectory)
        return try await answer()
    }
}
