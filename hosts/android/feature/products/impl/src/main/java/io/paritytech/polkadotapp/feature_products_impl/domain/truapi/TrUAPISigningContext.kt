package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningContext
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRequestBody

/**
 * A core signing request, presented on the app's own signing sheet.
 *
 * Confirm-only, so the sheet's Sign button resolves a yes rather than producing
 * a signature: the core holds the key and signs once it hears the answer.
 */
class TrUAPISigningContext(
    override val requesterName: String,
    override val requesterIconUrl: String,
    override val signingRequestBody: SigningRequestBody,
    override val signingAccount: SigningAccount,
) : HostPrompt<Boolean>(dismissed = false), SigningContext {
    // A sheet that outlives its request, withdrawn while the app was off screen, must not report a signature.
    override suspend fun approve(): Result<Unit> =
        if (answer(true)) {
            Result.success(Unit)
        } else {
            Result.failure(IllegalStateException("the signing request was withdrawn"))
        }
}
