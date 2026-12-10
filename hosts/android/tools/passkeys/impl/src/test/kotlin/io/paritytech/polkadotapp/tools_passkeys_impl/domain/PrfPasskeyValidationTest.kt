package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import io.paritytech.polkadotapp.tools_passkeys_impl.CREDENTIAL_ID
import io.paritytech.polkadotapp.tools_passkeys_impl.FLAG_BACKUP_ELIGIBLE
import io.paritytech.polkadotapp.tools_passkeys_impl.FLAG_USER_VERIFIED
import io.paritytech.polkadotapp.tools_passkeys_impl.SYNCED_PASSKEY_FLAGS
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.AuthenticatorFlags
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticatorAttachment
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.RegisteredAuthenticator
import io.paritytech.polkadotapp.tools_passkeys_impl.extensionOutputs
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PrfPasskeyValidationTest {
    private val prfOutput = ByteArray(32) { 9 }

    @Test
    fun `Google Password Manager's AAGUID is accepted`() {
        assertTrue(requireGooglePasswordManager("ea9b8d664d011d213ce4b6b48cb575d4").isSuccess)
    }

    @Test
    fun `another provider's AAGUID is unavailable`() {
        assertUnavailable(requireGooglePasswordManager("d548826e79b4db40a3d811116f7e8349"))
    }

    @Test
    fun `a synced, user-verified Google Password Manager passkey is accepted`() {
        val authenticator = gpmAuthenticator(SYNCED_PASSKEY_FLAGS)

        assertTrue(requireSyncedGooglePasswordManagerPasskey(authenticator).isSuccess)
    }

    @Test
    fun `a passkey that cannot sync is unavailable`() {
        val authenticator = gpmAuthenticator(SYNCED_PASSKEY_FLAGS and FLAG_BACKUP_ELIGIBLE.inv())

        assertUnavailable(requireSyncedGooglePasswordManagerPasskey(authenticator))
    }

    @Test
    fun `a passkey made without user verification is unavailable`() {
        val authenticator = gpmAuthenticator(SYNCED_PASSKEY_FLAGS and FLAG_USER_VERIFIED.inv())

        assertUnavailable(requireSyncedGooglePasswordManagerPasskey(authenticator))
    }

    @Test
    fun `a registration without authenticator data is unavailable`() {
        assertUnavailable(requireSyncedGooglePasswordManagerPasskey(null))
    }

    @Test
    fun `a passkey on this phone is accepted`() {
        assertTrue(requirePlatformAuthenticator(PasskeyAuthenticatorAttachment.PLATFORM).isSuccess)
    }

    @Test
    fun `a passkey without a reported attachment is accepted`() {
        assertTrue(requirePlatformAuthenticator(null).isSuccess)
    }

    @Test
    fun `a passkey on another device is unavailable`() {
        assertUnavailable(requirePlatformAuthenticator(PasskeyAuthenticatorAttachment.CROSS_PLATFORM))
    }

    @Test
    fun `a PRF passkey carries its id and PRF output`() {
        val passkey = prfPasskey(CREDENTIAL_ID, extensionOutputs(prfOutput)).getOrThrow()

        assertEquals(PasskeyId(CREDENTIAL_ID), passkey.id)
        assertArrayEquals(prfOutput, passkey.prfOutput)
    }

    @Test
    fun `a passkey without a PRF output is unavailable`() {
        assertUnavailable(prfPasskey(CREDENTIAL_ID, extensionOutputs(prfOutput = null)))
    }

    @Test
    fun `a PRF output of the wrong size is unavailable`() {
        assertUnavailable(prfPasskey(CREDENTIAL_ID, extensionOutputs(ByteArray(16))))
    }

    @Test
    fun `a passkey without a credential id is unavailable`() {
        assertUnavailable(prfPasskey(id = "", extensionOutputs(prfOutput)))
    }

    private fun gpmAuthenticator(flags: Int): RegisteredAuthenticator {
        return RegisteredAuthenticator("ea9b8d664d011d213ce4b6b48cb575d4", AuthenticatorFlags(flags.toByte()))
    }

    private fun assertUnavailable(result: Result<*>) {
        val error = result.exceptionOrNull()
        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
    }
}
