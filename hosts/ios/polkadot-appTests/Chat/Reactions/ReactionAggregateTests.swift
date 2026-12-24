import CoreData
import Foundation
import Operation_iOS
import Testing
@testable import polkadot_app

/// Reaction rows go through `ChatMessageEntityMapper.populate`, which folds them into the target's aggregate.
@Suite(.timeLimit(.minutes(1)))
struct ReactionAggregateTests {
    struct Source: Sendable {
        let origin: Chat.LocalMessage.Origin
        let creationSource: Chat.LocalMessage.CreationSource
    }

    private let fixture = SeenReceiptStorageFixture()

    init() async throws {
        try await fixture.seedChat()
    }

    @Test("A reaction row becomes the target's reaction for either origin, whatever source saved it", arguments: [
        Source(origin: .user, creationSource: .localDevice),
        Source(origin: .user, creationSource: .deviceSync),
        Source(origin: .contact(Data(repeating: 0x01, count: 32)), creationSource: .localDevice),
        Source(origin: .contact(Data(repeating: 0x01, count: 32)), creationSource: .deviceSync)
    ])
    func reactionRowBecomesTheTargetsReaction(source: Source) async throws {
        try await insert(text("target", timestamp: 1_000), order: 1)

        try await insert(
            reaction(
                "r1",
                .reacted,
                "👍",
                on: "target",
                timestamp: 2_000,
                origin: source.origin,
                source: source.creationSource
            ),
            order: 2
        )

        let reactions = try await reactions(of: "target")
        #expect(reactions.map(\.emoji) == ["👍"])
        #expect(reactions.first?.origin == source.origin)
        #expect(reactions.first?.timestamp == 2_000)
    }

    @Test("A removal saved before its add leaves nothing: row order decides, not arrival order")
    func removalArrivingBeforeItsAddLeavesNothing() async throws {
        try await insert(text("target", timestamp: 1_000), order: 1)

        try await insert(reaction("rm", .reactionRemoved, "👍", on: "target", timestamp: 3_000), order: 3)
        try await insert(reaction("add", .reacted, "👍", on: "target", timestamp: 2_000), order: 2)

        #expect(try await reactions(of: "target").isEmpty)
    }

    @Test("A reaction that arrives before its target is applied when the target lands")
    func reactionBeforeItsTargetIsAppliedWhenTheTargetLands() async throws {
        try await insert(reaction("r1", .reacted, "🔥", on: "target", timestamp: 2_000), order: 2)
        #expect(try await aggregateRowCount() == 0)

        try await insert(text("target", timestamp: 1_000), order: 1)

        #expect(try await reactions(of: "target").map(\.emoji) == ["🔥"])
    }

    @Test("Replacing an own reaction keeps only the new one")
    func replacingOwnReactionKeepsOnlyTheNewOne() async throws {
        try await insert(text("target", timestamp: 1_000), order: 1)

        try await insert(reaction("a", .reacted, "👍", on: "target", timestamp: 2_000, origin: .user), order: 2)
        try await insert(reaction("b", .reacted, "❤️", on: "target", timestamp: 3_000, origin: .user), order: 3)
        try await insert(
            reaction("rm-a", .reactionRemoved, "👍", on: "target", timestamp: 4_000, origin: .user),
            order: 4
        )

        #expect(try await reactions(of: "target").map(\.emoji) == ["❤️"])
    }

    @Test("Rows saved without a content key are indexed by the next fold and keep counting")
    func rowsWithoutContentKeyAreIndexedByTheNextFold() async throws {
        try await insert(text("target", timestamp: 1_000), order: 1)
        try await insert(reaction("r1", .reacted, "👍", on: "target", timestamp: 2_000), order: 2)
        try await clearContentKey(of: "r1")

        try await insert(text("unrelated", timestamp: 5_000), order: 5)
        try await insert(reaction("r2", .reacted, "🔥", on: "target", timestamp: 6_000), order: 6)

        #expect(try await contentKey(of: "r1") == "target")
        #expect(try await Set(reactions(of: "target").map(\.emoji)) == ["👍", "🔥"])
    }

    @Test("Saving the same reaction row again changes nothing")
    func applyingTheSameRowsAgainChangesNothing() async throws {
        try await insert(text("target", timestamp: 1_000), order: 1)
        let row = reaction("r1", .reacted, "👍", on: "target", timestamp: 2_000)

        try await insert(row, order: 2)
        try await resave(row)

        #expect(try await reactions(of: "target").map(\.emoji) == ["👍"])
        #expect(try await aggregateRowCount() == 1)
    }
}

private extension ReactionAggregateTests {
    enum ReactionKind {
        case reacted
        case reactionRemoved
    }

    func text(_ id: String, timestamp: UInt64) -> Chat.LocalMessage {
        fixture.makeMessage(id: id, status: .outgoing(.sent), timestamp: timestamp, content: .text(id))
    }

    func reaction(
        _ id: String,
        _ kind: ReactionKind,
        _ emoji: String,
        on target: String,
        timestamp: UInt64,
        origin: Chat.LocalMessage.Origin = .contact(Data(repeating: 0x01, count: 32)),
        source: Chat.LocalMessage.CreationSource = .localDevice
    ) -> Chat.LocalMessage {
        let content = Chat.RemoteMessageContentV1.MessageContent.ReactionContent(messageId: target, emoji: emoji)
        let isOutgoing = origin == .user

        return Chat.LocalMessage(
            messageId: id,
            chatId: fixture.chatId,
            origin: origin,
            creationSource: source,
            status: isOutgoing ? .outgoing(.sent) : .incoming(.new),
            timestamp: timestamp,
            content: kind == .reacted ? .reacted(content) : .reactionRemoved(content),
            reactions: [],
            compactionId: nil,
            relatedMessages: []
        )
    }

    func insert(_ message: Chat.LocalMessage, order: Int64) async throws {
        try await fixture.insertMessage(message, order: order)
    }

    /// The existing-row path of `populate`, as a status update or a repeated sync page would take it.
    func resave(_ message: Chat.LocalMessage) async throws {
        try await fixture.facade.databaseService.performWrite { context in
            let stored: CDChatMessage? = try context.first(for: .chatMessage(with: message.messageId))
            let entity = try #require(stored)
            try ChatMessageEntityMapper().populate(entity: entity, from: message, using: context)
        }
    }

    func reactions(of messageId: String) async throws -> [Chat.MessageReaction] {
        try await fixture.facade.databaseService.performRead { context in
            let entity: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            return try entity.map { try ChatMessageEntityMapper().transform(entity: $0).reactions } ?? []
        }
    }

    func aggregateRowCount() async throws -> Int {
        try await fixture.facade.databaseService.performRead { context in
            try context.count(for: CDChatMessageReaction.fetchRequest())
        }
    }

    func contentKey(of messageId: String) async throws -> String? {
        try await fixture.facade.databaseService.performRead { context in
            let entity: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            return entity?.contentKey
        }
    }

    func clearContentKey(of messageId: String) async throws {
        try await fixture.facade.databaseService.performWrite { context in
            let entity: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            entity?.contentKey = nil
        }
    }
}
