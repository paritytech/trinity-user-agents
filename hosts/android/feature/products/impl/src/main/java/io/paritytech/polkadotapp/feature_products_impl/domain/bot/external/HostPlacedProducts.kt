package io.paritytech.polkadotapp.feature_products_impl.domain.bot.external

import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import io.paritytech.polkadotapp.feature_products_api.model.Product
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.flowOf
import uniffi.truapi.Stack
import javax.inject.Inject
import javax.inject.Singleton

/**
 * The products the host itself puts in chat: listed on first run, with no add, install or discover
 * step, and removable by nobody. The chat analogue of Pocket's privileged card
 * ([io.paritytech.polkadotapp.feature_products_impl.domain.pocket.PinnedPocketCards]).
 *
 * The stack the app runs decides which they are.
 */
@Singleton
class HostPlacedProducts @Inject constructor(
    private val stack: Stack?,
) {
    fun observe(): Flow<List<Product>> = flowOf(
        PrivilegedProducts.chats(stack).map { Product(it.productId, it.name, icon = null) }
    )
}
