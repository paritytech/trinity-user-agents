import Foundation
import TrUAPIHost

/// The feed updates that a product pushes into one of its rooms, as the core reads and writes them.
protocol ChatProductFeedApplying {
    /// The room and the messages that `read` names, for the core to decide one feed update. Throws only for a
    /// failure of the store.
    func readFeed(for chatBot: ChatExtensionBotProtocol, roomId: String, read: ChatFeedRead) async throws
        -> ChatFeedRoomSnapshot?

    /// Writes one feed update that the core decided, if the room still reads as the core read it. Throws only for
    /// a failure of the store.
    func applyFeed(for chatBot: ChatExtensionBotProtocol, roomId: String, apply: ChatFeedApply) async throws
        -> ChatFeedApplyOutcome
}

extension ChatExtensionDiscoverContext: ChatProductFeedApplying {
    func readFeed(for chatBot: ChatExtensionBotProtocol, roomId: String, read: ChatFeedRead) async throws
        -> ChatFeedRoomSnapshot? {
        try await feedStore.read(read, productId: chatBot.identifier, roomId: roomId)
    }

    func applyFeed(for chatBot: ChatExtensionBotProtocol, roomId: String, apply: ChatFeedApply) async throws
        -> ChatFeedApplyOutcome {
        try await feedStore.applyIfCurrent(apply, productId: chatBot.identifier, roomId: roomId)
    }

    private var feedStore: ChatProductFeedStore {
        ChatProductFeedStore(databaseService: storageFacade.databaseService, orderAllocator: messageOrderAllocator)
    }
}
