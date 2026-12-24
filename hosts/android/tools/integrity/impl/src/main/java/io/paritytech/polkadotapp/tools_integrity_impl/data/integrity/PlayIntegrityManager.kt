package io.paritytech.polkadotapp.tools_integrity_impl.data.integrity

import com.google.android.play.core.integrity.IntegrityManager
import com.google.android.play.core.integrity.IntegrityTokenRequest
import io.paritytech.polkadotapp.tools_integrity_api.domain.error.IntegrityError
import io.paritytech.polkadotapp.tools_integrity_impl.BuildConfig
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds

// Play services can hold a request for minutes before failing it, while the user waits on a spinner
private val TOKEN_REQUEST_TIMEOUT = 10.seconds

interface PlayIntegrityManager {
    suspend fun generateIntegrityToken(nonce: String): Result<String>
}

class RealPlayIntegrityManager @Inject constructor(
    private val integrityManager: IntegrityManager,
) : PlayIntegrityManager {
    override suspend fun generateIntegrityToken(nonce: String): Result<String> {
        // withTimeoutOrNull rather than withTimeout: its cancellation exception would escape the Result as a crash
        val result = withTimeoutOrNull(TOKEN_REQUEST_TIMEOUT) { requestIntegrityToken(nonce) }
        if (result != null) return result

        Timber.w("Play Integrity token request timed out after $TOKEN_REQUEST_TIMEOUT")
        return Result.failure(IntegrityError.AttestationTransient)
    }

    private suspend fun requestIntegrityToken(nonce: String): Result<String> {
        return suspendCancellableCoroutine { continuation ->
            integrityManager.requestIntegrityToken(
                IntegrityTokenRequest.builder()
                    .setCloudProjectNumber(BuildConfig.GOOGLE_PROJECT_ID)
                    .setNonce(nonce)
                    .build()
            )
                .addOnSuccessListener {
                    continuation.resume(Result.success(it.token())) {}
                }
                .addOnFailureListener { exception ->
                    continuation.resume(Result.failure(exception)) {}
                }
        }
    }
}
