package io.paritytech.polkadotapp.tools_passkeys_impl.domain

import android.annotation.SuppressLint
import android.os.Build
import androidx.annotation.RequiresApi
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.flatRecover
import io.paritytech.polkadotapp.common.utils.mapError
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyExistenceCheck
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeyId
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PasskeysService
import io.paritytech.polkadotapp.tools_passkeys_api.domain.PrfPasskey
import io.paritytech.polkadotapp.tools_passkeys_api.domain.error.PasskeyError
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyAttestationReader
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyCredentialManager
import io.paritytech.polkadotapp.tools_passkeys_impl.data.PasskeyFido2Registration
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyAuthenticationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyCreationOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRegistrationResponse
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRelyingParty
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRequestOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.RegisteredAuthenticator
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.presence
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.prfAssertion
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.prfPasskey
import javax.inject.Inject

private const val RELYING_PARTY_NAME = "Polkadot App"

internal class PasskeysConfig(val rpId: String?)

internal class RealPasskeysService @Inject constructor(
    private val config: PasskeysConfig,
    private val fido2Registration: PasskeyFido2Registration,
    private val credentialManager: PasskeyCredentialManager,
    private val attestationReader: PasskeyAttestationReader,
) : PasskeysService {
    override fun isAvailable(): Boolean = config.rpId != null

    override suspend fun registerPrfPasskey(
        userName: String,
        displayName: String,
        prfSalt: ByteArray,
    ): Result<PrfPasskey> {
        return configuredRpId()
            .flatMap { rpId ->
                val relyingParty = PasskeyRelyingParty(id = rpId, name = RELYING_PARTY_NAME)
                val options = PasskeyCreationOptions.prfPasskey(relyingParty, userName, displayName, prfSalt)
                registerWithFido2(options)
            }
            .flatMap(::registeredPrfPasskey)
    }

    override suspend fun getPrfPasskey(prfSalt: ByteArray): Result<PrfPasskey> {
        return configuredRpId()
            .flatMap { rpId ->
                val options = PasskeyRequestOptions.prfAssertion(rpId, prfSalt)
                assertWithCredentialManager(options)
            }
            .flatMap(::assertedPrfPasskey)
    }

    override suspend fun checkPrfPasskeyExists(id: PasskeyId): Result<Boolean> {
        return configuredRpId().flatMap { rpId ->
            val options = PasskeyRequestOptions.presence(rpId, id)
            checkExistence(options, id)
        }
    }

    override fun prfPasskeyExistenceCheck(): PasskeyExistenceCheck {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return PasskeyExistenceCheck.SILENT

        return PasskeyExistenceCheck.CONFIRMATION_REQUIRED
    }

    private fun configuredRpId(): Result<String> {
        val rpId = config.rpId ?: return Result.failure(rpIdNotConfiguredError())

        return Result.success(rpId)
    }

    private suspend fun registerWithFido2(options: PasskeyCreationOptions): Result<PasskeyRegistrationResponse> {
        return fido2Registration.register(options).mapError(::fido2RegistrationError)
    }

    private suspend fun assertWithCredentialManager(
        options: PasskeyRequestOptions,
    ): Result<PasskeyAuthenticationResponse> {
        return credentialManager.getPasskey(options).mapError(::credentialManagerError)
    }

    // Lint can't see through the enum, but SILENT is only returned on Android 14 and newer.
    @SuppressLint("NewApi")
    private suspend fun checkExistence(options: PasskeyRequestOptions, id: PasskeyId): Result<Boolean> {
        return when (prfPasskeyExistenceCheck()) {
            PasskeyExistenceCheck.SILENT -> checkSilently(options, id)
            PasskeyExistenceCheck.CONFIRMATION_REQUIRED -> checkWithConfirmation(options, id)
        }
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private suspend fun checkSilently(options: PasskeyRequestOptions, id: PasskeyId): Result<Boolean> {
        return credentialManager.preparePasskey(options)
            .mapError(::credentialManagerError)
            .flatMap { response -> preparedPasskeyExists(response, id) }
    }

    // The sheet may still offer other passkeys of the RP ID, so the one the user picked must be the requested one.
    private suspend fun checkWithConfirmation(options: PasskeyRequestOptions, id: PasskeyId): Result<Boolean> {
        return assertWithCredentialManager(options)
            .map { response -> id.isCredential(response.id) }
            .flatRecover(::absentWhenNotFound)
    }

    private fun registeredPrfPasskey(response: PasskeyRegistrationResponse): Result<PrfPasskey> {
        return requirePlatformAuthenticator(response.authenticatorAttachment)
            .flatMap { registeredAuthenticator(response) }
            .flatMap(::requireSyncedGooglePasswordManagerPasskey)
            .flatMap { prfPasskey(response.id, response.clientExtensionResults) }
    }

    private fun registeredAuthenticator(response: PasskeyRegistrationResponse): Result<RegisteredAuthenticator?> {
        return attestationReader.registeredAuthenticator(response.response).mapError { PasskeyError.Unavailable(it) }
    }

    private fun assertedPrfPasskey(response: PasskeyAuthenticationResponse): Result<PrfPasskey> {
        return prfPasskey(response.id, response.clientExtensionResults)
    }
}

private fun rpIdNotConfiguredError(): PasskeyError {
    val cause = IllegalStateException("Expected a passkey RP ID in this build's config, got none")

    return PasskeyError.Unavailable(cause)
}
