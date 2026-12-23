package io.paritytech.polkadotapp.feature_device_sync_impl.domain.engine

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_chats_api.domain.interactors.ApplySyncedChatStateUseCase
import io.paritytech.polkadotapp.feature_chats_api.domain.model.SyncedMessagePlacement
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftCheque
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftHandoff
import io.paritytech.polkadotapp.feature_device_sync_impl.domain.nftPurse
import io.paritytech.polkadotapp.feature_products_api.domain.deviceTransfer.CoreDeviceTransferUseCase
import io.paritytech.polkadotapp.test_shared.assertSuccess
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.CoreDeviceTransferBatch
import kotlin.time.Instant

class SyncEntityApplierNftTest {
    private val coreDeviceTransferUseCase = mockk<CoreDeviceTransferUseCase>()
    private val chatStateUseCase = mockk<ApplySyncedChatStateUseCase>(relaxed = true)
    private val applier = SyncEntityApplier(
        addContactUseCase = mockk(),
        removeContactUseCase = mockk(),
        applyRemoteChatMessageUseCase = mockk(),
        applySyncedChatStateUseCase = chatStateUseCase,
        coinageStateSyncUseCase = mockk(),
        coreDeviceTransferUseCase = coreDeviceTransferUseCase,
    )

    @Test
    fun `gives every received NFT entity to the core`() = runTest {
        val purse = nftPurse()
        val handoff = nftHandoff()
        val cheque = nftCheque()
        val received = withCoreApplyResult(Result.success(Unit))

        val entities = listOf(
            SyncEntity.NftPurses(listOf(purse)),
            SyncEntity.NftHandoffs(listOf(handoff)),
            SyncEntity.NftCheques(listOf(cheque)),
        )
        val result = applyUntilFirstFailure(entities)

        assertSuccess(result)
        assertEquals(listOf(purse), received.flatMap { it.v1.ledger.purses })
        assertEquals(listOf(handoff), received.flatMap { it.v1.ledger.handoffs })
        assertEquals(listOf(cheque), received.flatMap { it.v1.cheques })
    }

    // The receiver acknowledges an update only when it was applied, so a failure here would stop the whole transfer.
    @Test
    fun `applies the rest of an update when the core cannot store its NFT data`() = runTest {
        withCoreApplyResult(Result.failure(IllegalStateException("no session")))

        val result = applyUntilFirstFailure(listOf(SyncEntity.NftPurses(listOf(nftPurse())), SyncEntity.ChatsSeenStateUpdated(emptyList())))

        assertSuccess(result)
        coVerify { chatStateUseCase.applySeenStates(emptyList()) }
    }

    private fun withCoreApplyResult(result: Result<Unit>): List<CoreDeviceTransferBatch.Nft> {
        val batches = mutableListOf<CoreDeviceTransferBatch.Nft>()
        coEvery { coreDeviceTransferUseCase.apply(any()) } coAnswers {
            batches += firstArg<CoreDeviceTransferBatch>() as CoreDeviceTransferBatch.Nft
            result
        }
        return batches
    }

    private suspend fun applyUntilFirstFailure(entities: List<SyncEntity>) = applier.applyUntilFirstFailure(
        SyncUpdate(id = 1u, entities = entities, timePoint = Instant.fromEpochMilliseconds(1_000)),
        messagePlacement = SyncedMessagePlacement.SENDER_ORDER,
    )
}
