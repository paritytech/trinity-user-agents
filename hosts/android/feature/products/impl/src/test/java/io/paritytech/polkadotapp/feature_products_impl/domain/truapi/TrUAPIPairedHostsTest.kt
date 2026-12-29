package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.TrUAPIHostRuntime
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedSsoPeer
import uniffi.truapi.PairingProposalMetadata
import kotlin.time.Duration.Companion.seconds

@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIPairedHostsTest {
    private val desktop = PairedHost(
        peer = PairedSsoPeer(ByteArray(32) { 1 }, ByteArray(32) { 2 }),
        metadata = PairingProposalMetadata("Polkadot Desktop", null, null, null, null),
        pairedAt = 1_700_000_000uL,
    )
    private val walletSwitches = MutableStateFlow(0)
    private val added = PairedHostChange.Added(desktop)
    private val serves = mutableListOf<String>()
    private val runtime = mockk<TrUAPIHostRuntime> {
        every { pairedHostChanges() } returns emptyFlow()
        every { servePairedHosts() } returns flow {
            serves += "started"
            try {
                emit(added)
                awaitCancellation()
            } finally {
                serves += "stopped"
            }
        }
    }
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider> {
        coEvery { runtime() } returns Result.success(runtime)
        every { walletSwitches } returns this@TrUAPIPairedHostsTest.walletSwitches
    }
    private val pairedHosts = TrUAPIPairedHosts(runtimeProvider, PendingHostPairing())

    /** The core answers a paired host for as long as it serves, so it must stop with the scope that asked for it. */
    @Test
    fun `the core serves the paired hosts until the caller is cancelled`() = runTest(UnconfinedTestDispatcher()) {
        val changes = mutableListOf<PairedHostChange>()
        val serving = launch { pairedHosts.serve().toList(changes) }
        assertEquals(listOf("started") to listOf<PairedHostChange>(added), serves to changes)

        serving.cancelAndJoin()

        assertEquals(listOf("started", "stopped"), serves)
    }

    /**
     * The core serves once and stops when any caller does. A screen that is replaced overlaps the one that replaces
     * it, and the old one stopping late must not leave the new one unserved.
     */
    @Test
    fun `a second caller is served once the first has stopped`() = runTest(UnconfinedTestDispatcher()) {
        val first = launch { pairedHosts.serve().collect() }
        val second = launch { pairedHosts.serve().collect() }
        assertEquals(listOf("started"), serves)

        first.cancelAndJoin()

        assertEquals(listOf("started", "stopped", "started"), serves)
        second.cancelAndJoin()
    }

    /** The runtime boots over the network, and a phone that launched offline must serve once it is back. */
    @Test
    fun `a runtime that failed to boot is asked for again before serving`() = runTest(UnconfinedTestDispatcher()) {
        coEvery { runtimeProvider.runtime() } returnsMany
            listOf(Result.failure(IllegalStateException("offline")), Result.success(runtime))

        val serving = launch { pairedHosts.serve().collect() }
        assertEquals(emptyList<String>(), serves)
        advanceTimeBy(2.seconds)

        assertEquals(listOf("started"), serves)
        serving.cancelAndJoin()
    }

    /** The core keeps the list and only says that it changed, so each change it reports is a list to read again. */
    @Test
    fun `the paired hosts are read again when the core adds or removes one`() = runTest(UnconfinedTestDispatcher()) {
        val changes = MutableSharedFlow<PairedHostChange>()
        every { runtime.pairedHostChanges() } returns changes
        coEvery { runtime.pairedHosts() } returnsMany listOf(emptyList(), listOf(desktop))

        val lists = mutableListOf<List<PairedHost>>()
        val observing = launch { pairedHosts.observe().take(2).toList(lists) }
        changes.emit(added)
        observing.join()

        assertEquals(listOf(emptyList(), listOf(desktop)), lists)
    }

    /**
     * The core lists the hosts of the wallet its session is for and reports no change when that wallet is replaced,
     * so without a new read the other wallet's devices would stay on screen.
     */
    @Test
    fun `the paired hosts are read again when the wallet changes`() = runTest(UnconfinedTestDispatcher()) {
        coEvery { runtime.pairedHosts() } returnsMany listOf(listOf(desktop), emptyList())

        val lists = mutableListOf<List<PairedHost>>()
        val observing = launch { pairedHosts.observe().take(2).toList(lists) }
        walletSwitches.value = 1
        observing.join()

        assertEquals(listOf(listOf(desktop), emptyList()), lists)
    }
}
