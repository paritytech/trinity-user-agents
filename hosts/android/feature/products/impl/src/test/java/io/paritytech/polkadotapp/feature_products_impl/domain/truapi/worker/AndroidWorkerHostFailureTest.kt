package io.paritytech.polkadotapp.feature_products_impl.domain.truapi.worker

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductScriptResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.WorkerModuleLoader
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runTest
import org.junit.Test
import uniffi.truapi.WorkerAttempt
import uniffi.truapi.ProductId

@OptIn(ExperimentalCoroutinesApi::class)
class AndroidWorkerHostFailureTest {
    private val productId = ProductId.parse("chat.dot").getOrThrow()
    private val attempt = mockk<WorkerAttempt> {
        every { productId() } returns productId
        every { failed(any()) } returns true
    }
    private val resolver = mockk<ProductScriptResolver>()
    private val modules = mockk<WorkerModuleLoader>()

    @Test
    fun `script resolution failure is reported to the attempt that requested it`() = runTest {
        coEvery { resolver.resolveWorker(productId) } returns Result.failure(IllegalStateException("unavailable"))

        createHost().start(attempt)
        advanceUntilIdle()

        verify(exactly = 1) { attempt.failed("unavailable") }
    }

    @Test
    fun `a missing QuickJS entry fails its attempt without trying a WebView`() = runTest {
        coEvery { resolver.resolveWorker(productId) } returns Result.success(mockk { every { includesChat } returns false })
        coEvery { modules.load(productId, any()) } throws IllegalStateException("missing entry")

        createHost().start(attempt)
        advanceUntilIdle()

        verify(exactly = 1) { attempt.failed("missing entry") }
        verify(exactly = 0) { attempt.moduleStarted() }
    }

    @Test
    fun `stopping a pending WebView does not report a boot failure`() = runTest {
        val gate = CompletableDeferred<Unit>()
        coEvery { resolver.resolveWorker(productId) } coAnswers {
            gate.await()
            error("resolution cancelled")
        }
        val host = createHost()

        val launch = host.start(attempt)
        advanceUntilIdle()
        launch.stop()
        advanceUntilIdle()

        verify(exactly = 0) { attempt.failed(any()) }
    }

    private fun TestScope.createHost() = AndroidWorkerHost(
        hostBridgeFactory = mockk(),
        chainDirectory = mockk(),
        scriptResolver = resolver,
        quickJs = mockk { every { enabled } returns true },
        moduleLoader = modules,
        webViewProviderFactory = mockk(),
        bootstrapInstaller = mockk(),
        chatSurfaces = mockk(),
        navigation = mockk(),
        dispatchers = testDispatchers(),
    )
}
