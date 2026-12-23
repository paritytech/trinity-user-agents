package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.common.utils.mapCancellableCatching
import io.paritytech.polkadotapp.feature_products_api.domain.operation.ProductOperationsCounter
import javax.inject.Inject

/** Counts the NFT moves that are not final. The core does not count the other product operations it runs. */
class TrUAPIProductOperationsCounter @Inject constructor(
    private val runtimeProvider: TrUAPIHostRuntimeProvider,
) : ProductOperationsCounter {
    override suspend fun countOpenOperations(): Result<Int> =
        runtimeProvider.runtime().mapCancellableCatching { it.nftMovesInFlight().toInt() }
}
