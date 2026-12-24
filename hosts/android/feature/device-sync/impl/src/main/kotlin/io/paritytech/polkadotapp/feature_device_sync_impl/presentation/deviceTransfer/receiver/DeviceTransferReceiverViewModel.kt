package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver

import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReport
import io.paritytech.polkadotapp.common.utils.progressStallReport.launchWithDiagnostics
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.receiver.DeviceTransferReceiverInteractor
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferActivationState
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferProgressModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverSheet
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverStep
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferReceiverUiState
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.scan
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.transformLatest
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds

@HiltViewModel
class DeviceTransferReceiverViewModel @Inject constructor(
    private val interactor: DeviceTransferReceiverInteractor,
    private val router: DeviceTransferRouter,
) : BaseViewModel(), DeviceTransferReceiverContract {
    private companion object {
        val OLD_PHONE_ANSWER_DELAY = 5.seconds
    }

    override val stalenessReport = StalenessReport(this)

    private val sheet = MutableStateFlow<DeviceTransferReceiverSheet?>(null)
    private val activation = MutableStateFlow(DeviceTransferActivationState.IDLE)

    private val step: StateFlow<DeviceTransferReceiverStep> = interactor.observeTransferState()
        .scan<DeviceTransferState, DeviceTransferReceiverStep>(DeviceTransferReceiverStep.Start) { previous, transferState ->
            transferState.toStep(previous)
        }
        .stateIn(this, SharingStarted.Eagerly, DeviceTransferReceiverStep.Start)

    @OptIn(ExperimentalCoroutinesApi::class)
    private val isOldPhoneSilent = step
        .map { it == DeviceTransferReceiverStep.Waiting }
        .distinctUntilChanged()
        .transformLatest { isWaiting ->
            emit(false)
            if (isWaiting) {
                delay(OLD_PHONE_ANSWER_DELAY)
                emit(true)
            }
        }

    override val state: StateFlow<DeviceTransferReceiverUiState> = combine(
        step,
        interactor.observeInstallationStatus(),
        isOldPhoneSilent,
        sheet,
        activation,
    ) { transferStep, installationStatus, isOldPhoneSilent, sheet, activation ->
        val step = transferStep.withInstallationStatus(installationStatus)
        val oldPhone = (installationStatus as? InstallationStatus.Inactive)?.activeInstallation

        DeviceTransferReceiverUiState(
            step = step,
            oldPhone = oldPhone?.let { DeviceTransferPhoneModel(model = it.deviceModel, operatingSystem = it.operatingSystem) },
            offersActivation = step.offersActivation() || (step == DeviceTransferReceiverStep.Waiting && isOldPhoneSilent),
            sheet = sheet,
            activation = activation,
        )
    }.stateIn(
        this,
        SharingStarted.Eagerly,
        DeviceTransferReceiverUiState(
            step = DeviceTransferReceiverStep.Start,
            oldPhone = null,
            offersActivation = false,
            sheet = null,
            activation = DeviceTransferActivationState.IDLE,
        ),
    )

    override fun onTransferClick() {
        interactor.startTransfer()
    }

    override fun onCancelClick() {
        if (state.value.step.isTransferring()) {
            sheet.value = DeviceTransferReceiverSheet.CANCEL_TRANSFER
        } else {
            interactor.cancelTransfer()
        }
    }

    override fun onCancelTransferConfirmed() {
        sheet.value = null
        if (state.value.step.isTransferring()) interactor.cancelTransfer()
    }

    override fun onNoAccessClick() {
        sheet.value = DeviceTransferReceiverSheet.ACTIVATE_WITHOUT_TRANSFER
    }

    override fun onMakeThisPhoneActiveClick() {
        sheet.value = DeviceTransferReceiverSheet.ACTIVATE_WITH_UNKNOWN_ACTIVE_PHONE
    }

    override fun onActivationConfirmed() {
        if (activation.value == DeviceTransferActivationState.IN_PROGRESS || !state.value.offersActivation) return

        activation.value = DeviceTransferActivationState.IN_PROGRESS
        launchWithDiagnostics(stalenessReport) {
            interactor.activateWithoutTransfer()
                .logFailure("Device transfer: activation without a transfer failed")
                .onSuccess { router.openMain() }
                .onFailure {
                    sheet.value = null
                    activation.value = DeviceTransferActivationState.FAILED
                }
        }
    }

    override fun onSheetDismissed() {
        if (activation.value != DeviceTransferActivationState.IN_PROGRESS) sheet.value = null
    }

    override fun onActivationErrorDismissed() {
        activation.value = DeviceTransferActivationState.IDLE
    }

    override fun onContinueClick() {
        router.openMain()
    }

    override fun onBackClick() {
        when (state.value.step) {
            DeviceTransferReceiverStep.Waiting,
            DeviceTransferReceiverStep.Connecting,
            is DeviceTransferReceiverStep.Transferring,
            is DeviceTransferReceiverStep.Reconnecting -> onCancelClick()

            else -> router.back()
        }
    }

    private fun DeviceTransferState.toStep(previous: DeviceTransferReceiverStep): DeviceTransferReceiverStep = when (this) {
        DeviceTransferState.Idle -> DeviceTransferReceiverStep.Start
        DeviceTransferState.WaitingForSender -> DeviceTransferReceiverStep.Waiting
        DeviceTransferState.Connecting,
        DeviceTransferState.Transferring -> DeviceTransferReceiverStep.Connecting

        DeviceTransferState.Reconnecting -> DeviceTransferReceiverStep.Reconnecting(previous.lastProgress())
        is DeviceTransferState.Syncing -> DeviceTransferReceiverStep.Transferring(
            DeviceTransferProgressModel.Data(fraction(appliedChanges.toLong(), totalChanges.toLong())),
        )

        is DeviceTransferState.Files -> DeviceTransferReceiverStep.Transferring(
            DeviceTransferProgressModel.Files(
                fraction = fraction(receivedBytes.inWholeBytes, totalBytes.inWholeBytes),
                received = receivedBytes,
                total = totalBytes,
            ),
        )

        DeviceTransferState.Finalizing -> DeviceTransferReceiverStep.Finishing
        DeviceTransferState.Completed -> DeviceTransferReceiverStep.Done
        is DeviceTransferState.Failed -> reason.toStep()
    }

    private fun DeviceTransferFailure.toStep(): DeviceTransferReceiverStep = when (this) {
        DeviceTransferFailure.CANCELLED -> DeviceTransferReceiverStep.Start
        DeviceTransferFailure.REJECTED -> DeviceTransferReceiverStep.Declined
        DeviceTransferFailure.CANCELLED_BY_PEER -> DeviceTransferReceiverStep.CancelledOnOldPhone
        DeviceTransferFailure.EXPIRED,
        DeviceTransferFailure.ABORTED,
        DeviceTransferFailure.TIMED_OUT,
        DeviceTransferFailure.FAILED -> DeviceTransferReceiverStep.Failed
    }

    private fun DeviceTransferReceiverStep.withInstallationStatus(status: InstallationStatus): DeviceTransferReceiverStep {
        val isReplacedAfterTransfer = this == DeviceTransferReceiverStep.Done && status != InstallationStatus.Active
        val step = if (isReplacedAfterTransfer) DeviceTransferReceiverStep.Start else this
        val isActivePhoneUnknown = step == DeviceTransferReceiverStep.Start && status == InstallationStatus.Unreadable
        return if (isActivePhoneUnknown) DeviceTransferReceiverStep.ActivePhoneUnknown else step
    }

    private fun DeviceTransferReceiverStep.lastProgress(): DeviceTransferProgressModel? = when (this) {
        is DeviceTransferReceiverStep.Transferring -> progress
        is DeviceTransferReceiverStep.Reconnecting -> lastProgress
        else -> null
    }

    private fun DeviceTransferReceiverStep.isTransferring(): Boolean {
        return this is DeviceTransferReceiverStep.Transferring || this is DeviceTransferReceiverStep.Reconnecting
    }

    private fun DeviceTransferReceiverStep.offersActivation(): Boolean {
        return this == DeviceTransferReceiverStep.ActivePhoneUnknown ||
            this == DeviceTransferReceiverStep.Declined ||
            this == DeviceTransferReceiverStep.CancelledOnOldPhone ||
            this == DeviceTransferReceiverStep.Failed
    }

    private fun fraction(part: Long, whole: Long): Float {
        return if (whole > 0) (part.toFloat() / whole).coerceAtMost(1f) else 1f
    }
}
