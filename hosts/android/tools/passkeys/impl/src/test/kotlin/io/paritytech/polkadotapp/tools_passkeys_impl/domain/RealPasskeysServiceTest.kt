package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.gms.fido.fido2.api.common.ErrorCode
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.common.utils.NoAttachedActivityException
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import io.paritytech.polkadotapp.tools_passkeys_impl.CREDENTIAL_ID
import io.paritytech.polkadotapp.tools_passkeys_impl.FLAG_USER_VERIFIED
import io.paritytech.polkadotapp.tools_passkeys_impl.GPM_AAGUID
import io.paritytech.polkadotapp.tools_passkeys_impl.authenticationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.authenticatorDataResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2AuthenticatorException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2RegistrationCancelledException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyAttestationReader
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyCredentialManager
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyFido2Registration
import io.paritytech.polkadotapp.tools_passkeys_impl.data.createAttestationCbor
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticatorAttachment
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyCreationOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRequestOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.registrationResponse
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

private const val RP_ID = "wallet.example.org"
private const val PASSKEY_USER_NAME = "Polkadot App"
private const val PASSKEY_DISPLAY_NAME = "26 Nov 2026"
private val PRF_SALT = ByteArray(32) { 7 }

class RealPasskeysServiceTest {
    private val passkeyId = PasskeyId(CREDENTIAL_ID)
    private val prfOutput = ByteArray(32) { 9 }

    private val fido2Registration = mockk<PasskeyFido2Registration>()
    private val credentialManager = mockk<PasskeyCredentialManager>()

    @Test
    fun `registration returns the new passkey and its PRF output`() = runTest {
        withRegistration(GPM_AAGUID)

        val passkey = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).getOrThrow()

        assertEquals(passkeyId, passkey.id)
        assertArrayEquals(prfOutput, passkey.prfOutput)
    }

    @Test
    fun `registration names the passkey and evaluates the salt for the configured RP ID`() = runTest {
        withRegistration(GPM_AAGUID)

        service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT)

        coVerify { fido2Registration.register(match(::isWalletRegistration)) }
    }

    @Test
    fun `registration by another passkey provider is unavailable`() = runTest {
        withRegistration("d548826e79b4db40a3d811116f7e8349".fromHex())

        val error = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
    }

    @Test
    fun `a passkey that cannot sync is unavailable`() = runTest {
        val response = registrationResponse(authenticatorDataResponse(GPM_AAGUID, flags = FLAG_USER_VERIFIED), prfOutput, null)
        coEvery { fido2Registration.register(any()) } returns Result.success(response)

        val error = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
    }

    @Test
    fun `a passkey saved on another device is unavailable`() = runTest {
        withRegistration(GPM_AAGUID, PasskeyAuthenticatorAttachment.CROSS_PLATFORM)

        val error = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
    }

    @Test
    fun `a registration that returned no credential is a cancellation`() = runTest {
        val cancelled = Fido2RegistrationCancelledException()
        coEvery { fido2Registration.register(any()) } returns Result.failure(cancelled)

        val error = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).exceptionOrNull()

        assertSame(PasskeyError.Cancelled, error)
    }

    @Test
    fun `without an attached activity the passkey sheet is a transient failure`() = runTest {
        val noActivity = NoAttachedActivityException("No activity")
        coEvery { credentialManager.getPasskey(any()) } returns Result.failure(noActivity)

        val error = service().getPrfPasskey(PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Transient, got $error", error is PasskeyError.Transient)
    }

    @Test
    fun `an assertion returns the picked passkey and its PRF output`() = runTest {
        withAssertion()

        val passkey = service().getPrfPasskey(PRF_SALT).getOrThrow()

        assertArrayEquals(prfOutput, passkey.prfOutput)
        coVerify { credentialManager.getPasskey(match { allowedIdsOf(it) == null }) }
    }

    @Test
    fun `an assertion evaluates the salt for the configured RP ID`() = runTest {
        withAssertion()

        service().getPrfPasskey(PRF_SALT)

        coVerify { credentialManager.getPasskey(match(::isWalletAssertion)) }
    }

    @Test
    fun `passkeys are available with an RP ID`() {
        assertTrue(service(rpId = RP_ID).isAvailable())
    }

    @Test
    fun `passkeys are unavailable without an RP ID`() {
        assertFalse(service(rpId = null).isAvailable())
    }

    @Test
    fun `without an RP ID no passkey sheet is shown`() = runTest {
        val error = service(rpId = null).getPrfPasskey(PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
        coVerify(exactly = 0) { credentialManager.getPasskey(any()) }
    }

    @Test
    fun `an RP ID that fails the asset links check is unavailable`() = runTest {
        val rpIdRejected = Fido2AuthenticatorException(ErrorCode.DATA_ERR, "RP ID cannot be validated.")
        coEvery { fido2Registration.register(any()) } returns Result.failure(rpIdRejected)

        val error = service().registerPrfPasskey(PASSKEY_USER_NAME, PASSKEY_DISPLAY_NAME, PRF_SALT).exceptionOrNull()

        assertTrue("Expected PasskeyError.Unavailable, got $error", error is PasskeyError.Unavailable)
    }

    @Test
    fun `below Android 14 the existence check needs the user to confirm`() {
        assertEquals(PasskeyExistenceCheck.CONFIRMATION_REQUIRED, service().prfPasskeyExistenceCheck())
    }

    @Test
    fun `below Android 14 the existence check shows the sheet for only that passkey`() = runTest {
        withAssertion()

        val exists = service().checkPrfPasskeyExists(passkeyId).getOrThrow()

        assertTrue(exists)
        coVerify { credentialManager.getPasskey(match(::isPresenceOfPasskey)) }
        coVerify(exactly = 0) { credentialManager.preparePasskey(any()) }
    }

    @Test
    fun `below Android 14 another passkey picked in the sheet does not count as this one`() = runTest {
        withAssertion(credentialId = "b3RoZXItcGFzc2tleQ")

        val exists = service().checkPrfPasskeyExists(passkeyId).getOrThrow()

        assertFalse(exists)
    }

    @Test
    fun `below Android 14 the same passkey with a padded id counts as this one`() = runTest {
        withAssertion(credentialId = "$CREDENTIAL_ID==")

        val exists = service().checkPrfPasskeyExists(passkeyId).getOrThrow()

        assertTrue(exists)
    }

    @Test
    fun `below Android 14 a passkey the sheet cannot find no longer exists`() = runTest {
        val noCredential = NoCredentialException("No passkey")
        coEvery { credentialManager.getPasskey(any()) } returns Result.failure(noCredential)

        val exists = service().checkPrfPasskeyExists(passkeyId).getOrThrow()

        assertFalse(exists)
    }

    @Test
    fun `below Android 14 a dismissed existence check is a cancellation`() = runTest {
        val cancelled = GetCredentialCancellationException("Dismissed")
        coEvery { credentialManager.getPasskey(any()) } returns Result.failure(cancelled)

        val error = service().checkPrfPasskeyExists(passkeyId).exceptionOrNull()

        assertSame(PasskeyError.Cancelled, error)
    }

    private fun service(rpId: String? = RP_ID) = RealPasskeysService(
        config = PasskeysConfig(rpId),
        fido2Registration = fido2Registration,
        credentialManager = credentialManager,
        attestationReader = PasskeyAttestationReader(createAttestationCbor()),
    )

    private fun withRegistration(
        aaguid: ByteArray,
        attachment: PasskeyAuthenticatorAttachment? = PasskeyAuthenticatorAttachment.PLATFORM,
    ) {
        val response = registrationResponse(authenticatorDataResponse(aaguid), prfOutput, attachment)
        coEvery { fido2Registration.register(any()) } returns Result.success(response)
    }

    private fun withAssertion(credentialId: String = CREDENTIAL_ID) {
        val response = authenticationResponse(credentialId, prfOutput)
        coEvery { credentialManager.getPasskey(any()) } returns Result.success(response)
    }

    private fun isWalletRegistration(options: PasskeyCreationOptions): Boolean {
        val evaluatedSalt = options.extensions.prf.eval.first

        return options.rp.id == RP_ID && options.user.name == PASSKEY_USER_NAME &&
            options.user.displayName == PASSKEY_DISPLAY_NAME && evaluatedSalt.contentEquals(PRF_SALT)
    }

    private fun isWalletAssertion(options: PasskeyRequestOptions): Boolean {
        val evaluatedSalt = options.extensions?.prf?.eval?.first

        return options.rpId == RP_ID && evaluatedSalt.contentEquals(PRF_SALT)
    }

    private fun isPresenceOfPasskey(options: PasskeyRequestOptions): Boolean {
        return options.rpId == RP_ID && allowedIdsOf(options) == listOf(CREDENTIAL_ID) && options.extensions == null
    }

    private fun allowedIdsOf(options: PasskeyRequestOptions): List<String>? {
        return options.allowCredentials?.map { it.id }
    }
}
