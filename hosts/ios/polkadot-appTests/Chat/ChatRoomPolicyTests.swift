import Foundation
import PolkadotUI
import Products
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The host defaults for a product room that declares nothing.
struct ChatRoomPolicyTests {
    @Test func theHostStoresTheMessages() {
        #expect(room(footer: nil).roomConfig == .hostDefault)
    }

    @Test func theBotOfAProductHasNoMenu() {
        #expect(makeBot().peerMetadata.moreActions.isEmpty)
    }

    @Test(arguments: [nil, Chat.RoomFooter.textInput])
    func theFooterIsTheInput(footer: Chat.RoomFooter?) {
        let bot = makeBot()

        #expect(room(footer: footer).peerMetadata(using: SingleBotRegistry(bot: bot)).input == bot.peerMetadata.input)
    }

    @Test func anEmptyFooterHidesTheInput() {
        #expect(room(footer: .empty).peerMetadata(using: SingleBotRegistry(bot: makeBot())).input == .empty)
    }

    /// A docked card takes the place of the input.
    @Test func aCardTakesThePlaceOfTheInput() {
        let card = Chat.RoomFooter.card(messageType: "game", payload: Data([1]))

        #expect(room(footer: card).peerMetadata(using: SingleBotRegistry(bot: makeBot())).input
            == .productCard(messageType: "game", payload: Data([1])))
    }
}

private func makeBot() -> ProductBot {
    ProductBot(
        product: Product(id: try! ProductId("dim2.paseo"), name: "Jollity"),
        description: nil,
        runtime: TrUAPIChatHandler(productId: try! ProductId("dim2.paseo"), workers: StubWorkerManager()),
        resolveImage: WidgetImageResolver { _ in nil }
    )
}

private extension ChatRoomPolicyTests {
    func room(footer: Chat.RoomFooter?) -> Chat.LocalModel {
        Chat.LocalModel(
            peer: .chatExtension("dim2.paseo", roomId: "room"),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil,
            roomFooter: footer
        )
    }
}

/// A room takes its configuration from the stored declarations, and the default for bytes that hold none.
struct ChatRoomPolicyDeclarationsTests {
    @Test func aProductSourceRoomKeepsItsMessagesInTheProduct() {
        #expect(room(declarations(config: config(productSource: true))).roomConfig?.productSource == true)
    }

    /// Bytes that hold no configuration read as not declared, so the room keeps the host defaults.
    @Test func bytesThatDoNotDecodeKeepTheDefaults() {
        #expect(room(declarations(config: Data([1]))).roomConfig == .hostDefault)
    }

    /// The screen metadata changes with the configuration and its generation, so an open room reloads.
    @Test func theScreenMetadataFollowsTheConfigurationAndItsGeneration() {
        let registry = SingleBotRegistry(bot: makeBot())
        let metadata = { (declarations: Chat.RoomDeclarations) in
            room(declarations).chatMetadata(using: registry)
        }
        let base = metadata(declarations(config: config(productSource: false), generation: 3))

        #expect(base.roomConfigGeneration == 3)
        #expect(base == metadata(declarations(config: config(productSource: false), generation: 3)))
        #expect(base != metadata(declarations(config: config(productSource: false), generation: 4)))
        #expect(base != metadata(declarations(config: config(productSource: true), generation: 3)))
    }
}

private extension ChatRoomPolicyDeclarationsTests {
    func config(productSource: Bool) -> Data {
        wireConfigBytes(ChatRoomConfig(productSource: productSource, reactionDetails: false))
    }

    func room(_ declarations: Chat.RoomDeclarations) -> Chat.LocalModel {
        Chat.LocalModel(
            peer: .chatExtension("dim2.paseo", roomId: "room"),
            message: nil,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil,
            roomDeclarations: declarations
        )
    }

    func declarations(
        config: Data? = nil,
        generation: Int64 = 0
    ) -> Chat.RoomDeclarations {
        Chat.RoomDeclarations(
            config: config,
            configGeneration: generation,
            storedPreview: nil,
            preview: .hostDefault,
            placeholder: nil
        )
    }
}
