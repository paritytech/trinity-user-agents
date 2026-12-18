package io.paritytech.polkadotapp.chains.multiNetwork.chain

import com.google.gson.Gson
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapExternalApisToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteAssetToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteChainToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteExplorersToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.mappers.mapRemoteNodesToLocal
import io.paritytech.polkadotapp.chains.multiNetwork.chain.remote.ChainFetcher
import io.paritytech.polkadotapp.common.data.stack.StackServicesProvider
import io.paritytech.polkadotapp.common.utils.CollectionDiffer
import io.paritytech.polkadotapp.common.utils.retryUntilDone
import io.paritytech.polkadotapp.database.dao.ChainDao
import io.paritytech.polkadotapp.database.model.chain.ChainAssetLocal.Companion.ENABLED_DEFAULT
import io.paritytech.polkadotapp.database.model.chain.FullChainAssetIdLocal
import io.paritytech.polkadotapp.database.utils.fullId
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import timber.log.Timber
import javax.inject.Inject
import javax.inject.Singleton

@Singleton
class ChainSyncService @Inject constructor(
    private val chainDao: ChainDao,
    private val chainFetcher: ChainFetcher,
    private val stackServices: StackServicesProvider,
    private val stackChainCaches: StackChainCaches,
    private val gson: Gson,
) {
    private val syncRequests = Channel<Unit>(Channel.CONFLATED)

    /**
     * Asks for one more sync, as when the chain config the stack writes changes. A sync that is running may have read
     * the config before the change, so the new one starts once that sync ends, and requests made meanwhile share it.
     */
    fun requestSync() {
        syncRequests.trySend(Unit)
    }

    /** Syncs once, then once more for each [requestSync], one sync at a time, until cancelled. A failed sync is logged. */
    suspend fun syncOnRequests() {
        requestSync()
        for (request in syncRequests) {
            try {
                syncUp()
            } catch (error: Throwable) {
                // Only the loop's own cancellation ends it, or a stray cancellation would stop every later sync.
                currentCoroutineContext().ensureActive()
                Timber.e(error, "Failed to sync chains or assets")
            }
        }
    }

    suspend fun syncUp() =
        withContext(Dispatchers.Default) {
            val localChainsJoinedInfo = chainDao.getJoinChainInfo()
            val oldChains = localChainsJoinedInfo.map { it.chain }
            val oldAssets = localChainsJoinedInfo.flatMap { it.assets }
            val oldNodes = localChainsJoinedInfo.flatMap { it.nodes }
            val oldExplorers = localChainsJoinedInfo.flatMap { it.explorers }
            val oldExternalApis = localChainsJoinedInfo.flatMap { it.externalApis }

            val oldChainsById = oldChains.associateBy { it.id }
            val associatedOldAssets = oldAssets.associateBy { it.fullId() }

            val remoteChains = retryUntilDone { chainFetcher.getChains() }
            val stackChains = stackServices.services().getOrNull()?.chains.orEmpty()

            val newChains = remoteChains.map { mapRemoteChainToLocal(it, oldChainsById[it.chainId], gson) }
            val newAssets =
                remoteChains.flatMap { chain ->
                    chain.assets.map {
                        val fullAssetId = FullChainAssetIdLocal(chain.chainId, it.assetId)
                        val oldAsset = associatedOldAssets[fullAssetId]
                        mapRemoteAssetToLocal(chain, it, gson, oldAsset?.enabled ?: ENABLED_DEFAULT)
                    }
                }
            val newNodes = remoteChains.flatMap(::mapRemoteNodesToLocal)
            val newExplorers = remoteChains.flatMap(::mapRemoteExplorersToLocal)
            val newExternalApis = remoteChains.flatMap(::mapExternalApisToLocal)

            val chainsDiff = CollectionDiffer.findDiff(newChains, oldChains, forceUseNewItems = false)
            val assetDiff = CollectionDiffer.findDiff(newAssets, oldAssets, forceUseNewItems = false)
            val nodesDiff = CollectionDiffer.findDiff(newNodes, oldNodes, forceUseNewItems = false)
            val explorersDiff = CollectionDiffer.findDiff(newExplorers, oldExplorers, forceUseNewItems = false)
            val externalApisDiff = CollectionDiffer.findDiff(newExternalApis, oldExternalApis, forceUseNewItems = false)

            // A sync that fails to write the chains records no key, so the next one drops their caches again.
            stackChainCaches.dropMoved(stackChains)
            chainDao.applyDiff(
                chainDiff = chainsDiff,
                assetsDiff = assetDiff,
                nodesDiff = nodesDiff,
                explorersDiff = explorersDiff,
                externalApisDiff = externalApisDiff
            )
            stackChainCaches.record(stackChains)
        }
}
