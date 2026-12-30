package io.paritytech.polkadotapp.feature_device_sync_impl.domain.session

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.CollectionDiffer
import io.paritytech.polkadotapp.common.utils.diffed
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

@OptIn(ExperimentalCoroutinesApi::class)
class DevicesSessionManagerTest {
    private val desktop = PairedHost(
        pairingId = 1L,
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
        pairedAt = 1_700_000_000uL,
    )
    private val hosts = MutableStateFlow(listOf(desktop))

    @Test
    fun `a re-pair with the same keys in the same second replaces the sync engine`() = runTest {
        val manager = manager()
        try {
            val changes = mutableListOf<CollectionDiffer.Diff<OwnDeviceSession>>()
            backgroundScope.launch { manager.observeSessions().diffed().toList(changes) }
            manager.startSubscriptions()
            runCurrent()

            hosts.value = listOf(desktop.copy(pairingId = 2L))
            runCurrent()

            val diff = changes.last()
            assertEquals(1L to 2L, diff.removed.single().host.pairingId to diff.added.single().host.pairingId)
        } finally {
            manager.cancel()
        }
    }

    private fun TestScope.manager(): DevicesSessionManager {
        val wallet = mockk<MetaAccount> {
            every { accountIdIn(any()) } returns ByteArray(32).intoAccountId()
        }
        return DevicesSessionManager(
            sessionCreatorFactory = mockk { every { create(wallet, any()) } returns mockk(relaxed = true) },
            communicationEncryptionFactory = mockk { coEvery { createWithDeviceKeypair(any()) } returns mockk() },
            accountRepository = mockk { coEvery { getWalletAccount() } returns wallet },
            chainRegistry = mockk { coEvery { peopleChain() } returns mockk() },
            pairedHosts = mockk { every { observe() } returns hosts },
            dispatchers = testDispatchers(),
        )
    }
}
