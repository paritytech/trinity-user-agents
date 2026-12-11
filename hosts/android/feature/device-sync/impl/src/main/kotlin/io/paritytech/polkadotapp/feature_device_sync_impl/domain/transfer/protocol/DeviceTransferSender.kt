package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.sendSyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.subscribeSyncMessages
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.sendControl
import io.paritytech.polkadotapp.feature_device_sync_impl.data.transfer.subscribeControls
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileChannelRegistry
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.fileTransfer.SyncFileTransfer
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.launch

class DeviceTransferSender(
    private val sequencer: DeviceTransferSenderSequencer,
    private val ourDeviceKeypairProvider: OurDeviceKeypairProvider,
    private val fileTransferFactory: SyncFileTransfer.Factory,
) {
    private companion object {
        const val FILE_PEER_LOG_ID = "device-transfer-receiver"
    }

    private val cancelRequest = CompletableDeferred<Unit>()
    private val fileChannels = SyncFileChannelRegistry()

    fun cancel() {
        cancelRequest.complete(Unit)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    suspend fun run(transport: DataTransport): DeviceTransferSenderOutcome = transport.state
        .filter { it == DataTransportState.Open }
        .mapLatest { runOverConnection(transport) }
        .first()

    private suspend fun runOverConnection(transport: DataTransport): DeviceTransferSenderOutcome = raceFirst(
        { awaitReceiverEnd(transport) },
        { awaitCancelRequest(transport) },
        { serveFiles(transport) },
        { sendFromResume(transport) },
    )

    private suspend fun awaitReceiverEnd(transport: DataTransport): DeviceTransferSenderOutcome {
        return transport.subscribeControls()
            .mapNotNull { control -> control.toSenderOutcome() }
            .first()
    }

    private suspend fun serveFiles(transport: DataTransport): Nothing {
        fileTransferFactory.createForDeviceTransfer(transport, FILE_PEER_LOG_ID, fileChannels).run()
        awaitCancellation()
    }

    private suspend fun sendFromResume(transport: DataTransport): Nothing = coroutineScope {
        val acks = Channel<UInt>(Channel.UNLIMITED)

        launch(start = CoroutineStart.UNDISPATCHED) {
            transport.subscribeSyncMessages().collect { message ->
                if (message is SyncMessage.Ack) acks.send(message.updateId)
            }
        }

        val resume = transport.subscribeControls().filterIsInstance<DeviceTransferControl.Resume>().first()
        sendSteps(transport, sequencer.stepsFrom(resume.fromTimePoint), acks)
        awaitCancellation()
    }

    private suspend fun sendSteps(
        transport: DataTransport,
        steps: Flow<DeviceTransferSenderStep>,
        acks: ReceiveChannel<UInt>,
    ) {
        steps.collect { step ->
            when (step) {
                is DeviceTransferSenderStep.Started -> {
                    val deviceKey = ourDeviceKeypairProvider.get().privateKey
                    transport.sendControl(DeviceTransferControl.SenderStarted(deviceKey, step.totalChanges))
                }

                is DeviceTransferSenderStep.Update -> {
                    transport.sendSyncMessage(SyncMessage.Update(step.update))
                    awaitAck(step.update.id, acks)
                }
            }
        }

        transport.sendControl(DeviceTransferControl.SenderCompleted)
    }

    private suspend fun awaitAck(updateId: UInt, acks: ReceiveChannel<UInt>) {
        do {
            val ackedId = acks.receive()
        } while (ackedId != updateId)
    }

    private suspend fun awaitCancelRequest(transport: DataTransport): DeviceTransferSenderOutcome {
        cancelRequest.await()
        transport.sendControl(DeviceTransferControl.Abort(DeviceTransferAbortReason.USER_CANCELLED))
        return DeviceTransferSenderOutcome.Cancelled
    }

    private fun DeviceTransferControl.toSenderOutcome(): DeviceTransferSenderOutcome? = when (this) {
        DeviceTransferControl.ReceiverCompleted -> DeviceTransferSenderOutcome.Completed
        is DeviceTransferControl.Abort -> DeviceTransferSenderOutcome.AbortedByReceiver(reason)
        is DeviceTransferControl.SenderStarted,
        DeviceTransferControl.SenderCompleted,
        is DeviceTransferControl.Resume -> null
    }
}
