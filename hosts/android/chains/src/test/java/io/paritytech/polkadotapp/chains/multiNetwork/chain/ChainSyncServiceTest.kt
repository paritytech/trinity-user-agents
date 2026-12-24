package io.paritytech.polkadotapp.chains.multiNetwork.chain

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.ChainFetcher
import io.paritytech.polkadotapp.database.dao.ChainDao
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostChain
import uniffi.truapi.StackServices
import java.io.IOException
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds

private val STACK_PEOPLE = HostChain(
    role = "People",
    chainId = "release-people",
    genesisHash = ByteArray(32) { 0xAB.toByte() },
    rpc = listOf("wss://people.stack.example"),
    cacheKey = "0x4d43:1:abab",
)

class ChainSyncServiceTest {
    private val steps = mutableListOf<String>()
    private var writeFails = false

    private val chainDao = mockk<ChainDao> {
        coEvery { getJoinChainInfo() } returns emptyList()
        coEvery { applyDiff(any(), any(), any(), any(), any()) } answers {
            if (writeFails) throw IOException("disk full")
            steps += "write chains"
        }
    }
    private val launched = mockk<StackServices> { every { chains } returns listOf(STACK_PEOPLE) }
    private val stackChainCaches = mockk<StackChainCaches> {
        coEvery { dropMoved(any()) } answers { steps += "drop caches of ${chainIds(firstArg())}" }
        every { record(any()) } answers { steps += "record keys of ${chainIds(firstArg())}" }
    }

    private val sync = syncReading {
        steps += "read chains"
    }

    // The caches go only once the list is read, since the sync keeps the chains it has while it cannot read one. A key
    // recorded before the chains are written would let a failed write leave the old chains under the new key.
    @Test
    fun `the keys are recorded once the chains are written`() = runTest {
        sync.syncUp()

        val expected = listOf(
            "read chains",
            "drop caches of [release-people]",
            "write chains",
            "record keys of [release-people]",
        )
        assertEquals(expected, steps)
    }

    // The database still holds the old chains, so the next sync must find their keys moved and drop again.
    @Test
    fun `a sync that fails to write the chains records no key`() = runTest {
        writeFails = true

        runCatching { sync.syncUp() }

        assertEquals(listOf("read chains", "drop caches of [release-people]"), steps)
    }

    // The core reads the payment asset while a sync may already be running, and that sync may have read the chain
    // config before the change, so the wallet would keep the old asset until the next launch. Any number of changes
    // during one sync share the one after it.
    @Test
    fun `changes during a sync get one more sync after it`() = runBlocking {
        val reads = Channel<Int>(Channel.UNLIMITED)
        val firstReadHeld = CompletableDeferred<Unit>()
        var count = 0
        val sync = syncReading {
            count++
            reads.send(count)
            if (count == 1) firstReadHeld.await()
        }
        val syncing = launch { sync.syncOnRequests() }

        val during = withTimeout(5.seconds) { reads.receive() }
        sync.requestSync()
        sync.requestSync()
        firstReadHeld.complete(Unit)
        val after = withTimeout(5.seconds) { reads.receive() }
        delay(300.milliseconds)
        syncing.cancel()

        assertEquals(listOf(1, 2, null), listOf(during, after, reads.tryReceive().getOrNull()))
    }

    // With no sync running, a change reaches the wallet only through a sync of its own.
    @Test
    fun `a change with no sync running syncs at once`() = runBlocking {
        val synced = Channel<Unit>(Channel.UNLIMITED)
        val caches = mockk<StackChainCaches> {
            coEvery { dropMoved(any()) } returns Unit
            every { record(any()) } answers { synced.trySend(Unit) }
        }
        var reads = 0
        val sync = syncReading(caches) { reads++ }
        val syncing = launch { sync.syncOnRequests() }
        withTimeout(5.seconds) { synced.receive() }

        sync.requestSync()
        withTimeout(5.seconds) { synced.receive() }
        syncing.cancel()

        assertEquals(2, reads)
    }

    // A failed sync must not end the loop, or no later change would reach the wallet in that launch.
    @Test
    fun `a sync that fails leaves the next request to sync`() = runBlocking {
        val reads = Channel<Int>(Channel.UNLIMITED)
        var count = 0
        // The read itself is retried until it succeeds, so the first sync fails after it.
        val caches = mockk<StackChainCaches> {
            coEvery { dropMoved(any()) } answers { if (count == 1) throw IOException("disk full") }
            every { record(any()) } returns Unit
        }
        val sync = syncReading(caches) {
            count++
            reads.send(count)
        }
        val syncing = launch { sync.syncOnRequests() }
        withTimeout(5.seconds) { reads.receive() }

        sync.requestSync()
        val next = withTimeout(5.seconds) { reads.receive() }
        syncing.cancel()

        assertEquals(2, next)
    }

    private fun syncReading(caches: StackChainCaches = stackChainCaches, read: suspend () -> Unit) = ChainSyncService(
        chainDao = chainDao,
        chainFetcher = mockk<ChainFetcher> {
            coEvery { getChains() } coAnswers {
                read()
                emptyList()
            }
        },
        stackServices = mockk { coEvery { services() } returns Result.success(launched) },
        stackChainCaches = caches,
        gson = Gson(),
    )

    private fun chainIds(chains: List<HostChain>) = chains.map { it.chainId }
}
