package io.paritytech.polkadotapp.feature_dotns_impl.domain.dotNs

import android.net.Uri
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkStatic
import io.mockk.unmockkStatic
import io.novasama.substrate_sdk_android.extensions.toHexString
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsLoadProgress
import io.paritytech.polkadotapp.feature_dotns_impl.data.contract.DotNsContractApi
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetchHttpException
import io.paritytech.polkadotapp.feature_dotns_impl.data.ipfs.CarFetcher
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.ContentHashOverrides
import io.paritytech.polkadotapp.feature_dotns_impl.data.storage.DotNsContentStorage
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.eq
import io.paritytech.polkadotapp.test_shared.testDispatchers
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.times
import org.mockito.Mockito.verify
import java.io.File
import java.io.IOException

class RealDotNsResolverTest {
    private val contractApi: DotNsContractApi = mock()
    private val carFetcher: CarFetcher = mock()
    private val contentStorage: DotNsContentStorage = mock()
    private val contentHashOverrides: ContentHashOverrides = mock()

    private val domain = "peopl.testnet"

    // A host screen shows a spinner for as long as progress says the content is on its way. A domain
    // with nothing registered behind it never downloads and never unpacks, so unless the failure is
    // reported the spinner is the last thing the user ever sees.
    @Test
    fun `a domain with no content registered reports failure rather than staying silent`() = runTest {
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.success(null))
        val resolver = resolver()

        val result = resolver.resolveToLocalUri(domain)

        assertTrue(result.isFailure)
        assertTrue(resolver.getProgressByDomain(domain).first() is DotNsLoadProgress.Failed)
    }

    @Test
    fun `a chain that cannot be reached reports failure too`() = runTest {
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.failure(IllegalStateException("no node")))
        val resolver = resolver()

        val result = resolver.resolveToLocalUri(domain)

        assertTrue(result.isFailure)
        assertTrue(resolver.getProgressByDomain(domain).first() is DotNsLoadProgress.Failed)
    }

    // A failed lookup is usually a read that did not land, such as a device briefly offline.
    // Remembered, it would keep the product unreachable until the app restarts, network or not.
    @Test
    fun `a lookup that failed is read from the chain again rather than remembered`() = runTest {
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.failure(IllegalStateException("no node")))
        val resolver = resolver()

        resolver.resolveToLocalUri(domain)
        resolver.resolveToLocalUri(domain)

        verify(contractApi, times(2)).resolveContentHash(domain)
    }

    // A failure stays on record until an attempt reports past it, and a new attempt can wait a whole download of
    // another domain for the resolver. A screen reading progress meanwhile would show the product failed while it loads.
    @Test
    fun `a new attempt for a domain that failed does not report the old failure while it waits`() = runTest {
        val otherDomainRead = CompletableDeferred<Result<ByteArray?>>()
        val contractApi = mockk<DotNsContractApi> {
            coEvery { resolveContentHash(domain) } returns Result.failure(IllegalStateException("no node"))
            coEvery { resolveContentHash(OTHER_DOMAIN) } coAnswers { otherDomainRead.await() }
        }
        val resolver = resolver(contractApi = contractApi)
        resolver.resolveToLocalUri(domain)
        val other = async { resolver.resolveToLocalUri(OTHER_DOMAIN) }
        runCurrent()
        val retry = async { resolver.resolveToLocalUri(domain) }
        runCurrent()

        val progressWhileWaiting = resolver.getProgressByDomain(domain).first()
        otherDomainRead.complete(Result.success(null))
        listOf(other, retry).awaitAll()

        assertEquals(DotNsLoadProgress.Resolving, progressWhileWaiting)
    }

    // A gateway can reset the stream of a large archive midway while the next download completes.
    // Answered from the first attempt, the page that asked for the content shows Not Found.
    @Test
    fun `a download that breaks midway is retried before the domain fails`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any())).thenReturn(
            Result.failure(IOException("stream was reset: INTERNAL_ERROR")),
            Result.success(File.createTempFile("dotns_car", ".car")),
        )

        val result = resolver().resolveToLocalUri(domain)

        assertTrue(result.isSuccess)
        verify(carFetcher, times(2)).fetchCarToFile(any(), any())
    }

    @Test
    fun `a download that keeps failing reports failure after the last attempt`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any()))
            .thenReturn(Result.failure(IOException("stream was reset: INTERNAL_ERROR")))
        val resolver = resolver()

        val result = resolver.resolveToLocalUri(domain)

        assertTrue(result.isFailure)
        assertTrue(resolver.getProgressByDomain(domain).first() is DotNsLoadProgress.Failed)
        verify(carFetcher, times(3)).fetchCarToFile(any(), any())
    }

    // The resolver lock holds every other dotNS request while a download is retried, so a failure
    // a retry cannot change has to fail at once.
    @Test
    fun `a gateway that refuses the content fails without a retry`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any()))
            .thenReturn(Result.failure(CarFetchHttpException(404, "https://gateway/ipfs/content")))

        val result = resolver().resolveToLocalUri(domain)

        assertTrue(result.isFailure)
        verify(carFetcher, times(1)).fetchCarToFile(any(), any())
    }

    @Test
    fun `a content hash that is not a CID fails without a retry`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any()))
            .thenReturn(Result.failure(IllegalArgumentException("not a CID")))

        val result = resolver().resolveToLocalUri(domain)

        assertTrue(result.isFailure)
        verify(carFetcher, times(1)).fetchCarToFile(any(), any())
    }

    @Test
    fun `a gateway server error is retried`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any())).thenReturn(
            Result.failure(CarFetchHttpException(503, "https://gateway/ipfs/content")),
            Result.success(File.createTempFile("dotns_car", ".car")),
        )

        val result = resolver().resolveToLocalUri(domain)

        assertTrue(result.isSuccess)
        verify(carFetcher, times(2)).fetchCarToFile(any(), any())
    }

    // An open page resolves each of its requests by name, so it must keep the version it opened with
    // while the newer one published since lands on disk for the next launch.
    @Test
    fun `prefetch downloads the latest content without changing what an open page resolves to`() = runTest {
        val openedHash = byteArrayOf(1)
        val publishedHash = byteArrayOf(2)
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.success(openedHash), Result.success(publishedHash))
        whenever(contentStorage.getContentDirectory(openedHash.toHexString())).thenReturn(File("opened"))
        whenever(contentStorage.getContentDirectory(publishedHash.toHexString())).thenReturn(null, File("published"))
        whenever(carFetcher.fetchCarToFile(any(), any())).thenReturn(Result.success(File.createTempFile("dotns_car", ".car")))
        val openedUri: Uri = mockk()
        mockkStatic(Uri::class)
        every { Uri.fromFile(any()) } returns mockk()
        every { Uri.fromFile(File("opened")) } returns openedUri
        val resolver = resolver()

        resolver.resolveToLocalUri(domain)
        val prefetch = resolver.prefetch(domain)

        assertTrue(prefetch.isSuccess)
        verify(contentStorage).saveContentStreaming(eq(publishedHash.toHexString()), any())
        assertSame(openedUri, resolver.resolveToLocalUri(domain).getOrThrow())
    }

    @Test
    fun `prefetch of content already on disk downloads nothing`() = runTest {
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.success(byteArrayOf(1, 2, 3)))
        whenever(contentStorage.getContentDirectory(any())).thenReturn(File("unpacked"))
        mockkStatic(Uri::class)
        every { Uri.fromFile(any()) } returns mockk()

        val result = resolver().prefetch(domain)

        assertTrue(result.isSuccess)
        verify(carFetcher, never()).fetchCarToFile(any(), any())
    }

    // A loading screen watching an open product must not show a download it did not ask for.
    @Test
    fun `prefetch reports no progress`() = runTest {
        withUnpackedContentAfterDownload()
        whenever(carFetcher.fetchCarToFile(any(), any())).thenReturn(Result.success(File.createTempFile("dotns_car", ".car")))
        val resolver = resolver()

        resolver.prefetch(domain)

        verify(carFetcher).fetchCarToFile(any(), any())
        assertEquals(DotNsLoadProgress.Idle, resolver.getProgressByDomain(domain).first())
    }

    // Privileged archives are prefetched on every return to the foreground, and one can take minutes
    // on a slow link. A product the user opens meanwhile, published under another hash, must not wait.
    @Test
    fun `a prefetch still downloading does not hold back another product`() = runTest {
        val openedDomain = "dim2.testnet"
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contentHashOverrides.getContentHashOverride(openedDomain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.success(byteArrayOf(1)))
        whenever(contractApi.resolveContentHash(openedDomain)).thenReturn(Result.success(byteArrayOf(2)))
        whenever(contentStorage.getContentDirectory(byteArrayOf(2).toHexString())).thenReturn(File("opened"))
        mockkStatic(Uri::class)
        every { Uri.fromFile(any()) } returns mockk()
        val stalledFetcher: CarFetcher = mockk {
            coEvery { fetchCarToFile(any(), any()) } coAnswers { awaitCancellation() }
        }
        val resolver = resolver(carFetcher = stalledFetcher)

        backgroundScope.launch { resolver.prefetch(domain) }
        runCurrent()

        assertTrue(resolver.resolveToLocalUri(openedDomain).isSuccess)
    }

    @After
    fun tearDown() {
        unmockkStatic(Uri::class)
    }

    private suspend fun withUnpackedContentAfterDownload() {
        whenever(contentHashOverrides.getContentHashOverride(domain)).thenReturn(null)
        whenever(contractApi.resolveContentHash(domain)).thenReturn(Result.success(byteArrayOf(1, 2, 3)))
        whenever(contentStorage.getContentDirectory(any())).thenReturn(null, File("unpacked"))
        mockkStatic(Uri::class)
        every { Uri.fromFile(any()) } returns mockk()
    }

    private fun TestScope.resolver(
        contractApi: DotNsContractApi = this@RealDotNsResolverTest.contractApi,
        carFetcher: CarFetcher = this@RealDotNsResolverTest.carFetcher,
    ) = RealDotNsResolver(
        contractApi = contractApi,
        carFetcher = carFetcher,
        contentStorage = contentStorage,
        contentHashOverrides = contentHashOverrides,
        dispatchers = testDispatchers(),
    )

    private companion object {
        const val OTHER_DOMAIN = "other.testnet"
    }
}
