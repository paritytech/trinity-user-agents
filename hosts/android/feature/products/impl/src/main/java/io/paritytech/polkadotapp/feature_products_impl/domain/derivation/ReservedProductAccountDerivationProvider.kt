package io.paritytech.polkadotapp.feature_products_impl.domain.derivation

import io.paritytech.polkadotapp.feature_account_api.domain.derivation.AccountDerivationProvider
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.derivation.productAccountPath
import uniffi.truapi.ProductId

/**
 * RFC-0022: a built-in account is the first account of the product that owns the feature.
 * The id is never guessed: a path derived from a guessed id would mint keys that belong to no
 * network.
 */
class ReservedProductAccountDerivationProvider(
    private val reservedProductId: suspend () -> ProductId,
) : AccountDerivationProvider {
    override suspend fun provideDerivationPath(): String =
        productAccountPath(reservedProductId(), DerivationIndex32.default())
}
