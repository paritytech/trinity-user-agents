package io.paritytech.polkadotapp.feature_products_impl.domain.signTransaction

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_products_api.model.Product
import io.paritytech.polkadotapp.feature_products_api.model.ProductIcon
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningContextHolder
import io.paritytech.polkadotapp.feature_products_impl.data.repository.ProductRepository
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.tools_ipfs_api.Cid
import io.paritytech.polkadotapp.tools_ipfs_api.IpfsContentLookup
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ProductId

private const val CID = "QmXoypizjW3WknFiJnKLwHCnL72vedxjQkDDP1mXWo6uco"
private const val GATEWAY_URL = "gateway-link-of-$CID"

class ProductSigningScreenLauncherTest {
    private val requester = ProductId.parse("coinflip.dot").getOrThrow()
    private val productRepository = mockk<ProductRepository>()
    private val ipfs = mockk<IpfsContentLookup> {
        coEvery { getIpfsLinkFor(CID) } returns Result.success(GATEWAY_URL)
    }
    private val signingContextHolder = SigningContextHolder()
    private val launcher = ProductSigningScreenLauncher(
        signingContextHolder = signingContextHolder,
        productsRouter = mockk(relaxed = true),
        productIconUrlLookup = ProductIconUrlLookup(productRepository, ipfs),
    )

    @Test
    fun `the sheet shows the requesting product's icon`() = runTest {
        val icon = ProductIcon(Cid.decode(CID), ProductIcon.Format.PNG)
        coEvery { productRepository.getProductById(requester) } returns Product(requester, "Coinflip", icon)

        openSheet()

        assertEquals(GATEWAY_URL, signingContextHolder.get()?.requesterIconUrl)
    }

    @Test
    fun `the sheet shows no icon for a product the app does not know`() = runTest {
        coEvery { productRepository.getProductById(requester) } returns null

        openSheet()

        assertEquals("", signingContextHolder.get()?.requesterIconUrl)
    }

    private fun TestScope.openSheet() {
        backgroundScope.launch {
            launcher.awaitDecision(requester, signingRequestBody = mockk(), signingAccount = mockk())
        }
        runCurrent()
    }
}
