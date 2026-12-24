package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.notification.error
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequest
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRequestPayload
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferSenderPayload
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.request.DeviceTransferRequestInteractor
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.receiver.models.DeviceTransferPhoneModel
import io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.request.models.DeviceTransferRequestUiState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.dropWhile
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.launch
import javax.inject.Inject
import io.paritytech.polkadotapp.common.R as RCommon

@HiltViewModel
class DeviceTransferRequestViewModel @Inject constructor(
    private val interactor: DeviceTransferRequestInteractor,
    private val router: DeviceTransferRouter,
    private val appNotifier: AppNotifier,
    savedStateHandle: SavedStateHandle,
) : BaseViewModel(), DeviceTransferRequestContract {
    private val payload: DeviceTransferRequestPayload = savedStateHandle.getPayload()
    private val request = DeviceTransferRequest(
        requestId = payload.requestId,
        deviceModel = payload.deviceModel,
        operatingSystem = payload.operatingSystem,
        createdAt = payload.createdAt,
    )
    private val newPhone = DeviceTransferPhoneModel(model = payload.deviceModel, operatingSystem = payload.operatingSystem)
    private val isPendingPaymentsWarningVisible = MutableStateFlow(false)
    private var isAnswered = false

    override val state: StateFlow<DeviceTransferRequestUiState> = isPendingPaymentsWarningVisible
        .map { isWarningVisible -> DeviceTransferRequestUiState(newPhone = newPhone, isPendingPaymentsWarningVisible = isWarningVisible) }
        .stateIn(this, SharingStarted.Eagerly, DeviceTransferRequestUiState(newPhone = newPhone, isPendingPaymentsWarningVisible = false))

    init {
        launch { closeWhenWithdrawn() }
    }

    override fun onTransferClick() {
        launch {
            if (interactor.shouldWarnAboutPendingPayments()) {
                isPendingPaymentsWarningVisible.value = true
            } else {
                confirm()
            }
        }
    }

    override fun onTransferAnywayClick() {
        confirm()
    }

    override fun onDeclineClick() {
        isAnswered = true
        interactor.decline(request)
        router.back()
    }

    override fun onPendingPaymentsWarningDismissed() {
        isPendingPaymentsWarningVisible.value = false
    }

    private fun confirm() {
        isAnswered = true
        interactor.confirm(request)
        router.openDeviceTransferSender(
            DeviceTransferSenderPayload(deviceModel = request.deviceModel, operatingSystem = request.operatingSystem),
        )
    }

    private suspend fun closeWhenWithdrawn() {
        interactor.observePendingRequest()
            .map { it?.requestId == request.requestId }
            .dropWhile { isOffered -> !isOffered }
            .first { isOffered -> !isOffered }

        if (!isAnswered) {
            appNotifier.error(RCommon.string.device_transfer_request_withdrawn)
            router.back()
        }
    }
}
