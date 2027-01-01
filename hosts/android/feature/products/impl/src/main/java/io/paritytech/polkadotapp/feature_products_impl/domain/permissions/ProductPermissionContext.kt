package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.PermissionDecision
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import uniffi.truapi.ProductId
import java.util.UUID

class ProductPermissionContext(
    val productId: ProductId,
    val permissions: List<ProductPermission>,
) : HostPrompt<PermissionDecision>(dismissed = PermissionDecision.Deny) {
    val id: String = UUID.randomUUID().toString()
}
