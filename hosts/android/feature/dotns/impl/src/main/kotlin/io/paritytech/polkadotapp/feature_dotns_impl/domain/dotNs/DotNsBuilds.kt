package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsNameStorage
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject
import javax.inject.Singleton
import kotlin.time.Duration.Companion.minutes
import kotlin.time.TimeMark
import kotlin.time.TimeSource

@Singleton
internal class DotNsBuilds @Inject constructor(
    private val nameStorage: DotNsNameStorage,
    private val contentStorage: DotNsContentStorage,
) {
    private val lock = Mutex()

    private val lastChainReads = ConcurrentHashMap<DotNsName, TimeMark>()

    fun names(): Set<DotNsName> = nameStorage.all().keys

    fun served(dotNsName: DotNsName): DotNsNameVersion? = nameStorage.get(dotNsName)?.served

    fun servedDirectory(dotNsName: DotNsName): File? {
        return served(dotNsName)?.contentHash?.let(contentStorage::getContentDirectory)
    }

    fun wasReadFromChainRecently(dotNsName: DotNsName): Boolean {
        return lastChainReads[dotNsName]?.let { it.elapsedNow() < MIN_TIME_BETWEEN_CHAIN_READS } == true
    }

    suspend fun changeServed(dotNsName: DotNsName, change: (DotNsNameVersion) -> DotNsNameVersion) = lock.withLock {
        markReadFromChain(dotNsName)
        val storedName = nameStorage.get(dotNsName)
            ?: StoredDotNsName(served = DotNsNameVersion(contentHash = null, records = emptyMap()), update = null)

        nameStorage.putAll(mapOf(dotNsName to storedName.copy(served = change(storedName.served))))
    }

    suspend fun recordLatest(latest: Map<DotNsName, DotNsNameChange>) = lock.withLock {
        latest.keys.forEach(::markReadFromChain)
        val storedNames = latest.mapNotNull { (name, change) ->
            nameStorage.get(name)?.let { storedName -> name to storedName.copy(update = change.comparedTo(storedName.served)) }
        }.toMap()
        val replacedUpdates = latest.keys.mapNotNull { nameStorage.get(it)?.update?.contentHash }

        nameStorage.putAll(storedNames)
        (replacedUpdates + latest.values.mapNotNull { it.contentHash }).forEach { deleteUnlessReferenced(it) }
    }

    suspend fun deleteUnreferenced(contentHashes: Collection<ContentHash>) = lock.withLock {
        contentHashes.forEach { deleteUnlessReferenced(it) }
    }

    suspend fun deleteAllUnreferencedContent() = lock.withLock {
        contentStorage.deleteAllExcept(referencedContentHashes())
    }

    suspend fun clear() {
        nameStorage.clear()
        contentStorage.deleteAll()
    }

    private fun markReadFromChain(dotNsName: DotNsName) {
        lastChainReads[dotNsName] = TimeSource.Monotonic.markNow()
    }

    private suspend fun deleteUnlessReferenced(contentHash: ContentHash) {
        if (contentHash !in referencedContentHashes()) contentStorage.deleteContent(contentHash)
    }

    private fun referencedContentHashes(): Set<ContentHash> {
        return nameStorage.all().values.flatMapTo(HashSet()) { listOfNotNull(it.served.contentHash, it.update?.contentHash) }
    }

    private companion object {
        val MIN_TIME_BETWEEN_CHAIN_READS = 1.minutes
    }
}
