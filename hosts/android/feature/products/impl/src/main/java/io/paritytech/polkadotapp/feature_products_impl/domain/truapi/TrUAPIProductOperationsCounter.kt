package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.paritytech.polkadotapp.feature_products_api.domain.operation.ProductOperationsCounter
import javax.inject.Inject

/**
 * Product operations run in the core, so the host holds none that a device transfer has to wait for.
 */
class TrUAPIProductOperationsCounter @Inject constructor() : ProductOperationsCounter {
    override suspend fun countOpenOperations(): Result<Int> = Result.success(0)
}
