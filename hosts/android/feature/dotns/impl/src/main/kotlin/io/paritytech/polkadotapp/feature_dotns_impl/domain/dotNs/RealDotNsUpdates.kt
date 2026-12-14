package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.common.utils.flatMap
import io.paritytech.polkadotapp.common.utils.flattenResult
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.mapAsync
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsUpdates
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.withContext
import javax.inject.Inject

internal class RealDotNsUpdates @Inject constructor(
    private val chainReader: DotNsChainReader,
    private val contentDownloader: DotNsContentDownloader,
    private val builds: DotNsBuilds,
    private val dispatchers: CoroutineDispatchers,
) : DotNsUpdates {
    override suspend fun fetchUpdates(dotNsNames: Collection<DotNsName>): Result<Set<DotNsName>> = withContext(dispatchers.computation) {
        val served = dotNsNames.filterNot(builds::wasReadFromChainRecently).mapNotNull { name -> builds.served(name)?.let { name to it } }
        if (served.isEmpty()) return@withContext Result.success(emptySet())

        val latest = served.mapAsync { (name, version) -> readLatest(name, version).map { name to it } }

        latest.flattenResult()
            .map { changes -> builds.recordLatest(changes.toMap()) }
            .onFailure { builds.deleteUnreferenced(latest.mapNotNull { it.getOrNull()?.second?.contentHash }) }
            .logFailure("failed to fetch updates for $dotNsNames")
    }

    override suspend fun applyUpdates(dotNsNames: Collection<DotNsName>): Set<DotNsName> = withContext(dispatchers.computation) {
        builds.applyUpdates(dotNsNames)
    }

    override fun observePendingUpdates(): Flow<Set<DotNsName>> = builds.observePending()

    override fun namesOnDevice(): Set<DotNsName> = builds.names()

    private suspend fun readLatest(dotNsName: DotNsName, served: DotNsNameVersion): Result<DotNsNameChange> {
        val contentHash = if (served.contentHash == null) {
            null
        } else {
            downloadLatestContent(dotNsName).getOrElse { error ->
                if (error is DotNsNameNotRegisteredException) return Result.success(DotNsNameChange(contentHash = served.contentHash, records = served.records))
                return Result.failure(error)
            }
        }

        return served.records.keys
            .mapAsync { key -> chainReader.readRecord(dotNsName, key).map { key to it } }
            .flattenResult()
            .map { records -> DotNsNameChange(contentHash = contentHash, records = records.toMap()) }
    }

    private suspend fun downloadLatestContent(dotNsName: DotNsName): Result<ContentHash> {
        return chainReader.readContentHash(dotNsName).flatMap { contentHash ->
            contentDownloader.download(contentHash, progressDomain = null).map { contentHash }
        }
    }
}
