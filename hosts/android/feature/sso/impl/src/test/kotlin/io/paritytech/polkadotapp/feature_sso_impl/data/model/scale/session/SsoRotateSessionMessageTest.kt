package io.paritytech.polkadotapp.feature_sso_impl.data.model.scale.session

import io.novasama.substrate_sdk_android.koltinx_serialization_scale.binary.BinaryScale
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionId
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionRequest
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse
import io.paritytech.polkadotapp.feature_sso_impl.domain.session.model.SsoSessionResponse.Companion.responseWith
import kotlinx.serialization.encodeToByteArray
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test

private val SESSION_ID = SsoSessionId("session")
private const val REQUEST_ID = "rotate-1"

/**
 * The bytes are the core's encoding of `RemoteMessage`: a pairing host's key change and a signing host's
 * `RotateSessionResponse(Err(Unsupported))`. A mismatch leaves a pairing host's key change unanswered.
 */
class SsoRotateSessionMessageTest {
    @Test
    fun `decodes as a session key change when the pairing host sends RotateSessionRequest`() {
        val encoded = byteArrayOf(0x20) + REQUEST_ID.toByteArray() + byteArrayOf(0x00, 25) +
            ByteArray(32) { 1 } + ByteArray(32) { 2 } + ByteArray(64) { 3 }

        val decoded = encoded.toSsoSessionRequest(SESSION_ID, requireNotNull(DotNsTld.parse("dot"))).getOrThrow()

        assertEquals(REQUEST_ID, decoded.requestId)
        assertEquals(SsoSessionRequest.Content.SessionKeyChange, decoded.content)
    }

    @Test
    fun `answers Err(Unsupported) when a session key change arrives`() {
        val request = SsoSessionRequest(SESSION_ID, REQUEST_ID, SsoSessionRequest.Content.SessionKeyChange)
        val encoded = request.responseWith(SsoSessionResponse.Content.SessionKeyChangeUnsupported).toEncodedMessage()

        val message = encoded.decodeSsoSessionMessage().getOrThrow()
        val content = (message.versioned as VersionedSsoSessionMessage.V1).message

        assertArrayEquals(
            byteArrayOf(26, 0x20) + REQUEST_ID.toByteArray() + byteArrayOf(0x01, 0x00),
            BinaryScale.encodeToByteArray(content),
        )
    }
}
