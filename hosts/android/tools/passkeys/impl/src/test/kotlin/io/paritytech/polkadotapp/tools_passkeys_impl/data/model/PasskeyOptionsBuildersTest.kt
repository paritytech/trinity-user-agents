package io.paritytech.polkadotapp.tools_passkeys_impl.data.model

import io.paritytech.polkadotapp.common.di.modules.NetworkModule
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_impl.CREDENTIAL_ID
import io.paritytech.polkadotapp.tools_passkeys_impl.base64Url
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

private const val RP_ID = "wallet.example.org"
private const val USER_NAME = "Polkadot App"
private const val DISPLAY_NAME = "26 Nov 2026"
private val PRF_SALT = ByteArray(32) { 7 }

class PasskeyOptionsBuildersTest {
    private val json = NetworkModule().provideJson()
    private val relyingParty = PasskeyRelyingParty(id = RP_ID, name = "Polkadot App")

    @Test
    fun `a PRF passkey is discoverable, on this phone, user-verified and unattested`() {
        val request = encodeCreation(PasskeyCreationOptions.prfPasskey(relyingParty, USER_NAME, DISPLAY_NAME, PRF_SALT))
        val authenticatorSelection = request.objectAt("authenticatorSelection")

        assertEquals(RP_ID, request.objectAt("rp").stringAt("id"))
        assertEquals("required", authenticatorSelection.stringAt("residentKey"))
        assertEquals("platform", authenticatorSelection.stringAt("authenticatorAttachment"))
        assertEquals("required", authenticatorSelection.stringAt("userVerification"))
        assertEquals("none", request.stringAt("attestation"))
    }

    @Test
    fun `a PRF passkey is named after the user name and evaluates the salt`() {
        val request = encodeCreation(PasskeyCreationOptions.prfPasskey(relyingParty, USER_NAME, DISPLAY_NAME, PRF_SALT))
        val user = request.objectAt("user")

        assertEquals(USER_NAME, user.stringAt("name"))
        assertEquals(DISPLAY_NAME, user.stringAt("displayName"))
        assertEquals(base64Url(PRF_SALT), prfSaltOf(request))
    }

    @Test
    fun `every PRF passkey gets a random 16-byte user ID`() {
        val firstUserId = PasskeyCreationOptions.prfPasskey(relyingParty, USER_NAME, DISPLAY_NAME, PRF_SALT).user.id
        val secondUserId = PasskeyCreationOptions.prfPasskey(relyingParty, USER_NAME, DISPLAY_NAME, PRF_SALT).user.id

        assertEquals(16, firstUserId.size)
        assertFalse(firstUserId.contentEquals(secondUserId))
    }

    @Test
    fun `a PRF assertion accepts any passkey and evaluates the salt`() {
        val request = encodeRequest(PasskeyRequestOptions.prfAssertion(RP_ID, PRF_SALT))

        assertEquals(RP_ID, request.stringAt("rpId"))
        assertFalse(request.containsKey("allowCredentials"))
        assertEquals("required", request.stringAt("userVerification"))
        assertEquals(base64Url(PRF_SALT), prfSaltOf(request))
    }

    @Test
    fun `a presence request allows only the named passkey and asks for no PRF output`() {
        val request = encodeRequest(PasskeyRequestOptions.presence(RP_ID, PasskeyId(CREDENTIAL_ID)))

        assertEquals(RP_ID, request.stringAt("rpId"))
        assertEquals(listOf(CREDENTIAL_ID), allowedIdsOf(request))
        assertEquals("preferred", request.stringAt("userVerification"))
        assertFalse(request.containsKey("extensions"))
    }

    private fun encodeCreation(options: PasskeyCreationOptions): JsonObject {
        return json.encodeToJsonElement(PasskeyCreationOptions.serializer(), options).jsonObject
    }

    private fun encodeRequest(options: PasskeyRequestOptions): JsonObject {
        return json.encodeToJsonElement(PasskeyRequestOptions.serializer(), options).jsonObject
    }

    private fun prfSaltOf(request: JsonObject): String {
        return request.objectAt("extensions").objectAt("prf").objectAt("eval").stringAt("first")
    }

    private fun allowedIdsOf(request: JsonObject): List<String> {
        return request.getValue("allowCredentials").jsonArray.map { it.jsonObject.stringAt("id") }
    }
}

private fun JsonObject.objectAt(key: String): JsonObject = getValue(key).jsonObject

private fun JsonObject.stringAt(key: String): String = getValue(key).jsonPrimitive.content
