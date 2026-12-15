package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppInitializer
import io.paritytech.polkadotapp.feature_products_impl.data.worker.ProductUpdateEnqueuer
import io.paritytech.polkadotapp.feature_products_impl.domain.product.update.ProductUpdateTriggers
import io.paritytech.polkadotapp.feature_products_impl.domain.product.update.RealProductUpdateNotices
import javax.inject.Inject

class ProductUpdatesInitializer @Inject constructor(
    private val productUpdateTriggers: ProductUpdateTriggers,
    private val productUpdateNotices: RealProductUpdateNotices,
    private val productUpdateEnqueuer: ProductUpdateEnqueuer,
) : AppInitializer {
    context(scope: ComputationalScope)
    override fun initialize(): Result<Unit> = runCatching {
        productUpdateTriggers.start(scope)
        productUpdateNotices.start(scope)
        productUpdateEnqueuer.enqueue()
    }
}
