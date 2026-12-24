package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.feature_device_sync_impl.data.fileTransfer.SYNC_FILE_USE_CASE
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.sendSyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.subscribeSyncMessages
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.sendControl
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.subscribeControls
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.itemCount
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileChannelRegistry
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileTransfer
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.DeviceTransferConstants.ABORT_SEND_TIMEOUT
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import java.util.concurrent.atomic.AtomicInteger
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

class DeviceTransferSender(
    private val sequencer: DeviceTransferSenderSequencer,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    private val fileTransferFactory: SyncFileTransfer.Factory,
) {
    private companion object {
        const val FILE_PEER_LOG_ID = "device-transfer-receiver"
        val RESPONSE_TIMEOUT = 30.seconds
        const val RECONNECTS_WITHOUT_ACK_LIMIT = 5
        val NO_FILE_REQUEST_TIMEOUT = 15.minutes
    }

    private val cancelRequest = CompletableDeferred<Unit>()
    private val reconnectLimitReached = CompletableDeferred<Unit>()
    private val reconnectsWithoutAck = AtomicInteger(0)
    private val fileChannels = SyncFileChannelRegistry()
    private val mutableProgress = MutableStateFlow<DeviceTransferProgress.Syncing?>(null)

    val progress: StateFlow<DeviceTransferProgress.Syncing?> = mutableProgress.asStateFlow()

    fun cancel() {
        cancelRequest.complete(Unit)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    suspend fun run(transport: ReconnectableDataTransport): DeviceTransferSenderOutcome = transport.state
        .filter { it == DataTransportState.Open }
        .mapLatest { runOverConnection(transport) }
        .first()

    private suspend fun runOverConnection(transport: ReconnectableDataTransport): DeviceTransferSenderOutcome {
        val outcome = raceFirst(
            { awaitReceiverEnd(transport) },
            { awaitCancelRequest() },
            { awaitReconnectLimit() },
            { serveFiles(transport) },
            { sendFromResume(transport) },
        )

        when (outcome) {
            DeviceTransferSenderOutcome.Cancelled -> sendAbort(transport, DeviceTransferAbortReason.USER_CANCELLED)
            DeviceTransferSenderOutcome.ReceiverNotAcking -> sendAbort(transport, DeviceTransferAbortReason.INTERNAL_ERROR)
            DeviceTransferSenderOutcome.Completed, is DeviceTransferSenderOutcome.AbortedByReceiver -> Unit
        }

        return outcome
    }

    private suspend fun awaitReceiverEnd(transport: ReconnectableDataTransport): DeviceTransferSenderOutcome {
        return transport.subscribeControls()
            .mapNotNull { control -> control.toSenderOutcome() }
            .first()
    }

    private suspend fun serveFiles(transport: ReconnectableDataTransport): Nothing {
        fileTransferFactory.createForDeviceTransfer(transport, FILE_PEER_LOG_ID, fileChannels).run()
        awaitCancellation()
    }

    private suspend fun sendFromResume(transport: ReconnectableDataTransport): Nothing = coroutineScope {
        val acks = Channel<UInt>(Channel.UNLIMITED)
        val fileRequests = Channel<Unit>(Channel.CONFLATED)

        launch(start = CoroutineStart.UNDISPATCHED) {
            transport.subscribeSyncMessages().collect { message ->
                if (message is SyncMessage.Ack) acks.send(message.updateId)
            }
        }
        launch(start = CoroutineStart.UNDISPATCHED) {
            transport.subscribeMessages(SYNC_FILE_USE_CASE).collect { fileRequests.trySend(Unit) }
        }

        val resume = withinResponseTimeout(transport) {
            transport.subscribeControls().filterIsInstance<DeviceTransferControl.Resume>().first()
        }
        sendSteps(transport, sequencer.stepsFrom(resume.fromTimePoint), acks)
        reconnectWhenNoFileRequests(transport, fileRequests)
    }

    private suspend fun sendSteps(
        transport: ReconnectableDataTransport,
        steps: Flow<DeviceTransferSenderStep>,
        acks: ReceiveChannel<UInt>,
    ) {
        steps.collect { step ->
            when (step) {
                is DeviceTransferSenderStep.Started -> {
                    val deviceKey = ourDeviceKeypairProvider.get().privateKey
                    transport.sendControl(DeviceTransferControl.SenderStarted(deviceKey, step.totalChanges))
                    mutableProgress.value = DeviceTransferProgress.Syncing(appliedChanges = 0, totalChanges = step.totalChanges)
                }

                is DeviceTransferSenderStep.Update -> {
                    transport.sendSyncMessage(SyncMessage.Update(step.update))
                    awaitAck(transport, step.update.id, acks)
                    addSentChanges(step.update.entities.itemCount())
                }
            }
        }

        markAllChangesSent()
        transport.sendControl(DeviceTransferControl.SenderCompleted)
    }

    private fun addSentChanges(count: Int) {
        mutableProgress.update { progress -> progress?.copy(appliedChanges = progress.appliedChanges + count) }
    }

    private fun markAllChangesSent() {
        mutableProgress.update { progress -> progress?.copy(appliedChanges = maxOf(progress.appliedChanges, progress.totalChanges)) }
    }

    private suspend fun awaitAck(transport: ReconnectableDataTransport, updateId: UInt, acks: ReceiveChannel<UInt>) {
        do {
            val ackedId = withinResponseTimeout(transport) { acks.receive() }
        } while (ackedId != updateId)
        reconnectsWithoutAck.set(0)
    }

    private suspend fun <T : Any> withinResponseTimeout(transport: ReconnectableDataTransport, receive: suspend () -> T): T {
        return withTimeoutOrNull(RESPONSE_TIMEOUT) { receive() }
            ?: reconnectOrGiveUp(transport, "no response from the receiver for $RESPONSE_TIMEOUT")
    }

    private suspend fun reconnectWhenNoFileRequests(transport: ReconnectableDataTransport, fileRequests: ReceiveChannel<Unit>): Nothing {
        while (true) {
            withTimeoutOrNull(NO_FILE_REQUEST_TIMEOUT) { fileRequests.receive() }
                ?: reconnect(transport, "no file request from the receiver for $NO_FILE_REQUEST_TIMEOUT")
        }
    }

    private suspend fun reconnectOrGiveUp(transport: ReconnectableDataTransport, reason: String): Nothing {
        if (reconnectsWithoutAck.incrementAndGet() > RECONNECTS_WITHOUT_ACK_LIMIT) {
            Timber.w("DeviceTransferSender: $reason after $RECONNECTS_WITHOUT_ACK_LIMIT reconnects without an ack, giving up")
            reconnectLimitReached.complete(Unit)
            awaitCancellation()
        }
        reconnect(transport, reason)
    }

    private suspend fun reconnect(transport: ReconnectableDataTransport, reason: String): Nothing {
        Timber.w("DeviceTransferSender: $reason, reconnecting")
        transport.reconnect()
        awaitCancellation()
    }

    private suspend fun awaitCancelRequest(): DeviceTransferSenderOutcome {
        cancelRequest.await()
        return DeviceTransferSenderOutcome.Cancelled
    }

    private suspend fun awaitReconnectLimit(): DeviceTransferSenderOutcome {
        reconnectLimitReached.await()
        return DeviceTransferSenderOutcome.ReceiverNotAcking
    }

    private suspend fun sendAbort(transport: ReconnectableDataTransport, reason: DeviceTransferAbortReason) {
        withTimeoutOrNull(ABORT_SEND_TIMEOUT) {
            transport.sendControl(DeviceTransferControl.Abort(reason))
            transport.awaitSendBufferEmpty()
        } ?: Timber.w("DeviceTransferSender: abort $reason not delivered within $ABORT_SEND_TIMEOUT")
    }

    private fun DeviceTransferControl.toSenderOutcome(): DeviceTransferSenderOutcome? = when (this) {
        DeviceTransferControl.ReceiverCompleted -> DeviceTransferSenderOutcome.Completed
        is DeviceTransferControl.Abort -> DeviceTransferSenderOutcome.AbortedByReceiver(reason)
        is DeviceTransferControl.SenderStarted,
        DeviceTransferControl.SenderCompleted,
        is DeviceTransferControl.Resume -> null
    }
}
