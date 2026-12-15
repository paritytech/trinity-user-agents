package io.paritytech.polkadotapp.feature_products_impl.presentation.initialization

import android.net.Uri
import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.mockkObject
import io.mockk.unmockkAll
import io.paritytech.polkadotapp.common.data.app.AppLifecycleState
import io.paritytech.polkadotapp.common.data.memory.ComputationalScope
import io.paritytech.polkadotapp.common.presentation.AppLifecycleObserver
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductWorkerArchive
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ProductServingHostResolver
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ExecutableKind
import uniffi.truapi.ProductId
import java.io.File

class PrivilegedProductArchivesRefresherTest {
    private val tld = requireNotNull(DotNsTld.parse("paseo"))
    private val lifecycleState = MutableStateFlow(AppLifecycleState.FOREGROUND)
    private val downloaded = mutableListOf<String>()

    private val appLifecycleObserver: AppLifecycleObserver = mockk {
        every { subscribe() } returns lifecycleState
    }
    private val tldProvider: DotNsTldProvider = mockk {
        coEvery { getTld() } returns Result.success(tld)
    }
    private val servingHostResolver: ProductServingHostResolver = mockk {
        coEvery { servingHostFor(any(), any<ExecutableKind>()) } answers {
            Result.success("${secondArg<ExecutableKind>().name.lowercase()}.${firstArg<String>()}")
        }
    }
    private val dotNsResolver: DotNsResolver = mockk {
        coEvery { resolveToLocalUri(any()) } answers {
            downloaded += firstArg<String>()
            Result.success(mockk<Uri>())
        }
    }
    private val workerArchive: ProductWorkerArchive = mockk {
        coEvery { archive(any()) } answers {
            downloaded += "worker.${firstArg<ProductId>().value}"
            Result.success(File("worker"))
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

    @After
    fun tearDown() = unmockkAll()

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
        coEvery { workerArchive.archive(ProductId.parse("dim2.paseo").getOrThrow()) } coAnswers { awaitCancellation() }

        startRefresher()

        assertEquals(everyArchive - "worker.dim2.paseo", downloaded.sorted())
    }

    // Offline on a first run, for example. The refresh is skipped rather than crashing the scope it
    // runs in, so the next return to the foreground tries again.
    @Test
    fun `skips a refresh whose list cannot be read and tries again on the next return`() = runTest {
        mockkObject(PrivilegedProducts)
        every { PrivilegedProducts.refreshTargets(tld) } throws IllegalStateException("no list") andThenAnswer { callOriginal() }

        startRefresher()
        assertEquals(emptyList<String>(), downloaded)

        lifecycleState.value = AppLifecycleState.BACKGROUND
        runCurrent()
        lifecycleState.value = AppLifecycleState.FOREGROUND
        runCurrent()

        assertEquals(everyArchive, downloaded.sorted())
    }

    private fun TestScope.startRefresher() {
        val refresher = PrivilegedProductArchivesRefresher(appLifecycleObserver, tldProvider, servingHostResolver, dotNsResolver, workerArchive)

        with(ComputationalScope(backgroundScope)) { refresher.initialize() }
        runCurrent()
    }
}
