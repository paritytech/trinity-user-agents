package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.paritytech.polkadotapp.common.data.storage.DatabaseWriteLock
import io.paritytech.polkadotapp.common.data.storage.lastMillisecondWithAllWritesCommitted
import io.paritytech.polkadotapp.common.data.time.TimeProvider
import io.paritytech.polkadotapp.common.utils.InformationSize.Companion.kilobytes
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.model.ChatMessageSyncCursor
import io.paritytech.polkadotapp.feature_device_sync_impl.data.storage.SyncUpdateIdProvider
import io.paritytech.polkadotapp.feature_device_sync_impl.data.sync.SyncEntityChunker
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ChatStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ChatStateEntityCollector.Companion.NOTHING_SYNCED_CHECKPOINT
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.CoinageStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.ContactEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SeenStateEntityCollector
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncUpdate
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.itemCount
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.FlowCollector
import kotlinx.coroutines.flow.flow
import javax.inject.Inject
import kotlin.time.Instant

sealed interface DeviceTransferSenderStep {
    class Started(val totalChanges: Int) : DeviceTransferSenderStep

    class Update(val update: SyncUpdate) : DeviceTransferSenderStep
}

class DeviceTransferSenderSequencer @Inject constructor(
    private val contactCollector: ContactEntityCollector,
    private val chatStateCollector: ChatStateEntityCollector,
    private val seenStateCollector: SeenStateEntityCollector,
    private val coinageStateCollector: CoinageStateEntityCollector,
    private val nftCollector: NftEntityCollector,
    private val applyRemoteChatMessageUseCase: ApplyRemoteChatMessageUseCase,
    private val updateIdProvider: SyncUpdateIdProvider,
    private val timeProvider: TimeProvider,
    private val databaseWriteLock: DatabaseWriteLock,
) {
    private val chunker = SyncEntityChunker(UPDATE_ENTITY_BUDGET)

    fun stepsFrom(checkpoint: Instant?): Flow<DeviceTransferSenderStep> = flow {
        var round = Round(
            stateChangedAfter = NOTHING_SYNCED_CHECKPOINT,
            messagesUpdatedAfter = checkpoint ?: NOTHING_SYNCED_CHECKPOINT,
            messagesUpdatedUpTo = null,
            end = databaseWriteLock.lastMillisecondWithAllWritesCommitted(timeProvider::now),
        )
        var chatState = collectChatState(round)
        // NFT data does not change during a transfer, so only the first round of a connection sends it.
        var trailingState = collectTrailingState(round) + nftCollector.collect(maxItemSize = UPDATE_ENTITY_BUDGET)
        val messageCount = applyRemoteChatMessageUseCase.countMessagesForSync(round.messagesUpdatedAfter, round.messagesUpdatedUpTo)
        emit(DeviceTransferSenderStep.Started(chatState.itemCount() + messageCount + trailingState.itemCount()))

        while (emitRound(round, chatState, trailingState) > 0) {
            val end = databaseWriteLock.lastMillisecondWithAllWritesCommitted(timeProvider::now)
            round = Round(stateChangedAfter = round.end, messagesUpdatedAfter = round.end, messagesUpdatedUpTo = end, end = end)
            chatState = collectChatState(round)
            trailingState = collectTrailingState(round)
        }
    }

    private suspend fun collectTrailingState(round: Round): List<SyncEntity> {
        return seenStateCollector.collect(round.stateChangedAfter) + coinageStateCollector.collect(round.stateChangedAfter)
    }

    private suspend fun collectChatState(round: Round): List<SyncEntity> {
        val chatState = contactCollector.collect(round.stateChangedAfter) + chatStateCollector.collect(round.stateChangedAfter)
        return chatState.filterNot { it is SyncEntity.ChatsRemoved }
    }

    private suspend fun FlowCollector<DeviceTransferSenderStep>.emitRound(
        round: Round,
        chatState: List<SyncEntity>,
        trailingState: List<SyncEntity>,
    ): Int {
        var itemCount = emitChanges(round, chatState)
        var cursor: ChatMessageSyncCursor? = null

        do {
            val page = applyRemoteChatMessageUseCase.getMessagePageForSync(
                updatedAfter = round.messagesUpdatedAfter,
                updatedUpTo = round.messagesUpdatedUpTo,
                after = cursor,
                limit = MESSAGE_PAGE_SIZE,
            )
            itemCount += emitChanges(round, listOfNotNull(page.messages.takeIf { it.isNotEmpty() }?.let(SyncEntity::Messages)))
            cursor = page.nextCursor
        } while (cursor != null)

        itemCount += emitChanges(round, trailingState)
        emit(DeviceTransferSenderStep.Update(SyncUpdate(updateIdProvider.nextId(), emptyList(), round.end)))
        return itemCount
    }

    private suspend fun FlowCollector<DeviceTransferSenderStep>.emitChanges(round: Round, entities: List<SyncEntity>): Int {
        chunker.chunk(entities).forEach { chunk ->
            val update = SyncUpdate(updateIdProvider.nextId(), chunk, round.messagesUpdatedAfter)
            emit(DeviceTransferSenderStep.Update(update))
        }
        return entities.itemCount()
    }

    private class Round(
        val stateChangedAfter: Instant,
        val messagesUpdatedAfter: Instant,
        val messagesUpdatedUpTo: Instant?,
        val end: Instant,
    )

    private companion object {
        const val MESSAGE_PAGE_SIZE = 200
        val UPDATE_ENTITY_BUDGET = 60.kilobytes
    }
}
