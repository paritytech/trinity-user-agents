package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.notification.success
import io.paritytech.polkadotapp.common.presentation.resources.ContextManager
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.findInCauseChain
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReport
import io.paritytech.polkadotapp.common.utils.progressStallReport.launchWithDiagnostics
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_sso_impl.SsoRouter
import io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest.PairRequestInteractor
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import uniffi.truapi.PairHostOutcome
import uniffi.truapi.PairHostReview
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

@HiltViewModel
class PairRequestViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val router: SsoRouter,
    private val interactor: PairRequestInteractor,
    private val appNotifier: AppNotifier,
    private val contextManager: ContextManager,
) : BaseViewModel(), PairRequestContract {
    private val payload: PairRequestPayload = savedStateHandle.getPayload()

    override val stalenessReport = StalenessReport(this)

    private val phase = MutableStateFlow<Phase>(Phase.Reading)

    override val state: StateFlow<LoadingState<PairRequestUiState>> = phase
        .map { it.toUiState() }
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    init {
        launchWithDiagnostics(stalenessReport) {
            interactor.pair(payload.deeplink, ::awaitApproval)
                .onSuccess(::onPairingEnded)
                .onFailure(::onPairingFailed)
        }
    }

    override fun onApproveClicked() {
        val confirm = phase.value as? Phase.Confirm ?: return

        phase.value = Phase.Connecting(confirm.review)
        confirm.approval.complete(Unit)
    }

    // Closing the sheet before approving cancels the pairing, and the core says nothing to the other host
    override fun onRejectClicked() {
        router.back()
    }

    private suspend fun awaitApproval(review: PairHostReview): Boolean {
        val approval = CompletableDeferred<Unit>()
        phase.value = Phase.Confirm(review, approval)
        approval.await()

        return true
    }

    private fun onPairingEnded(outcome: PairHostOutcome) {
        if (outcome !is PairHostOutcome.Declined) {
            appNotifier.success(contextManager.applicationContext.getString(RCommon.string.device_connected_notification))
        }
        router.back()
    }

    private fun onPairingFailed(failure: Throwable) {
        val limitException = failure.findInCauseChain<NoFreeStmtStoreSlotsException>()

        phase.value = if (limitException != null) {
            Phase.LimitReached(limitException.totalSlots)
        } else {
            Phase.Failed(failure)
        }
    }

    private fun Phase.toUiState(): LoadingState<PairRequestUiState> = when (this) {
        Phase.Reading -> LoadingState.Loading
        is Phase.Confirm -> LoadingState.Loaded(PairRequestUiState.Confirmation(review.toDeviceUiModel()))
        is Phase.Connecting -> LoadingState.Loaded(PairRequestUiState.Connecting(review.toDeviceUiModel()))
        is Phase.LimitReached -> LoadingState.Loaded(PairRequestUiState.LimitReached(totalSlots))
        is Phase.Failed -> LoadingState.Error(failure)
    }

    private fun PairHostReview.toDeviceUiModel(): PairRequestDeviceUiModel {
        return PairRequestDeviceUiModel(
            name = metadata.hostName.orEmpty(),
            hostVersion = metadata.hostVersion,
            platformType = metadata.platformType,
        )
    }

    private sealed interface Phase {
        data object Reading : Phase
        class Confirm(val review: PairHostReview, val approval: CompletableDeferred<Unit>) : Phase
        class Connecting(val review: PairHostReview) : Phase
        class LimitReached(val totalSlots: Int) : Phase
        class Failed(val failure: Throwable) : Phase
    }
}
