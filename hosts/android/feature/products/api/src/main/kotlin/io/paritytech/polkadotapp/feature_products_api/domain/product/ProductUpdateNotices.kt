package io.paritytech.polkadotapp.feature_products_api.domain.product

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import kotlinx.coroutines.flow.Flow

data class PendingProductUpdate(
    val productName: String,
    val iconUri: String,
    val dotNsName: DotNsName,
)

interface ProductUpdateNotices {
    fun observeNotice(): Flow<PendingProductUpdate?>

    suspend fun applyUpdate(pendingUpdate: PendingProductUpdate)

    fun dismiss(pendingUpdate: PendingProductUpdate)
}
