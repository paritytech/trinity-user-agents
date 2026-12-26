import TrUAPIHost

@testable import polkadot_app

final class StubStackImporter: StackImporting {
    private let answer: () async throws -> StackImport

    init(answer: @escaping () async throws -> StackImport) {
        self.answer = answer
    }

    func importStack(_: BundledStack, databaseDirectory _: String) async throws -> StackImport {
        try await answer()
    }
}
