package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.novasama.substrate_sdk_android.extensions.fromHex
import io.paritytech.polkadotapp.common.utils.logFailure
import io.paritytech.polkadotapp.common.utils.requireNotNull
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsName
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetchHttpException
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetcher
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHash
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import io.paritytech.polkadotapp.tools_car_parser.CarParser
import kotlinx.coroutines.delay
import timber.log.Timber
import java.io.File
import java.io.IOException
import javax.inject.Inject

private const val CAR_DOWNLOAD_ATTEMPTS = 3
private const val CAR_RETRY_DELAY_MS = 1_000L
private const val SERVER_ERROR_STATUS = 500

internal class DotNsContentDownloader @Inject constructor(
    private val carFetcher: CarFetcher,
    private val contentStorage: DotNsContentStorage,
    private val progressRegistry: DotNsLoadProgressRegistry,
) {
    suspend fun download(contentHash: ContentHash, progressDomain: DotNsName): Result<File> {
        contentStorage.getContentDirectory(contentHash)?.let { directory ->
            progressRegistry.markCompleted(progressDomain)
            return Result.success(directory)
        }

        Timber.d("content $contentHash not on the device, fetching CAR")
        progressRegistry.markResolving(progressDomain)

        return fetchCarWithRetries(contentHash, progressDomain)
            .mapCatching { carFile ->
                progressRegistry.markUnpacking(progressDomain)
                unpack(contentHash, carFile)
            }
            .requireNotNull { IllegalStateException("nothing unpacked for $contentHash") }
            .onSuccess { progressRegistry.markCompleted(progressDomain) }
            .logFailure("failed to download $contentHash")
    }

    // A gateway can reset the stream of a large archive midway, and the next download usually
    // completes. Without a retry the page that asked for the content gets a Not Found. A failure a
    // retry cannot change fails at once: the resolver lock holds every other dotNS request meanwhile.
    private suspend fun fetchCarWithRetries(contentHash: ContentHash, progressDomain: DotNsName): Result<File> {
        var attempt = 1
        while (true) {
            val result = carFetcher.fetchCarToFile(
                contentHash = contentHash.fromHex(),
                onProgress = { downloaded, total -> progressRegistry.markDownloadProgress(progressDomain, downloaded, total) }
            )
            val failure = result.exceptionOrNull()
            if (failure == null || !failure.isTransient() || attempt == CAR_DOWNLOAD_ATTEMPTS) return result
            Timber.w(failure, "CAR download for $progressDomain failed on attempt $attempt, retrying")
            delay(CAR_RETRY_DELAY_MS * attempt)
            attempt++
        }
    }

    private fun Throwable.isTransient(): Boolean =
        this is IOException && (this !is CarFetchHttpException || statusCode >= SERVER_ERROR_STATUS)

    private suspend fun unpack(contentHash: ContentHash, carFile: File): File? {
        try {
            contentStorage.saveContentStreaming(contentHash) { writer ->
                CarParser.unpack(carFile) { path, content -> writer.write(path, content) }
            }
            return contentStorage.getContentDirectory(contentHash)
        } finally {
            carFile.delete()
        }
    }
}
