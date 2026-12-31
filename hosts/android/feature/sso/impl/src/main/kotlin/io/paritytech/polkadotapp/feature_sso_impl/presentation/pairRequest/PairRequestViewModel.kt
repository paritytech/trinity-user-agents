package io.paritytech.polkadotapp.feature_sso_impl.presentation.pairRequest

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.loading.dataOrNull
import io.paritytech.polkadotapp.common.presentation.notification.AppNotification
import io.paritytech.polkadotapp.common.presentation.notification.AppNotificationText
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.findInCauseChain
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReport
import io.paritytech.polkadotapp.common.utils.progressStallReport.launchWithDiagnostics
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_chain_resources_api.domain.slotAllocator.NoFreeStmtStoreSlotsException
import io.paritytech.polkadotapp.feature_sso_impl.SsoRouter
import io.paritytech.polkadotapp.feature_sso_impl.domain.pairRequest.PairRequestInteractor
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.job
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
) : BaseViewModel(), PairRequestContract {
    private val payload: PairRequestPayload = savedStateHandle.getPayload()

    override val stalenessReport = StalenessReport(this)

    private val approval = CompletableDeferred<Unit>(coroutineContext.job)

    override val state: StateFlow<LoadingState<PairRequestUiState>> = channelFlow<Result<PairRequestUiState>> {
        launchWithDiagnostics(stalenessReport) {
            interactor.pair(payload.deeplink) { review ->
                val device = review.toDeviceUiModel()
                send(Result.success(PairRequestUiState.Confirmation(device)))
                approval.await()
                send(Result.success(PairRequestUiState.Connecting(device)))
                true
            }
                .onSuccess(::onPairingEnded)
                .onFailure { send(it.toUiState()) }
        }
    }
        .withLoading("PairRequest")
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    override fun onApproveClicked() {
        if (state.value.dataOrNull is PairRequestUiState.Confirmation) approval.complete(Unit)
    }

    override fun onRejectClicked() {
        router.back()
    }

    private fun onPairingEnded(outcome: PairHostOutcome) {
        if (outcome !is PairHostOutcome.Declined) {
            appNotifier.notify(AppNotification.Success(AppNotificationText.Resource(RCommon.string.device_connected_notification)))
        }
        router.back()
    }

    private fun Throwable.toUiState(): Result<PairRequestUiState> {
        val limit = findInCauseChain<NoFreeStmtStoreSlotsException>() ?: return Result.failure(this)

        return Result.success(PairRequestUiState.LimitReached(limit.totalSlots))
    }

    private fun PairHostReview.toDeviceUiModel(): PairRequestDeviceUiModel {
        return PairRequestDeviceUiModel(
            name = metadata.hostName.orEmpty(),
            hostVersion = metadata.hostVersion,
            platformType = metadata.platformType,
        )
    }
}
