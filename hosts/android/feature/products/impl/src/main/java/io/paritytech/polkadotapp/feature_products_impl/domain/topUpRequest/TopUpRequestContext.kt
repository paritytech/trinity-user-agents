package io.paritytech.polkadotapp.feature_products_impl.domain.topUpRequest

import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

/**
 * RFC-0006 top-ups claim silently — the prompt is shown only to acknowledge a problem (a failed
 * claim or a Coins amount mismatch). [acknowledgement] is what that prompt displays; the user can
 * only dismiss it.
 */
class TopUpRequestContext(
    val acknowledgement: TopUpAcknowledgement,
) : HostPrompt<Unit>(dismissed = Unit)

/** What the top-up acknowledgement prompt displays. */
sealed interface TopUpAcknowledgement {
    val productId: ProductId

    /** Nothing was claimed, and nothing more will be tried. */
    data class Failure(override val productId: ProductId) : TopUpAcknowledgement

    /** The claim succeeded but [credited] funds were accepted instead of the [requested] amount. */
    data class PartialPayment(
        override val productId: ProductId,
        val requested: Balance,
        val credited: Balance,
    ) : TopUpAcknowledgement
}

@Singleton
class TopUpRequestPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<TopUpRequestContext>() {
    override suspend fun open(prompt: TopUpRequestContext) = productsRouter.openTopUpRequestPrompt()
}
