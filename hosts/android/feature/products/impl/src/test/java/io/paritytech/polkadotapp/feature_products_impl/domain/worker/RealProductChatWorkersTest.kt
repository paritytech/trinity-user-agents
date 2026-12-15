package io.paritytech.polkadotapp.feature_products_impl.domain.worker

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.parity.truapi.TrUAPIHostRuntime
import io.parity.truapi.WorkerClaim
import io.paritytech.polkadotapp.feature_products_impl.domain.truapi.TrUAPIHostRuntimeProvider
import io.paritytech.polkadotapp.test_shared.testDispatchers
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.job
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ProductId

class RealProductChatWorkersTest {
    private val productId = ProductId.parse("chat.dot").getOrThrow()
    private val runtimeProvider = mockk<TrUAPIHostRuntimeProvider>()

    @Test
    fun `the extension scope owns its claim`() = runTest {
        val claim = mockk<WorkerClaim>(relaxUnitFun = true)
        val runtime = mockk<TrUAPIHostRuntime> {
            every { claimWorker(productId) } returns claim
            every { workerExecutionState(productId) } returns emptyFlow()
        }
        coEvery { runtimeProvider.runtime() } returns Result.success(runtime)
        val workers = RealProductChatWorkers(runtimeProvider, testDispatchers())

        workers.claim(productId, mockk(), backgroundScope).getOrThrow()
        verify(exactly = 1) { runtime.claimWorker(productId) }
        verify(exactly = 0) { claim.release() }
        backgroundScope.coroutineContext.job.cancelAndJoin()

        verify(exactly = 1) { claim.release() }
    }

    @Test
    fun `claim returns both runtime failures and refused products to the extension`() = runTest {
        val unavailable = IllegalStateException("runtime unavailable")
        val runtime = mockk<TrUAPIHostRuntime> { every { claimWorker(productId) } returns null }
        coEvery { runtimeProvider.runtime() } returnsMany listOf(Result.failure(unavailable), Result.success(runtime))
        val workers = RealProductChatWorkers(runtimeProvider, testDispatchers())

        assertSame(unavailable, workers.claim(productId, mockk(), backgroundScope).exceptionOrNull())
        assertTrue(workers.claim(productId, mockk(), backgroundScope).exceptionOrNull() is IllegalStateException)
    }
}
