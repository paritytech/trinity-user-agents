import Foundation
import Operation_iOS
import PolkadotUI
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The room scenarios for the iOS host: the rust chat bridge on a real chat store, driven
/// the way the core drives it. For a new room the core calls `create_room` with its configuration, then
/// `set_room_metadata` and, when the request has one, `set_room_preview`. The chat list applies the declarations with
/// the core rules (`ChatListRows`).
struct ChatExtensionV2RoomScenarioTests {
    private let fixture = ProductRoomFixture()

    /// A first-version `create_room` gives a room that the host stores, with the host defaults.
    @Test func aFirstVersionRoomHasTheDefaults() async throws {
        let bridge = await fixture.bridge()
        let icon = "data:image/png;base64," + png.base64EncodedString()

        let status = try await create(
            bridge,
            icon: .inline(png),
            metadata: ChatRoomMetadata(name: "Lobby", description: nil, icon: .keep, placeholder: nil),
            config: .hostDefault,
            preview: nil
        )

        #expect(status == .new)
        let chat = try #require(try await fixture.storedChat("lobby"))
        #expect(chat.roomMetadata == Chat.RoomMetadata(chatRelativeId: "lobby", name: "Lobby", icon: icon))
        // The default configuration of a new room changes nothing, so it starts no generation.
        #expect(chat.roomPolicy == ProductRoomPolicy.defaults)
        #expect(try await bridge.room(roomId: "lobby") == .hosted(config: .hostDefault))
        #expect(try await bridge.listRooms() == [ChatRoom(roomId: "lobby", participatingAs: .roomHost)])
    }

    /// A second-version `create_room` keeps its configuration and preview. A repeat that finds the room, as a
    /// product sends at each start, keeps the preview and the configuration that it carries again.
    @Test func aSecondVersionRoomKeepsItsDeclarations() async throws {
        let bridge = await fixture.bridge()

        let first = try await create(bridge, metadata: metadata, config: config, preview: preview)
        let repeated = try await create(
            bridge,
            metadata: ChatRoomMetadata(name: "Lobby", description: "Another", icon: .keep, placeholder: nil),
            config: config,
            preview: nil
        )

        #expect(first == .new)
        #expect(repeated == .exists)
        let chat = try #require(try await fixture.storedChat("lobby"))
        #expect(chat.roomDeclarations?.effectiveConfig == config)
        #expect(chat.roomDeclarations?.configGeneration == 1)
        #expect(chat.roomDeclarations?.preview == Chat.RoomPreview(preview))
        #expect(chat.roomDeclarations?.storedPreview.flatMap { decodeChatRoomPreview(bytes: $0, layout: .wire) }
            == preview)
        #expect(chat.roomPolicy?.reportsSeen == false)
        #expect(try await bridge.room(roomId: "lobby") == .hosted(config: config))
    }

    /// This host keeps no page cache yet, so a room whose product keeps the messages is refused, and nothing is
    /// created.
    @Test func aProductSourceRoomIsRefused() async throws {
        let bridge = await fixture.bridge()
        let productSource = ChatRoomConfig(productSource: true, reactionDetails: false)

        await #expect(throws: HostChatCreateRoomError.UnsupportedConfig) {
            try await create(bridge, metadata: metadata, config: productSource, preview: nil)
        }

        #expect(try await fixture.storedChat("lobby") == nil)
        #expect(try await bridge.room(roomId: "lobby") == .unknown)
    }

    /// `set_room_metadata` reaches the chat-list row and the room screen. The native chat draws no
    /// description.
    @Test func metadataReachesTheListAndTheRoomScreen() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: .hostDefault, preview: nil)

        #expect(try await bridge.setRoomMetadata(
            roomId: "lobby",
            metadata: ChatRoomMetadata(name: "Finals", description: "x", icon: .keep, placeholder: "No games yet")
        ) == .applied)

        let chat = try #require(try await fixture.storedChat("lobby"))
        let registry = SingleBotRegistry(bot: fixture.bot)
        #expect(chat.chatWithPeerMetadata(using: registry).peerMetadata.name == "Finals")
        #expect(chat.chatMetadata(using: registry).peerMetadata.name == "Finals")
        #expect(chat.chatMetadata(using: registry).roomPlaceholder == "No games yet")
    }

    /// An image badge takes the place of the unread count, so the row counts no unread message.
    @Test func anImageBadgeTakesThePlaceOfTheUnreadCount() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: .hostDefault, preview: nil)
        _ = try await fixture.surface.sendMessage(.text("hello"), roomId: "lobby")
        #expect(try await listRow("lobby").unreadDisplayMessageCount == 1)

        _ = try await bridge.setRoomPreview(roomId: "lobby", preview: ChatRoomPreview(
            timestamp: nil,
            badge: .image(icon: .bulletin("bafkreiexamplecid")),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        ))

        let chat = try await listRow("lobby")
        #expect(chat.unreadDisplayMessageCount == 0)
        #expect(chat.roomDeclarations?.preview.badge == .image("bafkreiexamplecid"))
    }

    /// The badge, the time, the last message and the reaction of a preview reach the row of the chat list.
    @Test func thePreviewReachesTheRow() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: .hostDefault, preview: nil)

        _ = try await bridge.setRoomPreview(roomId: "lobby", preview: ChatRoomPreview(
            timestamp: 42,
            badge: .unreadCount(count: 3),
            // The product gives a message of the contact that the user has not seen as `Delivered`.
            lastMessage: previewMessage("m1", text: "Your turn", timestamp: 42, status: .delivered),
            lastReaction: nil,
            unseenReactions: 1,
            pinned: false,
            activity: nil
        ))
        var chat = try await listRow("lobby")
        #expect(chat.unreadDisplayMessageCount == 3)
        #expect(chat.hasIncomingReaction)
        #expect(chat.message?.content == .text("Your turn"))
        #expect(chat.message?.timestamp == 42)
        #expect(chat.message?.status == .incoming(.new))

        _ = try await bridge.setRoomPreview(roomId: "lobby", preview: ChatRoomPreview(
            timestamp: nil,
            badge: .unreadCount(count: 0),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        ))
        chat = try await listRow("lobby")
        #expect(chat.unreadDisplayMessageCount == 0)
        #expect(!chat.hasIncomingReaction)
        #expect(chat.message == nil)
    }

    /// `delete_room` removes the room, its messages and reactions, and its declarations. A second delete
    /// succeeds.
    @Test func deleteRemovesTheRoomAndEverythingInIt() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: config, preview: preview)
        let stored = Chat.ProductMessageId.stored("m1", in: fixture.chatId("lobby"))
        _ = try await bridge.write(.insert(storedId: stored, replyTo: nil), of: .new(message("m1", text: "hi")))
        _ = try await bridge.write(
            .placeReaction(storedId: stored, participantId: "alice", emoji: "👍"),
            of: .reactionPlaced(messageId: "m1", participantId: "alice", emoji: "👍")
        )

        #expect(try await bridge.deleteRoom(roomId: "lobby") == .applied)
        #expect(try await bridge.deleteRoom(roomId: "lobby") == .applied)

        #expect(try await fixture.storedChat("lobby") == nil)
        #expect(try await fixture.messages("lobby").isEmpty)
        #expect(try await reactionCount() == 0)
        #expect(try await bridge.listRooms().isEmpty)
        #expect(try await bridge.room(roomId: "lobby") == .unknown)
    }

    /// `delete_room` removes the footer with the room. A product that creates the room again with the same id
    /// and sets no footer gets the room screen of a fresh room, not the card that the deleted room docked.
    @Test func aRecreatedRoomDoesNotKeepTheFooterOfTheDeletedRoom() async throws {
        let bridge = await fixture.bridge()
        let registry = SingleBotRegistry(bot: fixture.bot)
        let card = ChatCustomMessage(messageType: "scoreboard", payload: Data([0x5C, 0x0B]))

        try await create(bridge, metadata: metadata, config: .hostDefault, preview: nil)
        let fresh = try #require(try await fixture.storedChat("lobby"))
        try await bridge.setRoomFooter(roomId: "lobby", footer: .card(card))

        let docked = try #require(try await fixture.storedChat("lobby"))
        #expect(docked.roomFooter == .card(messageType: "scoreboard", payload: Data([0x5C, 0x0B])))
        #expect(docked.chatMetadata(using: registry).peerMetadata.input
            == .productCard(messageType: "scoreboard", payload: Data([0x5C, 0x0B])))
        #expect(docked.roomPolicy?.footer == .empty)

        #expect(try await bridge.deleteRoom(roomId: "lobby") == .applied)
        #expect(try await fixture.storedChat("lobby") == nil)

        let status = try await create(bridge, metadata: metadata, config: .hostDefault, preview: nil)

        #expect(status == .new)
        let recreated = try #require(try await fixture.storedChat("lobby"))
        #expect(recreated.roomFooter == nil)
        #expect(recreated.roomDeclarations == fresh.roomDeclarations)
        #expect(recreated.chatMetadata(using: registry) == fresh.chatMetadata(using: registry))
        #expect(try await bridge.room(roomId: "lobby") == .hosted(config: .hostDefault))
    }

    /// The same configuration again writes nothing, so an open screen gets no new generation and does not reload.
    @Test func theSameConfigurationAgainKeepsTheGenerationOfAnOpenScreen() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: config, preview: nil)
        let generation = try #require(try await fixture.storedChat("lobby")?.roomPolicy?.configGeneration)

        _ = try await bridge.createRoom(roomId: "lobby", name: metadata.name, icon: nil, config: config)

        #expect(try await fixture.storedChat("lobby")?.roomPolicy?.configGeneration == generation)
    }

    /// The chat list draws a product room from what the store holds, and the bot of the product asks for
    /// no worker to do so.
    @Test func theListDrawsARoomWithoutTheWorker() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: config, preview: preview)

        let workers = StubWorkerManager()
        let productId = try ProductId(fixture.productId)
        let productBot = ProductBot(
            product: Product(id: productId, name: "Game"),
            description: nil,
            runtime: TrUAPIChatHandler(productId: productId, workers: workers),
            resolveImage: WidgetImageResolver { _ in nil }
        )

        let chats = try await fixture.storageFacade.createRepository(
            filter: .roomChatsForExtension(fixture.productId),
            sortDescriptors: [],
            mapper: AnyCoreDataMapper(ChatModelMapper())
        )
        .fetchAllOperation(with: RepositoryFetchOptions())
        .asyncExecute()

        let shown = try #require(ChatListRows.apply(to: chats).first)
        let row = shown.chatWithPeerMetadata(using: SingleBotRegistry(bot: productBot))
        #expect(row.peerMetadata.name == "Lobby")
        #expect(row.chat.message?.content == .text("Your turn"))
        #expect(workers.references.acquired.isEmpty)
        await productBot.dispose()
    }

    /// A `create_room` with another configuration while the room screen is open reaches the screen with a new
    /// configuration generation, so the screen reloads its policy without a reopen. The screen reads its policy from the chat
    /// stream that `ChatEngine.chatMetadataStream()` follows.
    @Test(.timeLimit(.minutes(1)))
    func aConfigurationChangeReachesAnOpenScreen() async throws {
        let bridge = await fixture.bridge()
        try await create(bridge, metadata: metadata, config: config, preview: nil)

        let provider = ChatContactDataProviderFactory(
            repositoryFactory: ChatContactRepositoryFactory(storageFacade: fixture.storageFacade)
        )
        var chats = provider.subscribeChat(by: fixture.chatId("lobby")).makeAsyncIterator()
        let opened = try #require(try await chats.next() ?? nil)
        let generation = try #require(opened.roomPolicy?.configGeneration)

        var changed = config
        changed.reactionDetails = false
        _ = try await bridge.createRoom(roomId: "lobby", name: metadata.name, icon: nil, config: changed)

        var reloaded = opened
        while reloaded.roomPolicy?.configGeneration == generation {
            reloaded = try #require(try await chats.next() ?? nil)
        }

        #expect(reloaded.roomPolicy?.configGeneration == generation + 1)
        #expect(reloaded.roomDeclarations?.effectiveConfig == changed)
    }
}

private let png = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])

private extension ChatExtensionV2RoomScenarioTests {
    var metadata: ChatRoomMetadata {
        ChatRoomMetadata(name: "Lobby", description: "Weekly game", icon: .keep, placeholder: nil)
    }

    var config: ChatRoomConfig {
        ChatRoomConfig(productSource: false, reactionDetails: true)
    }

    var preview: ChatRoomPreview {
        ChatRoomPreview(
            timestamp: nil,
            badge: nil,
            lastMessage: previewMessage("m0", text: "Your turn"),
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        )
    }

    /// The line a preview shows: a message without reactions.
    func previewMessage(
        _ id: String,
        text: String,
        timestamp: UInt64 = 1,
        status: ChatMessageStatus = .sent
    ) -> ChatPreviewMessage {
        ChatPreviewMessage(
            messageId: id,
            origin: ChatMessageOrigin(participantId: "product"),
            timestamp: timestamp,
            body: .text(text: text),
            status: status,
            replyTo: nil,
            editedAt: nil,
            request: false
        )
    }

    func message(
        _ id: String,
        text: String,
        timestamp: UInt64 = 1,
        status: ChatMessageStatus = .sent
    ) -> ChatMessage {
        ChatMessage(
            messageId: id,
            origin: ChatMessageOrigin(participantId: "product"),
            timestamp: timestamp,
            body: .text(text: text),
            status: status,
            reply: nil,
            editedAt: nil,
            reactions: [],
            request: false
        )
    }

    /// The calls of the core for one `create_room`.
    @discardableResult
    func create(
        _ bridge: RustChatExecutionBridge,
        icon: ImageSource? = nil,
        metadata: ChatRoomMetadata,
        config: ChatRoomConfig,
        preview: ChatRoomPreview?
    ) async throws -> ChatRoomRegistrationStatus {
        // The configuration arrives with the room, in one call.
        let status = try await bridge.createRoom(roomId: "lobby", name: metadata.name, icon: icon, config: config)

        if status == .new {
            _ = try await bridge.setRoomMetadata(roomId: "lobby", metadata: metadata)
            if let preview {
                _ = try await bridge.setRoomPreview(roomId: "lobby", preview: preview)
            }
        }

        return status
    }

    /// A stored room as the chat list shows it.
    func listRow(_ roomId: String) async throws -> Chat.LocalModel {
        let stored = try #require(try await fixture.storedChat(roomId))
        return try #require(ChatListRows.apply(to: [stored]).first)
    }

    func reactionCount() async throws -> Int {
        try await fixture.storageFacade.databaseService.performRead { context in
            try context.count(for: CDChatMessageReaction.fetchRequest())
        }
    }
}
