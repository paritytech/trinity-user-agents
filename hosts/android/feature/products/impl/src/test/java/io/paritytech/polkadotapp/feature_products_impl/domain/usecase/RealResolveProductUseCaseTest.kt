package io.paritytech.polkadotapp.feature_products_impl.domain.usecase

import com.google.gson.Gson
import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_products_api.domain.error.ProductResolutionError
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCardId
import io.paritytech.polkadotapp.feature_products_api.model.PocketCardPreview
import io.paritytech.polkadotapp.feature_products_api.model.ProductExecutable
import io.paritytech.polkadotapp.feature_products_impl.data.manifest.ManifestParser
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.pocket.DebugPocketCard
import io.paritytech.polkadotapp.feature_products_impl.domain.pocket.DebugPocketCards
import io.paritytech.polkadotapp.feature_products_impl.domain.product.RealProductScriptResolver
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.times
import org.mockito.Mockito.verify
import uniffi.truapi.ProductId
import uniffi.truapi.WorkerSource

private const val CID = "QmXoypizjW3WknFiJnKLwHCnL72vedxjQkDDP1mXWo6uco"

class RealResolveProductUseCaseTest {
    private val dotNsResolver: DotNsResolver = mock()
    private val productRepository: ProductRepository = mock()
    private val manifestParser = ManifestParser(Gson())

    private val base = "coinflip.dot"
    private val productId = ProductId.parse(base).getOrThrow()

    private var debugCard: DebugPocketCard? = null
    private val debugPocketCards = object : DebugPocketCards {
        override fun get(productId: ProductId): DebugPocketCard? = debugCard
        override fun set(productId: ProductId, card: DebugPocketCard?) = Unit
        override fun appUrl(productId: ProductId): String? = null
        override fun setAppUrl(productId: ProductId, appUrl: String?) = Unit
    }

    private fun useCase() = RealResolveProductUseCase(
        dotNsResolver,
        manifestParser,
        productRepository,
        debugPocketCards,
    )

    private fun appJson() = """{"${'$'}v":1,"kind":"app","appVersion":[1,0,0]}"""
    private fun widgetJson() = """{"${'$'}v":1,"kind":"widget","appVersion":[1,0,0],"dimensions":{"height":[1,2]}}"""
    private fun workerJson(entrypoint: String = "index.js") =
        """{"${'$'}v":1,"kind":"worker","appVersion":[1,0,0],"entrypoint":"$entrypoint","includes":{"chat":true,"pocket":false}}"""

    private fun rootJson() = """{"${'$'}v":1,"displayName":"Coinflip","description":"d","icon":{"cid":"$CID","format":"png"}}"""

    @Test
    fun `resolves manifest product with all executables`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(rootJson()))
        whenever(dotNsResolver.getMetadataEntry("app.$base", "executable")).thenReturn(Result.success(appJson()))
        whenever(dotNsResolver.getMetadataEntry("widget.$base", "executable")).thenReturn(Result.success(widgetJson()))
        whenever(dotNsResolver.getMetadataEntry("worker.$base", "executable")).thenReturn(Result.success(workerJson()))

        val resolved = useCase().resolve(productId).getOrThrow()

        assertEquals("Coinflip", resolved.product.name)
        assertEquals(CID, resolved.product.icon?.cid?.toString())
        assertEquals(base, resolved.product.id.value)
        assertTrue(resolved.executables.app != null)
        assertTrue(resolved.executables.widget != null)
        assertTrue(resolved.executables.worker != null)
    }

    @Test
    fun `legacy product synthesizes only app`() = runBlocking {
        // No manifest record → legacy product: an APP at the base name, and no worker.
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))

        val resolved = useCase().resolve(productId).getOrThrow()

        assertEquals(base, resolved.product.name)
        assertEquals(base, resolved.executables.app?.host?.value)
        assertEquals(null, resolved.executables.widget)
        assertEquals(null, resolved.executables.worker)
    }

    @Test
    fun `surfaces failure when manifest read fails`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest"))
            .thenReturn(Result.failure(RuntimeException("registry down")))

        val result = useCase().resolve(productId)

        assertEquals(ProductResolutionError.Unknown, result.exceptionOrNull())
    }

    @Test
    fun `a failed executable read is retryable, not a product without that surface`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(rootJson()))
        whenever(dotNsResolver.getMetadataEntry("app.$base", "executable"))
            .thenReturn(Result.failure(RuntimeException("rpc down")))
        whenever(dotNsResolver.getMetadataEntry("widget.$base", "executable")).thenReturn(Result.success(null))
        whenever(dotNsResolver.getMetadataEntry("worker.$base", "executable")).thenReturn(Result.success(null))

        // Otherwise the miss would cache as "this product has no app" until the process restarts.
        assertTrue(useCase().resolve(productId).isFailure)
    }

    @Test
    fun `a failed resolution is not cached`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest"))
            .thenReturn(Result.failure(RuntimeException("registry down")), Result.success(null))
        val useCase = useCase()

        assertTrue(useCase.resolve(productId).isFailure)
        assertTrue(useCase.resolve(productId).isSuccess)
    }

    @Test
    fun `reloading a worker during a lookup reads the saved script URL`() = runTest {
        val old = "https://worker.test/old.js"
        val updated = "https://worker.test/updated.js"
        val finish = CompletableDeferred<Unit>()
        val repository = mockk<ProductRepository> {
            coEvery { getUserWorkerUrl(productId) } returnsMany listOf(old, updated)
            coEvery { upsertResolvedProduct(any()) } coAnswers { finish.await() }
        }
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))
        val resolver = RealResolveProductUseCase(dotNsResolver, manifestParser, repository, debugPocketCards)
        val scripts = RealProductScriptResolver(resolver)

        val pending = async(start = CoroutineStart.UNDISPATCHED) { scripts.resolveWorker(productId).getOrThrow() }
        val invalidation = launch(start = CoroutineStart.UNDISPATCHED) { resolver.invalidate(productId) }
        finish.complete(Unit)
        invalidation.join()

        assertEquals(WorkerSource.Development("https://worker.test", "/old.js"), pending.await().source)
        assertEquals(WorkerSource.Development("https://worker.test", "/updated.js"), scripts.resolveWorker(productId).getOrThrow().source)
    }

    @Test
    fun `a successful resolution is served from cache`() = runBlocking<Unit> {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))
        val useCase = useCase()

        useCase.resolve(productId).getOrThrow()
        useCase.resolve(productId).getOrThrow()

        verify(dotNsResolver, times(1)).getMetadataEntry(base, "manifest")
    }

    @Test
    fun `surfaces failure when manifest record is malformed`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success("not json"))

        val result = useCase().resolve(productId)

        assertEquals(ProductResolutionError.MalformedManifest, result.exceptionOrNull())
    }

    /**
     * A worker served from a developer's machine is the whole point of the debug URL: without a card
     * on it there is nothing to add to the Pocket, and trying a card still costs a publish.
     */
    @Test
    fun `a debug worker carries the card the debug menu names`() = runBlocking {
        debugCard = DebugPocketCard(PocketCardId("loyalty"), "Loyalty", DEV_FACE, startsCovered = false)
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn(DEV_WORKER)

        val worker = useCase().resolve(productId).getOrThrow().executables.worker

        assertEquals(true, worker?.includesPocket)
        assertEquals(PocketCardId("loyalty"), worker?.pocketCards?.single()?.id)
        assertEquals(PocketCardPreview.Url(DEV_FACE), worker?.pocketCards?.single()?.preview)
    }

    /** Naming no card must leave the worker exactly as it was before cards existed. */
    @Test
    fun `a debug worker with no card named publishes none`() = runBlocking {
        debugCard = null
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn(DEV_WORKER)

        val worker = useCase().resolve(productId).getOrThrow().executables.worker

        assertEquals(false, worker?.includesPocket)
        assertEquals(emptyList<Any>(), worker?.pocketCards)
    }

    @Test
    fun `a saved development URL requires a successful lookup with no published worker`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(rootJson()))
        whenever(dotNsResolver.getMetadataEntry("app.$base", "executable")).thenReturn(Result.success(appJson()))
        whenever(dotNsResolver.getMetadataEntry("widget.$base", "executable")).thenReturn(Result.success(null))
        whenever(dotNsResolver.getMetadataEntry("worker.$base", "executable"))
            .thenReturn(Result.failure(RuntimeException("rpc down")), Result.success(null))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn(DEV_WORKER)
        val resolver = RealProductScriptResolver(useCase())

        assertEquals(ProductResolutionError.Unknown, resolver.resolveWorker(productId).exceptionOrNull())
        val worker = resolver.resolveWorker(productId).getOrThrow()
        assertEquals(WorkerSource.Development("http://127.0.0.1:5173", "/worker.js"), worker.source)
    }

    @Test
    fun `a bad published path cannot load the saved development script`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(rootJson()))
        whenever(dotNsResolver.getMetadataEntry("app.$base", "executable")).thenReturn(Result.success(appJson()))
        whenever(dotNsResolver.getMetadataEntry("widget.$base", "executable")).thenReturn(Result.success(null))
        whenever(dotNsResolver.getMetadataEntry("worker.$base", "executable")).thenReturn(Result.success(workerJson("../script.js")))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn(DEV_WORKER)

        assertEquals(null, useCase().resolve(productId).getOrThrow().executables.worker)
    }

    @Test
    fun `a saved URL with credentials cannot open a worker`() = runBlocking {
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(null))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn("https://user:password@worker.test/index.js")

        assertEquals(null, useCase().resolve(productId).getOrThrow().executables.worker)
    }

    /** A published worker is the product's own word; a local override must not quietly beat it. */
    @Test
    fun `a published worker still wins over the debug one`() = runBlocking {
        debugCard = DebugPocketCard(PocketCardId("loyalty"), "Loyalty", DEV_FACE, startsCovered = false)
        whenever(dotNsResolver.getMetadataEntry(base, "manifest")).thenReturn(Result.success(rootJson()))
        whenever(dotNsResolver.getMetadataEntry("app.$base", "executable")).thenReturn(Result.success(appJson()))
        whenever(dotNsResolver.getMetadataEntry("widget.$base", "executable")).thenReturn(Result.success(null))
        whenever(dotNsResolver.getMetadataEntry("worker.$base", "executable")).thenReturn(Result.success(workerJson("./src/index.js")))
        whenever(productRepository.getUserWorkerUrl(productId)).thenReturn(DEV_WORKER)

        val worker = useCase().resolve(productId).getOrThrow().executables.worker as ProductExecutable.Worker

        assertEquals(WorkerSource.Archive(ProductId.parse("worker.coinflip.dot").getOrThrow(), "src/index.js"), worker.source)
        assertEquals(emptyList<Any>(), worker.pocketCards)
    }

    private companion object {
        const val DEV_WORKER = "http://127.0.0.1:5173/worker.js"
        const val DEV_FACE = "http://127.0.0.1:5173/faces/loyalty.json"
    }
}
