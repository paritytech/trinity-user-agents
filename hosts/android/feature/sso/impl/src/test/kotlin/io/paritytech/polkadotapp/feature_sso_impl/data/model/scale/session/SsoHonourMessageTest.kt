package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.types.BSResult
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
    fun `a forwarded vote decodes as an Honour submission`() {
        // Message id "r", V1, HonourRequest, calling product "game.dot", Product("chess.dot"), Vote(Down).
        val encoded = bytes("04 72 00 19 20") + "game.dot".encodeToByteArray() +
            bytes("00 24") + "chess.dot".encodeToByteArray() + bytes("00 01")

        val request = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        val content = request.content as SsoSessionRequest.Content.HonourRequest
        assertEquals("game.dot", content.callingProduct.value)
        assertEquals(HonourRequestKind.SUBMIT, content.kind)
    }

    @Test
    fun `a forwarded status query decodes as an Honour status request`() {
        // Message id "r", V1, HonourStatusRequest, calling product "game.dot", Product("chess.dot").
        val encoded = bytes("04 72 00 1b 20") + "game.dot".encodeToByteArray() +
            bytes("00 24") + "chess.dot".encodeToByteArray()

        val request = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        assertEquals(HonourRequestKind.STATUS, (request.content as SsoSessionRequest.Content.HonourRequest).kind)
    }

    /** The paired host fails the call at once with `Unsupported` instead of waiting out its timeout. */
    @Test
    fun `each request is answered with the core's Unsupported error`() {
        val submit = request(HonourRequestKind.SUBMIT)
        val status = request(HonourRequestKind.STATUS)

        val submitAnswer = submit.responseWith(SsoSessionResponse.Content.HonourUnsupported(HonourRequestKind.SUBMIT))
        val statusAnswer = status.responseWith(SsoSessionResponse.Content.HonourUnsupported(HonourRequestKind.STATUS))

        // V1, HonourResponse or HonourStatusResponse, responding to "r", Err, HonourError::Unsupported.
        assertArrayEquals(bytes("00 1a 04 72 01 0a"), contentBytes(submitAnswer))
        assertArrayEquals(bytes("00 1c 04 72 01 0a"), contentBytes(statusAnswer))
    }

    @Test
    fun `an Unsupported answer decodes back to the error`() {
        val answer = request(HonourRequestKind.SUBMIT)
            .responseWith(SsoSessionResponse.Content.HonourUnsupported(HonourRequestKind.SUBMIT))

        val message = answer.toEncodedMessage().decodeSsoSessionMessage().getOrThrow()
        val content = (message.versioned as VersionedSsoSessionMessage.V1).message.content

        val payload = (content as SsoMessageContent.HonourResponse).payload
        assertEquals(HonourErrorScale.Unsupported, (payload as BSResult.Err).error)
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
