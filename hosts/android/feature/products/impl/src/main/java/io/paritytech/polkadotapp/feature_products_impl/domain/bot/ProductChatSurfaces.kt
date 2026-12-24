package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import uniffi.truapi.ProductId
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class ProductChatSurfaces @Inject constructor() {
    private val surfaces = ConcurrentHashMap<ProductId, BindableProductsBotApi>()

    operator fun get(productId: ProductId): BindableProductsBotApi =
        surfaces.computeIfAbsent(productId) { BindableProductsBotApi() }
}
