package io.paritytech.polkadotapp.feature_products_impl.model.signing

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import javax.inject.Inject
import javax.inject.Singleton

/** The signing sheet, shared by every caller that asks the user to sign. */
@Singleton
class SigningPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<SigningContext>() {
    override suspend fun open(prompt: SigningContext) = productsRouter.openSignTransaction()
}
