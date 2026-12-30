package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.TrUAPIHostRuntime
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.DeviceSyncCheckpoint
import uniffi.truapi.DeviceSyncException
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIPairedHostsTest {
    private val desktop = PairedHost(
        pairingId = 1L,
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
        pairedAt = 1_700_000_000uL,
    )
    private val walletSwitches = MutableStateFlow(0)
    private val hostChanges = MutableSharedFlow<PairedHostChange>()
    private val added = PairedHostChange.Added(desktop)
    private val serves = mutableListOf<String>()
    private val runtime = mockk<TrUAPIHostRuntime>()
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider>()
    private val pairedHosts = TrUAPIPairedHosts(runtimeProvider, PendingHostPairing())

    /**
     * The core serves once and stops when any caller does. A screen that is replaced overlaps the one that replaces
     * it, and the old one stopping late must not leave the new one unserved.
     */
    @Test
    fun `a second caller is served once the first has stopped`() = runTest(UnconfinedTestDispatcher()) {
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        withServing()

        val changes = mutableListOf<PairedHostChange>()
        val first = launch { pairedHosts.serve().toList(changes) }
        val second = launch { pairedHosts.serve().collect() }
        assertEquals(listOf("started") to listOf<PairedHostChange>(added), serves to changes)

        first.cancelAndJoin()

        assertEquals(listOf("started", "stopped", "started"), serves)
        second.cancelAndJoin()
    }

    /** The runtime boots over the network, and a phone that launched offline must serve once it is back. */
    @Test
    fun `a runtime that failed to boot is asked for again before serving`() = runTest(UnconfinedTestDispatcher()) {
        coEvery { runtimeProvider.runtime() } returnsMany
            listOf(Result.failure(IllegalStateException("offline")), Result.success(runtime))
        withServing()

        val serving = launch { pairedHosts.serve().collect() }
        assertEquals(emptyList<String>(), serves)
        advanceTimeBy(2.seconds)

        assertEquals(listOf("started"), serves)
        serving.cancelAndJoin()
    }

    /** The core keeps the list and only says that it changed, so each change it reports is a list to read again. */
    @Test
    fun `the paired hosts are read again when the core adds or removes one`() = runTest(UnconfinedTestDispatcher()) {
        withHostLists(emptyList(), listOf(desktop))

        val lists = async { pairedHosts.observe().take(2).toList() }
        hostChanges.emit(added)

        assertEquals(listOf(emptyList(), listOf(desktop)), lists.await())
    }

    /**
     * The core lists the hosts of the wallet its session is for and reports no change when that wallet is replaced,
     * so without a new read the other wallet's devices would stay on screen.
     */
    @Test
    fun `the paired hosts are read again when the wallet changes`() = runTest(UnconfinedTestDispatcher()) {
        withHostLists(listOf(desktop), emptyList())

        val lists = async { pairedHosts.observe().take(2).toList() }
        walletSwitches.value = 1

        assertEquals(listOf(listOf(desktop), emptyList()), lists.await())
    }

    @Test
    fun `a late ack and offer use the original pairing and report its removal`() = runTest {
        val replacement = desktop.copy(pairingId = 2L)
        val checkpoint = DeviceSyncCheckpoint(outgoingUpdateTime = null, lastSyncOfferId = null)
        val removed = DeviceSyncException.NotPaired()
        val through = Instant.fromEpochMilliseconds(1_700_000_000_123)
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        coEvery { runtime.advanceDeviceSyncCheckpoint(desktop.pairingId, 1_700_000_000_123uL) } throws removed
        coEvery { runtime.saveDeviceSyncOffer(desktop.pairingId, "old-offer") } throws removed
        coEvery { runtime.deviceSyncCheckpoint(replacement.pairingId) } returns checkpoint

        val ack = pairedHosts.advanceDeviceSyncCheckpoint(desktop.pairingId, through)
        val offer = pairedHosts.saveDeviceSyncOffer(desktop.pairingId, "old-offer")
        val fresh = pairedHosts.deviceSyncCheckpoint(replacement.pairingId).getOrThrow()

        assertEquals(Triple(removed, removed, checkpoint), Triple(ack.exceptionOrNull(), offer.exceptionOrNull(), fresh))
    }

    private fun withHostLists(initial: List<PairedHost>, updated: List<PairedHost>) {
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        every { runtimeProvider.walletSwitches } returns walletSwitches
        every { runtime.pairedHostChanges() } returns hostChanges
        coEvery { runtime.pairedHosts() } returnsMany listOf(initial, updated)
    }

    private fun withServing() {
        every { runtime.servePairedHosts() } returns flow {
            serves += "started"
            try {
                emit(added)
                awaitCancellation()
            } finally {
                serves += "stopped"
            }
        }
    }
}
