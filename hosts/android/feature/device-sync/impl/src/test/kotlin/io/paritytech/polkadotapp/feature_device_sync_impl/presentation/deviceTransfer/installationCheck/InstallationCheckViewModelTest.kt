package io.paritytech.polkadotapp.feature_device_sync_impl.presentation.deviceTransfer.installationCheck

import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.presentation.DeviceTransferRouter
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.deviceTransfer.installationCheck.InstallationCheckInteractor
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.verify
import org.mockito.Mockito.verifyNoInteractions
import kotlin.time.Duration.Companion.hours

class InstallationCheckViewModelTest {
    private val activeInstallationManager: ActiveInstallationManager = mock(ActiveInstallationManager::class.java)
    private val router: DeviceTransferRouter = mock(DeviceTransferRouter::class.java)
    private val status = MutableStateFlow<InstallationStatus>(InstallationStatus.Unknown)

    private val mainDispatcher = StandardTestDispatcher()

    @Before
    fun setUp() {
        Dispatchers.setMain(mainDispatcher)
        whenever(activeInstallationManager.status).thenReturn(status)
    }

    @After
    fun tearDown() {
        Dispatchers.resetMain()
    }

    @Test
    fun `opens nothing while the status stays unknown and opens the main screen once this phone is active`() = runTest(mainDispatcher) {
        InstallationCheckViewModel(InstallationCheckInteractor(activeInstallationManager), router)

        advanceTimeBy(1.hours)
        verifyNothingOpened()

        withStatus(InstallationStatus.Active)
        advanceUntilIdle()

        verifyMainOpened()
    }

    private fun withStatus(newStatus: InstallationStatus) {
        status.value = newStatus
    }

    private fun verifyNothingOpened() {
        verifyNoInteractions(router)
    }

    private fun verifyMainOpened() {
        verify(router).openMain()
    }
}
