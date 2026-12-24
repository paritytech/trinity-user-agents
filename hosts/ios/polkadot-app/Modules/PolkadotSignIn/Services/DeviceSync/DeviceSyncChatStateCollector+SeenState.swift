import CoreData
import Foundation

extension DeviceSyncChatStateCollector {
    /// Sent after the messages of its update, so the receiver can resolve the marks to its own orders.
    func collectSeenStates(after cutoff: Date?) async throws -> [Chat.DeviceSyncEntity] {
        try await databaseService.performRead { context in
            let chats = try Self.fetch(
                CDChat.self,
                matching: .chatsWithSeenState(modifiedAtOrAfter: cutoff),
                in: context
            )
            let states = try chats.compactMap { try context.seenState(of: $0) }

            return states.isEmpty ? [] : [.chatsSeenStateUpdated(states)]
        }
    }

    func countSeenStates(after cutoff: Date?) async throws -> Int {
        try await databaseService.performRead { context in
            try context.count(for: Self.request(CDChat.self, matching: .chatsWithSeenState(modifiedAtOrAfter: cutoff)))
        }
    }
}
