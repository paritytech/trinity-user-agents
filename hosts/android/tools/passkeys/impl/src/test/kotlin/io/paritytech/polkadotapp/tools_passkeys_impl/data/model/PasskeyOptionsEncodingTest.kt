package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import io.paritytech.polkadotapp.common.di.modules.NetworkModule
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Test

class PasskeyOptionsEncodingTest {
    private val json = NetworkModule().provideJson()

    @Test
    fun `creation options encode every field with base64url bytes`() {
        val encoded = json.encodeToString(PasskeyCreationOptions.serializer(), creationOptions())

        val expected = """
            {"rp":{"id":"wallet.example.org","name":"Wallet"},
            "user":{"id":"AQID","name":"Alice","displayName":"Alice"},
            "challenge":"-_8",
            "pubKeyCredParams":[{"type":"public-key","alg":-7}],
            "timeout":60000,
            "attestation":"none",
            "authenticatorSelection":{"residentKey":"required","userVerification":"preferred","authenticatorAttachment":"platform"},
            "extensions":{"prf":{"eval":{"first":"BAUG"}}}}
        """
        assertJsonEquals(expected, encoded)
    }

    @Test
    fun `request options leave absent credentials and extensions out`() {
        val options = requestOptions(allowCredentials = null, extensions = null)

        val encoded = json.encodeToString(PasskeyRequestOptions.serializer(), options)

        val expected = """
            {"rpId":"wallet.example.org","challenge":"-_8","timeout":60000,"userVerification":"required"}
        """
        assertJsonEquals(expected, encoded)
    }

    @Test
    fun `request options carry the allowed credentials and the PRF salt`() {
        val allowed = listOf(PasskeyCredentialDescriptor(PasskeyCredentialType.PUBLIC_KEY, "Y3JlZA"))
        val options = requestOptions(allowed, prfExtension())

        val encoded = json.encodeToString(PasskeyRequestOptions.serializer(), options)

        val expected = """
            {"rpId":"wallet.example.org","challenge":"-_8","timeout":60000,"userVerification":"required",
            "allowCredentials":[{"type":"public-key","id":"Y3JlZA"}],
            "extensions":{"prf":{"eval":{"first":"BAUG"}}}}
        """
        assertJsonEquals(expected, encoded)
    }

    private fun creationOptions(): PasskeyCreationOptions = PasskeyCreationOptions(
        rp = PasskeyRelyingParty(id = "wallet.example.org", name = "Wallet"),
        user = PasskeyUser(id = byteArrayOf(1, 2, 3), name = "Alice", displayName = "Alice"),
        challenge = CHALLENGE,
        pubKeyCredParams = listOf(PasskeyCredentialParameters(PasskeyCredentialType.PUBLIC_KEY, alg = -7)),
        timeout = 60_000L,
        attestation = PasskeyAttestation.NONE,
        authenticatorSelection = PasskeyAuthenticatorSelection(
            residentKey = PasskeyRequirement.REQUIRED,
            userVerification = PasskeyRequirement.PREFERRED,
            authenticatorAttachment = PasskeyAuthenticatorAttachment.PLATFORM,
        ),
        extensions = prfExtension(),
    )

    private fun requestOptions(
        allowCredentials: List<PasskeyCredentialDescriptor>?,
        extensions: PasskeyExtensionInputs?,
    ): PasskeyRequestOptions = PasskeyRequestOptions(
        rpId = "wallet.example.org",
        challenge = CHALLENGE,
        timeout = 60_000L,
        userVerification = PasskeyRequirement.REQUIRED,
        allowCredentials = allowCredentials,
        extensions = extensions,
    )

    private fun prfExtension(): PasskeyExtensionInputs {
        val salt = PasskeyPrfValues(first = byteArrayOf(4, 5, 6))
        return PasskeyExtensionInputs(PasskeyPrfInputs(eval = salt))
    }

    private fun assertJsonEquals(expected: String, actual: String) {
        val expectedElement = Json.parseToJsonElement(expected)
        val actualElement = Json.parseToJsonElement(actual)

        assertEquals(expectedElement, actualElement)
    }

    private companion object {
        // 0xFB 0xFF encodes to "-_8" only in unpadded base64url, never in plain base64.
        val CHALLENGE = byteArrayOf(0xFB.toByte(), 0xFF.toByte())
    }
}
