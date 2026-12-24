package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import androidx.credentials.PrepareGetCredentialResponse
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialInterruptedException
import androidx.credentials.exceptions.GetCredentialProviderConfigurationException
import androidx.credentials.exceptions.GetCredentialUnknownException
import androidx.credentials.exceptions.GetCredentialUnsupportedException
import androidx.credentials.exceptions.NoCredentialException
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.Status
import com.google.android.gms.fido.fido2.api.common.ErrorCode
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.ActivityResultLostException
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import io.paritytech.polkadotapp.tools_passkeys_impl.CREDENTIAL_ID
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2AuthenticatorException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.Fido2RegistrationCancelledException
import io.paritytech.polkadotapp.tools_passkeys_impl.data.MalformedPasskeyResponseException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class PasskeyErrorMappingTest {
    private val passkeyId = PasskeyId(CREDENTIAL_ID)

    @Test
    fun `no credential means the passkey was not found`() {
        assertSame(PasskeyError.NotFound, credentialManagerError(NoCredentialException()))
    }

    @Test
    fun `a cancelled credential request is a cancellation`() {
        assertSame(PasskeyError.Cancelled, credentialManagerError(GetCredentialCancellationException()))
    }

    @Test
    fun `an unreadable, unsupported or unconfigured credential provider is unavailable`() {
        val failures = listOf(
            MalformedPasskeyResponseException("Expected a passkey response, got none"),
            GetCredentialUnsupportedException(),
            GetCredentialProviderConfigurationException(),
        )

        assertAllUnavailable(failures.map(::credentialManagerError))
    }

    @Test
    fun `any other credential failure is transient`() {
        val failures = listOf(
            GetCredentialUnknownException(),
            GetCredentialInterruptedException(),
            IllegalStateException(),
        )

        assertAllTransient(failures.map(::credentialManagerError))
    }

    @Test
    fun `FIDO2 NOT_ALLOWED_ERR and a registration without a credential are cancellations`() {
        val notAllowed = Fido2AuthenticatorException(ErrorCode.NOT_ALLOWED_ERR, errorMessage = null)

        assertSame(PasskeyError.Cancelled, fido2RegistrationError(notAllowed))
        assertSame(PasskeyError.Cancelled, fido2RegistrationError(Fido2RegistrationCancelledException()))
    }

    @Test
    fun `FIDO2 NOT_SUPPORTED_ERR, SECURITY_ERR and DATA_ERR are unavailable`() {
        val codes = listOf(ErrorCode.NOT_SUPPORTED_ERR, ErrorCode.SECURITY_ERR, ErrorCode.DATA_ERR)

        assertAllUnavailable(codes.map(::fido2CodeError))
    }

    @Test
    fun `FIDO2 UNKNOWN_ERR with the passphrase status means Password Manager is locked`() {
        val passphraseRequired = Fido2AuthenticatorException(ErrorCode.UNKNOWN_ERR, "[11000] Passphrase required.")

        val error = fido2RegistrationError(passphraseRequired)

        assertTrue("Expected PasskeyError.PasswordManagerLocked, got $error", error is PasskeyError.PasswordManagerLocked)
    }

    @Test
    fun `FIDO2 UNKNOWN_ERR with any other message is transient`() {
        val otherFailure = Fido2AuthenticatorException(ErrorCode.UNKNOWN_ERR, "[8] Internal error.")

        assertAllTransient(listOf(fido2RegistrationError(otherFailure)))
    }

    @Test
    fun `every other FIDO2 error code is transient`() {
        val permanentCodes = setOf(
            ErrorCode.NOT_ALLOWED_ERR,
            ErrorCode.NOT_SUPPORTED_ERR,
            ErrorCode.SECURITY_ERR,
            ErrorCode.DATA_ERR,
        )
        val otherCodes = ErrorCode.entries - permanentCodes

        assertAllTransient(otherCodes.map(::fido2CodeError))
    }

    @Test
    fun `a registration lost to a destroyed activity is transient`() {
        val lost = ActivityResultLostException("Expected a result, but the activity was destroyed first")

        assertAllTransient(listOf(fido2RegistrationError(lost)))
    }

    @Test
    fun `a registration that fails before the sheet shows is unavailable`() {
        val failures = listOf(ApiException(Status.RESULT_INTERNAL_ERROR), IllegalArgumentException())

        assertAllUnavailable(failures.map(::fido2RegistrationError))
    }

    @Test
    fun `a passkey among the credential results exists`() {
        val response = prepareResponse(hasPasskeyResults = true, hasAuthenticationResults = false)

        assertEquals(true, preparedPasskeyExists(response, passkeyId).getOrThrow())
    }

    @Test
    fun `no passkey and no locked provider means the passkey does not exist`() {
        val response = prepareResponse(hasPasskeyResults = false, hasAuthenticationResults = false)

        assertEquals(false, preparedPasskeyExists(response, passkeyId).getOrThrow())
    }

    @Test
    fun `a locked provider leaves the existence unknown`() {
        val response = prepareResponse(hasPasskeyResults = false, hasAuthenticationResults = true)

        val error = preparedPasskeyExists(response, passkeyId).exceptionOrNull()

        assertAllTransient(listOf(error))
    }

    private fun fido2CodeError(code: ErrorCode): PasskeyError {
        return fido2RegistrationError(Fido2AuthenticatorException(code, errorMessage = null))
    }

    private fun prepareResponse(
        hasPasskeyResults: Boolean,
        hasAuthenticationResults: Boolean,
    ): PrepareGetCredentialResponse {
        val response = mockk<PrepareGetCredentialResponse>()
        val passkeyType = PublicKeyCredential.TYPE_PUBLIC_KEY_CREDENTIAL
        every { response.hasCredentialResults(passkeyType) } returns hasPasskeyResults
        every { response.hasAuthenticationResults() } returns hasAuthenticationResults
        return response
    }

    private fun assertAllUnavailable(errors: List<Throwable?>) {
        assertTrue("Expected only PasskeyError.Unavailable, got $errors", errors.all { it is PasskeyError.Unavailable })
    }

    private fun assertAllTransient(errors: List<Throwable?>) {
        assertTrue("Expected only PasskeyError.Transient, got $errors", errors.all { it is PasskeyError.Transient })
    }
}
