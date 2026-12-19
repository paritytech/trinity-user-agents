package io.paritytech.polkadotapp.feature_products_impl.domain.permissions

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.handlers.ProductPermissionHandler
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.PermissionDecision
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission
import io.paritytech.polkadotapp.feature_products_impl.domain.permissions.models.ProductPermission.RemotePermission
import io.paritytech.polkadotapp.test_shared.any
import io.paritytech.polkadotapp.test_shared.whenever
import kotlinx.coroutines.CancellableContinuation
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.suspendCancellableCoroutine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify
import uniffi.truapi.ProductId
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.resume
import kotlin.math.max

class RealProductPermissionGuardTest {
    private val remoteHandler: ProductPermissionHandler<RemotePermission> = mock()
    private val accountHandler: ProductPermissionHandler<ProductPermission.AccountAccess> = mock()
    private val balanceHandler: ProductPermissionHandler<ProductPermission.BalanceAccess> = mock()
    private val deviceHandler: ProductPermissionHandler<ProductPermission.DeviceCapability> = mock()
    private val identityHandler: ProductPermissionHandler<ProductPermission.UserIdentityAccess> = mock()
    private val repository: ProductPermissionRepository = mockk(relaxed = true)
    private val nftPurseReadHandler: ProductPermissionHandler<ProductPermission.NftPurseRead> = mock()

    private val productId = ProductId.parse("acme.dot").getOrThrow()
    private val permission = RemotePermission.WebRtcAccess

    private lateinit var guard: RealProductPermissionGuard

    @Before
    fun setUp() {
        coEvery { repository.withPermissionRequest(any(), any()) } coAnswers {
            secondArg<suspend () -> Boolean>().invoke()
        }
        guard = guardWith(remoteHandler)
    }

    @Test
    fun `consumePermission prompts handler when not granted`() = runBlocking<Unit> {
        withNotGranted()
        withHandlerGranting()

        val result = guard.consumePermission(productId, permission)

        assertTrue(result)
        verifyHandlerRequested()
    }

    @Test
    fun `consumePermission consumes a grant issued while waiting for the lock without prompting`() = runBlocking<Unit> {
        withOneTimeGrantIssuedWhileWaiting()

        val result = guard.consumePermission(productId, permission)

        assertTrue(result)
        verifyNoHandlerRequest()
    }

    @Test
    fun `consumePermission returns true from an existing one-time grant without prompting`() = runBlocking<Unit> {
        withExistingOneTimeGrant()

        val result = guard.consumePermission(productId, permission)

        assertTrue(result)
        verifyNoHandlerRequest()
    }

    @Test
    fun `only one request enters the lock at a time when calls are concurrent`() = runBlocking<Unit> {
        val coordinator = PromptCoordinator()
        val serializedGuard = guardWith(CoordinatedHandler(coordinator))
        withNoExistingGrant()

        val jobs = listOf(
            launch { serializedGuard.consumePermission(productId, RemotePermission.WebRtcAccess) },
            launch { serializedGuard.consumePermission(productId, RemotePermission.NetworkAccess("a.example")) },
            launch { serializedGuard.consumePermission(productId, RemotePermission.ChainSubmitAccess) },
            launch { serializedGuard.consumePermission(productId, RemotePermission.NetworkAccess("b.example")) },
            launch { serializedGuard.consumePermission(productId, RemotePermission.StatementSubmitAccess) },
        )

        // Release parked requests one at a time; if the lock let two in at once, maxConcurrent (a running peak) records it
        repeat(jobs.size) {
            coordinator.awaitParkedRequest().resume(PermissionDecision.AllowAlways)
        }
        jobs.joinAll()

        assertEquals(jobs.size, coordinator.totalRequests.get())
        assertEquals(1, coordinator.maxConcurrent.get())
    }

    @Test
    fun `check completes while a request is parked holding the lock`() = runBlocking<Unit> {
        val coordinator = PromptCoordinator()
        val lockedGuard = guardWith(CoordinatedHandler(coordinator))
        withNoExistingGrant()

        val requestJob = launch { lockedGuard.consumePermission(productId, RemotePermission.WebRtcAccess) }
        val pendingRequest = coordinator.awaitParkedRequest() // request now parked, holding the mutex

        // check touches no lock, so it must complete while the request stays parked under the mutex
        val checkResult = lockedGuard.check(productId, RemotePermission.ChainSubmitAccess)
        assertFalse(checkResult)

        pendingRequest.resume(PermissionDecision.Deny)
        requestJob.join()
    }

    // region setup helpers

    private fun withNoExistingGrant() {
        coEvery { repository.hasOneTimeGrant(any(), any()) } returns false
    }

    private suspend fun withNotGranted() {
        withNoExistingGrant()
        whenever(remoteHandler.isGranted(any(), any())).thenReturn(false)
    }

    private suspend fun withHandlerGranting() {
        whenever(remoteHandler.request(any(), any())).thenReturn(true)
    }

    private fun withExistingOneTimeGrant() {
        coEvery { repository.consumeOneTimeGrant(any(), any()) } returns true
    }

    /** First consume attempt (pre-lock) finds nothing; the under-lock retry finds a freshly issued grant. */
    private fun withOneTimeGrantIssuedWhileWaiting() {
        coEvery { repository.consumeOneTimeGrant(any(), any()) } returnsMany listOf(false, true)
    }

    // endregion

    // region verify helpers

    private suspend fun verifyHandlerRequested() {
        verify(remoteHandler).request(any(), any())
    }

    private suspend fun verifyNoHandlerRequest() {
        verify(remoteHandler, never()).request(any(), any())
    }

    // endregion

    private fun guardWith(
        remotePermissionHandler: ProductPermissionHandler<RemotePermission>,
    ) = RealProductPermissionGuard(
        remotePermissionHandler,
        accountHandler,
        balanceHandler,
        deviceHandler,
        identityHandler,
        nftPurseReadHandler,
        repository,
    )

    /**
     * A fake handler backing store: it parks every request on a stored continuation instead of
     * resolving it, so a test can observe how many requests are concurrently inside the lock and release them one at a
     * time. Mockito can't suspend a stubbed `suspend` call, so a fake is the only way to control the suspension point
     * deterministically — no sleep-based timing windows.
     */
    private class PromptCoordinator {
        private val parked = Channel<CancellableContinuation<PermissionDecision>>(Channel.UNLIMITED)
        private val inFlight = AtomicInteger(0)

        val maxConcurrent = AtomicInteger(0)
        val totalRequests = AtomicInteger(0)

        /** Suspends until a request is parked, then hands back its continuation for the test to resume. */
        suspend fun awaitParkedRequest(): CancellableContinuation<PermissionDecision> = parked.receive()

        suspend fun park(): PermissionDecision {
            totalRequests.incrementAndGet()
            val active = inFlight.incrementAndGet()
            maxConcurrent.getAndUpdate { observed -> max(observed, active) }
            try {
                return suspendCancellableCoroutine { continuation -> parked.trySend(continuation) }
            } finally {
                inFlight.decrementAndGet()
            }
        }
    }

    private class CoordinatedHandler<T : ProductPermission>(
        private val coordinator: PromptCoordinator,
    ) : ProductPermissionHandler<T> {
        override suspend fun isGranted(productId: ProductId, permission: T) = false
        override suspend fun request(productId: ProductId, permission: T) = coordinator.park() != PermissionDecision.Deny
        override suspend fun revoke(productId: ProductId, permission: T) = Unit
    }
}
