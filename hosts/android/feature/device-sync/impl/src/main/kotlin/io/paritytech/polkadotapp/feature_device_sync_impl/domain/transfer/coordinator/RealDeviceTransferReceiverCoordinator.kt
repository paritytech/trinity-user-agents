package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.progressStallReport.StalenessReportCollector
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferReceiverCoordinator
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
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferReceiverOutcome
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.toFailure
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.session.DeviceTransferRole
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import java.util.concurrent.TimeoutException
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.seconds

@Singleton
class RealDeviceTransferReceiverCoordinator @Inject constructor(
    private val activeInstallationManager: ActiveInstallationManager,
    private val requestPublisher: DeviceTransferRequestPublisher,
    private val sessionFactory: DeviceTransferSessionFactory,
    private val protocolFactory: DeviceTransferProtocolFactory,
    private val finalizer: DeviceTransferFinalizer,
    private val processedRequestStorage: DeviceTransferProcessedRequestStorage,
    private val coreDeviceTransferUseCase: CoreDeviceTransferUseCase,
    dispatchers: CoroutineDispatchers,
) : DeviceTransferReceiverCoordinator, CoroutineScope {
    private companion object {
        val ACTIVE_INSTALLATION_TIMEOUT = 30.seconds
        val ACTIVATION_TIMEOUT = 30.seconds
    }

    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val mutableState = MutableStateFlow<DeviceTransferState>(DeviceTransferState.Idle)
    override val state: StateFlow<DeviceTransferState> = mutableState.asStateFlow()

    private var runJob: Job? = null

    @Volatile
    private var publishedRequestId: DeviceTransferRequestId? = null

    @Volatile
    private var activeReceiver: DeviceTransferReceiver? = null

    @Volatile
    private var activeTransport: DataTransport? = null

    @Synchronized
    override fun start() {
        if (runJob?.isCompleted == false) return

        mutableState.value = DeviceTransferState.WaitingForSender
        runJob = launch { mutableState.value = receive() }.apply {
            invokeOnCompletion { cause ->
                if (cause is CancellationException) mutableState.value = DeviceTransferState.Failed(DeviceTransferFailure.CANCELLED)
            }
        }
    }

    @Synchronized
    override fun cancel() {
        val job = runJob?.takeIf { it.isActive } ?: return
        if (mutableState.value == DeviceTransferState.Finalizing) return

        if (activeTransport?.isOpen() == true) activeReceiver?.cancel() else job.cancel()
        publishedRequestId?.let { requestId ->
            launch { requestPublisher.cancelRequest(requestId).logFailure("Device transfer: failed to cancel request $requestId") }
        }
    }

    context(diagnostics: StalenessReportCollector)
    override suspend fun activateWithoutTransfer(): Result<Unit> {
        val requestId = publishedRequestId
        cancel()
        runJob?.join()
        requestId?.let { processedRequestStorage.markProcessed(it) }

        return withTimeoutOrNull(ACTIVATION_TIMEOUT) {
            coreDeviceTransferUseCase.ensureCoreStarted().flatMap { activeInstallationManager.activateThisInstallation() }
        } ?: Result.failure(TimeoutException("This phone was not made active within $ACTIVATION_TIMEOUT"))
    }

    private suspend fun receive(): DeviceTransferState {
        return try {
            transfer()
                .logFailure("Device transfer as receiver failed")
                .getOrElse { DeviceTransferState.Failed(DeviceTransferFailure.FAILED) }
        } finally {
            activeReceiver = null
            activeTransport = null
        }
    }

    private suspend fun transfer(): Result<DeviceTransferState> {
        return awaitSenderInstallationId().flatMap { senderInstallationId ->
            var result = receiveOverNewRequest(senderInstallationId)

            while (result.getOrNull() == DeviceTransferState.Failed(DeviceTransferFailure.TIMED_OUT)) {
                Timber.i("Device transfer: no connection over request $publishedRequestId, publishing a new one")
                mutableState.update { state ->
                    if (state == DeviceTransferState.WaitingForSender) state else DeviceTransferState.Reconnecting
                }
                result = receiveOverNewRequest(senderInstallationId)
            }

            result
        }
    }

    private suspend fun receiveOverNewRequest(senderInstallationId: DataByteArray): Result<DeviceTransferState> {
        return requestPublisher.publishRequest().flatMap { request ->
            publishedRequestId = request.requestId
            sessionFactory.create(request.requestId, DeviceTransferRole.RECEIVER, parentScope = this).flatMap { session ->
                runCancellableCatching {
                    try {
                        receiveOver(session, senderInstallationId, request.requestId)
                    } finally {
                        session.dispose()
                    }
                }
            }
        }
    }

    private suspend fun receiveOver(
        session: DeviceTransferSession,
        senderInstallationId: DataByteArray,
        requestId: DeviceTransferRequestId,
    ): DeviceTransferState {
        val failure = transferData(session, senderInstallationId)

        return failure?.let(DeviceTransferState::Failed) ?: finalize(requestId)
    }

    private suspend fun transferData(
        session: DeviceTransferSession,
        senderInstallationId: DataByteArray,
    ): DeviceTransferFailure? = coroutineScope {
        val receiver = protocolFactory.createReceiver(senderInstallationId).also { activeReceiver = it }
        val transport = session.connect().also { activeTransport = it }
        val peerWatching = launch {
            session.awaitPeerFound()
            mutableState.compareAndSet(DeviceTransferState.WaitingForSender, DeviceTransferState.Connecting)
        }
        val progressMirroring = launch {
            receiver.progress.filterNotNull().collect { progress -> mutableState.value = progress.toState() }
        }
        val connectionWatching = launch {
            transport.state
                .map { it == DataTransportState.Open }
                .distinctUntilChanged()
                .collect { isOpen -> if (isOpen) markConnectionRestored() else markConnectionLost() }
        }

        val failure = raceFirst(
            { receiver.run(transport).failure() },
            {
                session.awaitRejection()
                DeviceTransferFailure.REJECTED
            },
            {
                transport.state.first { it == DataTransportState.Closed }
                DeviceTransferFailure.TIMED_OUT
            },
        )

        peerWatching.cancel()
        progressMirroring.cancel()
        connectionWatching.cancel()
        failure
    }

    private fun markConnectionLost() {
        mutableState.update { state ->
            if (state is DeviceTransferState.Syncing || state is DeviceTransferState.Files) DeviceTransferState.Reconnecting else state
        }
    }

    private fun markConnectionRestored() {
        mutableState.compareAndSet(DeviceTransferState.Reconnecting, DeviceTransferState.Connecting)
    }

    private fun DeviceTransferReceiverOutcome.failure(): DeviceTransferFailure? = when (this) {
        DeviceTransferReceiverOutcome.Completed -> null
        is DeviceTransferReceiverOutcome.AbortedBySender -> reason.toFailure()
        DeviceTransferReceiverOutcome.Cancelled -> DeviceTransferFailure.CANCELLED
        DeviceTransferReceiverOutcome.ApplyFailed -> DeviceTransferFailure.ABORTED
    }

    private suspend fun finalize(requestId: DeviceTransferRequestId): DeviceTransferState {
        mutableState.value = DeviceTransferState.Finalizing

        return finalizer.finalize(requestId)
            .logFailure("Device transfer: finalization failed")
            .fold(
                onSuccess = { DeviceTransferState.Completed },
                onFailure = { DeviceTransferState.Failed(DeviceTransferFailure.FAILED) },
            )
    }

    private suspend fun awaitSenderInstallationId(): Result<DataByteArray> {
        val activeInstallation = withTimeoutOrNull(ACTIVE_INSTALLATION_TIMEOUT) {
            activeInstallationManager.status.filterIsInstance<InstallationStatus.Inactive>().first().activeInstallation
        }

        return activeInstallation?.let { Result.success(it.installationId) }
            ?: Result.failure(IllegalStateException("No active installation record names another phone"))
    }

    private fun DeviceTransferProgress.toState(): DeviceTransferState = when (this) {
        is DeviceTransferProgress.Syncing -> DeviceTransferState.Syncing(appliedChanges, totalChanges)
        is DeviceTransferProgress.Files -> DeviceTransferState.Files(receivedBytes, totalBytes)
    }
}
