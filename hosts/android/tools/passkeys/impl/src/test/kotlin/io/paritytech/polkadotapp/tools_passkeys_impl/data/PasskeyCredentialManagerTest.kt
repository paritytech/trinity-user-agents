package io.paritytech.polkadotapp.tools_passkeys_impl.data

import android.content.Context
import androidx.activity.ComponentActivity
import androidx.credentials.Credential
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetCredentialResponse
import androidx.credentials.PasswordCredential
import androidx.credentials.PublicKeyCredential
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.di.modules.NetworkModule
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.NoAttachedActivityException
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRequestOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.presence
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PasskeyCredentialManagerTest {
    private val activity = mockk<ComponentActivity>()
    private val contextManager = mockk<ContextManager> {
        every { getActivity() } returns activity
    }
    private val credentialManager = mockk<CredentialManager>()
    private val manager = PasskeyCredentialManager(credentialManager, contextManager, NetworkModule().provideJson())
    private val options = PasskeyRequestOptions.presence("wallet.example.org", PasskeyId("Y3JlZA"))

    @Test
    fun `a passkey credential decodes into its authentication response`() = runTest {
        withCredential(passkeyCredential(prfResponseJson(prfOutput = "AQID")))

        val response = manager.getPasskey(options).getOrThrow()

        assertEquals("Y3JlZA", response.id)
        assertArrayEquals(byteArrayOf(1, 2, 3), response.clientExtensionResults.prf?.results?.first)
    }

    @Test
    fun `the sheet is shown from the attached activity`() = runTest {
        withCredential(passkeyCredential(prfResponseJson(prfOutput = "AQID")))

        manager.getPasskey(options)

        coVerify { credentialManager.getCredential(activity, any<GetCredentialRequest>()) }
    }

    @Test
    fun `without an attached activity no sheet is shown`() = runTest {
        every { contextManager.getActivity() } returns null

        val error = manager.getPasskey(options).exceptionOrNull()

        assertTrue("Expected NoAttachedActivityException, got $error", error is NoAttachedActivityException)
        coVerify(exactly = 0) { credentialManager.getCredential(any<Context>(), any<GetCredentialRequest>()) }
    }

    @Test
    fun `a passkey response without an id is malformed`() = runTest {
        withCredential(passkeyCredential("""{"clientExtensionResults":{}}"""))

        assertMalformed(manager.getPasskey(options))
    }

    @Test
    fun `a PRF output that is not base64url is malformed`() = runTest {
        withCredential(passkeyCredential(prfResponseJson(prfOutput = "*")))

        assertMalformed(manager.getPasskey(options))
    }

    @Test
    fun `a credential that is not a passkey is malformed`() = runTest {
        val password = mockk<PasswordCredential> {
            every { type } returns PasswordCredential.TYPE_PASSWORD_CREDENTIAL
        }
        withCredential(password)

        assertMalformed(manager.getPasskey(options))
    }

    private fun withCredential(credential: Credential) {
        val response = GetCredentialResponse(credential)
        coEvery { credentialManager.getCredential(activity, any<GetCredentialRequest>()) } returns response
    }

    private fun passkeyCredential(responseJson: String): Credential {
        return mockk<PublicKeyCredential> {
            every { authenticationResponseJson } returns responseJson
        }
    }

    private fun prfResponseJson(prfOutput: String): String {
        return """{"id":"Y3JlZA","clientExtensionResults":{"prf":{"results":{"first":"$prfOutput"}}}}"""
    }

    private fun assertMalformed(result: Result<*>) {
        val error = result.exceptionOrNull()
        val isMalformed = error is MalformedPasskeyResponseException
        assertTrue("Expected MalformedPasskeyResponseException, got $error", isMalformed)
    }
}
