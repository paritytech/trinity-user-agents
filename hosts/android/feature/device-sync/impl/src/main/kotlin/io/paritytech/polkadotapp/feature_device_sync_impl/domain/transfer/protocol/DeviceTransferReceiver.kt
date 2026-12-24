package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.runCancellableCatching
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ChatStateSyncUseCase.SettledPayment
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.sendSyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.subscribeSyncMessages
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.DeviceTransferCheckpointStorage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.sendControl
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.subscribeControls
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntityApplier
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncUpdate
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.itemCount
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileChannelRegistry
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileTransfer
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferConstants.ABORT_SEND_TIMEOUT
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.channels.SendChannel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

class DeviceTransferReceiver(
    private val senderInstallationId: DataByteArray,
    private val applier: SyncEntityApplier,
    private val checkpointStorage: DeviceTransferCheckpointStorage,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    private val fileTransferFactory: SyncFileTransfer.Factory,
    private val filePuller: DeviceTransferFilePuller,
) {
    private companion object {
        const val FILE_PEER_LOG_ID = "device-transfer-sender"
        val RESPONSE_TIMEOUT = 60.seconds
        const val APPLY_ATTEMPTS_PER_CHECKPOINT = 3
    }

    private val cancelRequest = CompletableDeferred<Unit>()
    private val fileChannels = SyncFileChannelRegistry()
    private val applyingUpdate = MutableStateFlow(false)
    private val mutableProgress = MutableStateFlow<DeviceTransferProgress?>(null)
    private val failedAppliesByCheckpoint = mutableMapOf<Instant?, Int>()

    val progress: StateFlow<DeviceTransferProgress?> = mutableProgress.asStateFlow()

    @Volatile
    private var waitingPayments = emptyList<SettledPayment>()

    fun cancel() {
        cancelRequest.complete(Unit)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    suspend fun run(transport: ReconnectableDataTransport): DeviceTransferReceiverOutcome = transport.state
        .filter { it == DataTransportState.Open }
        .mapLatest { runOverConnection(transport) }
        .first()

    private suspend fun runOverConnection(transport: ReconnectableDataTransport): DeviceTransferReceiverOutcome {
        waitingPayments = emptyList()
        val senderStarted = CompletableDeferred<Unit>()
        val senderCompleted = CompletableDeferred<Unit>()
        val senderMessageArrived = Channel<Unit>(Channel.CONFLATED)

        return raceFirst(
            { applyUpdates(transport, senderStarted, senderMessageArrived) },
            { handleControls(transport, senderStarted, senderCompleted, senderMessageArrived) },
            { serveFiles(transport) },
            { awaitCancelRequest(transport) },
            { complete(transport, senderCompleted) },
            { reconnectOnSenderSilence(transport, senderCompleted, senderMessageArrived) },
        )
    }

    private suspend fun applyUpdates(
        transport: ReconnectableDataTransport,
        senderStarted: CompletableDeferred<Unit>,
        senderMessageArrived: SendChannel<Unit>,
    ): DeviceTransferReceiverOutcome {
        return transport.subscribeSyncMessages()
            .filterIsInstance<SyncMessage.Update>()
            .mapNotNull { message ->
                senderStarted.await()
                applyingUpdate.value = true
                senderMessageArrived.trySend(Unit)
                try {
                    apply(transport, message.update)
                } finally {
                    applyingUpdate.value = false
                }
            }
            .first()
    }

    private suspend fun handleControls(
        transport: ReconnectableDataTransport,
        senderStarted: CompletableDeferred<Unit>,
        senderCompleted: CompletableDeferred<Unit>,
        senderMessageArrived: SendChannel<Unit>,
    ): DeviceTransferReceiverOutcome {
        return transport.subscribeControls()
            .onEach { senderMessageArrived.trySend(Unit) }
            .mapNotNull { control -> handleControl(control, senderStarted, senderCompleted) }
            .first()
    }

    private suspend fun serveFiles(transport: ReconnectableDataTransport): Nothing {
        fileTransferFactory.createForDeviceTransfer(transport, FILE_PEER_LOG_ID, fileChannels).run()
        awaitCancellation()
    }

    private suspend fun complete(
        transport: ReconnectableDataTransport,
        senderCompleted: CompletableDeferred<Unit>,
    ): DeviceTransferReceiverOutcome {
        transport.sendControl(DeviceTransferControl.Resume(checkpointStorage.getCheckpoint(senderInstallationId)))
        senderCompleted.await()
        dropWaitingPayments()
        pullFiles()
        transport.sendControl(DeviceTransferControl.ReceiverCompleted)
        return DeviceTransferReceiverOutcome.Completed
    }

    private suspend fun apply(transport: ReconnectableDataTransport, update: SyncUpdate): DeviceTransferReceiverOutcome? {
        if (update.entities.isEmpty()) {
            closeRound(update)
        } else {
            applier.applyUntilFirstFailure(update, messagePlacement = SyncedMessagePlacement.SENDER_ORDER).fold(
                onSuccess = { newlyWaitingPayments ->
                    waitingPayments = waitingPayments + newlyWaitingPayments
                    addAppliedChanges(update.entities.itemCount())
                },
                onFailure = {
                    currentCoroutineContext().ensureActive()
                    return retryOrAbortFailedApply(transport)
                },
            )
        }

        transport.sendSyncMessage(SyncMessage.Ack(update.id))
        return null
    }

    private suspend fun retryOrAbortFailedApply(transport: ReconnectableDataTransport): DeviceTransferReceiverOutcome {
        val checkpoint = checkpointStorage.getCheckpoint(senderInstallationId)
        val failedApplies = (failedAppliesByCheckpoint[checkpoint] ?: 0) + 1
        failedAppliesByCheckpoint[checkpoint] = failedApplies

        if (failedApplies < APPLY_ATTEMPTS_PER_CHECKPOINT) {
            Timber.w("DeviceTransferReceiver: update not applied ($failedApplies of $APPLY_ATTEMPTS_PER_CHECKPOINT at $checkpoint), reconnecting to get it again")
            transport.reconnect()
            awaitCancellation()
        }

        Timber.e("DeviceTransferReceiver: update not applied $APPLY_ATTEMPTS_PER_CHECKPOINT times at $checkpoint, aborting")
        withTimeoutOrNull(ABORT_SEND_TIMEOUT) {
            transport.sendControl(DeviceTransferControl.Abort(DeviceTransferAbortReason.INTERNAL_ERROR))
            transport.awaitSendBufferEmpty()
        } ?: Timber.w("DeviceTransferReceiver: abort not delivered within $ABORT_SEND_TIMEOUT")

        return DeviceTransferReceiverOutcome.ApplyFailed
    }

    private suspend fun closeRound(update: SyncUpdate) {
        if (waitingPayments.isNotEmpty()) {
            runCancellableCatching { applier.applySettledPayments(waitingPayments) }
                .onSuccess { stillWaiting -> waitingPayments = stillWaiting }
                .logFailure("DeviceTransferReceiver: failed to apply held payment outcomes, keeping them")
        }

        if (waitingPayments.isEmpty()) {
            checkpointStorage.saveCheckpoint(senderInstallationId, update.timePoint)
        } else {
            Timber.w("DeviceTransferReceiver: checkpoint held back by ${waitingPayments.size} payment outcomes without a message")
        }
    }

    private fun dropWaitingPayments() {
        if (waitingPayments.isEmpty()) return

        Timber.w("DeviceTransferReceiver: dropped ${waitingPayments.size} payment outcomes without a message")
        waitingPayments = emptyList()
    }

    private fun addAppliedChanges(count: Int) {
        mutableProgress.update { progress ->
            when (progress) {
                is DeviceTransferProgress.Syncing -> progress.copy(appliedChanges = progress.appliedChanges + count)
                is DeviceTransferProgress.Files, null -> progress
            }
        }
    }

    private suspend fun handleControl(
        control: DeviceTransferControl,
        senderStarted: CompletableDeferred<Unit>,
        senderCompleted: CompletableDeferred<Unit>,
    ): DeviceTransferReceiverOutcome? = when (control) {
        is DeviceTransferControl.SenderStarted -> {
            ourDeviceKeypairProvider.importPrivateKey(control.deviceKey)
            mutableProgress.value = DeviceTransferProgress.Syncing(appliedChanges = 0, totalChanges = control.totalChanges)
            senderStarted.complete(Unit)
            null
        }

        DeviceTransferControl.SenderCompleted -> {
            senderCompleted.complete(Unit)
            null
        }

        is DeviceTransferControl.Abort -> DeviceTransferReceiverOutcome.AbortedBySender(control.reason)

        DeviceTransferControl.ReceiverCompleted, is DeviceTransferControl.Resume -> null
    }

    private suspend fun pullFiles() {
        val requester = fileChannels.openRequester()
        if (requester == null) {
            Timber.w("DeviceTransferReceiver: no file channel, completing without files")
            return
        }

        filePuller.pull(requester, onProgress = { mutableProgress.value = it })
            .logFailure("DeviceTransferReceiver: failed to pull missing files, completing without them")
    }

    private suspend fun reconnectOnSenderSilence(
        transport: ReconnectableDataTransport,
        senderCompleted: Deferred<Unit>,
        senderMessageArrived: ReceiveChannel<Unit>,
    ): Nothing {
        while (true) {
            applyingUpdate.first { applying -> !applying }
            val messageArrived = withTimeoutOrNull(RESPONSE_TIMEOUT) {
                select<Boolean> {
                    senderMessageArrived.onReceive { true }
                    senderCompleted.onAwait { false }
                }
            } ?: reconnect(transport)

            if (!messageArrived) awaitCancellation()
        }
    }

    private suspend fun reconnect(transport: ReconnectableDataTransport): Nothing {
        Timber.w("DeviceTransferReceiver: no message from the sender for $RESPONSE_TIMEOUT, reconnecting")
        transport.reconnect()
        awaitCancellation()
    }

    private suspend fun awaitCancelRequest(transport: ReconnectableDataTransport): DeviceTransferReceiverOutcome {
        cancelRequest.await()
        withTimeoutOrNull(ABORT_SEND_TIMEOUT) { transport.sendControl(DeviceTransferControl.Abort(DeviceTransferAbortReason.USER_CANCELLED)) }
            ?: Timber.w("DeviceTransferReceiver: abort not sent within $ABORT_SEND_TIMEOUT")
        return DeviceTransferReceiverOutcome.Cancelled
    }
}
