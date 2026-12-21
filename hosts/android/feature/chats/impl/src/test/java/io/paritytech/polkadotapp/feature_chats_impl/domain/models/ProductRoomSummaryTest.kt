package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.truapi.ChatListRowFacts
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.ChatRoomActivity
import uniffi.truapi.ChatRoomBadge
import uniffi.truapi.ChatRoomPreview
import uniffi.truapi.ImageSource
import uniffi.truapi.chatListRow
import uniffi.truapi.encodeChatRoomPreview
import uniffi.truapi.ChatMessageOrigin as CoreOrigin

class ProductRoomSummaryTest {
    private val room = ChatId.forExtensionRoom("ProductBot_weather", "berlin")
    private val base = ChatSummary(
        chatId = room,
        preview = ChatPreview.EmptyChat,
        order = Order.ByTimestamp,
        badge = ChatSummaryBadge.Unread(4),
        timestamp = 10L,
        lastMessageSortOrder = null,
        roomMetadata = RoomMetadata(name = null, icon = null),
        hasUnseenReaction = true,
        customPreviewRenderer = null,
    )

    @Test
    fun `a declared preview sets pinning, activity, preview line, badge and time`() {
        val previewMessage = previewMessage("m1", "hi", timestamp = 1_000uL)
        val preview = ChatRoomPreview(
            timestamp = 2_000uL,
            badge = ChatRoomBadge.UnreadCount(7u),
            lastMessage = previewMessage,
            lastReaction = null,
            unseenReactions = 2u,
            pinned = true,
            activity = null,
        )

        val row = chatListRow(ChatListRowFacts(null, encodeChatRoomPreview(preview), true))
        val drawn = base.withListRow(row)

        assertEquals(Order.PinToTop, drawn.order)
        assertEquals(ChatSummaryBadge.DeclaredCount(7), drawn.badge)
        assertEquals(null, drawn.activity)
        assertEquals(2_000L to true, drawn.timestamp to drawn.hasUnseenReaction)
        val message = (drawn.preview as ChatPreview.Message).message
        assertEquals("m1", message.id)
        assertEquals("hi", (message.content as ChatMessage.Content.Text).text)
        assertEquals(ChatMessageOrigin.User, message.origin)
    }

    @Test
    fun `a declared zero count hides the badge and an image replaces it`() {
        val zero = preview(badge = ChatRoomBadge.UnreadCount(0u))
        val image = preview(badge = ChatRoomBadge.Image(ImageSource.Bulletin("bafy-badge")))

        assertEquals(ChatSummaryBadge.None, base.withListRow(row(zero)).badge)
        assertEquals(ChatSummaryBadge.Image("bafy-badge"), base.withListRow(row(image)).badge)
        assertEquals(
            ChatSummaryBadge.DeclaredCount(Int.MAX_VALUE),
            base.withListRow(row(preview(badge = ChatRoomBadge.UnreadCount(UInt.MAX_VALUE)))).badge,
        )
    }

    @Test
    fun `an empty room keeps its declared badge and a reset preview returns to host defaults`() {
        val declared = base.withListRow(row(preview(badge = ChatRoomBadge.UnreadCount(3u), pinned = true)))
        assertEquals(ChatSummaryBadge.DeclaredCount(3), declared.badge)
        assertEquals(Order.PinToTop, declared.order)

        val reset = declared.withListRow(row(preview()))
        assertEquals(ChatSummaryBadge.DeclaredCount(3), reset.badge)
        assertEquals(Order.PinToTop, reset.order)
        assertEquals(null, reset.activity)
        assertSame(ChatPreview.EmptyChat, reset.preview)
    }

    @Test
    fun `a reaction line draws as the reacted or removed line on its message`() {
        val reaction = ChatPreviewReaction(
            emoji = "👍",
            byUser = false,
            message = previewMessage("m1", "hi", timestamp = 1_000uL),
            removed = false,
        )
        val drawn = base.withListRow(row(preview(lastReaction = reaction)))
        val message = (drawn.preview as ChatPreview.Message).message
        val content = message.content as ChatMessage.Content.Reacted
        assertEquals("👍" to "m1", content.content.emoji to content.messageId)
        assertEquals("ProductBot_weather", (message.origin as ChatMessageOrigin.Extension).extensionId)

        val removed = reaction.copy(byUser = true, removed = true)
        val removedMessage = (base.withListRow(row(preview(lastReaction = removed))).preview as ChatPreview.Message).message
        assertEquals("m1", (removedMessage.content as ChatMessage.Content.ReactionRemoved).messageId)
        assertEquals(ChatMessageOrigin.User, removedMessage.origin)
    }

    @Test
    fun `activity replaces the host preview line and keeps an empty preview`() {
        val drawn = base.withListRow(
            row(
                preview(
                    activity = ChatRoomActivity("Ben is typing", ongoing = false),
                    pinned = false,
                    badge = null,
                    unseenReactions = 0u,
                ),
                hostUnseenReaction = false,
            ),
        )
        assertEquals(ChatRoomActivityModel("Ben is typing", false), drawn.activity)
        assertSame(ChatPreview.EmptyChat, drawn.preview)
        assertEquals(ChatSummaryBadge.Unread(4), drawn.badge)
        assertEquals(false, drawn.hasUnseenReaction)
    }

    @Test
    fun `a declared message line draws through the extension content conversion`() {
        val custom = ChatPreviewMessage(
            messageId = "p1",
            origin = CoreOrigin("product"),
            timestamp = 5uL,
            body = ChatMessageBody.Custom(
                uniffi.truapi.ChatCustomBody("poll", byteArrayOf(9, 8)),
                "A poll",
            ),
            status = ChatMessageStatus.SENT,
            replyTo = null,
            editedAt = null,
            request = false,
        )
        val message = (base.withListRow(row(preview(lastMessage = custom))).preview as ChatPreview.Message).message
        assertEquals("ProductBot_weather", (message.origin as ChatMessageOrigin.Extension).extensionId)
        val content = message.content as ChatMessage.Content.Custom<*>
        val payload = content.content.getOrThrow() as io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductsMessageContent
        assertEquals("ProductBot_weather", content.rendererId)
        assertEquals("poll", payload.messageType)
    }

    private fun preview(
        timestamp: ULong? = null,
        badge: ChatRoomBadge? = null,
        lastMessage: ChatPreviewMessage? = null,
        lastReaction: ChatPreviewReaction? = null,
        unseenReactions: UInt = 0u,
        pinned: Boolean = false,
        activity: ChatRoomActivity? = null,
    ) = ChatRoomPreview(timestamp, badge, lastMessage, lastReaction, unseenReactions, pinned, activity)

    private fun row(preview: ChatRoomPreview, hostUnseenReaction: Boolean = true) =
        chatListRow(ChatListRowFacts(null, encodeChatRoomPreview(preview), hostUnseenReaction))

    private fun previewMessage(id: String, text: String, timestamp: ULong) = ChatPreviewMessage(
        messageId = id,
        origin = CoreOrigin("user"),
        timestamp = timestamp,
        body = ChatMessageBody.Text(text),
        status = ChatMessageStatus.SENT,
        replyTo = null,
        editedAt = null,
        request = false,
    )
}
