package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.model.signing.RawPayloadContent
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningContextHolder
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRawPayload
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.HostRejection
import uniffi.truapi.ProductId

class TrUAPIConfirmationLauncherTest {
    private val signingContexts = SigningContextHolder()
    private val prompts = TrUAPIConfirmationContextHolder()
    private val contents = ContentConfirmationContextHolder()
    private val router: ProductsRouter = mockk(relaxUnitFun = true) {
        coEvery { openSignTransaction() } returns true
        coEvery { openTrUAPIConfirmation() } returns true
        coEvery { openContentConfirmation() } returns true
    }
    private val product = ProductId.parse("dapp.paseo").getOrThrow()
    private val iconUrlLookup = mockk<ProductIconUrlLookup> {
        coEvery { iconUrlOf(product) } returns PRODUCT_ICON_URL
    }
    private val launcher =
        TrUAPIConfirmationLauncher(prompts, signingContexts, contents, router, iconUrlLookup)

    /**
     * The core withdraws a request by cancelling its confirmation. A sheet closes itself once its request has an
     * answer, and the user cannot dismiss it otherwise, so a withdrawn request is answered no: a sheet left open
     * would collect an approval that authorizes nothing.
     */
    @Test
    fun `a withdrawn signing confirmation is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }
        val sheet = checkNotNull(signingContexts.get())

        decision.cancelAndJoin()
        sheet.approve()

        assertEquals(false, sheet.await())
    }

    @Test
    fun `a withdrawn prompt is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) {
            launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product))
        }
        val sheet = checkNotNull(prompts.get())

        decision.cancelAndJoin()
        sheet.approve()

        assertEquals(false, sheet.await())
    }

    /** As with a prompt, an approval collected after the core withdrew the request authorizes nothing. */
    @Test
    fun `a withdrawn content confirmation is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(content()) }
        val sheet = checkNotNull(contents.get())

        decision.cancelAndJoin()
        sheet.approve()

        assertEquals(false, sheet.await())
    }

    /** The core waits on the sheet's answer, so an approval has to reach it. */
    @Test
    fun `an approved content confirmation is answered yes`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(content()) }

        checkNotNull(contents.get()).approve()

        assertEquals(true, decision.await())
    }

    /**
     * Navigation is ignored while the app is off screen. A sheet nobody can see would hold the core, and every
     * confirmation queued behind it, until the request is withdrawn.
     */
    @Test
    fun `a sheet that could not be shown answers no`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returns false

        assertEquals(false, launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product)))
    }

    // The core keeps the answer to a calling prompt, so a product that asks off screen must not be refused for good.
    @Test
    fun `a calling prompt that could not be shown fails instead of answering no`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returns false

        val outcome = runCatching { launcher.awaitDecision(TrUAPIConfirmation.Calling(product)) }

        assertTrue(outcome.exceptionOrNull() is HostRejection)
    }

    @Test
    fun `dismissing a calling prompt leaves it unanswered`() = runTest {
        val outcome = async(start = CoroutineStart.UNDISPATCHED) {
            runCatching { launcher.awaitDecision(TrUAPIConfirmation.Calling(product)) }
        }

        checkNotNull(prompts.get()).dismiss()

        assertTrue(outcome.await().exceptionOrNull() is CancellationException)
    }

    @Test
    fun `a product's signing request shows the product's name and icon`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }

        val sheet = checkNotNull(signingContexts.get())
        assertEquals(Pair(product.value, PRODUCT_ICON_URL), Pair(sheet.requesterName, sheet.requesterIconUrl))
        decision.cancelAndJoin()
    }

    /** A signature with the wallet's identity account names no product, and the title still has to say who asks. */
    @Test
    fun `a signing request that names no product is titled as a connected app`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = null)) }

        val sheet = checkNotNull(signingContexts.get())
        assertEquals(Pair("A connected app", ""), Pair(sheet.requesterName, sheet.requesterIconUrl))
        decision.cancelAndJoin()
    }

    private fun content() = TrUAPIConfirmation.Content(
        requesterProductId = product,
        requesterName = "Dapp",
        requesterIcon = null,
        callName = "System.remark",
        details = "{}",
        account = SigningAccount.IdentityAccount,
    )

    private fun signing(requester: ProductId?) = TrUAPIConfirmation.Signing(
        requesterProductId = requester,
        request = SigningRequestBody.Raw(
            SigningRawPayload(ProductAccountId(product, DerivationIndex32.default()), RawPayloadContent.Bytes(byteArrayOf())),
        ),
        account = SigningAccount.IdentityAccount,
    )

    private companion object {
        const val PRODUCT_ICON_URL = "gateway-link-of-icon"
    }
}
