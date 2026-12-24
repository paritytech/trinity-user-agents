package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationState
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationStateProvider
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import kotlin.time.Instant
import uniffi.truapi.InstallationStatus as CoreInstallationStatus

class CoreInstallationStatusProviderTest {
    private val otherPhone = ActiveInstallation(
        installationId = ByteArray(32) { 2 }.toDataByteArray(),
        deviceModel = "Pixel 10a",
        operatingSystem = "Android 16",
        activatedAt = Instant.fromEpochMilliseconds(1_700_000_000_000),
    )

    private val state = MutableStateFlow(ActiveInstallationState.THIS_INSTALLATION)
    private val status = MutableStateFlow<InstallationStatus>(InstallationStatus.Active)
    private val provider = CoreInstallationStatusProvider(
        stateProvider = { mockk<ActiveInstallationStateProvider> { every { observeState() } returns state } },
        installationManager = { mockk<ActiveInstallationManager> { every { status } returns this@CoreInstallationStatusProviderTest.status } },
    )

    // Purse calls would wait for the network on every launch if the core were told to wait for the record again.
    @Test
    fun `reports the active phone as active`() = runTest {
        assertEquals(CoreInstallationStatus.Active, provider.awaitCurrent())
    }

    @Test
    fun `reports an unknown status until the record is read`() = runTest {
        status.value = InstallationStatus.Unknown
        state.value = ActiveInstallationState.UNKNOWN

        assertEquals(CoreInstallationStatus.Unknown, provider.awaitCurrent())
    }

    @Test
    fun `reports a phone that hands its data over although its record still names it`() = runTest {
        state.value = ActiveInstallationState.HANDING_OVER_TO_ANOTHER_INSTALLATION

        assertEquals(CoreInstallationStatus.HandingOver, provider.awaitCurrent())
    }

    @Test
    fun `reports the record of the other phone when that phone is active`() = runTest {
        withOtherPhoneActive(InstallationStatus.Inactive(otherPhone))

        val reported = (provider.awaitCurrent() as CoreInstallationStatus.Inactive).active!!

        assertArrayEquals(otherPhone.installationId.value, reported.installationId)
        assertEquals("Pixel 10a", reported.deviceModel)
        assertEquals("Android 16", reported.operatingSystem)
        assertEquals(1_700_000_000_000uL, reported.activatedAt)
    }

    // The other phone can receive NFTs here too, so the core must scan again afterwards.
    @Test
    fun `reports an unreadable record as another active phone`() = runTest {
        withOtherPhoneActive(InstallationStatus.Unreadable)

        assertEquals(CoreInstallationStatus.Inactive(active = null), provider.awaitCurrent())
    }

    // The state is derived from the status, so it changes a moment later.
    @Test
    fun `does not report an inactive phone while its state lags behind`() = runTest {
        withOtherPhoneActive(InstallationStatus.Inactive(otherPhone))
        val reported = collectStatuses()

        status.value = InstallationStatus.Active
        runCurrent()
        state.value = ActiveInstallationState.THIS_INSTALLATION
        runCurrent()

        assertEquals(listOf("Inactive", "Active"), reported.map { it::class.simpleName })
    }

    private fun withOtherPhoneActive(newStatus: InstallationStatus) {
        status.value = newStatus
        state.value = ActiveInstallationState.NOT_THIS_INSTALLATION
    }

    private fun TestScope.collectStatuses(): List<CoreInstallationStatus> {
        val reported = mutableListOf<CoreInstallationStatus>()
        backgroundScope.launch { provider.observe().toList(reported) }
        runCurrent()
        return reported
    }
}
