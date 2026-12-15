import Foundation
import TrUAPIHost

/// The feed updates that a product pushes into one of its rooms.
protocol ChatProductFeedApplying {
    /// Decides and applies one feed update. Throws only for a failure of the store.
    func applyFeedUpdate(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        update: ChatFeedUpdate,
        persist: Bool
    ) async throws -> ChatFeedOutcome
}

extension ChatExtensionDiscoverContext: ChatProductFeedApplying {
    func applyFeedUpdate(
        for chatBot: ChatExtensionBotProtocol,
        roomId: String,
        update: ChatFeedUpdate,
        persist: Bool
    ) async throws -> ChatFeedOutcome {
        let store = ChatProductFeedStore(
            databaseService: storageFacade.databaseService,
            orderAllocator: messageOrderAllocator
        )
        return try await store.apply(update, persist: persist, productId: chatBot.identifier, roomId: roomId)
    }
}
