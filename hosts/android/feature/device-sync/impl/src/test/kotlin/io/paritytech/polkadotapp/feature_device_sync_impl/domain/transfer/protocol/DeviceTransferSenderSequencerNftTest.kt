package io.paritytech.polkadotapp.feature_device_sync_impl.domain.transfer.protocol

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.storage.DatabaseWriteLock
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplyRemoteChatMessageUseCase.MessagePageForSync
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine.SyncEntity
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftBatch
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftCheque
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreDeviceTransferBatch
import uniffi.truapi.CoreDeviceTransferEntityKey
import uniffi.truapi.DeviceTransferNftBatch
import uniffi.truapi.TransferredCheque
import kotlin.time.Instant

class DeviceTransferSenderSequencerNftTest {
    private val coreDeviceTransferUseCase = mockk<CoreDeviceTransferUseCase>()
    private val messages = mockk<ApplyRemoteChatMessageUseCase> {
        coEvery { countMessagesForSync(any(), any()) } returns 0
        coEvery { getMessagePageForSync(any(), any(), any(), any()) } returns MessagePageForSync(emptyList(), nextCursor = null)
    }
    private val sequencer = DeviceTransferSenderSequencer(
        contactCollector = mockk { coEvery { collect(any()) } returns emptyList() },
        chatStateCollector = mockk { coEvery { collect(any()) } returns emptyList() },
        seenStateCollector = mockk { coEvery { collect(any()) } returns emptyList() },
        coinageStateCollector = mockk { coEvery { collect(any()) } returns emptyList() },
        nftCollector = NftEntityCollector(coreDeviceTransferUseCase),
        applyRemoteChatMessageUseCase = messages,
        updateIdProvider = mockk { coEvery { nextId() } returnsMany (1u..20u).toList() },
        timeProvider = mockk { every { now() } returns Instant.fromEpochMilliseconds(1_000) },
        databaseWriteLock = NoContentionWriteLock,
    )

    // Rounds repeat until one is empty, so NFT data in every round would keep the transfer from ending.
    @Test
    fun `sends the NFT data once per connection`() = runTest {
        withCoreExporting(nftBatch(cheques = listOf(nftCheque())))

        val steps = sequencer.stepsFrom(checkpoint = null).toList()

        assertEquals(listOf("NftPurses", "NftHandoffs", "NftCheques"), steps.sentEntities().map { it::class.simpleName })
        assertEquals(3, steps.announcedChanges())
    }

    // The receiver may have lost any of it with the connection, and a checkpoint covers only messages.
    @Test
    fun `sends all NFT data again after a reconnect`() = runTest {
        withCoreExporting(nftBatch(cheques = emptyList()))
        sequencer.stepsFrom(checkpoint = null).toList()

        val stepsAfterReconnect = sequencer.stepsFrom(checkpoint = Instant.fromEpochMilliseconds(900)).toList()

        assertEquals(listOf("NftPurses", "NftHandoffs"), stepsAfterReconnect.sentEntities().map { it::class.simpleName })
    }

    @Test
    fun `leaves out a cheque larger than one message and sends the others`() = runTest {
        val sendable = nftCheque()
        withCoreExporting(nftBatch(cheques = listOf(nftCheque(encodedCheque = ByteArray(70_000)), sendable)))

        val steps = sequencer.stepsFrom(checkpoint = null).toList()

        assertEquals(listOf(sendable), steps.sentCheques())
    }

    @Test
    fun `finishes without NFT data when the core cannot export it`() = runTest {
        coEvery { coreDeviceTransferUseCase.export(any()) } returns Result.failure(IllegalStateException("no database"))

        val steps = sequencer.stepsFrom(checkpoint = null).toList()

        assertEquals(emptyList<SyncEntity>(), steps.sentEntities())
        assertEquals(0, steps.announcedChanges())
    }

    private fun withCoreExporting(batch: DeviceTransferNftBatch) {
        coEvery { coreDeviceTransferUseCase.export(CoreDeviceTransferEntityKey.NFT) } returns
            Result.success(CoreDeviceTransferBatch.Nft(batch))
    }

    private fun List<DeviceTransferSenderStep>.sentEntities(): List<SyncEntity> =
        filterIsInstance<DeviceTransferSenderStep.Update>().flatMap { it.update.entities }

    private fun List<DeviceTransferSenderStep>.sentCheques(): List<TransferredCheque> =
        sentEntities().filterIsInstance<SyncEntity.NftCheques>().flatMap { it.cheques }

    private fun List<DeviceTransferSenderStep>.announcedChanges(): Int =
        filterIsInstance<DeviceTransferSenderStep.Started>().single().totalChanges

    private object NoContentionWriteLock : DatabaseWriteLock {
        override suspend fun <T> withWriteLock(block: suspend () -> T): T = block()
    }
}
