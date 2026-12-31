package io.paritytech.polkadotapp.feature_settings_impl.presentation.deviceDetails

import androidx.lifecycle.SavedStateHandle
import dagger.hilt.android.lifecycle.HiltViewModel
import io.paritytech.polkadotapp.common.presentation.formatters.time.TimeFormatter
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.common.presentation.notification.AppNotifier
import io.paritytech.polkadotapp.common.presentation.notification.error
import io.paritytech.polkadotapp.common.presentation.screens.BaseViewModel
import io.paritytech.polkadotapp.common.utils.launchUnit
import io.paritytech.polkadotapp.common.utils.takeWhileInclusive
import io.paritytech.polkadotapp.common.utils.withLoading
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.deviceDetails.DeviceDetailsInteractor
import io.paritytech.polkadotapp.feature_settings_impl.presentation.deviceDetails.models.DeviceDetailsUiState
import io.paritytech.polkadotapp.feature_sso_api.presentation.formatHostVersionLabel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.stateIn
import uniffi.truapi.PairedHost
import javax.inject.Inject
import kotlin.time.Duration.Companion.seconds
import io.paritytech.polkadotapp.common.R as RCommon

@HiltViewModel
class DeviceDetailsViewModel @Inject constructor(
    savedStateHandle: SavedStateHandle,
    private val interactor: DeviceDetailsInteractor,
    private val router: SettingsRouter,
    private val appNotifier: AppNotifier,
    private val timeFormatter: TimeFormatter,
) : BaseViewModel(), DeviceDetailsContract {
    private val payload: DeviceDetailsPayload = savedStateHandle.getPayload()

    private val removal = MutableStateFlow(Removal.Idle)

    private val device = interactor.observeDevice(payload.deviceId)
        .takeWhileInclusive { it != null }
        .onEach { if (it == null && removal.value != Removal.Removing) onRemoved() }
        .stateIn(this, SharingStarted.Eagerly, null)

    override val state: StateFlow<LoadingState<DeviceDetailsUiState>> = combine(
        device.filterNotNull(),
        removal,
    ) { host, removal -> host.toUiState(removal) }
        .withLoading("DeviceDetails")
        .stateIn(this, SharingStarted.Eagerly, LoadingState.Loading)

    override fun onBackClick() {
        router.back()
    }

    override fun onRemoveDeviceClick() {
        removal.compareAndSet(Removal.Idle, Removal.Confirming)
    }

    override fun onCancelRemoveClick() {
        removal.compareAndSet(Removal.Confirming, Removal.Idle)
    }

    override fun onConfirmRemoveClick() {
        val selected = device.value ?: return
        if (!removal.compareAndSet(Removal.Confirming, Removal.Removing)) return

        launchUnit {
            val result = interactor.removeDevice(selected)
            if (result.isSuccess || device.value == null) {
                onRemoved()
            } else {
                removal.value = Removal.Idle
                appNotifier.error(RCommon.string.generic_error_notification)
            }
        }
    }

    private suspend fun onRemoved() {
        if (removal.value == Removal.Removed) return
        removal.value = Removal.Removed
        router.closeDeviceDetails()
    }

    private fun PairedHost.toUiState(removal: Removal): DeviceDetailsUiState {
        val deviceLabel = metadata.platformType
        val name = metadata.hostName.orEmpty()
        val hostLabel = metadata.hostVersion?.let { "$name ${formatHostVersionLabel(it)}" } ?: name
        val addedLabel = timeFormatter.formatChatDateSeparator(
            pairedAt.toLong().seconds.inWholeMilliseconds,
            relativeTo = System.currentTimeMillis()
        )

        return DeviceDetailsUiState(
            deviceLabel = deviceLabel,
            hostLabel = hostLabel,
            addedLabel = addedLabel,
            isRemoving = removal == Removal.Removing,
            isRemoveConfirmationVisible = removal == Removal.Confirming || removal == Removal.Removing,
        )
    }

    private enum class Removal { Idle, Confirming, Removing, Removed }
}
