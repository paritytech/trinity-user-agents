package io.paritytech.polkadotapp.tools_passkeys_impl.data

import io.paritytech.polkadotapp.tools_passkeys_impl.FLAG_USER_PRESENT
import io.paritytech.polkadotapp.tools_passkeys_impl.GPM_AAGUID
import io.paritytech.polkadotapp.tools_passkeys_impl.attestationObjectResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.authenticatorDataResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAttestationResponse
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private const val GPM_AAGUID_HEX = "ea9b8d664d011d213ce4b6b48cb575d4"

class PasskeyAttestationReaderTest {
    private val reader = PasskeyAttestationReader(createAttestationCbor())

    @Test
    fun `the AAGUID and flags are read from authenticatorData`() {
        val authenticator = reader.registeredAuthenticator(authenticatorDataResponse(GPM_AAGUID)).getOrThrow()

        assertEquals(GPM_AAGUID_HEX, authenticator?.aaguidHex)
        assertTrue(authenticator?.flags?.isUserVerified == true)
        assertTrue(authenticator?.flags?.isBackupEligible == true)
    }

    @Test
    fun `the AAGUID and flags are read from the attestation object`() {
        val authenticator = reader.registeredAuthenticator(attestationObjectResponse(GPM_AAGUID)).getOrThrow()

        assertEquals(GPM_AAGUID_HEX, authenticator?.aaguidHex)
        assertTrue(authenticator?.flags?.isBackupEligible == true)
    }

    @Test
    fun `unset flags read as unset`() {
        val response = authenticatorDataResponse(GPM_AAGUID, flags = FLAG_USER_PRESENT)

        val flags = reader.registeredAuthenticator(response).getOrThrow()?.flags

        assertFalse(flags?.isUserVerified ?: true)
        assertFalse(flags?.isBackupEligible ?: true)
    }

    @Test
    fun `a response without authenticator data has no authenticator`() {
        val response = PasskeyAttestationResponse(authenticatorData = null, attestationObject = null)

        assertNull(reader.registeredAuthenticator(response).getOrThrow())
    }

    @Test
    fun `authenticator data too short for an AAGUID has no authenticator`() {
        val response = PasskeyAttestationResponse(authenticatorData = ByteArray(37), attestationObject = null)

        assertNull(reader.registeredAuthenticator(response).getOrThrow())
    }

    @Test
    fun `an unreadable attestation object is malformed`() {
        val response = PasskeyAttestationResponse(authenticatorData = null, attestationObject = ByteArray(8))

        val error = reader.registeredAuthenticator(response).exceptionOrNull()

        val isMalformed = error is MalformedPasskeyResponseException
        assertTrue("Expected MalformedPasskeyResponseException, got $error", isMalformed)
    }
}
