package io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest

import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompt
import io.paritytech.polkadotapp.common.domain.prompt.HostPrompts
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import uniffi.truapi.ProductId
import javax.inject.Inject
import javax.inject.Singleton

sealed interface PaymentRequestStep {
    data object Confirm : PaymentRequestStep

    data object PrivacyWarning : PaymentRequestStep
}

class PaymentRequestContext(
    val productId: ProductId,
    val amount: Balance,
    val steps: List<PaymentRequestStep>,
) : HostPrompt<PaymentRequestContext.Decision>(dismissed = Decision.Rejected) {
    sealed interface Decision {
        data object Approved : Decision
        data object Rejected : Decision
    }
}

@Singleton
class PaymentRequestPrompts @Inject constructor(
    private val productsRouter: ProductsRouter,
) : HostPrompts<PaymentRequestContext>() {
    override suspend fun open(prompt: PaymentRequestContext) = productsRouter.openPaymentRequestPrompt()
}
