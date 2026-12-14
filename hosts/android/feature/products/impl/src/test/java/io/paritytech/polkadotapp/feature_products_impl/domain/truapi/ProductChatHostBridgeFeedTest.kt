package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMediaItemModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatResourceModel
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ProductMessageBody
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductFeedUpdateModel
import io.paritytech.polkadotapp.feature_chats_api.domain.productRoom.ProductMessageStatusModel
import io.paritytech.polkadotapp.feature_products_api.model.ProductChatIdParameter
import io.paritytech.polkadotapp.feature_products_api.model.toChatExtensionId
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.ProductChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductsMessageContent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatCallRecord
import uniffi.truapi.ChatContactEvent
import uniffi.truapi.ChatCustomBody
import uniffi.truapi.ChatFeedOutcome
import uniffi.truapi.ChatFeedUpdate
import uniffi.truapi.ChatMediaItem
import uniffi.truapi.ChatMediaMeta
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatMessageOrigin
import uniffi.truapi.ChatMessageStatus
import uniffi.truapi.ChatPaymentRecord
import uniffi.truapi.ChatReactionSummary
import uniffi.truapi.ChatReply
import uniffi.truapi.ChatReplyPreview
import uniffi.truapi.ChatResource
import uniffi.truapi.HostChatUpdateFeedError
import uniffi.truapi.HostRejection
import uniffi.truapi.ChatMessage as CoreChatMessage
import uniffi.truapi.ProductId

private const val ROOM = "lobby"

class ProductChatHostBridgeFeedTest {
    private val productId = ProductId.parse("game.dot").getOrThrow()
    private val room = ProductChatIdParameter(ROOM)
    private val messaging: ProductChatMessaging = mockk()
    private val bridge = ProductChatHostBridge(productId, messaging)

    @Test
    fun `a stored new message keeps its product id, participant, time and status`() {
        val update = ChatFeedUpdate.New(coreMessage(ChatMessageBody.Text("hi"))).toModel(productId)

        val message = (update as ProductFeedUpdateModel.New).message
        assertEquals("m1", message.messageId)
        assertEquals("alice", message.participantId)
        assertEquals(9L, message.timestamp)
        assertEquals(ProductMessageStatusModel.DELIVERED, message.status)
        assertEquals("parent", message.replyTo)
        assertEquals("hi", (message.content as ChatMessage.Content.Text).text)
        assertEquals(1, message.reactions.single().count)
    }

    @Test
    fun `a welcome text of a chat request draws as a request message`() {
        val update = ChatFeedUpdate.New(coreMessage(ChatMessageBody.Text("hi"), request = true)).toModel(productId)

        val message = (update as ProductFeedUpdateModel.New).message
        assertTrue(message.request)
        val welcome = requireNotNull((message.content as ChatMessage.Content.ChatRequest).welcome)
        assertEquals("hi", welcome.text)
    }

    // The events, the calls and the payments of a contact room come with the Chat Extension v2 additions.
    @Test
    fun `contact events, calls and payments draw as unsupported messages`() {
        assertTrue(ChatMessageBody.Event(ChatContactEvent.CONTACT_ADDED).toContent(productId) is ChatMessage.Content.Unsupported)
        assertTrue(ChatMessageBody.Call(ChatCallRecord(video = true, answeredAt = null, closed = null)).toContent(productId) is ChatMessage.Content.Unsupported)
        assertTrue(ChatMessageBody.Payment(ChatPaymentRecord(amount = "1000", legacy = false)).toContent(productId) is ChatMessage.Content.Unsupported)
    }

    @Test
    fun `rich text with media keeps its text and its media as a product body`() {
        val hop = ChatResource.Hop(identifier = ByteArray(32) { 1 }, ticket = ByteArray(32) { 2 }, node = "wss://hop.example", size = 12uL)
        val image = ChatMediaItem.Image(hop, ChatMediaMeta("image/png", 12uL, 2u, 1u, placeholder = null, alt = "a dot", durationMs = null))

        val content = ChatMessageBody.RichText("Look", listOf(image)).toContent(productId)

        val body = (content as ChatMessage.Content.ProductBody).body as ProductMessageBody.RichText
        assertEquals("Look", body.text)
        val item = body.media.single() as ChatMediaItemModel.Image
        assertEquals("a dot", item.meta.alt)
        assertEquals("wss://hop.example", (item.resource as ChatResourceModel.Hop).node)
    }

    // The renderer of the product draws a custom body, as it draws a custom message that the product posts.
    @Test
    fun `a custom body is stored for the renderer of the product`() {
        val body = ChatMessageBody.Custom(ChatCustomBody("poll", byteArrayOf(1, 2)), alt = "A poll")

        val update = ChatFeedUpdate.Edited("m1", body, 1uL).toModel(productId)

        val expected = ChatMessage.Content.Custom(
            rendererId = productId.toChatExtensionId(),
            content = Result.success(ProductsMessageContent("poll", byteArrayOf(1, 2).toDataByteArray(), "A poll")),
        )
        assertEquals(expected, (update as ProductFeedUpdateModel.Edited).content)
    }

    @Test
    fun `rich text without media draws as a text message`() {
        val update = ChatFeedUpdate.Edited("m1", ChatMessageBody.RichText("caption", emptyList()), 1uL).toModel(productId)

        val content = (update as ProductFeedUpdateModel.Edited).content
        assertEquals("caption", (content as ChatMessage.Content.Text).text)
    }

    @Test
    fun `the update and persist reach the store as the core gave them`() = runTest {
        val update = ChatFeedUpdate.StatusChanged("m1", ChatMessageStatus.FAILED)
        coEvery { messaging.applyFeedUpdate(room, update, false) } returns Result.success(ChatFeedOutcome.Applied)

        assertEquals(ChatFeedOutcome.Applied, bridge.updateFeed(ROOM, update, persist = false))
    }

    // The core's chat room rules refuse an update; the refusal is an answer to the product, not a failure.
    @Test
    fun `a refusal of the rules reaches the product as its outcome, and a failure as a rejection`() = runTest {
        val update = ChatFeedUpdate.Deleted("m1")
        val refused = ChatFeedOutcome.Refused(HostChatUpdateFeedError.UNKNOWN_MESSAGE)
        coEvery { messaging.applyFeedUpdate(room, update, true) } returns Result.success(refused)

        assertEquals(refused, bridge.updateFeed(ROOM, update, persist = true))

        coEvery { messaging.applyFeedUpdate(room, update, true) } returns Result.failure(IllegalStateException("disk full"))
        assertTrue(runCatching { bridge.updateFeed(ROOM, update, persist = true) }.exceptionOrNull() is HostRejection.Rejected)
    }

    @Test
    fun `an update without a room is refused before the store`() = runTest {
        val thrown = runCatching { bridge.updateFeed("", ChatFeedUpdate.StatusChanged("m1", ChatMessageStatus.READ), persist = true) }.exceptionOrNull()

        assertTrue(thrown is HostRejection.Rejected)
    }

    @Test
    fun `a reply carries the quote of its replied message`() {
        val reply = coreMessage(ChatMessageBody.Text("yes"))
            .copy(reply = ChatReply("parent", ChatReplyPreview(ChatMessageOrigin("contact"), ChatMessageBody.Text("lunch?"))))

        val preview = requireNotNull(reply.toModel(productId).replyPreview)

        assertEquals("contact", preview.participantId)
        assertEquals("lunch?", (preview.content as ChatMessage.Content.Text).text)
    }

    private fun coreMessage(body: ChatMessageBody, request: Boolean = false) = CoreChatMessage(
        messageId = "m1",
        origin = ChatMessageOrigin("alice"),
        timestamp = 9uL,
        body = body,
        status = ChatMessageStatus.DELIVERED,
        reply = ChatReply("parent", null),
        editedAt = null,
        reactions = listOf(ChatReactionSummary("👍", 1u, false, unseen = false)),
        request = request,
    )
}
