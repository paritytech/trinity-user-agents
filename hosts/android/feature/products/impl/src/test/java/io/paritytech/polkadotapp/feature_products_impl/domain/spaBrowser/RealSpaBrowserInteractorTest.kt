package io.paritytech.polkadotapp.feature_products_impl.domain.spaBrowser

import io.mockk.coEvery
import io.mockk.every
import io.mockk.mockk
import io.mockk.verify
import io.paritytech.polkadotapp.common.presentation.sharing.SharingManager
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsLoadProgress
import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsResolver
import io.paritytech.polkadotapp.feature_products_impl.domain.webView.ProductServingHostResolver
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class RealSpaBrowserInteractorTest {
    private val productId = ProductId.parse("app.dim2.paseo").getOrThrow()
    private val developmentProductId = ProductId.parse("localhost:3000").getOrThrow()

    private val sharingManager: SharingManager = mockk(relaxUnitFun = true)
    private val dotNsResolver: DotNsResolver = mockk()
    private val servingHostResolver: ProductServingHostResolver = mockk()

    private val stack: Stack = mockk {
        every { productShareUrl(productId) } returns "https://paseo.li/app.dim2"
        every { productShareUrl(developmentProductId) } returns null
    }

    private fun interactorOn(stack: Stack?) = RealSpaBrowserInteractor(
        resolveProductUseCase = mockk(),
        integrationRepository = mockk(),
        chatRoomRepository = mockk(),
        sharingManager = sharingManager,
        dotNsTldProvider = mockk(),
        stack = stack,
        dotNsResolver = dotNsResolver,
        servingHostResolver = servingHostResolver,
    )

    // The browser shows its error screen from this progress. A page under a product can be served from an
    // archive of its own rather than the app's, and a page with no archive must still report something, or the
    // screen combining it with the tab's progress never shows the page at all.
    @Test
    fun `archive progress follows the archive a page is served from, and is idle without one`() = runTest {
        coEvery { servingHostResolver.servingHostFor("docs.dim2.paseo") } returns Result.success("docs.dim2.paseo")
        coEvery { servingHostResolver.servingHostFor("dim2.paseo") } returns Result.failure(IllegalStateException("no app"))
        every { dotNsResolver.getProgressByDomain("docs.dim2.paseo") } returns flowOf(DotNsLoadProgress.Completed)

        val interactor = interactorOn(stack)

        assertEquals(
            listOf(DotNsLoadProgress.Completed, DotNsLoadProgress.Idle),
            listOf(interactor.archiveProgress("docs.dim2.paseo").first(), interactor.archiveProgress("dim2.paseo").first()),
        )
    }

    @Test
    fun `share sends the link on the stack's web gateway`() {
        interactorOn(stack).share(productId)

        verify { sharingManager.shareText("https://paseo.li/app.dim2") }
    }

    @Test
    fun `share sends a development product's own link`() {
        interactorOn(stack).share(developmentProductId)

        verify { sharingManager.shareText("https://localhost:3000") }
    }

    @Test
    fun `share sends the product's own link when the build's stack did not open`() {
        interactorOn(stack = null).share(productId)

        verify { sharingManager.shareText("https://app.dim2.paseo") }
    }
}
