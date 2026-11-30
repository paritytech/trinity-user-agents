package io.paritytech.polkadotapp.feature_products_api.model.signing

interface SigningRouter {
    /** Returns whether the signing sheet opened; one that did not will never answer its context. */
    suspend fun openSignTransaction(): Boolean
}
