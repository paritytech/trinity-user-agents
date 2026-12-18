package io.paritytech.polkadotapp.chains.multiNetwork.chain

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ChainConnection
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ConnectionPool
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.database.dao.ChainDao
import io.paritytech.polkadotapp.database.dao.StorageDao
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.HostChain

private const val PEOPLE = "release-people"
private const val ASSET_HUB = "release-ah"

class StackChainCachesTest {
    private val preferenceValues = mutableMapOf<String, String?>()
    private val preferences = mockk<Preferences> {
        every { getString(any()) } answers { preferenceValues[firstArg()] }
        every { putString(any(), any()) } answers { preferenceValues[firstArg()] = secondArg() }
    }

    private val dropped = mutableListOf<Pair<String, List<String>>>()
    private val chainDao = mockk<ChainDao> {
        coEvery { deleteRuntimeInfos(any()) } answers { dropped += "runtime info" to firstArg<List<String>>() }
    }
    private val storageDao = mockk<StorageDao> {
        coEvery { removeChains(any()) } answers { dropped += "storage" to firstArg<List<String>>() }
    }
    private val connectionPool = mockk<ConnectionPool> {
        every { getConnectionOrNull(any()) } answers { connection(firstArg()) }
    }

    private val caches = StackChainCaches(preferences, chainDao, storageDao, connectionPool)

    // The app may hold metadata and storage under a stack chain's id from before it read chains from the stack, and
    // they may belong to another chain than the stack's. With no key to compare, the app drops them once. The updaters
    // already running write a key again only when its value changes, so the chain then reconnects and its
    // subscriptions deliver their values again.
    @Test
    fun `a chain with no key yet loses what the app cached under its id`() = runTest {
        caches.dropMoved(listOf(people(cacheKey = "a")))

        assertEquals(droppedFor(PEOPLE), dropped)
    }

    // A chain whose key stays keeps its metadata, so a relaunch does not fetch it again. A chain whose key moved, from
    // a restart, a new generation or another stack, loses its caches while the other chains keep theirs.
    @Test
    fun `only a moved key drops the caches`() = runTest {
        val assetHub = chain(role = "AssetHub", chainId = ASSET_HUB, cacheKey = "a")
        sync(listOf(people(cacheKey = "a"), assetHub))
        dropped.clear()

        sync(listOf(people(cacheKey = "a"), assetHub))
        val afterRelaunch = dropped.toList()
        sync(listOf(people(cacheKey = "b"), assetHub))
        val afterMove = dropped.toList()

        assertEquals(listOf(emptyList(), droppedFor(PEOPLE)), listOf(afterRelaunch, afterMove))
    }

    // A sync without stack services saves Remote Config's chains under the stack ids, and they fill the caches. The app
    // then forgets every key, so the next sync with services drops what those chains left.
    @Test
    fun `a sync without stack chains forgets the keys`() = runTest {
        sync(listOf(people(cacheKey = "a")))
        sync(emptyList())
        dropped.clear()

        caches.dropMoved(listOf(people(cacheKey = "a")))

        assertEquals(droppedFor(PEOPLE), dropped)
    }

    // The chain sync records the keys only once it has written the chains. One that fails to write them leaves the
    // database holding the old chains, so the next sync has to drop their caches again.
    @Test
    fun `a drop stores no key`() = runTest {
        caches.dropMoved(listOf(people(cacheKey = "a")))
        dropped.clear()

        caches.dropMoved(listOf(people(cacheKey = "a")))

        assertEquals(droppedFor(PEOPLE), dropped)
    }

    // Installed apps hold their keys as a JSON object of chain id to cache key. The core reads that as its record, so
    // an update drops no cache whose key stayed.
    @Test
    fun `keys stored as a JSON object still count`() = runTest {
        preferenceValues["StackChainCacheKeys"] = """{"$PEOPLE":"a"}"""

        caches.dropMoved(listOf(people(cacheKey = "a")))

        assertEquals(emptyList<Pair<String, List<String>>>(), dropped)
    }

    private suspend fun sync(chains: List<HostChain>) {
        caches.dropMoved(chains)
        caches.record(chains)
    }

    private fun connection(chainId: String) = mockk<ChainConnection> {
        coEvery { reconnect() } answers { dropped += "reconnect" to listOf(chainId) }
    }

    private fun droppedFor(vararg chainIds: String) =
        listOf("runtime info" to chainIds.toList(), "storage" to chainIds.toList()) +
            chainIds.map { "reconnect" to listOf(it) }

    private fun people(cacheKey: String) = chain(role = "People", chainId = PEOPLE, cacheKey = cacheKey)

    private fun chain(role: String, chainId: String, cacheKey: String) =
        HostChain(role = role, chainId = chainId, genesisHash = ByteArray(32), rpc = emptyList(), cacheKey = cacheKey)
}
