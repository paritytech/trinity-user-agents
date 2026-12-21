import AsyncExtensions
import AsyncAlgorithms
import Foundation

/// Provides the app badge count from persisted incoming-new chat messages.
protocol UnreadMessageCountServicing {
    func totalUnreadBadgeMessageCount() async throws -> Int
    func totalUnreadBadgeMessageCountStream() -> AnyAsyncSequence<Int>
}

extension UnreadMessageCountService: UnreadMessageCountServicing {
    func totalUnreadBadgeMessageCountStream() -> AnyAsyncSequence<Int> {
        let messages = ChatMessageDataProviderFactory()
            .subscribeMessages(with: Self.badgeCountPredicate())
        let store = try? ProductChatStoreProvider.shared.store()
        let snapshots = Self.snapshotStream(revisions: store?.revisions, provider: snapshotProvider)

        return combineLatest(messages, snapshots)
            .map { messages, snapshot in
                let nativeGroups = Set(
                    messages
                        .filter { !snapshot.excludesNativeChat($0.chatId) }
                        .map(\.groupingId)
                )
                return nativeGroups.count + Int(snapshot.rustBadgeTotal)
            }
            .removeDuplicates()
            .eraseToAnyAsyncSequence()
    }

    static func snapshotStream(
        revisions: ChatStoreObservation.Revisions?,
        provider: @escaping () -> ChatStoreSnapshot
    ) -> AnyAsyncSequence<ChatStoreSnapshot> {
        guard let revisions else {
            return AsyncStream { continuation in
                continuation.yield(provider())
                continuation.finish()
            }
            .eraseToAnyAsyncSequence()
        }
        return ChatStoreObservation.snapshots(revisions: revisions, fallback: provider) {
            let snapshot = provider()
            guard snapshot.ready else { throw ProductRoomStoreError.failedToOpen }
            return snapshot
        }
        .removeDuplicates()
        .eraseToAnyAsyncSequence()
    }
}
