package io.paritytech.polkadotapp.feature_products_impl.presentation.truapiConfirm

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.inBackground
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContext
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContextHolder
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

@HiltViewModel
class TrUAPIConfirmationViewModel @Inject constructor(
    private val router: ProductsRouter,
    private val context: TrUAPIConfirmationContext<TrUAPIConfirmation.Prompt>,
    private val holder: TrUAPIConfirmationContextHolder,
    private val resolveProduct: ResolveProductUseCase,
) : BaseViewModel(), TrUAPIConfirmationContract {
    private var deciding = false

    override val state: StateFlow<LoadingState<TrUAPIConfirmationUiState>> = run {
        val confirmation = context.confirmation
        val initial = confirmation.toUiState()
        flow<LoadingState<TrUAPIConfirmationUiState>> {
            // Show the core-supplied requester immediately; manifest branding is optional.
            if (confirmation is TrUAPIConfirmation.ServicePersonhoodProof) {
                val name = resolveProduct.resolve(initial.productId).getOrNull()?.product?.name
                if (!name.isNullOrBlank() && name != initial.productId.value) {
                    emit(LoadingState.Loaded(initial.copy(requesterName = name)))
                }
            }
        }
            .inBackground()
            .stateIn(this, SharingStarted.Eagerly, LoadingState.Loaded(initial))
    }

    /** The request's answer. The core gives it too, by withdrawing the request, so the sheet closes on it. */
    val answered = flowOf { context.await() }

    override fun onApproveClicked() = decide { context.approve() }

    override fun onRejectClicked() = decide { context.reject() }

    private fun decide(answer: () -> Unit) = launchUnit {
        if (deciding) return@launchUnit
        deciding = true
        answer()
        close()
    }

    fun close() = router.closeTrUAPIConfirmation()

    override fun onCleared() {
        // The core is still blocked if the sheet went away without an answer,
        // so a dismissal has to resolve as a refusal.
        context.reject()
        holder.clear(context)
        super.onCleared()
    }
}
