package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.feature_products_api.model.signing.SignedTransaction
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningContext
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody

/**
 * A core signing request, presented on the app's own signing sheet.
 *
 * Confirm-only, so the sheet's Sign button resolves a yes rather than producing
 * a signature: the core holds the key and signs once it hears the answer. That
 * is the only difference from [ProductSigningContext]; decoding, the details
 * modal and the layout are the native path's.
 */
class TrUAPISigningContext(
    override val requesterName: String,
    override val signingRequestBody: SigningRequestBody,
    override val signingAccount: SigningAccount,
) : HostPrompt<Boolean>(dismissed = false), SigningContext {
    // Matches the native host, which has no icon for a product either.
    override val requesterIconUrl: String = ""

    override suspend fun approve(sign: suspend () -> Result<SignedTransaction>): Result<Unit> {
        answer(true)
        return Result.success(Unit)
    }
}
