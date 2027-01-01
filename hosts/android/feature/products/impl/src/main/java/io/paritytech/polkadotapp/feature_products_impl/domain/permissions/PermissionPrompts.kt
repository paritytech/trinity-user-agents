package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class PermissionPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<ProductPermissionContext>() {
    override suspend fun open(prompt: ProductPermissionContext) = productsRouter.openPermissionPrompt(prompt.id)

    override suspend fun close(prompt: ProductPermissionContext) = productsRouter.closePermissionPrompt(prompt.id)
}
