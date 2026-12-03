package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import io.paritytech.polkadotapp.feature_products_api.model.signing.SignedTransaction
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import javax.inject.Inject

/**
 * Shows a [ProductSigningContext] on the signing sheet and awaits the user's
 * decision. Shared by every host-side entry point that needs a confirmation, since neither may
 * depend on the other: `HostApiInteractor` already injects `AccountsProtocol`.
 */
class ProductSigningScreenLauncher @Inject constructor(
    private val signingPrompts: SigningPrompts,
) {
    suspend fun awaitDecision(
        requesterName: String,
        requesterIconUrl: String,
        signingRequestBody: SigningRequestBody,
        signingAccount: SigningAccount,
    ): Result<SignedTransaction> {
        val context = ProductSigningContext(
            requesterName = requesterName,
            requesterIconUrl = requesterIconUrl,
            signingRequestBody = signingRequestBody,
            signingAccount = signingAccount,
        )

        return signingPrompts.show(context).await()
    }
}
