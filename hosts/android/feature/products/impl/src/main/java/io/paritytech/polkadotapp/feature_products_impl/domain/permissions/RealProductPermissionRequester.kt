package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.PermissionDecision
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission.RemotePermission
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class RealProductPermissionRequester @Inject constructor(
    private val prompts: PermissionPrompts,
) : ProductPermissionRequester {
    override suspend fun prompt(
        productId: ProductId,
        permission: ProductPermission,
    ): PermissionDecision = doPrompt(productId, listOf(permission))

    override suspend fun promptBatched(
        productId: ProductId,
        permissions: List<RemotePermission>,
    ): PermissionDecision {
        require(permissions.isNotEmpty()) { "promptBatched called with no permissions" }
        return doPrompt(productId, permissions)
    }

    private suspend fun doPrompt(
        productId: ProductId,
        permissions: List<ProductPermission>,
    ): PermissionDecision = prompts.show(ProductPermissionContext(productId, permissions)).await()
}
