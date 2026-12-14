import ChainRegistry
import Foundation
@testable import PolkadotUI
import Testing
import TrUAPIHost
@testable import polkadot_app

/// The chat list draws the activity line and the image badge that a product sets in the preview of its room.
struct ProductRoomChatListRowTests {
    /// The activity line replaces the preview line, and an ongoing activity animates the line.
    @Test(arguments: [true, false])
    func anActivityReplacesThePreviewLine(ongoing: Bool) throws {
        let activity = ChatRoomActivity(text: "Ben is typing", ongoing: ongoing)

        let row = try row(for: room(preview: preview(activity: activity)))

        #expect(row.message == "Ben is typing")
        #expect(row.isMessageOngoing == ongoing)
    }

    @Test func withoutAnActivityTheRowShowsTheLastMessage() throws {
        let row = try row(for: room(preview: preview()))

        #expect(row.message == "Your turn")
        #expect(!row.isMessageOngoing)
    }

    /// The row draws an inline image. This host has no loader for a Bulletin image in the list.
    @Test(arguments: [
        (ImageSource.inline(pngBytes), true),
        (.bulletin("bafkreiexamplecid"), false)
    ])
    func anImageBadgeShowsItsImage(icon: ImageSource, showsImage: Bool) throws {
        let row = try row(for: room(preview: preview(badge: .image(icon: icon))))

        #expect(row.badgeImage?.key == (showsImage ? pngBytes.base64EncodedString() : nil))
    }

    @Test func aCountBadgeShowsNoImage() throws {
        let row = try row(for: room(preview: preview(badge: .unreadCount(count: 2))))

        #expect(row.badgeImage == nil)
    }
}

private let pngBytes = Data([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])

private extension ProductRoomChatListRowTests {
    func preview(
        badge: ChatRoomBadge? = nil,
        activity: ChatRoomActivity? = nil
    ) -> ChatRoomPreview {
        ChatRoomPreview(
            timestamp: nil,
            badge: badge,
            lastMessage: nil,
            lastReaction: nil,
            unseenReactions: 0,
            pinned: false,
            activity: activity
        )
    }

    /// A stored room as the chat list shows it, after the core rules apply its preview.
    func room(preview: ChatRoomPreview) -> Chat.LocalModel {
        let chatId = Chat.Id.chatExtension("game.dot", roomId: "lobby")
        let update = Chat.RoomPreviewUpdate(chatId: chatId, preview: preview)

        let stored = Chat.LocalModel(
            peer: .chatExtension("game.dot", roomId: "lobby"),
            message: Chat.LocalMessage(
                messageId: "m1",
                chatId: chatId,
                origin: .chatExtension("game.dot"),
                creationSource: .localDevice,
                status: .incoming(.seen),
                timestamp: 1_000,
                content: .text("Your turn"),
                reactions: [],
                compactionId: nil,
                relatedMessages: []
            ),
            unreadDisplayMessageCount: 0,
            hasIncomingReaction: false,
            createdAt: nil,
            roomMetadata: nil,
            roomDeclarations: Chat.RoomDeclarations(
                config: nil,
                configGeneration: 0,
                storedPreview: update.storedPreview,
                preview: update.preview,
                placeholder: nil
            )
        )

        return ChatListRows.apply(to: [stored])[0]
    }

    func row(for chat: Chat.LocalModel) throws -> DSChatListItemConfiguration {
        let chain = ChainMock.makeChainModel(from: ChainMock.makeRemoteChain(name: "Polkadot"), order: 0)
        let asset = try #require(chain.assets.first)
        let factory = ContactsListViewModelFactory(
            chatMessageDecoderFactory: NoChatMessageDecoderFactory(),
            iconViewModelFactory: ChatIconViewModelFactory(
                productFactory: NoProductIconViewModelFactory(),
                publicProfileFactory: NoPublicProfileAvatarFactory(),
                options: .init(forceFresh: false, skipStale: false)
            ),
            chain: chain,
            tokenFormatter: { info in
                TransferAmountViewModelFactory(targetAssetInfo: info, formatterFactory: AssetBalanceFormatterFactory())
            }
        )
        let peerMetadata = Chat.PeerListMetadata(name: "Lobby", icon: .bot)

        let viewModel = factory.createViewModel(
            assetDisplayInfo: asset.displayInfo,
            model: ChatListModel(
                establishedChats: [ChatWithPeerMetadata(chat: chat, peerMetadata: peerMetadata)],
                pendingIncomingRequestCount: 0,
                newIncomingRequestCount: 0
            )
        )

        return try #require(viewModel.contactsById.first).configuration
    }
}

private struct NoChatMessageDecoderFactory: ChatMessageDecoderMaking {
    func makeDecoders(for _: ChainModel, chatId _: Chat.Id) -> [ChatMessageCustomDecoding] {
        []
    }
}

private struct NoPublicProfileAvatarFactory: PublicProfileAvatarViewModelMaking {
    func createViewModel(for _: String, options _: PublicProfileResolutionOptions) -> AnyImageViewModel {
        AnyImageViewModel(StaticImageViewModel(image: nil))
    }
}

private struct NoProductIconViewModelFactory: ProductIconViewModelMaking {
    func createViewModel(for _: ProductId) -> any IdentifiableImageViewModelProtocol {
        StaticImageViewModel(image: nil)
    }
}
