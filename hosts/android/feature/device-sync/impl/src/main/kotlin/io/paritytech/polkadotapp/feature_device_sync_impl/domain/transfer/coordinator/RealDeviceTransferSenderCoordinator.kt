package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.coordinator

import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.ActiveInstallationManager
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.InstallationStatus
import io.paritytech.polkadotapp.feature_device_sync_api.domain.activeInstallation.isNotThisInstallation
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferFailure
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferRequest
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferSenderCoordinator
import io.paritytech.polkadotapp.feature_device_sync_api.domain.transfer.DeviceTransferState
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferProcessedRequestStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSession
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.session.DeviceTransferSessionFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferConstants
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProgress
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferProtocolFactory
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferSender
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.DeviceTransferSenderOutcome
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol.toFailure
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.session.DeviceTransferRole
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
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.seconds

@Singleton
class RealDeviceTransferSenderCoordinator @Inject constructor(
    private val processedRequestStorage: DeviceTransferProcessedRequestStorage,
    private val sessionFactory: DeviceTransferSessionFactory,
    private val protocolFactory: DeviceTransferProtocolFactory,
    private val timeProvider: TimeProvider,
    private val activeInstallationManager: ActiveInstallationManager,
    dispatchers: CoroutineDispatchers,
) : DeviceTransferSenderCoordinator, CoroutineScope {
    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val mutableState = MutableStateFlow<DeviceTransferState>(DeviceTransferState.Idle)
    override val state: StateFlow<DeviceTransferState> = mutableState.asStateFlow()

    private var runJob: Job? = null

    @Volatile
    private var handOverJob: Job? = null

    @Volatile
    private var activeSender: DeviceTransferSender? = null

    @Volatile
    private var activeTransport: DataTransport? = null

    @Synchronized
    override fun confirm(request: DeviceTransferRequest) {
        if (runJob?.isCompleted == false) return
        handOverJob?.cancel()

        if (!request.isFresh()) {
            mutableState.value = DeviceTransferState.Failed(DeviceTransferFailure.EXPIRED)
            return
        }

        mutableState.value = DeviceTransferState.Connecting
        runJob = launch {
            val finalState = send(request)
            if (finalState == DeviceTransferState.Completed) startHandOver() else mutableState.value = finalState
        }.apply {
            invokeOnCompletion { cause ->
                if (cause is CancellationException) mutableState.value = DeviceTransferState.Failed(DeviceTransferFailure.CANCELLED)
            }
        }
    }

    override fun reject(request: DeviceTransferRequest) {
        launch {
            processedRequestStorage.markProcessed(request.requestId)
            sendRejection(request).logFailure("Device transfer: failed to reject request ${request.requestId}")
        }
    }

    @Synchronized
    override fun cancel() {
        val job = runJob?.takeIf { it.isActive } ?: return

        if (activeTransport?.isOpen() == true) activeSender?.cancel() else job.cancel()
    }

    private fun startHandOver() {
        activeInstallationManager.clearSavedStatus()
        mutableState.value = DeviceTransferState.Completed
        handOverJob = launch { endHandOver() }
    }

    private suspend fun endHandOver() {
        val handedOver = withTimeoutOrNull(HAND_OVER_TIMEOUT) {
            activeInstallationManager.status.first { it.isNotThisInstallation }
        }
        if (handedOver != null) activeInstallationManager.status.first { it == InstallationStatus.Active }

        mutableState.compareAndSet(DeviceTransferState.Completed, DeviceTransferState.Idle)
    }

    private suspend fun send(request: DeviceTransferRequest): DeviceTransferState {
        return try {
            transfer(request)
                .logFailure("Device transfer as sender failed")
                .getOrElse { DeviceTransferState.Failed(DeviceTransferFailure.FAILED) }
        } finally {
            activeSender = null
            activeTransport = null
        }
    }

    private suspend fun transfer(request: DeviceTransferRequest): Result<DeviceTransferState> {
        processedRequestStorage.markProcessed(request.requestId)

        return sessionFactory.create(request.requestId, DeviceTransferRole.SENDER, parentScope = this).flatMap { session ->
            runCancellableCatching {
                try {
                    sendOver(session)
                } finally {
                    session.dispose()
                }
            }
        }
    }

    private suspend fun sendOver(session: DeviceTransferSession): DeviceTransferState = coroutineScope {
        val sender = protocolFactory.createSender().also { activeSender = it }
        val transport = session.connect().also { activeTransport = it }
        val progressMirroring = launch {
            sender.progress.filterNotNull().collect { progress -> mutableState.value = progress.toState() }
        }
        val connectionWatching = launch {
            transport.state
                .map { it == DataTransportState.Open }
                .distinctUntilChanged()
                .collect { isOpen -> if (isOpen) markConnectionOpen(sender) else markConnectionLost() }
        }

        val state = raceFirst(
            { sender.run(transport).toState() },
            {
                transport.state.first { it == DataTransportState.Closed }
                DeviceTransferState.Failed(DeviceTransferFailure.TIMED_OUT)
            },
        )

        progressMirroring.cancel()
        connectionWatching.cancel()
        state
    }

    private fun markConnectionOpen(sender: DeviceTransferSender) {
        mutableState.update { state ->
            if (state == DeviceTransferState.Connecting || state == DeviceTransferState.Reconnecting) {
                sender.progress.value?.toState() ?: DeviceTransferState.Transferring
            } else {
                state
            }
        }
    }

    private fun markConnectionLost() {
        mutableState.update { state ->
            if (state == DeviceTransferState.Transferring || state is DeviceTransferState.Syncing) DeviceTransferState.Reconnecting else state
        }
    }

    private fun DeviceTransferProgress.Syncing.toState(): DeviceTransferState = DeviceTransferState.Syncing(appliedChanges, totalChanges)

    private suspend fun sendRejection(request: DeviceTransferRequest): Result<Unit> {
        return sessionFactory.create(request.requestId, DeviceTransferRole.SENDER, parentScope = this).flatMap { session ->
            try {
                session.sendRejection()
            } finally {
                session.dispose()
            }
        }
    }

    private fun DeviceTransferSenderOutcome.toState(): DeviceTransferState = when (this) {
        DeviceTransferSenderOutcome.Completed -> DeviceTransferState.Completed
        is DeviceTransferSenderOutcome.AbortedByReceiver -> DeviceTransferState.Failed(reason.toFailure())
        DeviceTransferSenderOutcome.Cancelled -> DeviceTransferState.Failed(DeviceTransferFailure.CANCELLED)
        DeviceTransferSenderOutcome.ReceiverNotAcking -> DeviceTransferState.Failed(DeviceTransferFailure.TIMED_OUT)
    }

    private fun DeviceTransferRequest.isFresh(): Boolean {
        return timeProvider.now() <= createdAt + DeviceTransferConstants.STATEMENT_LIFETIME
    }

    private companion object {
        val HAND_OVER_TIMEOUT = 120.seconds
    }
}
