package io.paritytech.polkadotapp.feature_device_sync_impl.domain.session

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.utils.CollectionDiffer
import io.paritytech.polkadotapp.common.utils.diffed
import io.paritytech.polkadotapp.feature_account_api.domain.model.MetaAccount
import io.paritytech.polkadotapp.feature_statement_store_api.domain.CommunicationSessionCreator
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

    private var currentWallet = wallet(3)
    private val sessionCreators = mockk<CommunicationSessionCreator.Factory> {
        every { create(any<MetaAccount>(), any()) } returns mockk(relaxed = true)
    }

    @Test
    fun `a re-pair with the same keys in the same second replaces the sync session`() = runTest {
        val diff = replaceSession()

        assertEquals(1L to 2L, diff.removed.single().host.pairingId to diff.added.single().host.pairingId)
    }

    @Test
    fun `a session after a wallet switch signs with the new wallet`() = runTest {
        val nextWallet = wallet(4)

        val diff = replaceSession(nextWallet)

        assertEquals(ByteArray(32) { 4 }.intoAccountId(), diff.added.single().ourStatementAccountId)
        verify { sessionCreators.create(nextWallet, any()) }
    }

    private fun TestScope.replaceSession(nextWallet: MetaAccount = currentWallet): CollectionDiffer.Diff<OwnDeviceSession> {
        val manager = manager()
        try {
            val changes = mutableListOf<CollectionDiffer.Diff<OwnDeviceSession>>()
            backgroundScope.launch { manager.observeSessions().diffed().toList(changes) }
            manager.startSubscriptions()
            runCurrent()

            currentWallet = nextWallet
            hosts.value = listOf(desktop.copy(pairingId = 2L))
            runCurrent()

            return changes.last()
        } finally {
            manager.cancel()
        }
    }

    private fun wallet(id: Byte) = mockk<MetaAccount> {
        every { accountIdIn(any()) } returns ByteArray(32) { id }.intoAccountId()
    }

    private fun TestScope.manager() = DevicesSessionManager(
        sessionCreatorFactory = sessionCreators,
        communicationEncryptionFactory = mockk { coEvery { createWithDeviceKeypair(any()) } returns mockk() },
        accountRepository = mockk { coEvery { getWalletAccount() } answers { currentWallet } },
        chainRegistry = mockk { coEvery { peopleChain() } returns mockk() },
        pairedHosts = mockk { every { observe() } returns hosts },
        dispatchers = testDispatchers(),
    )
}
