package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContext
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContextHolder
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class TrUAPIConfirmationViewModel @Inject constructor(
    private val router: ProductsRouter,
    private val context: TrUAPIConfirmationContext<TrUAPIConfirmation.Prompt>,
    private val holder: TrUAPIConfirmationContextHolder,
) : BaseViewModel(), TrUAPIConfirmationContract {
    private val deciding = MutableStateFlow(false)

    override val state: StateFlow<LoadingState<TrUAPIConfirmationUiState>> =
        deciding.map { context.confirmation.toUiState() }
            .withLoading("TrUAPIConfirmation")
            .inBackground()
            .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    /** The request's answer. The core gives it too, by withdrawing the request, so the sheet closes on it. */
    val answered = flowOf { context.awaitClosed() }

    override fun onApproveClicked() = decide { context.approve() }

    override fun onRejectClicked() = decide { context.reject() }

    private fun decide(answer: () -> Unit) = launchUnit {
        if (deciding.value) return@launchUnit
        deciding.value = true
        answer()
        close()
    }

    fun close() = router.closeTrUAPIConfirmation()

    override fun onCleared() {
        // The core is still blocked if the sheet went away without an answer,
        // so a dismissal has to end the request.
        context.dismiss()
        holder.clear(context)
        super.onCleared()
    }
}
