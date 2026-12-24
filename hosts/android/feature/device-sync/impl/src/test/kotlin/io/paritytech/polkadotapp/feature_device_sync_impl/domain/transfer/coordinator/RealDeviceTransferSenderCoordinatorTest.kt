package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator

import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequest
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferProcessedRequestStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSession
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSessionFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProgress
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProtocolFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferSender
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.ReconnectableDataTransport
import io.paritytech.polkadotapp.test_shared.FakeTimeProvider
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.test_shared.thenSuspend
import io.paritytech.polkadotapp.test_shared.whenever
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.mockito.Mockito.mock
import kotlin.time.Instant

class RealDeviceTransferSenderCoordinatorTest {
    private val sessionFactory: DeviceTransferSessionFactory = mock(DeviceTransferSessionFactory::class.java)
    private val protocolFactory: DeviceTransferProtocolFactory = mock(DeviceTransferProtocolFactory::class.java)
    private val session: DeviceTransferSession = mock(DeviceTransferSession::class.java)
    private val sender: DeviceTransferSender = mock(DeviceTransferSender::class.java)

    private val connectionState = MutableStateFlow(DataTransportState.Connecting)
    private val senderProgress = MutableStateFlow<DeviceTransferProgress.Syncing?>(null)

    private var coordinator: RealDeviceTransferSenderCoordinator? = null

    @After
    fun tearDown() {
        coordinator?.coroutineContext?.cancel()
    }

    @Test
    fun `shows reconnecting while sending when the connection drops and transferring once it is back`() = runTest {
        withSendingSession()
        val coordinator = coordinator()

        coordinator.confirm(request())
        connectionState.value = DataTransportState.Open
        runCurrent()
        connectionState.value = DataTransportState.Connecting
        runCurrent()

        assertEquals(DeviceTransferState.Reconnecting, coordinator.state.value)

        connectionState.value = DataTransportState.Open
        runCurrent()

        assertEquals(DeviceTransferState.Transferring, coordinator.state.value)
    }

    @Test
    fun `shows the data progress again once the connection is back after a drop`() = runTest {
        withSendingSession()
        val coordinator = coordinator()

        coordinator.confirm(request())
        connectionState.value = DataTransportState.Open
        senderProgress.value = DeviceTransferProgress.Syncing(appliedChanges = 3, totalChanges = 10)
        runCurrent()
        connectionState.value = DataTransportState.Connecting
        runCurrent()

        assertEquals(DeviceTransferState.Reconnecting, coordinator.state.value)

        connectionState.value = DataTransportState.Open
        runCurrent()

        assertEquals(DeviceTransferState.Syncing(appliedChanges = 3, totalChanges = 10), coordinator.state.value)
    }

    private suspend fun withSendingSession() {
        val connection = mock(ReconnectableDataTransport::class.java)
        whenever(connection.state).thenReturn(connectionState)
        whenever(sessionFactory.create(any(), any(), any())).thenReturn(Result.success(session))
        whenever(session.connect()).thenReturn(connection)
        whenever(protocolFactory.createSender()).thenReturn(sender)
        whenever(sender.progress).thenReturn(senderProgress)
        whenever(sender.run(any())).thenSuspend { awaitCancellation() }
    }

    private fun request() = DeviceTransferRequest(
        requestId = "request",
        deviceModel = "Pixel 10a",
        operatingSystem = "Android 16",
        createdAt = Instant.fromEpochMilliseconds(NOW_MILLIS),
    )

    private fun TestScope.coordinator() = RealDeviceTransferSenderCoordinator(
        processedRequestStorage = mock(DeviceTransferProcessedRequestStorage::class.java),
        sessionFactory = sessionFactory,
        protocolFactory = protocolFactory,
        timeProvider = FakeTimeProvider { NOW_MILLIS },
        activeInstallationManager = mock(ActiveInstallationManager::class.java),
        dispatchers = testDispatchers(),
    ).also { coordinator = it }

    private companion object {
        const val NOW_MILLIS = 1_000L
    }
}
