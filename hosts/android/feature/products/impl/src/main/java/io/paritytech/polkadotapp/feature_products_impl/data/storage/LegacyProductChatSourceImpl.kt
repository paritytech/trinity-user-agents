package io.paritytech.polkadotapp.feature_products_impl.data.storage

import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductChatSource
import io.paritytech.polkadotapp.feature_chats_api.domain.LegacyProductRoomFooter
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRepository
import uniffi.truapi.ProductId
import javax.inject.Inject

/** Reads the native product-room footer preferences and product display name for the import. */
class LegacyProductChatSourceImpl @Inject constructor(
    private val roomFooterStorage: ProductRoomFooterStorage,
    private val productRepository: ProductRepository,
) : LegacyProductChatSource {
    override fun roomFooter(productId: ProductId, roomId: String): LegacyProductRoomFooter =
        roomFooterStorage.readForImport(productId, roomId)

    override suspend fun productName(productId: ProductId): String? =
        productRepository.getProductById(productId)?.name?.takeIf { it.isNotEmpty() }
}
