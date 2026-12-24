package io.paritytech.polkadotapp.tools_passkeys_impl.data

import android.os.Build
import androidx.annotation.RequiresApi
import androidx.credentials.Credential
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PrepareGetCredentialResponse
import androidx.credentials.PublicKeyCredential
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.NoAttachedActivityException
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRequestOptions
import kotlinx.serialization.json.Json
import javax.inject.Inject

internal class PasskeyCredentialManager @Inject constructor(
    private val credentialManager: CredentialManager,
    private val contextManager: ContextManager,
    private val json: Json,
) {
    suspend fun getPasskey(options: PasskeyRequestOptions): Result<PasskeyAuthenticationResponse> {
        val activity = contextManager.getActivity() ?: return Result.failure(noActivityError())
        val request = passkeyRequest(options)

        return runCancellableCatching { credentialManager.getCredential(activity, request) }
            .flatMap { response -> decodeAuthentication(response.credential) }
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    suspend fun preparePasskey(options: PasskeyRequestOptions): Result<PrepareGetCredentialResponse> {
        val request = immediatePasskeyRequest(options)

        return runCancellableCatching { credentialManager.prepareGetCredential(request) }
    }

    private fun decodeAuthentication(credential: Credential): Result<PasskeyAuthenticationResponse> {
        if (credential !is PublicKeyCredential) return Result.failure(unexpectedCredential(credential))

        val responseJson = credential.authenticationResponseJson

        return json.decodePasskeyResponse(PasskeyAuthenticationResponse.serializer(), responseJson)
    }

    private fun passkeyRequest(options: PasskeyRequestOptions): GetCredentialRequest {
        return GetCredentialRequest(listOf(passkeyOption(options)))
    }

    private fun immediatePasskeyRequest(options: PasskeyRequestOptions): GetCredentialRequest {
        return GetCredentialRequest.Builder()
            .addCredentialOption(passkeyOption(options))
            .setPreferImmediatelyAvailableCredentials(true)
            .build()
    }

    private fun passkeyOption(options: PasskeyRequestOptions): GetPublicKeyCredentialOption {
        val requestJson = json.encodeToString(PasskeyRequestOptions.serializer(), options)

        return GetPublicKeyCredentialOption(requestJson)
    }
}

private fun noActivityError(): NoAttachedActivityException {
    return NoAttachedActivityException("Expected an attached activity to show the Credential Manager sheet, but none is attached")
}

private fun unexpectedCredential(credential: Credential): MalformedPasskeyResponseException {
    val expectedType = PublicKeyCredential.TYPE_PUBLIC_KEY_CREDENTIAL

    return MalformedPasskeyResponseException("Expected a $expectedType credential, got ${credential.type}")
}
