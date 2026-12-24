package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import io.paritytech.polkadotapp.common.di.modules.NetworkModule
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PasskeyResponsesDecodingTest {
    private val json = NetworkModule().provideJson()

    @Test
    fun `registration response decodes its id, authenticator data and PRF output`() {
        val responseJson = """
            {"id":"Y3JlZA","rawId":"Y3JlZA","type":"public-key","authenticatorAttachment":"cross-platform",
            "response":{"clientDataJSON":"e30","authenticatorData":"AQID","transports":["internal"]},
            "clientExtensionResults":{"prf":{"enabled":true,"results":{"first":"-_8"}}}}
        """

        val response = json.decodeFromString(PasskeyRegistrationResponse.serializer(), responseJson)

        assertEquals("Y3JlZA", response.id)
        assertArrayEquals(byteArrayOf(1, 2, 3), response.response.authenticatorData)
        assertNull(response.response.attestationObject)
        assertEquals(PasskeyAuthenticatorAttachment.CROSS_PLATFORM, response.authenticatorAttachment)
        assertArrayEquals(PRF_OUTPUT, response.clientExtensionResults.prf?.results?.first)
    }

    @Test
    fun `registration response decodes a padded attestation object`() {
        val responseJson = """
            {"id":"Y3JlZA","response":{"attestationObject":"AQI="},"clientExtensionResults":{}}
        """

        val response = json.decodeFromString(PasskeyRegistrationResponse.serializer(), responseJson)

        assertNull(response.response.authenticatorData)
        assertArrayEquals(byteArrayOf(1, 2), response.response.attestationObject)
        assertNull(response.clientExtensionResults.prf)
    }

    @Test
    fun `authentication response decodes its id and PRF output`() {
        val responseJson = """
            {"id":"Y3JlZA","response":{"signature":"AQ"},
            "clientExtensionResults":{"prf":{"results":{"first":"-_8"}}}}
        """

        val response = json.decodeFromString(PasskeyAuthenticationResponse.serializer(), responseJson)

        assertEquals("Y3JlZA", response.id)
        assertArrayEquals(PRF_OUTPUT, response.clientExtensionResults.prf?.results?.first)
    }

    @Test
    fun `authentication response without PRF results decodes them as absent`() {
        val responseJson = """{"id":"Y3JlZA","clientExtensionResults":{"prf":{}}}"""

        val response = json.decodeFromString(PasskeyAuthenticationResponse.serializer(), responseJson)

        assertNull(response.clientExtensionResults.prf?.results)
    }

    private companion object {
        val PRF_OUTPUT = byteArrayOf(0xFB.toByte(), 0xFF.toByte())
    }
}
