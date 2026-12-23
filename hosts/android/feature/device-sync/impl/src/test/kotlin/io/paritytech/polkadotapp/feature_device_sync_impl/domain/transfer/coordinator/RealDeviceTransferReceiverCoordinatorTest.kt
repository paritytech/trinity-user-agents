package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator

import io.paritytech.polkadotapp.common.domain.model.toDataByteArray
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequest
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestId
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequestPublisher
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferProcessedRequestStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSession
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSessionFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.finalization.DeviceTransferFinalizer
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProgress
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProtocolFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferReceiver
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.ReconnectableDataTransport
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.assertFailure
import io.paritytech.polkadotapp.test_shared.assertSuccess
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.test_shared.thenSuspend
import io.paritytech.polkadotapp.test_shared.whenever
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.inOrder
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.times
import org.mockito.Mockito.verify
import java.util.concurrent.TimeoutException
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Instant

class RealDeviceTransferReceiverCoordinatorTest {
    private val oldPhoneInstallationId = ByteArray(32) { 2 }.toDataByteArray()

    private val activeInstallationManager: ActiveInstallationManager = mock(ActiveInstallationManager::class.java)
    private val requestPublisher: DeviceTransferRequestPublisher = mock(DeviceTransferRequestPublisher::class.java)
    private val sessionFactory: DeviceTransferSessionFactory = mock(DeviceTransferSessionFactory::class.java)
    private val protocolFactory: DeviceTransferProtocolFactory = mock(DeviceTransferProtocolFactory::class.java)
    private val processedRequestStorage: DeviceTransferProcessedRequestStorage = mock(DeviceTransferProcessedRequestStorage::class.java)
    private val coreDeviceTransferUseCase: CoreDeviceTransferUseCase = mock(CoreDeviceTransferUseCase::class.java)
    private val session: DeviceTransferSession = mock(DeviceTransferSession::class.java)
    private val receiver: DeviceTransferReceiver = mock(DeviceTransferReceiver::class.java)

    private val receiverProgress = MutableStateFlow<DeviceTransferProgress?>(null)
    private val firstConnectionState = MutableStateFlow(DataTransportState.Connecting)
    private val secondConnectionState = MutableStateFlow(DataTransportState.Connecting)

    private var coordinator: RealDeviceTransferReceiverCoordinator? = null

    @After
    fun tearDown() {
        coordinator?.coroutineContext?.cancel()
    }

    @Test
    fun `publishes a new request and keeps waiting when the old phone never connects over the first one`() = runTest {
        withOldPhoneActive()
        withPublishedRequests("first", "second")
        withSessionWherePeer(isFound = false)
        val coordinator = coordinator()

        coordinator.start()
        runCurrent()
        withFirstConnectionClosed()
        runCurrent()

        assertEquals(DeviceTransferState.WaitingForSender, coordinator.state.value)
        verifyRequestsPublished(count = 2)
    }

    @Test
    fun `shows reconnecting and publishes a new request when the connection closes after the old phone was found`() = runTest {
        withOldPhoneActive()
        withPublishedRequests("first", "second")
        withSessionWherePeer(isFound = true)
        val coordinator = coordinator()

        coordinator.start()
        runCurrent()
        withFirstConnectionClosed()
        runCurrent()

        assertEquals(DeviceTransferState.Reconnecting, coordinator.state.value)
        verifyRequestsPublished(count = 2)
    }

    @Test
    fun `shows reconnecting while data moves when the connection drops and connecting once it is back`() = runTest {
        withOldPhoneActive()
        withPublishedRequests("first")
        withSessionWherePeer(isFound = true)
        val coordinator = coordinator()

        coordinator.start()
        firstConnectionState.value = DataTransportState.Open
        receiverProgress.value = DeviceTransferProgress.Syncing(appliedChanges = 3, totalChanges = 10)
        runCurrent()
        firstConnectionState.value = DataTransportState.Connecting
        runCurrent()

        assertEquals(DeviceTransferState.Reconnecting, coordinator.state.value)

        firstConnectionState.value = DataTransportState.Open
        runCurrent()

        assertEquals(DeviceTransferState.Connecting, coordinator.state.value)
    }

    @Test
    fun `marks the published request as processed when activating without a transfer`() = runTest {
        withOldPhoneActive()
        withPublishedRequests("first")
        withSessionWherePeer(isFound = false)
        withCoreStarting(Result.success(Unit))
        withActivationSucceeding()
        val coordinator = coordinator()

        coordinator.start()
        runCurrent()
        val result = with(StalenessReportCollector.NoOp) { coordinator.activateWithoutTransfer() }

        assertTrue("expected success but was $result", result.isSuccess)
        verify(processedRequestStorage).markProcessed("first")
    }

    @Test
    fun `starts the core before it publishes this phone as active without a transfer`() = runTest {
        withCoreStarting(Result.success(Unit))
        withActivationSucceeding()

        val result = with(StalenessReportCollector.NoOp) { coordinator().activateWithoutTransfer() }

        assertSuccess(result)
        verifyCoreStartedBeforeActivation()
    }

    @Test
    fun `does not publish this phone as active when the core cannot start`() = runTest {
        withCoreStarting(Result.failure(IllegalStateException("no database")))

        val result = with(StalenessReportCollector.NoOp) { coordinator().activateWithoutTransfer() }

        assertFailure(result)
        verifyNotActivated()
    }

    @Test
    fun `fails activation without a transfer when the active record is still being published after 30 s`() = runTest {
        withCoreStarting(Result.success(Unit))
        withActivationSucceedingAfter10Minutes()

        val result = with(StalenessReportCollector.NoOp) { coordinator().activateWithoutTransfer() }

        assertTimedOut(result)
    }

    private fun withOldPhoneActive() {
        val oldPhone = ActiveInstallation(
            installationId = oldPhoneInstallationId,
            deviceModel = "iPhone 15",
            operatingSystem = "iOS 26.0",
            activatedAt = Instant.fromEpochMilliseconds(1_000),
        )
        whenever(activeInstallationManager.status).thenReturn(MutableStateFlow(InstallationStatus.Inactive(oldPhone)))
    }

    private suspend fun withPublishedRequests(vararg requestIds: DeviceTransferRequestId) {
        val results = requestIds.map { Result.success(request(it)) }
        whenever(requestPublisher.publishRequest()).thenReturn(results.first(), *results.drop(1).toTypedArray())
        whenever(requestPublisher.cancelRequest(any())).thenReturn(Result.success(Unit))
    }

    private suspend fun withSessionWherePeer(isFound: Boolean) {
        whenever(sessionFactory.create(any(), any(), any())).thenReturn(Result.success(session))
        val firstConnection = connection(firstConnectionState)
        val secondConnection = connection(secondConnectionState)
        whenever(session.connect()).thenReturn(firstConnection, secondConnection)
        whenever(session.awaitPeerFound()).thenSuspend { if (!isFound) awaitCancellation() }
        whenever(session.awaitRejection()).thenSuspend { awaitCancellation() }
        whenever(protocolFactory.createReceiver(oldPhoneInstallationId)).thenReturn(receiver)
        whenever(receiver.progress).thenReturn(receiverProgress)
        whenever(receiver.run(any())).thenSuspend { awaitCancellation() }
    }

    private suspend fun withCoreStarting(result: Result<Unit>) {
        whenever(coreDeviceTransferUseCase.ensureCoreStarted()).thenReturn(result)
    }

    private suspend fun withActivationSucceeding() {
        whenever(with(StalenessReportCollector.NoOp) { activeInstallationManager.activateThisInstallation() })
            .thenReturn(Result.success(Unit))
    }

    private suspend fun withActivationSucceedingAfter10Minutes() {
        whenever(with(StalenessReportCollector.NoOp) { activeInstallationManager.activateThisInstallation() }).thenSuspend {
            delay(10.minutes)
            Result.success(Unit)
        }
    }

    private fun withFirstConnectionClosed() {
        firstConnectionState.value = DataTransportState.Closed
    }

    private suspend fun verifyRequestsPublished(count: Int) {
        verify(requestPublisher, times(count)).publishRequest()
    }

    private suspend fun verifyCoreStartedBeforeActivation() {
        val order = inOrder(coreDeviceTransferUseCase, activeInstallationManager)
        order.verify(coreDeviceTransferUseCase).ensureCoreStarted()
        with(StalenessReportCollector.NoOp) { order.verify(activeInstallationManager).activateThisInstallation() }
    }

    private suspend fun verifyNotActivated() {
        with(StalenessReportCollector.NoOp) { verify(activeInstallationManager, never()).activateThisInstallation() }
    }

    private fun connection(state: MutableStateFlow<DataTransportState>): ReconnectableDataTransport {
        val connection = mock(ReconnectableDataTransport::class.java)
        whenever(connection.state).thenReturn(state)
        return connection
    }

    private fun request(requestId: DeviceTransferRequestId) = DeviceTransferRequest(
        requestId = requestId,
        deviceModel = "Pixel 10a",
        operatingSystem = "Android 16",
        createdAt = Instant.fromEpochMilliseconds(1_000),
    )

    private fun TestScope.coordinator() = RealDeviceTransferReceiverCoordinator(
        activeInstallationManager = activeInstallationManager,
        requestPublisher = requestPublisher,
        sessionFactory = sessionFactory,
        protocolFactory = protocolFactory,
        finalizer = mock(DeviceTransferFinalizer::class.java),
        processedRequestStorage = processedRequestStorage,
        coreDeviceTransferUseCase = coreDeviceTransferUseCase,
        dispatchers = testDispatchers(),
    ).also { coordinator = it }

    private fun assertTimedOut(result: Result<Unit>) {
        assertTrue("expected a TimeoutException but was $result", result.exceptionOrNull() is TimeoutException)
    }
}
