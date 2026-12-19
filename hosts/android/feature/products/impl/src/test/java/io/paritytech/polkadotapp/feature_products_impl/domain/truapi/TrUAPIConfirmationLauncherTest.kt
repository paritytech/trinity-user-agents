package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_impl.domain.product.ProductIconUrlLookup
import io.paritytech.polkadotapp.feature_products_impl.model.signing.RawPayloadContent
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningPrompts
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRawPayload
import io.paritytech.polkadotapp.feature_products_impl.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import uniffi.truapi.ProductId

class TrUAPIConfirmationLauncherTest {
    private val router: ProductsRouter = mockk(relaxUnitFun = true) {
        coEvery { openSignTransaction() } returns true
        coEvery { openTrUAPIConfirmation() } returns true
        coEvery { openContentConfirmation() } returns true
    }
    private val signingPrompts = SigningPrompts(router)
    private val prompts = TrUAPIConfirmationPrompts(router)
    private val contents = ContentConfirmationPrompts(router)
    private val product = ProductId.parse("dapp.paseo").getOrThrow()
    private val iconUrlLookup = mockk<ProductIconUrlLookup> {
        coEvery { iconUrlOf(product) } returns PRODUCT_ICON_URL
    }
    private val launcher = TrUAPIConfirmationLauncher(prompts, contents, signingPrompts, iconUrlLookup)

    /**
     * The core withdraws a request by cancelling its confirmation. A sheet closes itself once its request has an
     * answer, and the user cannot dismiss it otherwise, so a withdrawn request is answered no: a sheet left open
     * would collect an approval that authorizes nothing.
     */
    @Test
    fun `a withdrawn signing confirmation is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }
        val sheet = checkNotNull(signingPrompts.current)

        decision.cancelAndJoin()

        assertFalse(sheet.approve().isSuccess)
        assertEquals(false, sheet.await())
    }

    @Test
    fun `a withdrawn prompt is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) {
            launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product))
        }
        val sheet = checkNotNull(prompts.current)

        decision.cancelAndJoin()
        sheet.answer(true)

        assertEquals(false, sheet.await())
    }

    /** As with a prompt, an approval collected after the core withdrew the request authorizes nothing. */
    @Test
    fun `a withdrawn content confirmation is answered no`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(content()) }
        val sheet = checkNotNull(contents.current)

        decision.cancelAndJoin()
        sheet.answer(true)

        assertEquals(false, sheet.await())
    }

    /** The core waits on the sheet's answer, so an approval has to reach it. */
    @Test
    fun `an approved content confirmation is answered yes`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(content()) }

        checkNotNull(contents.current).answer(true)

        assertEquals(true, decision.await())
    }

    /**
     * Navigation is ignored while the app is off screen. A sheet nobody can see would hold the core, and every
     * confirmation queued behind it, until the request is withdrawn.
     */
    @Test
    fun `a prompt that cannot open answers no and the next one still opens`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returnsMany listOf(false, true)

        assertFalse(launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product)))
        val next = async(start = CoroutineStart.UNDISPATCHED) {
            launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product))
        }
        checkNotNull(prompts.current).answer(true)

        assertEquals(true, next.await())
    }

    @Test
    fun `a signing sheet that cannot open answers no and the next one still opens`() = runTest {
        coEvery { router.openSignTransaction() } returnsMany listOf(false, true)

        assertFalse(launcher.awaitDecision(signing(requester = product)))
        val next = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }
        checkNotNull(signingPrompts.current).approve()

        assertEquals(true, next.await())
    }

    @Test
    fun `a content confirmation that cannot open answers no`() = runTest {
        coEvery { router.openContentConfirmation() } returns false

        assertFalse(launcher.awaitDecision(content()))
    }

    @Test
    fun `a product's signing request shows the product's name and icon`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }

        val sheet = checkNotNull(signingPrompts.current)
        assertEquals(Pair(product.value, PRODUCT_ICON_URL), Pair(sheet.requesterName, sheet.requesterIconUrl))
        decision.cancelAndJoin()
    }

    /** A signature with the wallet's identity account names no product, and the title still has to say who asks. */
    @Test
    fun `a signing request that names no product is titled as a connected app`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = null)) }

        val sheet = checkNotNull(signingPrompts.current)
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
