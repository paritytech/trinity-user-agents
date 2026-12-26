import TrUAPIHost

struct StackImporter: StackImporting {
    func importStack(_ stack: BundledStack, databaseDirectory: String) async throws -> StackImport {
        try await stack.importStack(databaseDirectory: databaseDirectory, fetcher: StackHTTPClient())
    }
}
