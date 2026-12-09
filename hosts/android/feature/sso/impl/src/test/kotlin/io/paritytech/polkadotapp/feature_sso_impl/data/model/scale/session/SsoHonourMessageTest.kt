package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.decodeFromByteArray
import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.encodeToByteArray
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.HonourRequestKind
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionId
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionRequest
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse.Companion.responseWith
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

private val SESSION_ID = SsoSessionId("session")

/** `ProductRequest<HonourOperation>` and `ProductRequest<HonourStatusQuery>` as the core encodes them. */
class SsoHonourMessageTest {
    @Test
    fun `forwarded vote decoding`() {
        // Message id "r", V1, HonourRequest, calling product "game.dot", DotNs("chess.dot"), Vote(Down).
        val encoded = bytes("04 72 00 1b 20") + "game.dot".encodeToByteArray() +
            bytes("00 24") + "chess.dot".encodeToByteArray() + bytes("00 01")

        val request = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        val content = request.content as SsoSessionRequest.Content.HonourRequest
        assertEquals("game.dot", content.callingProduct.value)
        assertEquals(HonourRequestKind.SUBMIT, content.kind)
    }

    @Test
    fun `Tag subject decoding`() {
        val subject = BinaryScale.decodeFromByteArray<HonourSubjectScale>(bytes("01 10") + "rust".encodeToByteArray())

        assertEquals("rust", (subject as HonourSubjectScale.Tag).tag)
    }

    @Test
    fun `Item subject decoding`() {
        val encoded = bytes("02 28") + "market.dot".encodeToByteArray() + bytes("24") + "item-8f3a".encodeToByteArray()

        val item = BinaryScale.decodeFromByteArray<HonourSubjectScale>(encoded) as HonourSubjectScale.Item

        assertEquals(listOf("market.dot", "item-8f3a"), listOf(item.scope, item.id))
    }

    @Test
    fun `forwarded clear decoding`() {
        // Message id "r", V1, HonourRequest, calling product "game.dot", DotNs("chess.dot"), Clear.
        val encoded = bytes("04 72 00 1b 20") + "game.dot".encodeToByteArray() +
            bytes("00 24") + "chess.dot".encodeToByteArray() + bytes("01")

        val request = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        assertEquals(HonourRequestKind.SUBMIT, (request.content as SsoSessionRequest.Content.HonourRequest).kind)
    }

    @Test
    fun `forwarded status query decoding`() {
        // Message id "r", V1, HonourStatusRequest, calling product "game.dot", DotNs("chess.dot").
        val encoded = bytes("04 72 00 1d 20") + "game.dot".encodeToByteArray() +
            bytes("00 24") + "chess.dot".encodeToByteArray()

        val request = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        assertEquals(HonourRequestKind.STATUS, (request.content as SsoSessionRequest.Content.HonourRequest).kind)
    }

    /** The paired host fails the call at once with `Unsupported` instead of waiting out its timeout. */
    @Test
    fun `Unsupported response encoding`() {
        val submit = request(HonourRequestKind.SUBMIT)
        val status = request(HonourRequestKind.STATUS)

        val submitAnswer = submit.responseWith(SsoSessionResponse.Content.HonourUnsupported(HonourRequestKind.SUBMIT))
        val statusAnswer = status.responseWith(SsoSessionResponse.Content.HonourUnsupported(HonourRequestKind.STATUS))

        // V1, HonourResponse or HonourStatusResponse, responding to "r", Err, HonourError::Unsupported.
        assertArrayEquals(bytes("00 1c 04 72 01 0a"), contentBytes(submitAnswer))
        assertArrayEquals(bytes("00 1e 04 72 01 0a"), contentBytes(statusAnswer))
    }

    @Test
    fun `InBlock status encoding`() {
        val status: HonourStatusScale = HonourStatusScale.InBlock(
            HonourActionScale.Vote(HonourDirectionScale.UP),
            ByteArray(32) { 0x11 },
            125UL,
        )

        // InBlock, Vote, Up, the block hash, block number 125 as a little-endian u64.
        val expected = bytes("02 00 00") + ByteArray(32) { 0x11 } + bytes("7d 00 00 00 00 00 00 00")
        assertArrayEquals(expected, BinaryScale.encodeToByteArray(status))
    }

    private fun request(kind: HonourRequestKind) = SsoSessionRequest(
        sessionId = SESSION_ID,
        requestId = "r",
        content = SsoSessionRequest.Content.HonourRequest(
            callingProduct = ProductId.parse("game.dot").getOrThrow(),
            kind = kind,
        ),
    )

    /** The encoded message without its own message id, a random UUID under 64 bytes. */
    private fun contentBytes(response: SsoSessionResponse): ByteArray {
        val encoded = response.toEncodedMessage()
        val idLength = (encoded[0].toInt() and 0xff) shr 2
        return encoded.copyOfRange(1 + idLength, encoded.size)
    }

    private fun bytes(hex: String): ByteArray =
        hex.split(" ").map { it.toInt(16).toByte() }.toByteArray()
}
