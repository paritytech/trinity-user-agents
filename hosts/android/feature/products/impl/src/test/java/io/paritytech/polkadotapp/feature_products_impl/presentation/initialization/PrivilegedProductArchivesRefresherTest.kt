package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.data.app.AppLifecycleState
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductWorkerArchive
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ProductServingHostResolver
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ExecutableKind
import uniffi.truapi.PinnedCard
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class PrivilegedProductArchivesRefresherTest {
    private val lifecycleState = MutableStateFlow(AppLifecycleState.FOREGROUND)
    private val downloaded = mutableListOf<String>()

    private val appLifecycleObserver: AppLifecycleObserver = mockk {
        every { subscribe() } returns lifecycleState
    }
    private val stack: Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(product("peopl.paseo"), listOf(PrivilegedProductUsage.Pocket(PinnedCard("humanity", "Humanity")))),
            PrivilegedProductEntry(product("dim2.paseo"), listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity")))),
            PrivilegedProductEntry(product("stash.paseo"), listOf(PrivilegedProductUsage.Collectibles))
        )
    }
    private val servingHostResolver: ProductServingHostResolver = mockk {
        coEvery { servingHostFor(any(), any<ExecutableKind>()) } answers {
            Result.success("${secondArg<ExecutableKind>().name.lowercase()}.${firstArg<String>()}")
        }
    }
    private val dotNsResolver: DotNsResolver = mockk {
        coEvery { prefetch(any()) } answers {
            downloaded += firstArg<String>()
            Result.success(Unit)
        }
    }
    private val workerArchive: ProductWorkerArchive = mockk {
        coEvery { prefetch(any()) } answers {
            downloaded += "worker.${firstArg<ProductId>().value}"
            Result.success(Unit)
        }
    }

    // Humanity's card opens a widget and runs a worker, Jollity's chat runs a worker, and
    // Collectibles opens its app.
    private val everyArchive = listOf(
        "app.peopl.paseo",
        "widget.peopl.paseo",
        "worker.peopl.paseo",
        "app.dim2.paseo",
        "worker.dim2.paseo",
        "app.stash.paseo"
    ).sorted()

    // A fresh install opens a privileged product from disk only if its archives were fetched first.
    @Test
    fun `downloads every privileged archive at a launch in the foreground`() = runTest {
        startRefresher()

        assertEquals(everyArchive, downloaded.sorted())
    }

    // A process woken in the background, for a push for example, must not spend the user's data on
    // archives nobody is about to open.
    @Test
    fun `waits for the foreground when launched in the background`() = runTest {
        lifecycleState.value = AppLifecycleState.BACKGROUND
        startRefresher()
        assertEquals(emptyList<String>(), downloaded)

        lifecycleState.value = AppLifecycleState.FOREGROUND
        runCurrent()

        assertEquals(everyArchive, downloaded.sorted())
    }

    // A product published while the app sat in the background is picked up the next time the user
    // returns, not at the next cold start.
    @Test
    fun `refreshes again on every return to the foreground`() = runTest {
        startRefresher()

        lifecycleState.value = AppLifecycleState.BACKGROUND
        runCurrent()
        lifecycleState.value = AppLifecycleState.FOREGROUND
        runCurrent()

        assertEquals((everyArchive + everyArchive).sorted(), downloaded.sorted())
    }

    // One unreachable archive must not keep the rest off the disk.
    @Test
    fun `a download that never finishes does not hold back the others`() = runTest {
        coEvery { workerArchive.prefetch(product("dim2.paseo")) } coAnswers { awaitCancellation() }

        startRefresher()

        assertEquals(everyArchive - "worker.dim2.paseo", downloaded.sorted())
    }

    // A round still downloading when the user returns would fetch a version the chain may no longer
    // name, and every return would stack another round on top of it.
    @Test
    fun `a return to the foreground replaces a round still downloading`() = runTest {
        var cancelledDownloads = 0
        coEvery { workerArchive.prefetch(product("dim2.paseo")) } coAnswers {
            try {
                awaitCancellation()
            } finally {
                cancelledDownloads++
            }
        }
        startRefresher()

        lifecycleState.value = AppLifecycleState.BACKGROUND
        runCurrent()
        lifecycleState.value = AppLifecycleState.FOREGROUND
        runCurrent()

        assertEquals(1, cancelledDownloads)
    }

    // A build whose stack cannot be opened names no privileged product, so there is nothing to fetch.
    @Test
    fun `downloads nothing without a stack`() = runTest {
        startRefresher(stack = null)

        assertEquals(emptyList<String>(), downloaded)
    }

    private fun product(id: String) = ProductId.parse(id).getOrThrow()

    private fun TestScope.startRefresher(stack: Stack? = this@PrivilegedProductArchivesRefresherTest.stack) {
        val refresher = PrivilegedProductArchivesRefresher(appLifecycleObserver, stack, servingHostResolver, dotNsResolver, workerArchive)

        with(ComputationalScope(backgroundScope)) { refresher.initialize() }
        runCurrent()
    }
}
