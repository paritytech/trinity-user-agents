package io.paritytech.polkadotapp.feature_products_impl.domain.product

import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRepository
import io.paritytech.polkadotapp.tools_ipfs_api.IpfsContentLookup
import uniffi.truapi.ProductId
import javax.inject.Inject

/**
 * Icon URL of a product the app already knows, for a prompt that names the requester. Reads the
 * local store only, so the prompt never waits on the network to open.
 */
class ProductIconUrlLookup @Inject constructor(
    private val productRepository: ProductRepository,
    private val ipfsContentLookup: IpfsContentLookup,
) {
    /** Empty when the product, its icon or a gateway is missing; the prompt then shows no icon. */
    suspend fun iconUrlOf(id: ProductId): String {
        val icon = productRepository.getProductById(id)?.icon ?: return ""
        return ipfsContentLookup.gatewayUrlOf(icon).orEmpty()
    }
}
