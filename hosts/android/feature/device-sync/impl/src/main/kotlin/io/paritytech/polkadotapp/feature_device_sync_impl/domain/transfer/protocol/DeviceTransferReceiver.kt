package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.domain.model.DataByteArray
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase.Placement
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
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.raceFirst
import io.paritytech.polkadotapp.feature_statement_store_api.domain.OurDeviceKeypairProvider
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransport
import io.paritytech.polkadotapp.tools_media_connection_api.domain.DataTransportState
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.update
import timber.log.Timber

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
    }

    private val cancelRequest = CompletableDeferred<Unit>()
    private val fileChannels = SyncFileChannelRegistry()
    private val mutableProgress = MutableStateFlow<DeviceTransferProgress>(
        DeviceTransferProgress.Syncing(appliedChanges = 0, totalChanges = 0)
    )

    val progress: StateFlow<DeviceTransferProgress> = mutableProgress.asStateFlow()

    fun cancel() {
        cancelRequest.complete(Unit)
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    suspend fun run(transport: DataTransport): DeviceTransferReceiverOutcome = transport.state
        .filter { it == DataTransportState.Open }
        .mapLatest { runOverConnection(transport) }
        .first()

    private suspend fun runOverConnection(transport: DataTransport): DeviceTransferReceiverOutcome {
        val senderStarted = CompletableDeferred<Unit>()
        val senderCompleted = CompletableDeferred<Unit>()

        return raceFirst(
            { applyUpdates(transport, senderStarted) },
            { handleControls(transport, senderStarted, senderCompleted) },
            { serveFiles(transport) },
            { awaitCancelRequest(transport) },
            { complete(transport, senderCompleted) },
        )
    }

    private suspend fun applyUpdates(transport: DataTransport, senderStarted: CompletableDeferred<Unit>): Nothing {
        transport.subscribeSyncMessages().collect { message ->
            if (message is SyncMessage.Update) {
                senderStarted.await()
                apply(transport, message.update)
            }
        }
        awaitCancellation()
    }

    private suspend fun handleControls(
        transport: DataTransport,
        senderStarted: CompletableDeferred<Unit>,
        senderCompleted: CompletableDeferred<Unit>,
    ): DeviceTransferReceiverOutcome {
        return transport.subscribeControls()
            .mapNotNull { control -> handleControl(control, senderStarted, senderCompleted) }
            .first()
    }

    private suspend fun serveFiles(transport: DataTransport): Nothing {
        fileTransferFactory.createForDeviceTransfer(transport, FILE_PEER_LOG_ID, fileChannels).run()
        awaitCancellation()
    }

    private suspend fun complete(transport: DataTransport, senderCompleted: CompletableDeferred<Unit>): DeviceTransferReceiverOutcome {
        transport.sendControl(DeviceTransferControl.Resume(checkpointStorage.getCheckpoint(senderInstallationId)))
        senderCompleted.await()
        pullFiles()
        transport.sendControl(DeviceTransferControl.ReceiverCompleted)
        return DeviceTransferReceiverOutcome.Completed
    }

    private suspend fun apply(transport: DataTransport, update: SyncUpdate) {
        if (update.entities.isEmpty()) {
            checkpointStorage.saveCheckpoint(senderInstallationId, update.timePoint)
        } else {
            applier.apply(update, messagePlacement = Placement.AFTER_EXISTING)
            addAppliedChanges(update.entities.itemCount())
        }

        transport.sendSyncMessage(SyncMessage.Ack(update.id))
    }

    private fun addAppliedChanges(count: Int) {
        mutableProgress.update { progress ->
            when (progress) {
                is DeviceTransferProgress.Syncing -> progress.copy(appliedChanges = progress.appliedChanges + count)
                is DeviceTransferProgress.Files -> progress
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

    private suspend fun awaitCancelRequest(transport: DataTransport): DeviceTransferReceiverOutcome {
        cancelRequest.await()
        transport.sendControl(DeviceTransferControl.Abort(DeviceTransferAbortReason.USER_CANCELLED))
        return DeviceTransferReceiverOutcome.Cancelled
    }
}
