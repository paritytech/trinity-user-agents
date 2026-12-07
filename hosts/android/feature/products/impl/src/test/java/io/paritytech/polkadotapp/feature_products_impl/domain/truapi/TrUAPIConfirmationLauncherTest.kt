package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningContextHolder
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

private const val ICON_URL = "gateway-link-of-icon"

class TrUAPIConfirmationLauncherTest {
    private val requester = ProductId.parse("coinflip.dot").getOrThrow()
    private val iconUrlLookup = mockk<ProductIconUrlLookup> {
        coEvery { iconUrlOf(requester) } returns ICON_URL
    }
    private val signingContextHolder = SigningContextHolder()
    private val launcher = TrUAPIConfirmationLauncher(
        holder = TrUAPIConfirmationContextHolder(),
        signingContextHolder = signingContextHolder,
        productsRouter = mockk(relaxed = true),
        productIconUrlLookup = iconUrlLookup,
    )

    @Test
    fun `a product's signing request shows the product's icon`() = runTest {
        openSigningSheet(requester)

        assertEquals(ICON_URL, signingContextHolder.get()?.requesterIconUrl)
    }

    @Test
    fun `a host signing request shows no icon`() = runTest {
        openSigningSheet(requesterProductId = null)

        assertEquals("", signingContextHolder.get()?.requesterIconUrl)
    }

    private fun TestScope.openSigningSheet(requesterProductId: ProductId?) {
        val confirmation = TrUAPIConfirmation.Signing(requesterProductId, request = mockk(), account = mockk())
        backgroundScope.launch { launcher.awaitDecision(confirmation) }
        runCurrent()
    }
}
