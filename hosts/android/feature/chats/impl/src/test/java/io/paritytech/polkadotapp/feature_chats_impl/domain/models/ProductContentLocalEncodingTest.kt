package io.paritytech.polkadotapp.feature_chats_impl.domain.models

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.decodeFromByteArray
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMediaItemLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMediaMetaLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatMessageContentLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ChatResourceLocal
import io.paritytech.polkadotapp.feature_chats_impl.domain.models.scale.ProductMessageBodyLocal
import kotlinx.serialization.encodeToByteArray
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The stored form of a Chat Extension v2 message body: content tag 24, rich text at index 0, and a Hop resource at
 * index 4.
 *
 * DO NOT modify the encoded hex below: it is the stored format, which a change must migrate.
 */
class ProductContentLocalEncodingTest {
    @Test
    fun `a rich text with a Hop image encodes to its stored bytes`() {
        assertEquals(RICH_TEXT, BinaryScale.encodeToByteArray<ChatMessageContentLocal>(richText()).toHexString())
    }

    @Test
    fun `the stored bytes of a rich text with a Hop image decode back`() {
        val decoded = BinaryScale.decodeFromByteArray<ChatMessageContentLocal>(RICH_TEXT.fromHex())

        val body = (decoded as ChatMessageContentLocal.ProductBody).body as ProductMessageBodyLocal.RichText
        assertEquals("Look", body.text)
        val image = body.media.single() as ChatMediaItemLocal.Image
        val hop = image.resource as ChatResourceLocal.Hop
        assertArrayEquals(byteArrayOf(1, 2), hop.identifier)
        assertArrayEquals(byteArrayOf(3), hop.ticket)
        assertEquals("n" to 5L, hop.node to hop.size)
        assertEquals(
            listOf("image/png", 3L, 2, 1, null, "dot"),
            with(image.meta) { listOf(mimeType, sizeBytes, width, height, placeholder, alt) },
        )
    }

    private fun richText() = ChatMessageContentLocal.ProductBody(
        ProductMessageBodyLocal.RichText(
            text = "Look",
            media = listOf(
                ChatMediaItemLocal.Image(
                    ChatResourceLocal.Hop(identifier = byteArrayOf(1, 2), ticket = byteArrayOf(3), node = "n", size = 5),
                    ChatMediaMetaLocal("image/png", 3, 2, 1, null, "dot"),
                ),
            ),
        ),
    )

    private companion object {
        const val RICH_TEXT = "1800" + "01104c6f6f6b" + "04" + "00" + "04" + "080102" + "0403" + "046e" + "0500000000000000" +
            "24696d6167652f706e67" + "010300000000000000" + "0102000000" + "0101000000" + "00" + "010c646f74"
    }
}
