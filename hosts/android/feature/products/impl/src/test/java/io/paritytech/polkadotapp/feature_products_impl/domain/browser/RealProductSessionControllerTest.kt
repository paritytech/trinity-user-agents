package io.paritytech.polkadotapp.feature_products_impl.domain.browser

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.common.utils.CoroutineDispatchers
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTldProvider
import io.paritytech.polkadotapp.feature_products_impl.data.repository.BrowserTabRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.BrowserWebViewProvider
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.isActive
import org.junit.Assert.assertEquals
import org.junit.Test

class RealProductSessionControllerTest {
    private val liveCalls = mutableSetOf<String>()
    private val tabScopes = mutableMapOf<String, CoroutineScope>()
    private val tabSessionFactory = mockk<ProductTabSessionFactory> {
        every { create(any(), any(), any()) } answers {
            val url = firstArg<String>()
            tabScopes[url] = secondArg()
            mockk<BrowserWebViewProvider>(relaxed = true) {
                every { hasLiveCall } answers { url in liveCalls }
                every { webViews() } returns emptyFlow()
                every { loadProgress } returns emptyFlow()
            }
        }
    }
    private val controller = RealProductSessionController(
        tabSessionFactory = tabSessionFactory,
        productRegistrar = mockk(),
        deepLinkHandler = mockk(),
        appNotifier = mockk(),
        repository = mockk<BrowserTabRepository>(relaxUnitFun = true) { coEvery { loadAll() } returns emptyList() },
        productRepository = mockk { every { observeProducts() } returns emptyFlow() },
        ipfsContentLookup = mockk(),
        context = mockk(),
        dispatchers = mockk<CoroutineDispatchers> { every { main } returns Dispatchers.Unconfined },
        dotNsTldProvider = mockk<DotNsTldProvider> {
            every { currentTldOrNull() } returns null
            coEvery { getTld() } returns Result.failure(IllegalStateException("no tld"))
        },
        devServers = mockk { every { productAt(any()) } returns null },
    )

    @Test
    fun `the oldest tab sleeps when too many are open`() {
        listOf("a", "b", "c", "d").forEach(controller::openUrl)

        assertEquals(listOf("b", "c", "d"), awakeTabs())
    }

    // Putting the tab to sleep destroys its page, which would hang up on the other person.
    @Test
    fun `a tab in a call stays awake and the next oldest sleeps instead`() {
        liveCalls += "a"

        listOf("a", "b", "c", "d").forEach(controller::openUrl)

        assertEquals(listOf("a", "c", "d"), awakeTabs())
    }

    private fun awakeTabs() = tabScopes.filterValues { it.isActive }.keys.toList()
}
