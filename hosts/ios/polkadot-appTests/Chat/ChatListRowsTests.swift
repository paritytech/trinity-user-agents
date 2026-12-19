import Foundation
import Testing
import TrUAPIHost
@testable import polkadot_app

@Suite("Chat list rows")
struct ChatListRowsTests {
    private let productId = "jollity.paseo"

    @Test(arguments: [true, false])
    func firstListWaitsForBothSources(nativeFirst: Bool) throws {
        let contact = makeNativeChat(id: "contact", order: 1, timestamp: 100)
        let room = makeRoom(roomId: "lobby", storedPreview: nil)
        var state = MergedChatsState()
        let first = nativeFirst ? state.receiveNative([contact]) : state.receiveRust(.empty, rooms: [room])
        #expect(first == nil)
        let second = nativeFirst ? state.receiveRust(.empty, rooms: [room]) : state.receiveNative([contact])
        #expect(Set(try #require(second).map(\.chatId)) == [room.chatId, contact.chatId])
        #expect(state.receiveNative([])?.map(\.chatId) == [room.chatId])
        #expect(state.receiveRust(.empty, rooms: [])?.isEmpty == true)
    }

    @Test func missingStoreKeepsNativeUpdatesAndSuppressesImportedRows() async throws {
        let contact = makeNativeChat(id: "contact", order: 1, timestamp: 100)
        let deleted = makeRoom(roomId: "deleted", storedPreview: nil)
        let ownership = ChatStoreSnapshot(
            ready: true,
            rustOwnedRoomIdentifiers: [deleted.chatId.rawRepresentation],
            rustBadgeContributions: [:],
            rustBadgeTotal: 0,
            productIds: []
        )
        var rows = ChatContactDataProviderFactory.productSnapshots(store: nil) { ownership }.makeAsyncIterator()
        let (snapshot, rooms) = try #require(try await rows.next())
        var state = MergedChatsState()
        #expect(state.receiveRust(snapshot, rooms: rooms) == nil)
        #expect(state.receiveNative([deleted, contact])?.map(\.chatId) == [contact.chatId])
        #expect(state.receiveNative([deleted])?.isEmpty == true)
        #expect(ChatStoreSnapshot.empty.excludesNativeChat(deleted.chatId))
    }

    @Test("a declared badge count replaces the host count and keeps the row pinned first")
    func declaredBadgeAndPin() {
        let preview = ChatRoomPreview(
            timestamp: 5_000,
            badge: .unreadCount(count: 3),
            lastMessage: previewMessage(id: "m1", text: "hello", timestamp: 4_000),
            lastReaction: nil,
            unseenReactions: 1,
            pinned: true,
            activity: ChatRoomActivity(text: "Ben is typing", ongoing: true)
        )
        let product = makeRoom(roomId: "lobby", storedPreview: encodeChatRoomPreview(preview: preview))
        let native = makeNativeChat(id: "native", order: 100, timestamp: 9_000)

        let rows = ChatListRows.apply(to: [native, product])

        #expect(rows.map(\.chatId) == [product.chatId, native.chatId])
        #expect(rows[0].unreadDisplayMessageCount == 3)
        #expect(rows[0].roomListDecoration?.activity == Chat.RoomActivity(text: "Ben is typing", ongoing: true))
        #expect(rows[0].hasIncomingReaction == true)
        #expect(rows[0].roomMetadata?.placeholder == "Hi there")
    }

    @Test("an inline badge replaces the count without hiding reactions or sticking on reuse")
    func inlineBadge() {
        let bytes = Data([1, 2, 3])
        func row(_ badge: ChatRoomBadge) -> Chat.LocalModel {
            let preview = ChatRoomPreview(
                timestamp: 5_000, badge: badge, lastMessage: nil, lastReaction: nil,
                unseenReactions: 1, pinned: false, activity: nil
            )
            return ChatListRows.apply(to: [
                makeRoom(roomId: "lobby", storedPreview: encodeChatRoomPreview(preview: preview))
            ])[0]
        }
        let image = row(.image(icon: .inline(bytes)))
        #expect(image.roomListDecoration?.badgeImage == bytes)
        #expect(image.unreadDisplayMessageCount == 0)
        #expect(image.hasIncomingReaction)
        let count = row(.unreadCount(count: 2))
        #expect(count.roomListDecoration?.badgeImage == nil)
        #expect(count.unreadDisplayMessageCount == 2)
    }

    @Test("a declared zero count shows no badge")
    func declaredZeroBadge() {
        let preview = ChatRoomPreview(
            timestamp: 5_000,
            badge: .unreadCount(count: 0),
            lastMessage: previewMessage(id: "m1", text: "hello", timestamp: 4_000),
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: nil
        )
        let product = makeRoom(roomId: "lobby", storedPreview: encodeChatRoomPreview(preview: preview))

        let rows = ChatListRows.apply(to: [product])

        #expect(rows[0].unreadDisplayMessageCount == 0)
        #expect(rows[0].message?.messageId == "m1")
        #expect(rows[0].message?.content == .text("hello"))
    }

    @Test("a declared reaction line becomes a reaction preview")
    func reactionPreview() {
        let message = previewMessage(id: "m1", text: "hello", timestamp: 4_000)!
        let reaction = ChatPreviewReaction(emoji: "👍", byUser: false, message: message, removed: false)
        let preview = ChatRoomPreview(
            timestamp: 6_000,
            badge: nil,
            lastMessage: message,
            lastReaction: reaction,
            unseenReactions: 1,
            pinned: false,
            activity: nil
        )
        let product = makeRoom(roomId: "lobby", storedPreview: encodeChatRoomPreview(preview: preview))

        let rows = ChatListRows.apply(to: [product])

        guard case let .reacted(content)? = rows[0].message?.content else {
            Issue.record("expected a reaction preview")
            return
        }
        #expect(content.emoji == "👍")
        #expect(content.messageId == "m1")
    }

    @Test("the mixed order never compares the stores' local sequence counters")
    func mixedOrder() {
        let older = makeNativeChat(id: "older", order: 1, timestamp: 1_000)
        let newer = makeNativeChat(id: "newer", order: 2, timestamp: 3_000)
        let product = makeRoom(
            roomId: "lobby",
            storedPreview: encodeChatRoomPreview(preview: ChatRoomPreview(
                timestamp: 2_000,
                badge: nil,
                lastMessage: nil,
                lastReaction: nil,
                unseenReactions: 0,
                pinned: false,
                activity: nil
            )),
            message: Chat.LocalMessage(
                messageId: "product-message",
                chatId: .chatExtension(productId, roomId: "lobby"),
                origin: .chatExtension(productId),
                creationSource: .localDevice,
                status: .incoming(.seen),
                timestamp: 5_000,
                content: .text("product"),
                reactions: [],
                compactionId: nil,
                relatedMessages: [],
                order: 999
            )
        )

        let rows = ChatListRows.apply(to: [older, product, newer])

        #expect(rows.map(\.chatId) == [newer.chatId, product.chatId, older.chatId])
        let imported = makeRoom(roomId: "lobby", storedPreview: nil, message: product.message)
        let mixed = ChatListRows.apply(to: [older, imported, newer])
        #expect(mixed.map(\.chatId) == [imported.chatId, newer.chatId, older.chatId])
    }

    @Test("a product reply keeps its text and quoted target")
    func replyBody() {
        let content = ChatMessageBody.text(text: "answer").nativeContent(replyTo: "target")
        guard case let .reply(reply) = content else {
            Issue.record("expected a reply")
            return
        }
        #expect(reply.messageId == "target")
        #expect(reply.ownContent.text == "answer")
    }

    /// This host draws the caption of a media body and no photo or video, so a photo with a caption
    /// stays readable and quotable instead of turning unsupported.
    @Test("a media body shows its caption")
    func mediaBodyCaption() {
        let photo = ChatMediaItem.image(resource: Self.hop, meta: Self.meta)
        let captioned = ChatMessageBody.richText(text: "look", media: [photo])
        #expect(captioned.nativeContent(replyTo: nil) == .text("look"))
        let uncaptioned = ChatMessageBody.richText(text: nil, media: [photo])
        #expect(uncaptioned.nativeContent(replyTo: nil) == .unsupported(nil))

        guard case let .reply(quote) = captioned.nativeContent(replyTo: "target") else {
            Issue.record("expected a reply")
            return
        }
        #expect(quote.messageId == "target")
        #expect(quote.ownContent.text == "look")
    }

    @Test("a product custom card keeps its type, payload and alt")
    func customBody() {
        let payload = Data([1, 2, 3])
        let content = ChatMessageBody.custom(
            message: ChatCustomBody(messageType: "card", payload: payload),
            alt: "A card"
        ).nativeContent(replyTo: nil)

        guard case let .customRendered(data) = content else {
            Issue.record("expected a custom renderer message")
            return
        }
        #expect(data.identifier == "card")
        #expect(data.data == payload)
        #expect(data.alt == "A card")
    }
}

private extension ChatListRowsTests {
    static let hop = ChatResource.hop(
        identifier: Data(repeating: 1, count: 32),
        ticket: Data(repeating: 2, count: 32),
        node: "wss://hop",
        size: 3
    )

    static let meta = ChatMediaMeta(
        mimeType: "image/png",
        sizeBytes: 3,
        width: 4,
        height: 5,
        placeholder: "L",
        alt: nil,
        durationMs: nil
    )

    func previewMessage(id: String, text: String, timestamp: UInt64) -> ChatPreviewMessage? {
        ChatPreviewMessage(
            messageId: id,
            origin: ChatMessageOrigin(participantId: "product"),
            timestamp: timestamp,
            body: .text(text: text),
            status: .delivered,
            replyTo: nil,
            editedAt: nil,
            request: false
        )
    }

    func makeRoom(
        roomId: String,
        storedPreview: Data?,
        message: Chat.LocalMessage? = nil
    ) -> Chat.LocalModel {
        Chat.LocalModel(
            peer: .chatExtension(productId, roomId: roomId),
            message: message,
            unreadDisplayMessageCount: 9,
            hasIncomingReaction: false,
            createdAt: Date(timeIntervalSince1970: 1),
            roomMetadata: Chat.RoomMetadata(
                chatRelativeId: roomId,
                name: "Jollity",
                icon: nil,
                placeholder: "Hi there"
            ),
            roomFooter: .textInput,
            roomDeclarations: Chat.RoomDeclarations(
                config: nil,
                configGeneration: 0,
                storedPreview: storedPreview,
                placeholder: "Hi there"
            )
        )
    }

    func makeNativeChat(id: String, order: UInt64, timestamp: UInt64) -> Chat.LocalModel {
        let contact = Chat.Contact(
            accountId: Data(repeating: UInt8(order), count: 32),
            username: id,
            publicKey: Data(),
            pin: nil,
            pushId: nil,
            pushToken: nil,
            voipPushToken: nil,
            peerPlatform: nil,
            lastOwnToken: nil,
            voipLastOwnToken: nil,
            chatRequest: nil,
            ownKeyId: .init(signKeyId: "sign", encryptionKeyId: "enc"),
            imageData: nil,
            isBlocked: false,
            devices: [],
            pendingDevicesFanOut: false,
            addedAt: nil,
            acceptedAt: nil,
            peerLeftAt: nil
        )
        let message = Chat.LocalMessage(
            messageId: id + "-message",
            chatId: .person(contact.accountId),
            origin: .contact(contact.accountId),
            creationSource: .localDevice,
            status: .incoming(.seen),
            timestamp: timestamp,
            content: .text("native"),
            reactions: [],
            compactionId: nil,
            relatedMessages: [],
            order: order
        )
        return Chat.LocalModel(
            peer: .person(contact),
            message: message,
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: Date(timeIntervalSince1970: 1),
            roomMetadata: nil
        )
    }
}
