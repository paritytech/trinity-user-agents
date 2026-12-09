package io.paritytech.polkadotapp.feature_products_impl.presentation.contentConfirm

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.flowOf
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.ContentConfirmationContextHolder
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmation
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIConfirmationContext
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.RequesterIcon
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.SigningContent
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.TransactionSignContract
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.TransactionSignUiState
import io.paritytech.polkadotapp.feature_products_impl.presentation.signTransaction.toUi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import javax.inject.Inject

/**
 * The signing sheet for a confirmation the core rendered in full. It shows what the confirmation carries and
 * answers the core.
 */
@HiltViewModel
class ContentConfirmationViewModel @Inject constructor(
    private val router: ProductsRouter,
    private val context: TrUAPIConfirmationContext<TrUAPIConfirmation.Content>,
    private val holder: ContentConfirmationContextHolder,
) : BaseViewModel(), TransactionSignContract {
    private val deciding = MutableStateFlow(false)
    private val showingDetails = MutableStateFlow(false)

    override val state: StateFlow<LoadingState<TransactionSignUiState>> =
        combine(deciding, showingDetails) { isDeciding, isShowingDetails ->
            context.confirmation.toUiState(isDeciding, isShowingDetails)
        }
            .withLoading("ContentConfirmation")
            .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    /** The request's answer. The core gives it too, by withdrawing the request, so the sheet closes on it. */
    val answered = flowOf { context.await() }

    override fun onApproveClicked() = decide { context.approve() }

    override fun onRejectClicked() = decide { context.reject() }

    override fun onDetailsClicked() {
        showingDetails.value = true
    }

    override fun onBackFromDetailsClicked() {
        showingDetails.value = false
    }

    fun close() = router.closeContentConfirmation()

    private fun decide(answer: () -> Unit) = launchUnit {
        if (deciding.value) return@launchUnit
        deciding.value = true
        answer()
        close()
    }

    override fun onCleared() {
        // The core is still blocked if the sheet went away without an answer, so a dismissal is a refusal.
        context.reject()
        holder.clear(context)
        super.onCleared()
    }
}

private fun TrUAPIConfirmation.Content.toUiState(deciding: Boolean, showingDetails: Boolean) = TransactionSignUiState(
    requesterName = requesterName,
    requesterIcon = requesterIcon?.let(RequesterIcon::Bulletin),
    content = SigningContent.Transaction(callName = callName, detailsJson = detailsJson),
    signingAccount = account.toUi(),
    signing = deciding,
    showingDetails = showingDetails,
)
