package io.paritytech.polkadotapp.feature_device_sync_impl.domain.activeInstallation

import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.domain.model.AeadKey
import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_coinage_api.data.installation.CoinageCurrentInstallationRepository
import io.paritytech.polkadotapp.feature_coinage_api.domain.model.CoinageInstallationId
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.ActiveInstallationRecordRepository
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.ActiveInstallationRecordsPage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.activeInstallation.InstallationStatusStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.device.DeviceInfo
import io.paritytech.polkadotapp.feature_device_sync_impl.data.device.DeviceInfoProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeed
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferSeedProvider
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.asFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.RETURNS_DEEP_STUBS
import org.mockito.Mockito.mock
import kotlin.time.Instant

class RealActiveInstallationManagerTest {
    private val ownInstallationId = ByteArray(32) { 1 }.toDataByteArray()
    private val otherInstallationId = ByteArray(32) { 2 }.toDataByteArray()

    private val recordRepository = FakeRecordRepository()
    private val preferences: Preferences = mock(Preferences::class.java, RETURNS_DEEP_STUBS)

    @Test
    fun `is active when the newest record is ours`() = runTest {
        withRecords(record(otherInstallationId, activatedAtMillis = 1_000), record(ownInstallationId, activatedAtMillis = 2_000))

        val manager = followWithManager()

        assertEquals(InstallationStatus.Active, manager.status.value)
    }

    // Without it, NFT purse calls would wait for the network on every launch.
    @Test
    fun `starts from the saved status before any record is read`() = runTest {
        whenever(preferences.getString("active_installation_status")).thenReturn("ACTIVE")

        assertEquals(InstallationStatus.Active, manager().status.value)
    }

    @Test
    fun `is inactive with the newest record when it belongs to another installation`() = runTest {
        val newest = record(otherInstallationId, activatedAtMillis = 2_000)
        withRecords(record(ownInstallationId, activatedAtMillis = 1_000), newest)

        val manager = followWithManager()

        assertEquals(InstallationStatus.Inactive(newest), manager.status.value)
    }

    @Test
    fun `is unreadable when the topic has only records it cannot open`() = runTest {
        withUnreadableRecordsOnly()

        val manager = followWithManager()

        assertEquals(InstallationStatus.Unreadable, manager.status.value)
    }

    @Test
    fun `publishes its own record again after a failed attempt when the topic is empty`() = runTest {
        withRecords()
        recordRepository.publishResults += Result.failure(IllegalStateException("statement store is down"))

        val manager = followWithManager()

        assertEquals(listOf(ownInstallationId, ownInstallationId), recordRepository.publishedInstallationIds)
        assertEquals(InstallationStatus.Active, manager.status.value)
    }

    @Test
    fun `does not publish its own record when the topic already has one`() = runTest {
        withRecords(record(otherInstallationId, activatedAtMillis = 1_000))

        followWithManager()

        assertEquals(emptyList<DataByteArray>(), recordRepository.publishedInstallationIds)
    }

    @Test
    fun `fails activation after 10 failed publishes even when the next one would succeed`() = runTest {
        withPublishFailures(count = 10)

        val result = with(StalenessReportCollector.NoOp) { manager().activateThisInstallation() }

        assertTrue("expected a failure but was $result", result.isFailure)
    }

    private fun withRecords(vararg records: ActiveInstallation) {
        recordRepository.page = ActiveInstallationRecordsPage(records.toList(), hasUnreadableRecords = false, isComplete = true)
    }

    private fun withUnreadableRecordsOnly() {
        recordRepository.page = ActiveInstallationRecordsPage(emptyList(), hasUnreadableRecords = true, isComplete = true)
    }

    private fun withPublishFailures(count: Int) {
        repeat(count) { recordRepository.publishResults += Result.failure(IllegalStateException("statement store is down")) }
    }

    private suspend fun TestScope.followWithManager(): RealActiveInstallationManager {
        val manager = manager()
        manager.followActiveInstallation()
        return manager
    }

    private fun TestScope.manager() = RealActiveInstallationManager(
        seedProvider = FakeSeedProvider(),
        currentInstallationRepository = FakeCurrentInstallationRepository(ownInstallationId),
        recordRepository = recordRepository,
        deviceInfoProvider = FakeDeviceInfoProvider(),
        timeProvider = FakeTimeProvider { NOW_MILLIS },
        dispatchers = testDispatchers(),
        statusStorage = InstallationStatusStorage(preferences),
    )

    private fun record(installationId: DataByteArray, activatedAtMillis: Long) = ActiveInstallation(
        installationId = installationId,
        deviceModel = "Pixel 10a",
        operatingSystem = "Android 16",
        activatedAt = Instant.fromEpochMilliseconds(activatedAtMillis),
    )

    private class FakeRecordRepository : ActiveInstallationRecordRepository {
        var page = ActiveInstallationRecordsPage(emptyList(), hasUnreadableRecords = false, isComplete = true)
        val publishResults = ArrayDeque<Result<Unit>>()
        val publishedInstallationIds = mutableListOf<DataByteArray>()

        override fun subscribeRecords(topic: DataByteArray, key: AeadKey): Flow<Result<ActiveInstallationRecordsPage>> {
            return listOf(Result.success(page)).asFlow()
        }

        override suspend fun publishRecord(installation: ActiveInstallation, topic: DataByteArray, key: AeadKey): Result<Unit> {
            publishedInstallationIds += installation.installationId
            return publishResults.removeFirstOrNull() ?: Result.success(Unit)
        }
    }

    private class FakeSeedProvider : DeviceTransferSeedProvider {
        override suspend fun get(): Result<DeviceTransferSeed> = Result.success(DeviceTransferSeed.fromEntropy(ByteArray(16)))
    }

    private class FakeCurrentInstallationRepository(private val id: DataByteArray) : CoinageCurrentInstallationRepository {
        override suspend fun getOrCreateCurrent(): CoinageInstallationId = CoinageInstallationId(id)
    }

    private class FakeDeviceInfoProvider : DeviceInfoProvider {
        override fun current(): DeviceInfo = DeviceInfo(model = "Pixel 10a", operatingSystem = "Android 16")
    }

    private companion object {
        const val NOW_MILLIS = 5_000L
    }
}
