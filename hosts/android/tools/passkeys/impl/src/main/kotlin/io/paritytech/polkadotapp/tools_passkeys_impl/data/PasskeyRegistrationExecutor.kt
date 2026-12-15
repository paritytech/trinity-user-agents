package io.paritytech.polkadotapp.tools_passkeys_impl.data

import android.app.PendingIntent
import android.content.Intent
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts
import com.google.android.gms.fido.Fido
import com.google.android.gms.fido.fido2.api.common.AuthenticatorErrorResponse
import com.google.android.gms.fido.fido2.api.common.ErrorCode
import com.google.android.gms.fido.fido2.api.common.PublicKeyCredential
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.utils.ContractResultExecutor
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatten
import io.paritytech.polkadotapp.common.utils.runCancellableCatching

class Fido2AuthenticatorException(val errorCode: ErrorCode, val errorMessage: String?) :
    IllegalStateException("FIDO2 registration failed with $errorCode: $errorMessage")

class Fido2RegistrationCancelledException : IllegalStateException("FIDO2 registration returned no credential")

internal class PasskeyRegistrationExecutor(
    contextManager: ContextManager,
    private val registration: PendingIntent,
    coroutineDispatchers: CoroutineDispatchers,
) : ContractResultExecutor<IntentSenderRequest, ActivityResult, PublicKeyCredential>(
    contextManager,
    coroutineDispatchers,
    ActivityResultContracts.StartIntentSenderForResult(),
) {
    override fun createInput(): IntentSenderRequest = IntentSenderRequest.Builder(registration).build()

    override fun handleResult(result: ActivityResult): Result<PublicKeyCredential> {
        val data = result.data ?: return Result.failure(Fido2RegistrationCancelledException())

        return runCancellableCatching { registrationCredential(data) }.flatten()
    }
}

// Deserializing a malformed extra throws; the caller gets that as a failure instead of a crash.
private fun registrationCredential(data: Intent): Result<PublicKeyCredential> {
    val errorBytes = data.getByteArrayExtra(Fido.FIDO2_KEY_ERROR_EXTRA)
    if (errorBytes != null) {
        val errorResponse = AuthenticatorErrorResponse.deserializeFromBytes(errorBytes)
        return Result.failure(errorResponse.toException())
    }

    val credentialBytes = data.getByteArrayExtra(Fido.FIDO2_KEY_CREDENTIAL_EXTRA)
        ?: return Result.failure(Fido2RegistrationCancelledException())
    val credential = PublicKeyCredential.deserializeFromBytes(credentialBytes)
    val errorResponse = credential.response as? AuthenticatorErrorResponse
    if (errorResponse != null) return Result.failure(errorResponse.toException())

    return Result.success(credential)
}

private fun AuthenticatorErrorResponse.toException(): Fido2AuthenticatorException {
    return Fido2AuthenticatorException(errorCode, errorMessage)
}
