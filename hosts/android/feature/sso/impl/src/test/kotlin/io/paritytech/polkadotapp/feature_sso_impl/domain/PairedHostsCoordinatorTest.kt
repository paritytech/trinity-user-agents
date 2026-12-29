package io.paritytech.polkadotapp.feature_sso_impl.domain

import io.mockk.coEvery
import io.mockk.coVerifySequence
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.domain.model.intoAccountId
import io.paritytech.polkadotapp.common.domain.model.requireX25519PublicKey
import io.paritytech.polkadotapp.feature_chats_api.domain.devices.BroadcastDeviceLifecycleUseCase
import io.paritytech.polkadotapp.feature_sso_api.domain.PairedHosts
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Test
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedHostRemoval
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata

class PairedHostsCoordinatorTest {
    private val desktop = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 })
    private val laptop = PairedSsoPeer(ByteArray(32) { 3 }, ByteArray(32) { 4 })
    private val pairedHosts = mockk<PairedHosts>()
    private val broadcasts = mockk<BroadcastDeviceLifecycleUseCase> {
        coEvery { broadcastDeviceAdded(any(), any()) } returns Result.success(Unit)
        coEvery { broadcastDeviceRemoved(any()) } returns Result.success(Unit)
    }

    /** Contacts encrypt to every device of the user, so they hear of each host the core adds. */
    @Test
    fun `contacts are told of a host the core pairs`() = runTest {
        follow(added(desktop))

        coVerifySequence { broadcasts.toldAdded(desktop) }
    }

    /**
     * A host the pairing host disconnected is removed by the core alone, so the change is the only notice the app
     * gets, and contacts would otherwise keep sending to that device.
     */
    @Test
    fun `contacts are told of a host the core removes`() = runTest {
        follow(PairedHostChange.Removed(desktop, PairedHostRemoval.PEER_DISCONNECTED))

        coVerifySequence { broadcasts.broadcastDeviceRemoved(desktop.statementAccountId.intoAccountId()) }
    }

    /** The changes come in one stream for as long as the app runs, and one bad change must not end it. */
    @Test
    fun `a change contacts could not be told of does not stop the changes that follow`() = runTest {
        coEvery { broadcasts.broadcastDeviceRemoved(any()) } throws IllegalStateException("closed")

        follow(PairedHostChange.Removed(desktop, PairedHostRemoval.UNPAIRED_HERE), added(laptop))

        coVerifySequence {
            broadcasts.broadcastDeviceRemoved(desktop.statementAccountId.intoAccountId())
            broadcasts.toldAdded(laptop)
        }
    }

    private fun added(peer: PairedSsoPeer) =
        PairedHostChange.Added(PairedHost(peer, PairingProposalMetadata(null, null, null, null, null), 0uL))

    private suspend fun BroadcastDeviceLifecycleUseCase.toldAdded(peer: PairedSsoPeer) = broadcastDeviceAdded(
        peer.statementAccountId.intoAccountId(),
        peer.encryptionPublicKey.requireX25519PublicKey(),
    )

    private suspend fun follow(vararg changes: PairedHostChange) {
        every { pairedHosts.serve() } returns flowOf(*changes)

        PairedHostsCoordinator(pairedHosts, broadcasts).run()
    }
}
