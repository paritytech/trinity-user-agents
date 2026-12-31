package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.parity.truapi.TrUAPIHostRuntime
import io.paritytech.polkadotapp.test_shared.pairedDesktop
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.DeviceSyncCheckpoint
import uniffi.truapi.DeviceSyncException
import uniffi.truapi.PairedHost
import uniffi.truapi.PairedHostChange
import uniffi.truapi.PairedHostRemoval
import kotlin.time.Duration.Companion.seconds
import kotlin.time.Instant

@OptIn(ExperimentalCoroutinesApi::class)
class TrUAPIPairedHostsTest {
    private val desktop = pairedDesktop()
    private val added = PairedHostChange.Added(desktop)
    private val serves = mutableListOf<String>()
    private val runtime = mockk<TrUAPIHostRuntime>()
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider>()
    private val pairedHosts = TrUAPIPairedHosts(runtimeProvider, PendingHostPairing())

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

    @Test
    fun `the host list follows additions, removals and wallet switches`() = runTest(UnconfinedTestDispatcher()) {
        val walletSwitches = MutableStateFlow(0)
        val hostChanges = MutableSharedFlow<PairedHostChange>()
        var hosts = listOf(desktop)
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        every { runtimeProvider.walletSwitches } returns walletSwitches
        every { runtime.pairedHostChanges() } returns hostChanges
        coEvery { runtime.pairedHosts() } answers { hosts }
        val lists = mutableListOf<List<PairedHost>>()
        backgroundScope.launch { pairedHosts.observe().toList(lists) }

        hosts = emptyList()
        walletSwitches.value = 1
        val replacement = desktop.copy(pairingId = 2L)
        hosts = listOf(replacement)
        hostChanges.emit(PairedHostChange.Added(replacement))
        hosts = emptyList()
        hostChanges.emit(PairedHostChange.Removed(replacement.peer, PairedHostRemoval.PEER_DISCONNECTED))

        assertEquals(listOf(listOf(desktop), emptyList(), listOf(replacement), emptyList()), lists)
    }

    @Test
    fun `a late ack and offer use the original pairing and report its removal`() = runBlocking<Unit> {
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
