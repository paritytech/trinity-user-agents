package io.paritytech.polkadotapp.feature_settings_impl.presentation.deviceDetails

import androidx.lifecycle.SavedStateHandle
import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.loading.LoadingState
import io.paritytech.polkadotapp.feature_settings_impl.SettingsRouter
import io.paritytech.polkadotapp.feature_settings_impl.domain.deviceDetails.DeviceDetailsInteractor
import io.paritytech.polkadotapp.feature_settings_impl.presentation.deviceDetails.models.DeviceDetailsUiState
import io.paritytech.polkadotapp.feature_sso_api.domain.deviceId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

@OptIn(ExperimentalCoroutinesApi::class)
class DeviceDetailsViewModelTest {
    private val router = mockk<SettingsRouter>(relaxed = true)
    private val interactor = mockk<DeviceDetailsInteractor>()
    private val device = PairedHost(
        pairingId = 1L,
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
        pairedAt = 1uL,
    )
    private val current = MutableStateFlow<PairedHost?>(device)

    @Before
    fun setUp() {
        Dispatchers.setMain(UnconfinedTestDispatcher())
        every { interactor.observeDevice(device.deviceId) } returns current
    }

    @After
    fun tearDown() = Dispatchers.resetMain()

    @Test
    fun `a disconnect while confirming closes details and never removes a later pairing`() = runTest {
        coEvery { interactor.removeDevice(any()) } returns Result.success(Unit)
        val details = details()
        details.onRemoveDeviceClick()
        val confirming = DeviceDetailsUiState(
            deviceLabel = null,
            hostLabel = "Polkadot Desktop",
            addedLabel = "Today",
            isRemoveConfirmationVisible = true,
        )
        assertEquals(LoadingState.Loaded(confirming), details.state.value)

        current.value = null
        details.onConfirmRemoveClick()
        current.value = device.copy(pairingId = 2L)

        coVerify(exactly = 0) { interactor.removeDevice(any()) }
        verify(exactly = 0) { router.back() }
        coVerify(exactly = 1) { router.closeDeviceDetails() }
    }

    @Test
    fun `the core reporting our removal closes only device details`() = runTest {
        coEvery { interactor.removeDevice(device) } coAnswers {
            current.value = null
            Result.success(Unit)
        }
        val details = details()
        details.onRemoveDeviceClick()
        details.onConfirmRemoveClick()

        coVerify(exactly = 1) { interactor.removeDevice(device) }
        verify(exactly = 0) { router.back() }
        coVerify(exactly = 1) { router.closeDeviceDetails() }
    }

    private fun details() = DeviceDetailsViewModel(
        savedStateHandle = SavedStateHandle(mapOf(DeviceDetailsPayload::class.java.name to DeviceDetailsPayload(device.deviceId))),
        interactor = interactor,
        router = router,
        appNotifier = mockk(),
        timeFormatter = mockk {
            every { formatChatDateSeparator(any(), any()) } returns "Today"
        },
    )
}
