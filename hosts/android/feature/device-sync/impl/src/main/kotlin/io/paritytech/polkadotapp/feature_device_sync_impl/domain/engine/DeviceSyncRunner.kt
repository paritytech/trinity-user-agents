package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.paritytech.polkadotapp.common.data.storage.DatabaseWriteLock
import io.paritytech.polkadotapp.common.data.storage.lastMillisecondWithAllWritesCommitted
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement
import io.paritytech.polkadotapp.feature_device_sync_impl.data.storage.SyncUpdateIdProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.SyncEntityChunker
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.sendSyncMessage
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.subscribeSyncMessages
import io.paritytech.polkadotapp.tools_media_connection_api.domain.PeerChannel
import io.paritytech.polkadotapp.tools_media_connection_api.domain.models.isTerminal
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import timber.log.Timber
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

/**
 * Runs the device-sync data protocol over an already-open [PeerChannel] until it goes terminal:
 * push entities accumulated since the peer's checkpoint, apply inbound updates, advance the
 * checkpoint on ack. The connection lifecycle (open / reconnect) is owned by [DeviceSyncEngine].
 */
class DeviceSyncRunner(
    private val peerLogId: String,
    private val advanceCheckpoint: suspend (Instant) -> Unit,
    private val updateIdProvider: SyncUpdateIdProvider,
    private val collectors: List<SyncEntityCollector>,
    private val applier: SyncEntityApplier,
    private val localSyncTrigger: LocalSyncTrigger,
    private val databaseWriteLock: DatabaseWriteLock,
    private val timeProvider: TimeProvider,
) {
    private companion object {
        private val ACK_TIMEOUT = 30.seconds

        private val UPDATE_ENTITY_BUDGET = 60.kilobytes
    }

    private val retrySignal = MutableSharedFlow<Unit>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)

    private val chunker = SyncEntityChunker(UPDATE_ENTITY_BUDGET)

    @Volatile
    private var pendingAcks: Map<SyncUpdateId, CompletableDeferred<Unit>> = emptyMap()

    /** Runs until [channel] goes terminal, then returns so the engine can rebuild. */
    suspend fun run(channel: PeerChannel, syncedThrough: Instant) = coroutineScope {
        try {
            val syncJob = launch {
                channel.dataTransport.subscribeSyncMessages()
                    .onEach { channel.handleIncoming(it) }
                    .launchIn(this)
                channel.runActiveSync(syncedThrough)
            }
            channel.connectionState.first { it.isTerminal() }
            Timber.w("DeviceSyncRunner: connection to $peerLogId went terminal — reconnecting")
            syncJob.cancelAndJoin()
        } finally {
            pendingAcks = emptyMap()
        }
    }

    private suspend fun PeerChannel.runActiveSync(syncedThrough: Instant) {
        var checkpoint = syncedThrough
        merge(localSyncTrigger.observe(), retrySignal)
            .conflate()
            .collect { checkpoint = runSyncRound(checkpoint) }
    }

    private suspend fun PeerChannel.runSyncRound(checkpoint: Instant): Instant {
        val committedThrough = databaseWriteLock.lastMillisecondWithAllWritesCommitted(timeProvider::now)
        val timePoint = Instant.fromEpochMilliseconds(committedThrough.toEpochMilliseconds())
        val entities = collectors.collectAll(checkpoint)

        // Every update of the round carries the same timePoint: the checkpoint advances only once all are acked.
        val updates = chunker.chunk(entities).map { batch ->
            SyncUpdate(id = updateIdProvider.nextId(), entities = batch, timePoint = timePoint)
        }
        val acks = updates.associate { it.id to CompletableDeferred<Unit>() }
        pendingAcks = acks

        updates.forEachIndexed { index, update ->
            dataTransport.sendSyncMessage(SyncMessage.Update(update))
            Timber.i(
                "DeviceSyncRunner: pushed update id=${update.id} (${index + 1}/${updates.size}) to $peerLogId — ${update.entities.summary()}"
            )
        }

        val unacked = updates.firstOrNull { update ->
            withTimeoutOrNull(ACK_TIMEOUT) { acks.getValue(update.id).await() } == null
        }
        pendingAcks = emptyMap()

        if (unacked != null) {
            Timber.w("DeviceSyncRunner: no ack for update id=${unacked.id} within $ACK_TIMEOUT — re-arming retry")
            retrySignal.emit(Unit)
            return checkpoint
        }

        val syncedThrough = maxOf(checkpoint, timePoint)
        advanceCheckpoint(syncedThrough)
        Timber.i("DeviceSyncRunner: acked ${updates.size} updates, advanced checkpoint for $peerLogId to $syncedThrough")
        return syncedThrough
    }

    private suspend fun PeerChannel.handleIncoming(message: SyncMessage) {
        when (message) {
            is SyncMessage.Update -> {
                Timber.i("DeviceSyncRunner: applying update id=${message.update.id} from $peerLogId — ${message.update.entities.summary()}")
                applier.apply(message.update, messagePlacement = SyncedMessagePlacement.BY_TIMESTAMP)
                dataTransport.sendSyncMessage(SyncMessage.Ack(message.update.id))
                Timber.i("DeviceSyncRunner: applied update id=${message.update.id} from $peerLogId, sent ack")
            }

            is SyncMessage.Ack -> applyAck(message.updateId)
        }
    }

    private fun applyAck(updateId: SyncUpdateId) {
        val pending = pendingAcks[updateId]
        if (pending != null) {
            pending.complete(Unit)
        } else {
            Timber.w("DeviceSyncRunner: received ack for unknown/stale update id=$updateId from $peerLogId")
        }
    }
}

internal fun List<SyncEntity>.summary(): String {
    val devices = filterIsInstance<SyncEntity.Devices>().sumOf { it.devices.size }
    val added = filterIsInstance<SyncEntity.ChatsAdded>().sumOf { it.contacts.size }
    val removed = filterIsInstance<SyncEntity.ChatsRemoved>().sumOf { it.contacts.size }
    val messages = filterIsInstance<SyncEntity.Messages>().sumOf { it.messages.size }
    return "Devices=$devices, ChatsAdded=$added, ChatsRemoved=$removed, Messages=$messages"
}
