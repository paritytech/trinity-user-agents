import CoreData
import Foundation
import Keystore_iOS
import Operation_iOS
import StructuredConcurrency
import Testing
import TrUAPIHost
@testable import polkadot_app

/// `delete_room` removes the room and everything that the host keeps for it, as the core decides
/// (`decideChatRoomDelete`). The ids in the names of the tests are the cases of the shared Option B acceptance list.
struct ChatRoomDeletionTests {
    private let facade = UserDataStorageTestFacade()
    private let bot = ChatSampleExtension(logger: StubLogger())

    /// ROOM-DEL-003.
    @Test func deletingARoomRemovesItsChatMessagesReactionsHistoryAndDeclarations() async throws {
        let context = makeContext()
        let message = try await fillRoom("lobby", in: context)

        try await context.deleteRoom(for: bot, roomId: "lobby")

        #expect(try await storedChat("lobby") == nil)
        #expect(try await count(CDChatMessage.self) == 0)
        #expect(try await count(CDMessageContent.self) == 0)
        #expect(try await count(CDChatMessageReaction.self) == 0)
        #expect(try await count(CDChatUnreadMessage.self) == 0)
        #expect(try await count(CDChatRoomMetadata.self) == 0)
        #expect(try await history(for: message.chatId).isEmpty)
    }

    @Test func theOtherRoomsOfTheProductStay() async throws {
        let context = makeContext()
        _ = try await fillRoom("lobby", in: context)
        let kept = try await fillRoom("other", in: context)

        try await context.deleteRoom(for: bot, roomId: "lobby")

        let other = try await storedChat("other")
        #expect(other?.message?.messageId == kept.messageId)
        #expect(other?.roomDeclarations?.effectiveConfig == config)
        #expect(try await history(for: kept.chatId).count == 1)
    }

    /// ROOM-DEL-001: a delete of an id that names no room changes nothing and succeeds, so a retry is safe.
    @Test func deletingAnUnknownRoomChangesNothing() async throws {
        let context = makeContext()
        _ = try await fillRoom("lobby", in: context)

        try await context.deleteRoom(for: bot, roomId: "missing")
        try await context.deleteRoom(for: bot, roomId: "missing")

        #expect(try await storedChat("lobby") != nil)
    }

    /// ROOM-DEL-002: a room of another product with the same id stays.
    @Test func deletingNeverTouchesTheRoomOfAnotherProduct() async throws {
        let context = makeContext()
        let otherProduct = ProductRoomBotStub()
        _ = try await context.createRoom(for: otherProduct, roomId: "shared", name: nil, icon: nil)

        try await context.deleteRoom(for: bot, roomId: "shared")

        let otherChatId = Chat.Id.chatExtension(otherProduct.identifier, roomId: "shared")
        let other = try await facade.createRepository(mapper: AnyCoreDataMapper(ChatModelMapper()))
            .fetchOperation(by: { otherChatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()
        #expect(other != nil)
    }

    @Test func theSurfaceForwardsADeleteToTheContext() async throws {
        let context = makeContext()
        let surface = ProductChatSurface()
        surface.bind(.init(bot: bot, context: context), owner: bot)
        _ = try await context.createRoom(for: bot, roomId: "lobby", name: nil, icon: nil)

        try await surface.deleteRoom(roomId: "lobby")

        #expect(try await storedChat("lobby") == nil)
    }
}

private let config = ChatRoomConfig(productSource: false, reactionDetails: true)

private extension ChatRoomDeletionTests {
    func chatId(_ roomId: String) -> Chat.Id {
        .chatExtension(bot.identifier, roomId: roomId)
    }

    func makeContext() -> ChatExtensionDiscoverContext {
        ChatExtensionDiscoverContext(
            settings: InMemorySettingsManager(),
            storageFacade: facade,
            operationQueue: OperationQueue(),
            logger: StubLogger(),
            messageOrderAllocator: InMemoryChatMessageOrderAllocator()
        )
    }

    /// A room with messages, a reaction, an unread mark, a history entry and declarations.
    func fillRoom(
        _ roomId: String,
        in context: ChatExtensionDiscoverContext,
        icon: String? = nil
    ) async throws -> Chat.LocalMessage {
        _ = try await context.createRoom(
            for: bot,
            request: Chat.RoomCreationRequest(roomId: roomId, name: "Room", icon: icon, config: config)
        )
        try await context.setRoomMetadata(for: bot, roomId: roomId, name: "Room", icon: .keep, placeholder: nil)
        try await context.setRoomPreview(for: bot, roomId: roomId, preview: ChatRoomPreview(
            timestamp: nil,
            badge: .unreadCount(count: 1),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        ))

        let media = Chat.LocalMessage.newExtensionMessage(bot.identifier, roomId: roomId, content: .text("first"))
        let message = Chat.LocalMessage.newExtensionMessage(bot.identifier, roomId: roomId, content: .text("hi"))
        let messages = AnyDataProviderRepository(facade.createRepository(mapper: AnyCoreDataMapper(
            ChatMessageEntityMapper(orderAllocator: InMemoryChatMessageOrderAllocator())
        )))
        try await messages.saveOperation({ [media, message] }, { [] }).asyncExecute()

        let messageId = message.messageId
        try await facade.databaseService.performWrite { context in
            let target: CDChatMessage? = try context.first(for: .chatMessage(with: messageId))
            let reaction = try context.insertNew(CDChatMessageReaction.self)
            reaction.identifier = "\(messageId)_👍_user"
            reaction.emoji = "👍"
            reaction.originType = Chat.LocalMessage.Origin.user.rawType
            reaction.timestamp = 1
            reaction.message = target
        }

        let history = ChatExtension.ProcessingHistory(
            messageId: message.messageId,
            chatId: message.chatId.rawRepresentation,
            extensionId: bot.identifier
        )
        try await facade.createRepository(mapper: AnyCoreDataMapper(ChatExtensionProcessingHistoryMapper()))
            .saveOperation({ [history] }, { [] })
            .asyncExecute()

        return message
    }

    func storedChat(_ roomId: String) async throws -> Chat.LocalModel? {
        try await facade.createRepository(mapper: AnyCoreDataMapper(ChatModelMapper()))
            .fetchOperation(by: { chatId(roomId).rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()
    }

    func history(for chatId: Chat.Id) async throws -> [ChatExtension.ProcessingHistory] {
        try await facade.createRepository(
            filter: .chatExtensionHistoryForChat(chatId),
            sortDescriptors: [],
            mapper: AnyCoreDataMapper(ChatExtensionProcessingHistoryMapper())
        )
        .fetchAllOperation(with: RepositoryFetchOptions())
        .asyncExecute()
    }

    func count<Entity: NSManagedObject>(_: Entity.Type) async throws -> Int {
        try await facade.databaseService.performRead { context in
            try context.count(for: NSFetchRequest<Entity>(entityName: String(describing: Entity.self)))
        }
    }
}
