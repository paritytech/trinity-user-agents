import AsyncExtensions
import Foundation
import Keystore_iOS
import Operation_iOS
import Testing
@testable import polkadot_app

struct ChatRoomFooterTests {
    private let bot = ChatSampleExtension(logger: StubLogger())
    private let facade = UserDataStorageTestFacade()

    private func room(footer: Chat.RoomFooter?, roomId: String? = "room") -> Chat.LocalModel {
        Chat.LocalModel(
            peer: .chatExtension(bot.identifier, roomId: roomId),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil,
            roomFooter: footer
        )
    }

    @Test func aRoomWithAnEmptyFooterShowsNoInput() {
        let registry = SingleBotRegistry(bot: bot)

        #expect(room(footer: .empty).peerMetadata(using: registry).input == .empty)
    }

    @Test func aRoomWithACardFooterHoldsTheProductCardInItsInputSlot() {
        let registry = SingleBotRegistry(bot: bot)

        let input = room(footer: .card(messageType: "register", payload: Data([1]))).peerMetadata(using: registry).input

        #expect(input == .productCard(messageType: "register", payload: Data([1])))
    }

    /// A card is rendered for the room it was docked in, so a chat with no room has nowhere to draw it.
    @Test func aCardFooterWithoutARoomShowsNoInput() {
        let registry = SingleBotRegistry(bot: bot)

        let footer = Chat.RoomFooter.card(messageType: "register", payload: Data([1]))

        #expect(room(footer: footer, roomId: nil).peerMetadata(using: registry).input == .empty)
    }

    /// A room the product never set a footer on keeps the text input.
    @Test(arguments: [nil, Chat.RoomFooter.textInput])
    func anyOtherRoomShowsTheBotInput(footer: Chat.RoomFooter?) {
        let registry = SingleBotRegistry(bot: bot)

        #expect(room(footer: footer).peerMetadata(using: registry).input == bot.peerMetadata.input)
    }

    @Test func anEmptyFooterIsStoredOnTheRoom() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: "room", name: nil, icon: nil)

        try await context.setRoomFooter(for: bot, roomId: "room", footer: .empty)

        #expect(try await storedRoom()?.roomFooter == .empty)
    }

    @Test func aDockedCardIsStoredOnTheRoom() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: "room", name: nil, icon: nil)

        try await context.setRoomFooter(
            for: bot,
            roomId: "room",
            footer: .card(messageType: "register", payload: Data([1]))
        )

        #expect(try await storedRoom()?.roomFooter == .card(messageType: "register", payload: Data([1])))
    }

    @Test func aFooterForARoomNeverCreatedIsRefused() async throws {
        let context = makeContext()

        await #expect(throws: RoomFooterError.self) {
            try await context.setRoomFooter(for: bot, roomId: "room", footer: .empty)
        }
    }

    /// The text input is the default footer, so the store keeps none for it (`chatRoomFooterWrite` gives nil).
    /// A fresh room stays untouched, and a room with another footer goes back to none.
    @Test func noFooterLeavesAFreshRoomUntouchedAndClearsAStoredOne() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: "room", name: nil, icon: nil)

        try await context.setRoomFooter(for: bot, roomId: "room", footer: nil)
        #expect(try await storedRoom()?.roomFooter == nil)

        try await context.setRoomFooter(for: bot, roomId: "room", footer: .empty)
        try await context.setRoomFooter(for: bot, roomId: "room", footer: nil)
        #expect(try await storedRoom()?.roomFooter == nil)
    }
}

private extension ChatRoomFooterTests {
    func makeContext() -> ChatExtensionDiscoverContext {
        ChatExtensionDiscoverContext(
            settings: InMemorySettingsManager(),
            storageFacade: facade,
            operationQueue: OperationQueue(),
            logger: StubLogger()
        )
    }

    func storedRoom() async throws -> Chat.LocalModel? {
        let chatId = Chat.Id.chatExtension(bot.identifier, roomId: "room").rawRepresentation
        return try await facade.makeRepo(mapper: ChatModelMapper())
            .fetchOperation(by: { chatId }, options: RepositoryFetchOptions())
            .asyncExecute()
    }
}

extension InMemorySettingsManager: ChatExtensionBotSettings {}
