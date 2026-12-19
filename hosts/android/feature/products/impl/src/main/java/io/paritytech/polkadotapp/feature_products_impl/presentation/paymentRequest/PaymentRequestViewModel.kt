package io.paritytech.polkadotapp.feature_products_impl.presentation.paymentRequest

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.withAmount
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_products_impl.domain.paymentRequest.PaymentRequestContext
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import io.paritytech.polkadotapp.feature_tokens_api.di.DigitalDollarChainAssetProvider
import io.paritytech.polkadotapp.feature_tokens_api.domain.ChainAssetProvider
import io.paritytech.polkadotapp.feature_tokens_api.presentation.mapper.TokenAmountMapper
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class PaymentRequestViewModel @Inject constructor(
    private val router: ProductsRouter,
    private val context: PaymentRequestContext,
    @param:DigitalDollarChainAssetProvider private val chainAssetProvider: ChainAssetProvider,
    private val tokenAmountMapper: TokenAmountMapper,
) : BaseViewModel(), PaymentRequestContract {
    init {
        context.markShown()
    }

    override val state: StateFlow<LoadingState<PaymentRequestUiState>> = flowOf {
        PaymentRequestUiState(
            productId = context.productId,
            amount = tokenAmountMapper.mapFrom(chainAssetProvider.asset().withAmount(context.amount)),
            step = context.step,
        )
    }
        .withLoading("PaymentRequest")
        .inBackground()
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    /** The request's answer. A request that timed out or was withdrawn has one too, so the sheet closes on it. */
    val answered = flowOf { context.await() }

    override fun onApproveClicked() = launchUnit {
        context.answer(PaymentRequestContext.Decision.Approved)
        close()
    }

    override fun onRejectClicked() = launchUnit {
        context.dismiss()
        close()
    }

    fun close() = router.closePaymentRequestPrompt()

    override fun onCleared() {
        super.onCleared()
        context.dismiss()
    }
}
