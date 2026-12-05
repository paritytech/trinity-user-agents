package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import io.paritytech.polkadotapp.feature_products_api.model.signing.SignedTransaction
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Shows a [ProductSigningContext] on the signing sheet and awaits the user's
 * decision. Shared by every host-side entry point that needs a confirmation, since neither may
 * depend on the other: `HostApiInteractor` already injects `AccountsProtocol`.
 */
class ProductSigningScreenLauncher @Inject constructor(
    private val signingPrompts: SigningPrompts,
    private val productIconUrlLookup: ProductIconUrlLookup,
) {
    suspend fun awaitDecision(
        requester: ProductId,
        signingRequestBody: SigningRequestBody,
        signingAccount: SigningAccount,
    ): Result<SignedTransaction> {
        val context = ProductSigningContext(
            requesterName = requester.value,
            requesterIconUrl = productIconUrlLookup.iconUrlOf(requester),
            signingRequestBody = signingRequestBody,
            signingAccount = signingAccount,
        )

        return signingPrompts.show(context).await()
    }
}
