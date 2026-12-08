package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import uniffi.truapi.ProductId

private const val ICON_URL = "gateway-link-of-icon"

class TrUAPIConfirmationLauncherTest {
    private val requester = ProductId.parse("coinflip.dot").getOrThrow()
    private val iconUrlLookup = mockk<ProductIconUrlLookup> {
        coEvery { iconUrlOf(requester) } returns ICON_URL
    }
    private val router = mockk<ProductsRouter> { coEvery { openSignTransaction() } returns true }
    private val prompts = TrUAPIConfirmationPrompts(router)
    private val signingPrompts = SigningPrompts(router)
    private val launcher = TrUAPIConfirmationLauncher(prompts, signingPrompts, iconUrlLookup)

    @Test
    fun `a prompt that cannot open rejects at once and the next one still opens`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returnsMany listOf(false, true)

        assertFalse(launcher.awaitDecision(TrUAPIConfirmation.IdentityDisclosure(requester)))
        val next = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(TrUAPIConfirmation.IdentityDisclosure(requester)) }
        checkNotNull(prompts.current).answer(true)

        assertEquals(true, next.await())
    }

    @Test
    fun `a signing sheet that cannot open rejects at once and the next one still opens`() = runTest {
        coEvery { router.openSignTransaction() } returnsMany listOf(false, true)
        val account = ProductAccountId(requester, DerivationIndex32.default())
        val request = SigningRequestBody.SignVrf(account = account, transcriptLabel = ByteArray(0), items = emptyList())
        val signing = TrUAPIConfirmation.Signing(requester, request, SigningAccount.Product(account))

        assertFalse(launcher.awaitDecision(signing))
        val next = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing) }
        checkNotNull(signingPrompts.current).approve { error("the core signs, not the sheet") }

        assertEquals(true, next.await())
    }

    @Test
    fun `a product's signing request shows the product's icon`() = runTest {
        openSigningSheet(requester)

        assertEquals(ICON_URL, signingPrompts.current?.requesterIconUrl)
    }

    @Test
    fun `a host signing request shows no icon`() = runTest {
        openSigningSheet(requesterProductId = null)

        assertEquals("", signingPrompts.current?.requesterIconUrl)
    }

    private fun TestScope.openSigningSheet(requesterProductId: ProductId?) {
        val confirmation = TrUAPIConfirmation.Signing(requesterProductId, request = mockk(), account = mockk())
        backgroundScope.launch { launcher.awaitDecision(confirmation) }
        runCurrent()
    }
}
