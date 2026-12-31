package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.mockk.coEvery
import io.mockk.coVerifySequence
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.feature_chats_api.domain.devices.BroadcastDeviceLifecycleUseCase
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import io.paritytech.polkadotapp.test_shared.pairedDesktop
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.runBlocking
import org.junit.Test
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedHostRemoval
import uniffi.truapi.PairedSsoPeer

class PairedHostsCoordinatorTest {
    private val desktop = pairedDesktop()
    private val laptop = PairedSsoPeer(ByteArray(32) { 3 }, ByteArray(32) { 4 })
    private val pairedHosts = mockk<PairedHosts>()
    private val broadcasts = mockk<BroadcastDeviceLifecycleUseCase>()

    @Test
    fun `contacts are told of a host the core removes`() = runBlocking<Unit> {
        coEvery { broadcasts.broadcastDeviceRemoved(any()) } returns Result.success(Unit)

        follow(PairedHostChange.Removed(laptop, PairedHostRemoval.PEER_DISCONNECTED))

        coVerifySequence { broadcasts.broadcastDeviceRemoved(laptop.statementAccountId.intoAccountId()) }
    }

    @Test
    fun `a change contacts could not be told of does not stop the changes that follow`() = runBlocking<Unit> {
        coEvery { broadcasts.broadcastDeviceRemoved(any()) } throws IllegalStateException("closed")
        coEvery { broadcasts.broadcastDeviceAdded(any(), any()) } returns Result.success(Unit)

        follow(PairedHostChange.Removed(laptop, PairedHostRemoval.UNPAIRED_HERE), PairedHostChange.Added(desktop))

        coVerifySequence {
            broadcasts.broadcastDeviceRemoved(laptop.statementAccountId.intoAccountId())
            broadcasts.broadcastDeviceAdded(
                desktop.peer.statementAccountId.intoAccountId(),
                desktop.peer.encryptionPublicKey.requireX25519PublicKey(),
            )
        }
    }

    private suspend fun follow(vararg changes: PairedHostChange) {
        every { pairedHosts.serve() } returns flowOf(*changes)

        PairedHostsCoordinator(pairedHosts, broadcasts).run()
    }
}
