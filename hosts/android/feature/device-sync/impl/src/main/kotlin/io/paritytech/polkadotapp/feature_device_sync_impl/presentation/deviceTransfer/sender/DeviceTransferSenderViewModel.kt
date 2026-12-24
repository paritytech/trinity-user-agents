package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.notification.error
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferSenderPayload
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.sender.DeviceTransferSenderInteractor
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderStep
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.sender.models.DeviceTransferSenderUiState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.scan
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

@HiltViewModel
class DeviceTransferSenderViewModel @Inject constructor(
    private val interactor: DeviceTransferSenderInteractor,
    private val router: DeviceTransferRouter,
    private val appNotifier: AppNotifier,
    savedStateHandle: SavedStateHandle,
) : BaseViewModel(), DeviceTransferSenderContract {
    private val payload: DeviceTransferSenderPayload = savedStateHandle.getPayload()
    private val newPhone = DeviceTransferPhoneModel(model = payload.deviceModel, operatingSystem = payload.operatingSystem)
    private val isCancelConfirmationRequested = MutableStateFlow(false)

    private val step: StateFlow<DeviceTransferSenderStep> = interactor.observeTransferState()
        .scan<DeviceTransferState, DeviceTransferSenderStep>(DeviceTransferSenderStep.Connecting) { previous, transferState ->
            transferState.toStep(previous)
        }
        .stateIn(this, SharingStarted.Eagerly, DeviceTransferSenderStep.Connecting)

    override val state: StateFlow<DeviceTransferSenderUiState> = combine(
        step,
        isCancelConfirmationRequested,
    ) { step, isCancelConfirmationRequested ->
        DeviceTransferSenderUiState(
            step = step,
            newPhone = newPhone,
            isCancelConfirmationVisible = isCancelConfirmationRequested && step.isTransferring(),
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        DeviceTransferSenderUiState(
            step = DeviceTransferSenderStep.Connecting,
            newPhone = newPhone,
            isCancelConfirmationVisible = false,
        ),
    )

    init {
        launch {
            interactor.observeTransferState().collect { transferState -> closeWhenTransferEnds(transferState) }
        }
    }

    override fun onCancelClick() {
        if (step.value.isTransferring()) {
            isCancelConfirmationRequested.value = true
        } else {
            interactor.cancelTransfer()
        }
    }

    override fun onCancelTransferConfirmed() {
        isCancelConfirmationRequested.value = false
        if (step.value.isTransferring()) interactor.cancelTransfer()
    }

    override fun onCancelConfirmationDismissed() {
        isCancelConfirmationRequested.value = false
    }

    override fun onBackToChatsClick() {
        router.openMain()
    }

    override fun onBackClick() {
        when (step.value) {
            DeviceTransferSenderStep.Connecting,
            is DeviceTransferSenderStep.SendingData,
            DeviceTransferSenderStep.SendingFiles,
            is DeviceTransferSenderStep.Reconnecting -> onCancelClick()

            DeviceTransferSenderStep.Finishing -> Unit
            DeviceTransferSenderStep.CancelledOnNewPhone -> router.openMain()
        }
    }

    private fun closeWhenTransferEnds(transferState: DeviceTransferState) {
        when (transferState) {
            DeviceTransferState.Idle -> router.openMain()

            is DeviceTransferState.Failed -> when (transferState.reason) {
                DeviceTransferFailure.CANCELLED_BY_PEER -> Unit
                DeviceTransferFailure.CANCELLED -> router.openMain()
                else -> {
                    appNotifier.error(RCommon.string.device_transfer_sender_failed)
                    router.openMain()
                }
            }

            else -> Unit
        }
    }

    private fun DeviceTransferState.toStep(previous: DeviceTransferSenderStep): DeviceTransferSenderStep = when (this) {
        DeviceTransferState.Idle,
        DeviceTransferState.WaitingForSender,
        DeviceTransferState.Connecting,
        DeviceTransferState.Transferring -> DeviceTransferSenderStep.Connecting

        is DeviceTransferState.Syncing -> if (appliedChanges < totalChanges) {
            DeviceTransferSenderStep.SendingData(appliedChanges.toFloat() / totalChanges)
        } else {
            DeviceTransferSenderStep.SendingFiles
        }

        is DeviceTransferState.Files -> DeviceTransferSenderStep.SendingFiles
        DeviceTransferState.Reconnecting -> DeviceTransferSenderStep.Reconnecting(previous.lastDataFraction())
        DeviceTransferState.Finalizing,
        DeviceTransferState.Completed -> DeviceTransferSenderStep.Finishing

        is DeviceTransferState.Failed -> if (reason == DeviceTransferFailure.CANCELLED_BY_PEER) {
            DeviceTransferSenderStep.CancelledOnNewPhone
        } else {
            DeviceTransferSenderStep.Finishing
        }
    }

    private fun DeviceTransferSenderStep.lastDataFraction(): Float? = when (this) {
        is DeviceTransferSenderStep.SendingData -> fraction
        is DeviceTransferSenderStep.Reconnecting -> lastDataFraction
        DeviceTransferSenderStep.SendingFiles -> null
        DeviceTransferSenderStep.Connecting,
        DeviceTransferSenderStep.Finishing,
        DeviceTransferSenderStep.CancelledOnNewPhone -> 0f
    }

    private fun DeviceTransferSenderStep.isTransferring(): Boolean = when (this) {
        is DeviceTransferSenderStep.SendingData,
        DeviceTransferSenderStep.SendingFiles,
        is DeviceTransferSenderStep.Reconnecting -> true

        DeviceTransferSenderStep.Connecting,
        DeviceTransferSenderStep.Finishing,
        DeviceTransferSenderStep.CancelledOnNewPhone -> false
    }
}
