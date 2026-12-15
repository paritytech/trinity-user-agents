import struct TrUAPIHost.ProductId
import AsyncExtensions
import Foundation
import Keystore_iOS
import Operation_iOS
import Testing
import UIKitExt
import StructuredConcurrency
import TrUAPIHost
@testable import polkadot_app

@Suite("Chat extension room metadata")
struct ChatExtensionRoomMetadataTests {
    private let storageFacade = UserDataStorageTestFacade()
    private let bot = StubRoomBot()

    /// The host places Jollity before its worker runs, so the worker's own `createRoom` always
    /// finds the room. That call is the only time the product says what its room looks like.
    @Test
    func anExistingRoomTakesTheNameAndIconTheProductRegisters() async throws {
        let context = makeContext()
        try await savePlacedRoom(name: "Fallback")

        let status = try await context.createRoom(for: bot, roomId: roomId, name: "Jollity", icon: pngIcon)

        #expect(status == .exists)
        #expect(try await storedRoom()?.roomMetadata == Chat.RoomMetadata(
            chatRelativeId: roomId,
            name: "Jollity",
            icon: pngIcon
        ))
    }

    /// The refresh rewrites the room alone, so the chat keeps the messages it already holds.
    @Test
    func refreshingARoomKeepsItsLastMessage() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: roomId, name: nil, icon: nil)
        let message = Chat.LocalMessage.newExtensionMessage(bot.identifier, roomId: roomId, content: .text("hello"))
        try await messageRepository.saveOperation({ [message] }, { [] }).asyncExecute()

        _ = try await context.createRoom(for: bot, roomId: roomId, name: "Jollity", icon: pngIcon)

        #expect(try await storedRoom()?.message?.messageId == message.messageId)
    }

    /// `set_room_metadata` changes the icon only when the product sends one, and an empty icon removes it.
    @Test(arguments: [
        (Chat.RoomIconChange.keep, Optional(pngIcon)),
        (.replace(otherIcon), Optional(otherIcon)),
        (.replace(nil), nil)
    ])
    func metadataChangesTheIconAsTheProductAsks(change: Chat.RoomIconChange, storedIcon: String?) async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: roomId, name: "Jollity", icon: pngIcon)

        try await context.setRoomMetadata(for: bot, roomId: roomId, name: "Finals", icon: change, placeholder: nil)

        #expect(try await storedRoom()?.roomMetadata == Chat.RoomMetadata(
            chatRelativeId: roomId,
            name: "Finals",
            icon: storedIcon
        ))
    }

    /// Each `set_room_metadata` replaces the placeholder of the room, so a nil placeholder removes it.
    @Test
    func metadataReplacesThePlaceholder() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: roomId, name: "Jollity", icon: nil)

        try await context.setRoomMetadata(
            for: bot,
            roomId: roomId,
            name: "Jollity",
            icon: .keep,
            placeholder: "No games yet"
        )
        #expect(try await storedDeclarations()?.placeholder == "No games yet")

        try await context.setRoomMetadata(for: bot, roomId: roomId, name: "Jollity", icon: .keep, placeholder: nil)
        #expect(try await storedDeclarations()?.placeholder == nil)
        #expect(try await storedRoom()?.roomMetadata?.name == "Jollity")
    }

    /// A save of the chat model never deletes what the product declared for its room.
    @Test
    func savingTheRoomChatAgainKeepsItsDeclarations() async throws {
        let context = makeContext()
        _ = try await context.createRoom(for: bot, roomId: roomId, name: "Jollity", icon: nil)
        try await saveDeclarations()

        let withoutMetadata = Chat.LocalModel(
            peer: .chatExtension(bot.identifier, roomId: roomId),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: Date(),
            roomMetadata: nil
        )
        try await chatRepository.saveOperation({ [withoutMetadata] }, { [] }).asyncExecute()
        try await savePlacedRoom(name: "Renamed")

        let declarations = try await storedDeclarations()
        #expect(declarations?.effectiveConfig == config)
        #expect(declarations?.storedPreview.flatMap { decodeChatRoomPreview(bytes: $0) }?.badge == .unreadCount(count: 2))
        #expect(try await storedRoom()?.roomMetadata?.name == "Renamed")
    }

    /// The worker's own icon for its room wins over the one its manifest declares.
    @Test
    func aRoomDrawsTheInlineIconItsWorkerRegistered() {
        let chat = room(icon: pngIcon)

        #expect(chat.peerMetadata(using: StubRegistry(bot: bot)).icon == .image(pngData))
    }

    /// Drawing a remote room icon needs a fetch the chats list does not make.
    @Test
    func aRoomWithARemoteIconShowsTheManifestIcon() {
        let chat = room(icon: "https://example.com/icon.png")

        #expect(chat.peerMetadata(using: StubRegistry(bot: bot)).icon == bot.peerMetadata.icon)
    }
}

private let roomId = "jollity"
private let pngData = Data([0x89, 0x50, 0x4E, 0x47])
private let pngIcon = "data:image/png;base64," + pngData.base64EncodedString()
private let otherIcon = "data:image/png;base64," + Data([0x89, 0x50]).base64EncodedString()

private extension ChatExtensionRoomMetadataTests {
    var chatId: Chat.Id {
        .chatExtension(bot.identifier, roomId: roomId)
    }

    var chatRepository: AnyDataProviderRepository<Chat.LocalModel> {
        AnyDataProviderRepository(storageFacade.createRepository(mapper: AnyCoreDataMapper(ChatModelMapper())))
    }

    /// Orders messages in a counter of its own, since the test host has no shared storage directory.
    var messageRepository: AnyDataProviderRepository<Chat.LocalMessage> {
        let counter = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let mapper = ChatMessageEntityMapper(orderAllocator: FileChatMessageOrderAllocator(fileURL: counter))
        return AnyDataProviderRepository(storageFacade.createRepository(mapper: AnyCoreDataMapper(mapper)))
    }

    func makeContext() -> ChatExtensionDiscoverContext {
        ChatExtensionDiscoverContext(
            settings: InMemorySettingsManager(),
            storageFacade: storageFacade,
            operationQueue: OperationQueue(),
            logger: Logger.shared
        )
    }

    func savePlacedRoom(name: String) async throws {
        let chat = Chat.LocalModel.newChatWithRoom(
            extensionId: bot.identifier,
            roomId: roomId,
            roomMetadata: Chat.RoomMetadata(chatRelativeId: roomId, name: name, icon: nil)
        )
        try await chatRepository.saveOperation({ [chat] }, { [] }).asyncExecute()
    }

    var config: ChatRoomConfig {
        ChatRoomConfig(productSource: false, reactionDetails: true)
    }

    func saveDeclarations() async throws {
        let preview = Chat.RoomPreviewUpdate(chatId: chatId, preview: ChatRoomPreview(
            timestamp: nil,
            badge: .unreadCount(count: 2),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        ))
        try await storageFacade.createRepository(mapper: AnyCoreDataMapper(
            ChatRoomDeclarationUpdateMapper<Chat.RoomPreviewUpdate>()
        ))
        .saveOperation({ [preview] }, { [] })
        .asyncExecute()

        let rawChatId = chatId.rawRepresentation
        let configBytes = wireConfigBytes(config)
        try await storageFacade.databaseService.performWrite { context in
            let chat: CDChat? = try context.first(for: .chat(for: rawChatId))
            chat?.roomMetadata?.config = configBytes
        }
    }

    func storedDeclarations() async throws -> Chat.RoomDeclarations? {
        try await storageFacade.createRepository(mapper: AnyCoreDataMapper(ChatRoomDeclarationsMapper()))
            .fetchAllOperation(with: RepositoryFetchOptions())
            .asyncExecute()
            .first { $0.chatId == chatId.rawRepresentation }?
            .declarations
    }

    func storedRoom() async throws -> Chat.LocalModel? {
        try await chatRepository
            .fetchOperation(by: { chatId.rawRepresentation }, options: RepositoryFetchOptions())
            .asyncExecute()
    }

    func room(icon: String) -> Chat.LocalModel {
        .newChatWithRoom(
            extensionId: bot.identifier,
            roomId: roomId,
            roomMetadata: Chat.RoomMetadata(chatRelativeId: roomId, name: "Jollity", icon: icon)
        )
    }
}

private final class StubRoomBot: ChatExtensionBotProtocol {
    let identifier: ChatExtension.Id = "dim2.paseo"

    var peerMetadata: Chat.PeerMetadata {
        Chat.PeerMetadata(
            name: "Jollity",
            icon: .product(domain: try! ProductId(identifier)),
            input: .empty,
            moreActions: []
        )
    }

    func deliverAutomaticMessages(_: ChatExtensionDiscoverContextProtocol) {}

    func attach(presentationView _: ControllerBackedProtocol) {}

    func process(
        message _: Chat.LocalMessage,
        lastProcessingOutcome _: ChatExtension.ProcessingHistoryOutcome,
        context _: ChatExtensionProcessingContextProtocol
    ) async -> ChatExtension.ProcessingResult {
        .processed
    }

    func process(action _: Chat.Action, context _: ChatExtensionActionContextProtocol) async {}
}

private struct StubRegistry: ChatExtensionsRegistering {
    let bot: ChatExtensionBotProtocol

    var onChangeStream: AnyAsyncSequence<ChatExtensionRegistryChange> {
        AsyncStream { $0.finish() }.eraseToAnyAsyncSequence()
    }

    func discover() {}

    func getExtensions(for _: Chat.Id) -> [ChatExtending] {
        [bot]
    }

    func getChatExtensionBot(for _: ChatExtension.Id) -> ChatExtensionBotProtocol? {
        bot
    }

    func peerListMetadata(for _: ChatExtension.Id) -> Chat.PeerListMetadata? {
        bot.peerMetadata.list
    }

    func getWidgetProviders() -> [ChatExtensionWidgetProvider] {
        []
    }
}
