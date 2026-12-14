package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.network.NetworkRetryPolicy
import io.paritytech.polkadotapp.common.utils.network.NetworkStateService
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetchHttpException
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetcher
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException

class DotNsContentDownloaderTest {
    private val carFetcher: CarFetcher = mockk()
    private val contentStorage: DotNsContentStorage = mockk {
        every { getContentDirectory(CONTENT_HASH) } returnsMany listOf(null, File("unpacked"))
        coEvery { saveContentStreaming(CONTENT_HASH, any()) } returns Unit
    }
    private val builds: DotNsBuilds = mockk {
        coEvery { deleteAllUnreferencedContent() } returns Unit
    }
    private val networkStateService: NetworkStateService = mockk {
        every { isNetworkAvailable } returns MutableStateFlow(true)
    }

    private val downloader = DotNsContentDownloader(carFetcher, contentStorage, builds, DotNsLoadProgressRegistry(), networkStateService)

    @Test
    fun `a download that breaks midway is retried`() = runTest {
        coEvery { carFetcher.fetchCarToFile(any(), any()) } returnsMany listOf(
            Result.failure(IOException("stream was reset: INTERNAL_ERROR")),
            Result.success(carFile()),
        )

        val result = downloader.download(CONTENT_HASH, NetworkRetryPolicy.DEFAULT, progressDomain = null)

        assertTrue(result.isSuccess)
        coVerify(exactly = 2) { carFetcher.fetchCarToFile(any(), any()) }
    }

    @Test
    fun `a download that keeps failing reports failure after the last attempt`() = runTest {
        coEvery { carFetcher.fetchCarToFile(any(), any()) } returns Result.failure(IOException("stream was reset: INTERNAL_ERROR"))

        val result = downloader.download(CONTENT_HASH, NetworkRetryPolicy.DEFAULT, progressDomain = null)

        assertTrue(result.isFailure)
        coVerify(exactly = 3) { carFetcher.fetchCarToFile(any(), any()) }
    }

    @Test
    fun `a gateway that refuses the content fails without a retry`() = runTest {
        coEvery { carFetcher.fetchCarToFile(any(), any()) } returns Result.failure(CarFetchHttpException(404, "https://gateway/ipfs/content"))

        val result = downloader.download(CONTENT_HASH, NetworkRetryPolicy.DEFAULT, progressDomain = null)

        assertTrue(result.isFailure)
        coVerify(exactly = 1) { carFetcher.fetchCarToFile(any(), any()) }
    }

    @Test
    fun `a content hash that is not a CID fails without a retry`() = runTest {
        coEvery { carFetcher.fetchCarToFile(any(), any()) } returns Result.failure(IllegalArgumentException("not a CID"))

        val result = downloader.download(CONTENT_HASH, NetworkRetryPolicy.DEFAULT, progressDomain = null)

        assertTrue(result.isFailure)
        coVerify(exactly = 1) { carFetcher.fetchCarToFile(any(), any()) }
    }

    @Test
    fun `a gateway server error is retried`() = runTest {
        coEvery { carFetcher.fetchCarToFile(any(), any()) } returnsMany listOf(
            Result.failure(CarFetchHttpException(503, "https://gateway/ipfs/content")),
            Result.success(carFile()),
        )

        val result = downloader.download(CONTENT_HASH, NetworkRetryPolicy.DEFAULT, progressDomain = null)

        assertTrue(result.isSuccess)
        coVerify(exactly = 2) { carFetcher.fetchCarToFile(any(), any()) }
    }

    private fun carFile(): File = File.createTempFile("dotns_car", ".car")

    private companion object {
        const val CONTENT_HASH = "0x010203"
    }
}
