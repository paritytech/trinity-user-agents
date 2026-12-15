import CoreData
import Foundation
import Operation_iOS
import StructuredConcurrency
import SubstrateSdk
import SubstrateSdkExt
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The core encodes the declarations that the store keeps, so the stored bytes are the bytes the core pins.
struct ChatRoomDeclarationCodingTests {
    /// ROOM-BYTES-001: the configuration is the SCALE value of `ChatRoomConfig`.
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

    /// ROOM-BYTES-001: a preview is stored as the core pins it, version byte 3 then the SCALE value.
    @Test func aPreviewHasThePinnedBytes() throws {
        let preview = ChatRoomPreview(
            timestamp: 1_700_000_000_000,
            badge: .unreadCount(count: 3),
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 2,
            pinned: true,
            activity: nil
        )
        let pinned = try Data(hexString: "03010068e5cf8b0100000100030000000000020000000100")

        #expect(encodeChatRoomPreview(preview: preview) == pinned)
        #expect(decodeChatRoomPreview(bytes: pinned) == preview)
    }

    /// Bytes without the version byte of the core are not a preview, so the row shows what the host holds.
    @Test func previewBytesWithoutTheVersionByteAreNotAPreview() {
        let bytes = encodeChatRoomPreview(preview: ChatRoomPreview(
            timestamp: nil,
            badge: nil,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: true,
            activity: nil
        ))

        #expect(decodeChatRoomPreview(bytes: Data(bytes.dropFirst())) == nil)
        #expect(decodeChatRoomPreview(bytes: Data([2]) + bytes.dropFirst()) == nil)
        #expect(decodeChatRoomPreview(bytes: Data()) == nil)
    }

    /// The test fixtures write configurations by hand, so they must be the bytes the core reads.
    @Test(arguments: [false, true])
    func theConfigBytesOfTheFixturesAreTheOnesTheCoreReads(productSource: Bool) {
        for reactionDetails in [false, true] {
            let config = ChatRoomConfig(productSource: productSource, reactionDetails: reactionDetails)
            #expect(decodeChatRoomConfig(bytes: config.storedWireBytes) == config)
        }
    }
}

extension ChatRoomConfig {
    /// The bytes that the store keeps for this configuration, written out as the core pins them: one byte for
    /// `productSource`, then one for `reactionDetails` (`room_bytes_001` in the core). A change of that format fails
    /// here and in the core.
    var storedWireBytes: Data {
        Data([productSource ? 1 : 0, reactionDetails ? 1 : 0])
    }
}
