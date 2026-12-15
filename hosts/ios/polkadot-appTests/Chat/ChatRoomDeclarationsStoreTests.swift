import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import Testing
import TrUAPIHost
@testable import polkadot_app

/// `create_room` keeps the room and its configuration in one transaction, as the core decides
/// (`chatRoomConfigDecision`). The ids in the names of the tests are the cases of the shared Option B acceptance list.
struct ChatRoomDeclarationsStoreTests {
    private let fixture = ProductRoomFixture()

    /// ROOM-CFG-002: the same configuration again writes nothing, so an open room keeps its generation.
    @Test func theSameConfigurationAgainKeepsTheGeneration() async throws {
        #expect(try await createRoom(config: withReactionDetails) == .new)
        #expect(try await createRoom(config: withReactionDetails) == .exists)

        let declarations = try await fixture.context.roomDeclarations(for: fixture.bot, roomId: "lobby")
        #expect(declarations.effectiveConfig == withReactionDetails)
        #expect(declarations.configGeneration == 1)
    }

    /// A new room with the default configuration has nothing to store.
    @Test func theDefaultConfigurationOfANewRoomStoresNothing() async throws {
        try await createRoom(config: .hostDefault)
        try await fixture.save(fixture.userMessage(.text("hello"), roomId: "lobby"))
        try await createRoom(config: .hostDefault)

        let declarations = try await fixture.context.roomDeclarations(for: fixture.bot, roomId: "lobby")
        #expect(declarations.config == nil)
        #expect(declarations.configGeneration == 0)
        #expect(try await fixture.messages("lobby").count == 1)
    }

    /// ROOM-CFG-003: a change of `reactionDetails` alone stores the configuration and keeps the messages.
    @Test func aChangeThatKeepsTheMessageStoreKeepsTheMessages() async throws {
        try await createRoom(config: .hostDefault)
        try await fixture.save(fixture.userMessage(.text("hello"), roomId: "lobby"))

        try await createRoom(config: withReactionDetails)

        let declarations = try await fixture.context.roomDeclarations(for: fixture.bot, roomId: "lobby")
        #expect(declarations.effectiveConfig == withReactionDetails)
        #expect(declarations.configGeneration == 1)
        #expect(try await fixture.messages("lobby").count == 1)
    }

    /// This host keeps no page cache yet, so it refuses `productSource` before it creates or changes anything.
    @Test func aProductSourceRoomIsRefusedBeforeAnyWrite() async throws {
        await #expect(throws: HostChatCreateRoomError.UnsupportedConfig) {
            try await createRoom(config: productSource)
        }
        #expect(try await fixture.storedChat("lobby") == nil)

        try await createRoom(config: withReactionDetails, name: "Lobby")
        await #expect(throws: HostChatCreateRoomError.UnsupportedConfig) {
            try await createRoom(config: productSource, name: "Renamed")
        }

        let declarations = try await fixture.context.roomDeclarations(for: fixture.bot, roomId: "lobby")
        #expect(declarations.effectiveConfig == withReactionDetails)
        #expect(try await fixture.storedChat("lobby")?.roomMetadata?.name == "Lobby")
    }

    /// ROOM-CFG-001: a room that an earlier build stored with `productSource` returns to the host store. The
    /// change discards the messages and the preview.
    @Test func aChangeOfTheMessageStoreDiscardsTheMessagesAndThePreview() async throws {
        try await createRoom(config: .hostDefault)
        try await fixture.save(fixture.userMessage(.text("hello"), roomId: "lobby"))
        try await fixture.context.setRoomPreview(for: fixture.bot, roomId: "lobby", preview: pinnedPreview)
        try await storeConfig(productSource)

        try await createRoom(config: .hostDefault)

        #expect(try await fixture.messages("lobby").isEmpty)
        let chat = try #require(try await fixture.storedChat("lobby"))
        #expect(chat.message == nil)
        #expect(chat.roomMetadata?.name == "Lobby")
        #expect(chat.roomConfig?.productSource == false)
        #expect(chat.roomDeclarations?.storedPreview == nil)
        let badgeKinds = try await fixture.storageFacade.databaseService.performRead { context in
            try context.fetch(CDChatRoomMetadata.fetchRequest()).map(\.badgeKind)
        }
        #expect(badgeKinds == [0])
        #expect(chat.roomDeclarations?.configGeneration == 1)
    }

    @Test func theDeclarationsRefuseARoomThatDoesNotExist() async {
        let context = fixture.context
        let bot = fixture.bot

        await #expect(throws: ChatRoomError.self) { try await context.roomDeclarations(for: bot, roomId: "gone") }
    }
}

private extension ChatRoomDeclarationsStoreTests {
    var withReactionDetails: ChatRoomConfig {
        ChatRoomConfig(productSource: false, reactionDetails: true)
    }

    var productSource: ChatRoomConfig {
        ChatRoomConfig(productSource: true, reactionDetails: false)
    }

    var pinnedPreview: ChatRoomPreview {
        ChatRoomPreview(
            timestamp: 1_000,
            badge: .unreadCount(count: 3),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: true,
            activity: nil
        )
    }

    @discardableResult
    func createRoom(config: ChatRoomConfig, name: String = "Lobby") async throws -> Chat.RoomCreationStatus {
        try await fixture.context.createRoom(
            for: fixture.bot,
            request: Chat.RoomCreationRequest(roomId: "lobby", name: name, icon: nil, config: config)
        )
    }

    /// Writes a configuration as an earlier build did, which this host no longer accepts from a product.
    func storeConfig(_ config: ChatRoomConfig) async throws {
        let chatId = fixture.chatId("lobby").rawRepresentation
        try await fixture.storageFacade.databaseService.performWrite { context in
            let chat: CDChat? = try context.first(for: .chat(for: chatId))
            chat?.roomMetadata?.config = wireConfigBytes(config)
        }
    }
}
