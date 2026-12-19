package io.paritytech.polkadotapp.feature_chats_impl.data.rustchat

import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessage
import io.paritytech.polkadotapp.feature_chats_api.domain.model.productChatExtensionId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ChatMediaItem
import uniffi.truapi.ChatMediaMeta
import uniffi.truapi.ChatMessageBody
import uniffi.truapi.ChatResource
import uniffi.truapi.ProductId

/**
 * The host does not fetch the media of a product message yet. A media message must still read as its
 * caption, or as the alt text of its media, so the user can read it, quote it and find it in the chat list.
 */
class RustChatMappersTest {
    private val extensionId = productChatExtensionId(ProductId.parse("dim2.dot").getOrThrow())
    private val hop = ChatResource.Hop(
        identifier = ByteArray(32) { 1 },
        ticket = ByteArray(32) { 2 },
        node = "wss://hop.example",
        size = 12uL,
    )

    @Test
    fun `a media message shows its caption`() {
        val body = ChatMessageBody.RichText("Look", listOf(image(alt = "a dot")))

        assertEquals("Look", (body.toChatContent(extensionId) as ChatMessage.Content.Text).text)
    }

    @Test
    fun `a media message without a caption shows the first alt text`() {
        val body = ChatMessageBody.RichText(" ", listOf(image(alt = null), image(alt = "a dot"), image(alt = "a line")))

        assertEquals("a dot", (body.toChatContent(extensionId) as ChatMessage.Content.Text).text)
    }

    @Test
    fun `a media message with neither caption nor alt text stays unsupported`() {
        val body = ChatMessageBody.RichText(null, listOf(image(alt = null)))

        assertTrue(body.toChatContent(extensionId) is ChatMessage.Content.Unsupported)
    }

    private fun image(alt: String?) = ChatMediaItem.Image(
        hop,
        ChatMediaMeta("image/png", 12uL, 2u, 1u, placeholder = null, alt = alt, durationMs = null),
    )
}
