import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import SubstrateSdkExt
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The core encodes the declarations that the store keeps (`ChatDeclarationsLayout.wire`), so the stored bytes are
/// the bytes of the wire value. Rooms that an earlier build stored keep reading.
struct ChatRoomDeclarationCodingTests {
    /// ROOM-BYTES-001: the configuration has the layout of `ChatRoomConfig`, which the earlier build also wrote.
    @Test func aConfigurationHasTheWireLayout() {
        let config = ChatRoomConfig(productSource: true, reactionDetails: false)

        #expect(config.storedWireBytes == Data([1, 0]))
        #expect(decodeChatRoomConfig(bytes: Data([1, 0])) == config)
        #expect(decodeChatRoomConfig(bytes: Data([0, 1])) == ChatRoomConfig(productSource: false, reactionDetails: true))
    }

    /// Bytes that are not a complete value read as no declaration, so the room keeps the host defaults.
    @Test func bytesThatDoNotDecodeReadAsNotDeclared() async throws {
        let facade = UserDataStorageTestFacade()
        let declarations = try await facade.databaseService.performWrite { context in
            let entity = try context.insertNew(CDChatRoomMetadata.self)
            entity.config = Data([1])
            let declarations = Chat.RoomDeclarations(entity: entity)
            context.rollback()
            return declarations
        }

        #expect(declarations.config == Data([1]))
        #expect(declarations.effectiveConfig == .hostDefault)
    }

    /// The preview bytes of the core start with version byte 3, and a preview of an earlier build with 2.
    @Test func aPreviewOfTheCoreAndAPreviewOfAnEarlierBuildAreTold() throws {
        let preview = ChatRoomPreview(
            timestamp: 1_000,
            badge: nil,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: true,
            activity: nil
        )
        let coreBytes = encodeChatRoomPreview(preview: preview, layout: chatDeclarationsLayout)
        let legacyBytes = try Data([Chat.RoomPreviewMessage.legacyStoredVersion]) + legacyMessage.scaleEncoded()

        #expect(coreBytes.first == 3)
        #expect(Chat.RoomPreviewMessage.decodedIfLegacy(coreBytes) == nil)
        #expect(Chat.RoomPreviewMessage.decodedIfLegacy(legacyBytes) == legacyMessage)
        #expect(decodeChatRoomPreview(bytes: legacyBytes, layout: chatDeclarationsLayout) == nil)
    }
}

private extension ChatRoomDeclarationCodingTests {
    /// The last message of an earlier build keeps its edit, which the preview line of the chat list shows.
    var legacyMessage: Chat.RoomPreviewMessage {
        Chat.RoomPreviewMessage(
            messageId: "m1",
            status: .incoming(.new),
            timestamp: 1_000,
            content: .text("hello"),
            relatedMessages: [
                Chat.RelatedLocalMessage(
                    messageId: "m1/edit",
                    timestamp: 2_000,
                    content: .edited(.init(messageId: "m1", newContent: .init(text: "hi", attachments: nil))),
                    status: .incoming(.new)
                )
            ]
        )
    }
}

extension ChatRoomConfig {
    /// The bytes that the store keeps for this configuration in the wire layout, frozen from the core's fixtures:
    /// one byte for each flag, in the order of the fields. The core writes them from `chatRoomConfigDecision`.
    var storedWireBytes: Data {
        Data([productSource ? 1 : 0, reactionDetails ? 1 : 0])
    }
}
