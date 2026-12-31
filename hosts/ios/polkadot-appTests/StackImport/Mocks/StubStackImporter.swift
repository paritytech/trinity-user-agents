import Foundation
import TrUAPIHost

@testable import polkadot_app

/// Leaves a file where the core would leave its database, for as long as the stub lives.
final class StubStackImporter: StackImporting {
    private static let fileName = "import"

    private(set) var databaseDirectories: [String] = []
    private let answer: () async throws -> StackImport

    init(answer: @escaping () async throws -> StackImport) {
        self.answer = answer
    }

    deinit {
        for directory in databaseDirectories {
            try? FileManager.default.removeItem(atPath: "\(directory)/\(Self.fileName)")
        }
    }

    func hasFiles(ofImport index: Int) -> Bool {
        databaseDirectories.indices.contains(index) && Self.hasFile(in: databaseDirectories[index])
    }

    static func hasFile(in databaseDirectory: String) -> Bool {
        FileManager.default.fileExists(atPath: "\(databaseDirectory)/\(fileName)")
    }

    func importStack(_: BundledStack, databaseDirectory: String) async throws -> StackImport {
        databaseDirectories.append(databaseDirectory)
        try Data().write(to: URL(fileURLWithPath: "\(databaseDirectory)/\(Self.fileName)"))
        return try await answer()
    }
}
