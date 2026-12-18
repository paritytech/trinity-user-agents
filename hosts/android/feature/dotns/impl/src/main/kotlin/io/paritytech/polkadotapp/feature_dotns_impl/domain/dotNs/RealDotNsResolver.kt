package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import android.net.Uri
import io.novasama.substrate_sdk_android.extensions.fromHex
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.common.data.memory.MapCache
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapNotNull
import io.paritytech.polkadotapp.common.utils.requireNotNull
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsLoadProgress
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_dotns_impl.data.contract.DotNsContractApi
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetchHttpException
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetcher
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHashOverrides
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import io.paritytech.polkadotapp.tools_car_parser.CarParser
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import timber.log.Timber
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import javax.inject.Inject

private typealias DomainName = String

private const val CAR_DOWNLOAD_ATTEMPTS = 3
private const val CAR_RETRY_DELAY_MS = 1_000L
private const val SERVER_ERROR_STATUS = 500

@OptIn(ExperimentalStdlibApi::class)
internal class RealDotNsResolver @Inject constructor(
    private val contractApi: DotNsContractApi,
    private val carFetcher: CarFetcher,
    private val contentStorage: DotNsContentStorage,
    private val contentHashOverrides: ContentHashOverrides,
    private val dispatchers: CoroutineDispatchers
) : DotNsResolver, CoroutineScope {
    override val coroutineContext = dispatchers.io + SupervisorJob()

    private val progressRegistry = DotNsLoadProgressRegistry()

    // One download of a hash at a time, so the second finds the first's content instead of fetching it
    // again and failing to move it into place. Taken after the cache lock, never before.
    private val downloadLocks = ConcurrentHashMap<ContentHash, Mutex>()

    private val localDomainsCache: MapCache<DomainName, Result<Uri>> = MapCache(this) { domainName ->
        Timber.d("resolving content hash for $domainName")

        resolveContentHash(domainName)
            .logFailure("failed to resolve content hash for $domainName")
            .requireNotNull { IllegalStateException("Domain $domainName is not registered or has no content") }
            .flatMap { contentHash -> resolveContentHash(domainName, contentHash, progressRegistry) }
            .logFailure("failed to resolve $domainName")
    }

    // TODO v1: Currently always fetches the latest content hash from chain for session. In the target solution,
    //  product updates should be under full user control: once a content hash is fetched for a domain,
    //  it should be pinned and never auto-updated. A separate UX flow will prompt the user to
    //  acknowledge and update to a newer version when available.
    override suspend fun resolveToLocalUri(dotNsName: String): Result<Uri> = withContext(dispatchers.computation) {
        // This attempt can wait on another domain's download; until it reports, an old failure is not its own.
        progressRegistry.clearFailure(dotNsName)
        localDomainsCache.getOrCompute(dotNsName)
            .onFailure {
                // Usually a read that did not land; remembered, it would outlast the outage until restart.
                localDomainsCache.remove(dotNsName)
                // Every caller reports it: one may have cleared the failure while another call computed it.
                progressRegistry.markFailed(dotNsName, it)
            }
    }

    override suspend fun prefetch(dotNsName: String): Result<Unit> = withContext(dispatchers.computation) {
        resolveContentHash(dotNsName)
            .requireNotNull { IllegalStateException("Domain $dotNsName is not registered or has no content") }
            .flatMap { contentHash -> resolveContentHash(dotNsName, contentHash, progress = null) }
            .logFailure("failed to prefetch $dotNsName")
            .map {}
    }

    private suspend fun resolveContentHash(domainName: DomainName): Result<ContentHash?> {
        val override = contentHashOverrides.getContentHashOverride(domainName)
        if (override != null) return Result.success(override)

        return contractApi.resolveContentHash(domainName)
            .mapNotNull { it.toHexString() }
    }

    // A prefetch passes no progress: a loading screen watching the domain must not see a download it
    // did not ask for.
    private suspend fun resolveContentHash(
        dotNsName: String,
        contentHashHex: ContentHash,
        progress: DotNsLoadProgressRegistry?,
    ): Result<Uri> {
        // Reported before the lock, so a screen waiting behind a prefetch of the same hash shows loading.
        progress?.markResolving(dotNsName)
        return downloadLocks.computeIfAbsent(contentHashHex) { Mutex() }.withLock {
            fetchContent(dotNsName, contentHashHex, progress)
        }
    }

    private suspend fun fetchContent(
        dotNsName: String,
        contentHashHex: ContentHash,
        progress: DotNsLoadProgressRegistry?,
    ): Result<Uri> {
        val contentHash = contentHashHex.fromHex()
        Timber.d("resolving content for content hash $contentHashHex ($dotNsName)")

        // Check if we already have this content
        val existingDir = contentStorage.getContentDirectory(contentHashHex)
        if (existingDir != null) {
            Timber.d("content $contentHashHex already cached on disk for $dotNsName")
            progress?.markCompleted(dotNsName)
            return Result.success(Uri.fromFile(existingDir))
        }

        Timber.d("content $contentHashHex not cached — fetching CAR for $dotNsName")
        return fetchCarWithRetries(dotNsName, contentHash, progress)
            .mapCatching { carFile ->
                progress?.markUnpacking(dotNsName)
                try {
                    contentStorage.saveContentStreaming(contentHashHex) { writer ->
                        CarParser.unpack(carFile) { path, content -> writer.write(path, content) }
                    }
                    Timber.d("saved content $contentHashHex for $dotNsName")
                    Uri.fromFile(contentStorage.getContentDirectory(contentHashHex)!!)
                } finally {
                    carFile.delete()
                }
            }
            .onSuccess { progress?.markCompleted(dotNsName) }
            .onFailure { progress?.markFailed(dotNsName, it) }
            .logFailure("failed to parse CAR for $contentHashHex")
    }

    // A gateway can reset the stream of a large archive midway, and the next download usually
    // completes. Without a retry the page that asked for the content gets a Not Found. A failure a
    // retry cannot change fails at once: the resolver lock holds every other dotNS request meanwhile.
    private suspend fun fetchCarWithRetries(
        dotNsName: String,
        contentHash: ByteArray,
        progress: DotNsLoadProgressRegistry?,
    ): Result<File> {
        var attempt = 1
        while (true) {
            val result = carFetcher.fetchCarToFile(
                contentHash = contentHash,
                onProgress = { downloaded, total -> progress?.markDownloadProgress(dotNsName, downloaded, total) }
            )
            val failure = result.exceptionOrNull()
            if (failure == null || !failure.isTransient() || attempt == CAR_DOWNLOAD_ATTEMPTS) return result
            Timber.w(failure, "CAR download for $dotNsName failed on attempt $attempt, retrying")
            delay(CAR_RETRY_DELAY_MS * attempt)
            attempt++
        }
    }

    private fun Throwable.isTransient(): Boolean =
        this is IOException && (this !is CarFetchHttpException || statusCode >= SERVER_ERROR_STATUS)

    override fun getProgressByDomain(dotNsName: String): Flow<DotNsLoadProgress> {
        return progressRegistry.observe(dotNsName)
    }

    override suspend fun getMetadataEntry(dotNsName: String, key: String): Result<String?> {
        return withContext(dispatchers.computation) {
            contractApi.getMetadata(dotNsName, key)
        }
    }

    override suspend fun clearCache() {
        localDomainsCache.clear()
        progressRegistry.clear()

        contentStorage.deleteAll()
    }
}
