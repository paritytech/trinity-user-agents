import DurableTransactions

@testable import polkadot_app

final class SpyMessageStore: ChatMessageTransactionalStoring, @unchecked Sendable {
    private(set) var saveCount = 0

    func save(
        _: Chat.LocalMessage,
        onSaved _: @escaping (any DurableTxRegistrationScope) throws -> Void
    ) async throws {
        saveCount += 1
    }
}
