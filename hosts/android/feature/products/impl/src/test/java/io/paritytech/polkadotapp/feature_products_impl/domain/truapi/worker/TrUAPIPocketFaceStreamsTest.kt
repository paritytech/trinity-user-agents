package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.mockk.coEvery
import io.mockk.coVerify
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.parity.truapi.MaterialsResolution
import io.parity.truapi.TrUAPIHostRuntime
import uniffi.truapi.WorkerExecution
import io.parity.truapi.WorkerClaim
import uniffi.truapi.WorkerState
import io.paritytech.polkadotapp.feature_products_api.domain.error.ProductResolutionError
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCardId
import io.paritytech.polkadotapp.feature_products_api.model.Executables
import io.paritytech.polkadotapp.feature_products_api.model.PocketCardDefinition
import io.paritytech.polkadotapp.feature_products_api.model.PocketCardPreview
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductExecutable
import io.paritytech.polkadotapp.feature_products_api.model.ResolvedProduct
import io.paritytech.polkadotapp.feature_products_api.model.SemVer
import io.paritytech.polkadotapp.feature_products_impl.domain.bot.FakeChatMessaging
import io.paritytech.polkadotapp.feature_products_impl.domain.pocket.PublishedPocketCards
import io.paritytech.polkadotapp.feature_products_impl.domain.pocket.cardKey
import io.paritytech.polkadotapp.feature_products_impl.domain.pocket.gameProduct
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.feature_products_impl.domain.usecase.ResolveProductUseCase
import io.paritytech.polkadotapp.feature_products_impl.domain.worker.ProductChatWorkerFactory
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.HostRendererActionSubscribeItem
import uniffi.truapi.MaterialsProps
import uniffi.truapi.ProductId
import uniffi.truapi.WorkerSource
import uniffi.truapi.RenderContext
import uniffi.truapi.NativeSubscription
import uniffi.truapi.RendererObserver
import uniffi.truapi.RendererNode

class TrUAPIPocketFaceStreamsTest {
    private val key = cardKey(gameProduct, "loyalty")

    private val publishing = ResolvedProduct(
        product = Product(id = gameProduct, name = "Game", icon = null),
        description = null,
        executables = Executables(
            app = null,
            widget = null,
            worker = ProductExecutable.Worker(
                source = WorkerSource.Archive(ProductId.parse("worker.game.dot").getOrThrow(), "index.js"),
                appVersion = SemVer.ZERO,
                includesChat = true,
                includesPocket = true,
                pocketCards = listOf(
                    PocketCardDefinition(PocketCardId("loyalty"), "Loyalty", PocketCardPreview.Archive("face.json"), startsCovered = false),
                ),
            ),
        ),
    )

    private class ScriptedResolver(private val answers: List<Result<ResolvedProduct>>) : ResolveProductUseCase {
        var calls = 0

        override suspend fun resolve(productId: ProductId): Result<ResolvedProduct> = answers[minOf(calls++, answers.lastIndex)]

        override suspend fun invalidate(productId: ProductId) = Unit
    }

    // Reaching the runtime is the point past the lookup; refusing it ends the stream there.
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider> {
        coEvery { runtime() } returns Result.failure(IllegalStateException("runtime unavailable"))
    }

    private fun streams(resolver: ResolveProductUseCase) =
        TrUAPIPocketFaceStreams(runtimeProvider, PublishedPocketCards(resolver))

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `a pending replacement cancels the old render while Pocket keeps its claim`() = runTest {
        val subscription = mockk<NativeSubscription>(relaxUnitFun = true)
        val old = mockk<WorkerExecution> {
            every { render(any(), any()) } returns subscription
        }
        val replacement = mockk<WorkerExecution> {
            every { render(any(), any()) } answers {
                secondArg<RendererObserver>().onUpdate(RendererNode.Nil)
                mockk(relaxUnitFun = true)
            }
        }
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(old))
        val claim = mockk<WorkerClaim>(relaxUnitFun = true)
        val runtime = mockk<TrUAPIHostRuntime> {
            every { claimWorker(key.productId) } returns claim
            every { workerExecutionState(key.productId) } returns states
        }
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        val faces = streams(ScriptedResolver(listOf(Result.success(publishing)))).renderFaces(key)
        val drawn = mutableListOf<RendererNode>()
        val collector = launch { faces.map { it.tree }.toList(drawn) }
        runCurrent()
        states.value = WorkerState.Pending
        runCurrent()
        verify(exactly = 1) { subscription.cancel() }
        verify(exactly = 1) { subscription.close() }
        verify(exactly = 0) { claim.release() }

        states.value = WorkerState.Running(replacement)
        runCurrent()
        collector.cancelAndJoin()

        assertEquals(listOf(RendererNode.Nil), drawn)
        verify(exactly = 1) { claim.release() }
    }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Test
    fun `a replacement draws immediately while the failed render is backing off`() = runTest {
        val old = mockk<WorkerExecution> {
            every { render(any(), any()) } answers {
                secondArg<RendererObserver>().onError("disconnected")
                mockk(relaxUnitFun = true)
            }
        }
        val replacement = mockk<WorkerExecution>()
        val faces = drawnBy(replacement)
        val states = MutableStateFlow<WorkerState>(WorkerState.Running(old))
        every { runtime.workerExecutionState(gameProduct) } returns states
        every { runtime.claimWorker(gameProduct) } returns mockk(relaxUnitFun = true)

        val drawn = mutableListOf<RendererNode>()
        val collector = launch { faces.renderFaces(key).map { it.tree }.toList(drawn) }
        runCurrent()
        states.value = WorkerState.Pending
        runCurrent()
        states.value = WorkerState.Running(replacement)
        runCurrent()
        collector.cancelAndJoin()

        assertEquals(listOf(tree), drawn)
    }

    // A read that did not land, typically a device briefly offline, says nothing about the card.
    // Giving up on it leaves the card static for as long as it stays on screen.
    @Test
    fun `a card whose product could not be read is looked up again`() = runTest {
        val resolver = ScriptedResolver(listOf(Result.failure(ProductResolutionError.Unknown), Result.success(publishing)))

        streams(resolver).renderFaces(key).toList()

        assertEquals(2, resolver.calls)
        coVerify(exactly = 1) { runtimeProvider.runtime() }
    }

    // The core finds the worker that runs now, so a press needs no execution kept from the render stream.
    @Test
    fun `a press goes to the runtime under the card's product and context`() {
        val runtime = mockk<TrUAPIHostRuntime>(relaxed = true)
        every { runtimeProvider.currentRuntime() } returns runtime
        val payload = byteArrayOf(1)

        streams(ScriptedResolver(emptyList())).sendAction(key, "open", payload)

        verify {
            runtime.publishWorkerRendererAction(
                key.productId,
                HostRendererActionSubscribeItem(RenderContext.PocketCard(key.cardId.value), "open", payload),
            )
        }
    }

    // A malformed manifest reads the same bytes on every retry, and taking the worker reference
    // for it would boot a worker that can serve no face.
    @Test
    fun `a card whose manifest is malformed is not streamed and not looked up again`() = runTest {
        val resolver = ScriptedResolver(listOf(Result.failure(ProductResolutionError.MalformedManifest)))

        streams(resolver).renderFaces(key).toList()

        assertEquals(1, resolver.calls)
        coVerify(exactly = 0) { runtimeProvider.runtime() }
    }

    @Test
    fun `a product outside the active stack keeps its saved face`() = runTest {
        every { runtime.claimWorker(key.productId) } returns null
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        val faces = streams(ScriptedResolver(listOf(Result.success(publishing)))).renderFaces(key)

        assertTrue(faces.toList().isEmpty())
        verify(exactly = 0) { runtime.workerExecutionState(key.productId) }
    }

    private val tree = RendererNode.Materials(MaterialsProps(emptyList()), emptyList())

    private val runtime = mockk<TrUAPIHostRuntime>(relaxed = true)
    private val context = RenderContext.PocketCard(key.cardId.value)

    private fun drawnBy(execution: WorkerExecution): TrUAPIPocketFaceStreams {
        every { execution.render(any(), any()) } answers {
            secondArg<RendererObserver>().apply { onUpdate(tree); onComplete() }
            mockk(relaxUnitFun = true)
        }
        every { runtime.workerExecutionState(gameProduct) } returns flowOf(WorkerState.Running(execution))
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        return streams(ScriptedResolver(listOf(Result.success(publishing))))
    }

    @Test
    fun `only the execution that drew a live face receives its material reports`() = runTest {
        val live = mockk<MaterialsResolution>()
        val kept = mockk<MaterialsResolution>()
        val execution = mockk<WorkerExecution>()
        every { runtime.resolveWorkerMaterials(execution, tree, context, false) } returns live
        every { runtime.claimWorker(gameProduct) } returns mockk(relaxed = true)
        every { runtime.resolveMaterials(tree, context, false) } returns kept
        val faces = drawnBy(execution)
        val drawn = faces.renderFaces(key).first()

        assertEquals(live, drawn.resolveMaterials())
        assertEquals(kept, faces.resolveKeptMaterials(key, tree))
    }

    @Test
    fun `reopening a Pocket render preserves its claim independently of Chat`() = runTest {
        val chat = mockk<WorkerClaim>(relaxed = true)
        val pocket = mockk<WorkerClaim>(relaxed = true)
        every { runtime.claimWorker(gameProduct) } returnsMany listOf(chat, pocket)
        val execution = mockk<WorkerExecution>()
        val faces = drawnBy(execution)
        val chatJob = Job(coroutineContext.job)
        ProductChatWorkerFactory(runtimeProvider, testDispatchers()).claim(gameProduct, FakeChatMessaging(), this + chatJob).getOrThrow()

        val reopened = CompletableDeferred<Unit>()
        every { execution.render(any(), any()) } answers {
            secondArg<RendererObserver>().onError("render interrupted")
            mockk<NativeSubscription>(relaxUnitFun = true)
        } andThenAnswer {
            reopened.complete(Unit)
            mockk(relaxUnitFun = true)
        }
        val card = launch { faces.renderFaces(key).collect {} }
        reopened.await()

        verify(exactly = 2) { runtime.claimWorker(gameProduct) }
        verify(exactly = 0) { pocket.release() }
        card.cancelAndJoin()
        verify(exactly = 1) { pocket.release() }
        verify(exactly = 0) { chat.release() }
        chatJob.cancelAndJoin()
        verify(exactly = 1) { chat.release() }
    }

    @Test
    fun `a resolution that throws leaves the face plain`() = runTest {
        val execution = mockk<WorkerExecution>()
        every { runtime.claimWorker(gameProduct) } returns mockk(relaxed = true)
        every { runtime.resolveWorkerMaterials(execution, tree, context, false) } throws IllegalStateException()

        assertNull(drawnBy(execution).renderFaces(key).first().resolveMaterials())
    }
}
