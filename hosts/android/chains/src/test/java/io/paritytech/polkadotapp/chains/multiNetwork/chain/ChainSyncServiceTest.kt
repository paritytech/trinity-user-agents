package io.paritytech.polkadotapp.chains.multiNetwork.chain

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.ChainFetcher
import io.paritytech.polkadotapp.database.dao.ChainDao
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostChain
import uniffi.truapi.StackServices
import java.io.IOException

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

    private val sync = ChainSyncService(
        chainDao = chainDao,
        chainFetcher = mockk<ChainFetcher> {
            coEvery { getChains(any()) } answers {
                steps += "read chains"
                emptyList()
            }
        },
        stackServices = mockk { coEvery { services() } returns Result.success(launched) },
        stackChainCaches = stackChainCaches,
        gson = Gson(),
    )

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

    private fun chainIds(chains: List<HostChain>) = chains.map { it.chainId }
}
