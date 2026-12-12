package io.paritytech.polkadotapp.chains.multiNetwork.chain

import com.google.gson.Gson
import io.paritytech.polkadotapp.chains.multiNetwork.connection.ConnectionPool
import io.paritytech.polkadotapp.common.data.storage.preferences.Preferences
import io.paritytech.polkadotapp.common.utils.fromJson
import io.paritytech.polkadotapp.database.dao.ChainDao
import io.paritytech.polkadotapp.database.dao.StorageDao
import uniffi.truapi.HostChain
import javax.inject.Inject

private const val CACHE_KEYS_FIELD = "StackChainCacheKeys"

/**
 * Drops what the app cached from a stack chain once its `cacheKey` moves: the chain restarted from genesis, the stack
 * started a new generation, or the build runs another stack. A chain the app has no key for counts as moved, because
 * the id may have named another chain before, and a sync without stack chains forgets every key.
 */
class StackChainCaches @Inject constructor(
    private val preferences: Preferences,
    private val chainDao: ChainDao,
    private val storageDao: StorageDao,
    private val connectionPool: ConnectionPool,
    private val gson: Gson,
) {
    /**
     * Drops the runtime info and the storage of each chain in [chains] whose key moved, then reconnects the chain. A
     * running storage updater writes its key again only when the value changes, and the runtime version subscription
     * reports only changes after its first value, so the reconnect has them send again: the storage fills up and the
     * metadata is fetched again within the session.
     */
    suspend fun dropMoved(chains: List<HostChain>) {
        val cachedUnder = storedCacheKeys()
        val moved = chains.filter { cachedUnder[it.chainId] != it.cacheKey }.map { it.chainId }
        if (moved.isEmpty()) return

        chainDao.deleteRuntimeInfos(moved)
        storageDao.removeChains(moved)
        moved.forEach { chainId -> connectionPool.getConnectionOrNull(chainId)?.reconnect() }
    }

    /** Records the keys of [chains], once the chain sync has written the chains they belong to. */
    fun record(chains: List<HostChain>) {
        preferences.putString(CACHE_KEYS_FIELD, gson.toJson(chains.associate { it.chainId to it.cacheKey }))
    }

    private fun storedCacheKeys(): Map<String, String> =
        preferences.getString(CACHE_KEYS_FIELD)?.let { gson.fromJson<Map<String, String>>(it) }.orEmpty()
}
