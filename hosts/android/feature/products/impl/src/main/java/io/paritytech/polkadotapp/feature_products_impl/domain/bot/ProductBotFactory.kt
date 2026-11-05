package io.paritytech.polkadotapp.feature_products_impl.domain.bot

import android.content.Context
import dagger.hilt.android.qualifiers.ApplicationContext
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_impl.data.storage.ProductRoomFooterStorage
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.message.ProductMessageRenderObserver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductImageResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductChatWorkerFactory
import javax.inject.Inject
import javax.inject.Singleton

/**
 * Factory for creating [ProductChatExtension] instances.
 */
@Singleton
class ProductBotFactory @Inject constructor(
    @param:ApplicationContext private val appContext: Context,
    private val workerFactory: ProductChatWorkerFactory,
    private val chatSurfaces: ProductChatSurfaces,
    private val imageResolver: ProductImageResolver,
    private val resolveProduct: ResolveProductUseCase,
    private val roomFooterStorage: ProductRoomFooterStorage,
    private val dispatchers: CoroutineDispatchers,
    private val renderObservers: Set<@JvmSuppressWildcards ProductMessageRenderObserver>,
) {
    fun create(product: Product, origin: ProductChatExtensionOrigin): ProductChatExtension {
        return ProductChatExtension(
            appContext = appContext,
            product = product,
            workerFactory = workerFactory,
            chatSurface = chatSurfaces[product.id],
            imageResolver = imageResolver,
            resolveProduct = resolveProduct,
            roomFooterStorage = roomFooterStorage,
            dispatchers = dispatchers,
            renderObservers = renderObservers,
            origin = origin,
        )
    }
}
