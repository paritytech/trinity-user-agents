package io.paritytech.polkadotapp.feature_products_api.model.signing

interface SigningRouter {
    /** Returns whether the signing sheet opened. */
    suspend fun openSignTransaction(): Boolean
}
