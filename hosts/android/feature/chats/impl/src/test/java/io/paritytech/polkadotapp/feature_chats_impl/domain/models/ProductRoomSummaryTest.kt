package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.ExternalExtension
import io.paritytech.polkadotapp.feature_chats_api.domain.extension.RoomMetadata
import io.paritytech.polkadotapp.feature_chats_api.domain.middleware.bot.ChatPreview
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatId
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageOrigin
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatRoomActivityModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.Order
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageStatusModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductParticipant
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductRoomMessage
import io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy.ChatRoomPolicy
import io.paritytech.polkadotapp.feature_chats_impl.domain.roomPolicy.preview
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatListBadge
import uniffi.truapi.ChatListLine
import uniffi.truapi.ChatListRow
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatPreviewMessage
import uniffi.truapi.ChatPreviewReaction
import uniffi.truapi.ChatRoomActivity
import uniffi.truapi.ImageSource
import uniffi.truapi.ChatMessageOrigin as CoreChatMessageOrigin

// The core's chat list rules give the row; these tests cover how the host draws it.
class ProductRoomSummaryTest {
    private val room = ChatId.forExtensionRoom("ProductBot_weather", "berlin")
    private val summary = ChatSummary(
        chatId = room,
        preview = ChatPreview.EmptyChat,
        order = Order.ByTimestamp,
        badge = ChatSummaryBadge.Unread(4),
        timestamp = 10L,
        lastMessageSortOrder = null,
        roomMetadata = RoomMetadata(name = null, icon = null),
        hasUnseenReaction = true,
        activity = null,
        customPreviewRenderer = null,
    )
    private val policy = ChatRoomPolicy.Defaults
    private val hostRow = ChatListRow(
        pinned = false,
        productTime = null,
        badge = ChatListBadge.Count(4u),
        declaredUnread = null,
        line = ChatListLine.HostLastMessage,
        unseenReaction = true,
    )

    @Test
    fun `a person chat keeps the host row`() {
        assertSame(summary, summary.withListRow(row = null, policy = null, extension = null))
    }

    @Test
    fun `LIST-BADGE-001 no declared badge keeps the badge of the host`() {
        assertEquals(summary, summary.withListRow(hostRow, policy, extension = null))
    }

    @Test
    fun `LIST-BADGE-002 a declared count replaces the host count, and zero shows no badge`() {
        val seven = summary.withListRow(hostRow.copy(badge = ChatListBadge.Count(7u), declaredUnread = 7u), policy, extension = null)
        val zero = summary.withListRow(hostRow.copy(badge = ChatListBadge.None, declaredUnread = 0u), policy, extension = null)

        assertEquals(ChatSummaryBadge.DeclaredCount(7) to ChatSummaryBadge.None, seven.badge to zero.badge)
    }

    @Test
    fun `a declared count above Int MAX_VALUE never shows as a negative badge`() {
        val badges = listOf(Int.MAX_VALUE.toUInt(), Int.MAX_VALUE.toUInt() + 1u, UInt.MAX_VALUE).map { count ->
            summary.withListRow(hostRow.copy(badge = ChatListBadge.Count(count), declaredUnread = count), policy, extension = null).badge
        }

        assertEquals(List(3) { ChatSummaryBadge.DeclaredCount(Int.MAX_VALUE) }, badges)
    }

    @Test
    fun `LIST-BADGE-003 an image badge replaces the count and the activity goes to the row`() {
        val row = hostRow.copy(
            badge = ChatListBadge.Image(ImageSource.Bulletin("bafy-badge")),
            declaredUnread = 0u,
            line = ChatListLine.Activity(ChatRoomActivity("Ben is typing", ongoing = true)),
        )

        val drawn = summary.withListRow(row, policy, extension = null)

        assertEquals(
            ChatSummaryBadge.Image("bafy-badge") to ChatRoomActivityModel("Ben is typing", ongoing = true),
            drawn.badge to drawn.activity,
        )
        assertSame(ChatPreview.EmptyChat, drawn.preview)
    }

    @Test
    fun `the message of the preview draws through the extension and the product time orders the row`() {
        val wireMessage = ChatPreviewMessage(
            messageId = "m1",
            origin = CoreChatMessageOrigin(ProductParticipant.USER),
            timestamp = 1_000uL,
            body = ChatMessageBody.Text("hi"),
            status = ChatMessageStatus.READ,
            replyTo = null,
            editedAt = null,
            request = false,
        )
        val extension = mockk<ExternalExtension> { every { productRoomMessage(wireMessage) } returns message("m1", ProductParticipant.USER, "hi") }

        val drawn = summary.withListRow(hostRow.copy(productTime = 2_000uL, line = ChatListLine.Message(wireMessage), unseenReaction = false), policy, extension)

        val preview = (drawn.preview as ChatPreview.Message).message
        assertSame(ChatMessageOrigin.User, preview.origin)
        assertEquals("hi", (preview.content as ChatMessage.Content.Text).text)
        assertEquals(2_000L to false, drawn.timestamp to drawn.hasUnseenReaction)
    }

    @Test
    fun `a reaction line is the reacted line on the message it names`() {
        val reaction = ChatPreviewReaction(emoji = "👍", byUser = false, message = wirePreview("m1"), removed = false)

        val preview = (summary.withListRow(hostRow.copy(line = ChatListLine.Reaction(reaction)), policy, extension = null).preview as ChatPreview.Message).message

        val content = preview.content as ChatMessage.Content.Reacted
        assertEquals("👍" to "m1", content.content.emoji to content.messageId)
        assertTrue(preview.origin is ChatMessageOrigin.Extension)
    }

    @Test
    fun `a removed reaction is the removed reaction line`() {
        val reaction = ChatPreviewReaction(emoji = "👍", byUser = true, message = wirePreview("m1"), removed = true)

        val preview = (summary.withListRow(hostRow.copy(line = ChatListLine.Reaction(reaction)), policy, extension = null).preview as ChatPreview.Message).message

        assertEquals("m1", (preview.content as ChatMessage.Content.ReactionRemoved).messageId)
        assertSame(ChatMessageOrigin.User, preview.origin)
    }

    // A preview stored with the message content of the app still shows its message: the core reads it without one.
    @Test
    fun `the message of a legacy preview shows when the core gives the host line`() {
        val legacy = policy.copy(legacyPreview = preview(lastMessage = message("m1", ProductParticipant.PRODUCT, "old")))

        val preview = (summary.withListRow(hostRow, legacy, extension = null).preview as ChatPreview.Message).message

        assertEquals("old", (preview.content as ChatMessage.Content.Text).text)
    }

    @Test
    fun `a pinned row goes with the pinned rows`() {
        assertEquals(Order.PinToTop, summary.withListRow(hostRow.copy(pinned = true), policy, extension = null).order)
    }

    private fun wirePreview(id: String) = ChatPreviewMessage(
        messageId = id,
        origin = CoreChatMessageOrigin(ProductParticipant.USER),
        timestamp = 1_000uL,
        body = ChatMessageBody.Text("hi"),
        status = ChatMessageStatus.READ,
        replyTo = null,
        editedAt = null,
        request = false,
    )

    private fun message(id: String, participant: String, text: String) = ProductRoomMessage(
        messageId = id,
        participantId = participant,
        timestamp = 1_000L,
        content = ChatMessage.Content.Text(text),
        status = ProductMessageStatusModel.READ,
        replyTo = null,
        editedAt = null,
        reactions = emptyList(),
        request = false,
    )
}
