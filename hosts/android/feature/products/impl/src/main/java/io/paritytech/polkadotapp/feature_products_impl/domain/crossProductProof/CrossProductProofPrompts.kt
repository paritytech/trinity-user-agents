package io.paritytech.polkadotapp.feature_products_impl.domain.crossProductProof

import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class CrossProductProofPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<CrossProductProofContext>() {
    override suspend fun open(prompt: CrossProductProofContext) = productsRouter.openCrossProductProofPrompt()
}
