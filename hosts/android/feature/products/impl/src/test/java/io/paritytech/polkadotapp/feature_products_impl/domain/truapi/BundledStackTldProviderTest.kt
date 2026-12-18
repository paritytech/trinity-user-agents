package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import dagger.Lazy
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.test_shared.TestCoroutineDispatchers
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.Stack
import java.util.concurrent.Executors

private val PASEO = DotNsTld.parse("paseo")!!

class BundledStackTldProviderTest {
    private val inPlace = TestCoroutineDispatchers(Dispatchers.Unconfined)

    // The wallet derives its reserved identities under the TLD and the core runs the stack's, so the app takes the
    // stack's rather than reading one of its own that could differ.
    @Test
    fun `serves the TLD of the stack the build bundles`() = runTest {
        val provider = BundledStackTldProvider(Lazy { paseoStack() }, inPlace)

        assertEquals(listOf(PASEO, PASEO), listOf(provider.currentTldOrNull(), provider.getTld().getOrNull()))
    }

    // Deriving keys under a guessed TLD mints material that belongs to no network, so a build whose stack does not
    // open has none.
    @Test
    fun `has no TLD when the bundled stack could not be opened`() = runTest {
        val provider = BundledStackTldProvider(Lazy { null }, inPlace)

        assertEquals(listOf(null, true), listOf(provider.currentTldOrNull(), provider.getTld().isFailure))
    }

    // The app builds the provider on the main thread at start, and opening the stack loads the core there, which
    // delays every start, the ones WorkManager makes without a screen included.
    @Test
    fun `opens the stack when the TLD is first read`() {
        var opened = 0
        val provider = BundledStackTldProvider(
            Lazy {
                opened++
                paseoStack()
            },
            inPlace,
        )
        val openedBeforeRead = opened

        repeat(2) { provider.currentTldOrNull() }

        assertEquals(listOf(0, 1), listOf(openedBeforeRead, opened))
    }

    // The app's initializers ask for the TLD from coroutines on the main thread, and opening the stack loads the core.
    @Test
    fun `the first suspending read opens the stack on the IO dispatcher`() {
        var ioThread: Thread? = null
        val io = Executors.newSingleThreadExecutor { Thread(it).also { thread -> ioThread = thread } }.asCoroutineDispatcher()
        var openedOn: Thread? = null
        val provider = BundledStackTldProvider(
            Lazy {
                openedOn = Thread.currentThread()
                paseoStack()
            },
            TestCoroutineDispatchers(io),
        )

        val tld = io.use { runBlocking { provider.getTld().getOrNull() } }

        assertEquals(listOf(PASEO, ioThread), listOf(tld, openedOn))
    }

    private fun paseoStack() = mockk<Stack> { every { networkSuffix() } returns "paseo".encodeToByteArray() }
}
