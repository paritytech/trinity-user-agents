package io.paritytech.polkadotapp.tools_passkeys_impl.data

import android.app.PendingIntent
import com.google.android.gms.fido.fido2.Fido2ApiClient
import com.google.android.gms.fido.fido2.api.common.PublicKeyCredential
import com.google.android.gms.fido.fido2.api.common.PublicKeyCredentialCreationOptions
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.tools_common.executeSuspend
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyCreationOptions
import io.paritytech.polkadotapp.tools_passkeys_impl.data.model.PasskeyRegistrationResponse
import kotlinx.serialization.json.Json
import javax.inject.Inject

internal class PasskeyFido2Registration @Inject constructor(
    private val fido2ApiClient: Fido2ApiClient,
    private val contextManager: ContextManager,
    private val json: Json,
    private val coroutineDispatchers: CoroutineDispatchers,
) {
    suspend fun register(options: PasskeyCreationOptions): Result<PasskeyRegistrationResponse> {
        return registrationIntent(options)
            .flatMap { registration -> launchRegistration(registration) }
            .flatMap(::decodeRegistration)
    }

    private suspend fun registrationIntent(options: PasskeyCreationOptions): Result<PendingIntent> {
        return fido2CreationOptions(options)
            .flatMap { fido2Options -> fido2ApiClient.getRegisterPendingIntent(fido2Options).executeSuspend() }
    }

    private fun fido2CreationOptions(options: PasskeyCreationOptions): Result<PublicKeyCredentialCreationOptions> {
        val optionsJson = json.encodeToString(PasskeyCreationOptions.serializer(), options)

        return runCancellableCatching { PublicKeyCredentialCreationOptions(optionsJson) }
    }

    private suspend fun launchRegistration(registration: PendingIntent): Result<PublicKeyCredential> {
        return PasskeyRegistrationExecutor(contextManager, registration, coroutineDispatchers).execute()
    }

    private fun decodeRegistration(credential: PublicKeyCredential): Result<PasskeyRegistrationResponse> {
        return runCancellableCatching { credential.toJson() }
            .flatMap { responseJson -> json.decodePasskeyResponse(PasskeyRegistrationResponse.serializer(), responseJson) }
    }
}
