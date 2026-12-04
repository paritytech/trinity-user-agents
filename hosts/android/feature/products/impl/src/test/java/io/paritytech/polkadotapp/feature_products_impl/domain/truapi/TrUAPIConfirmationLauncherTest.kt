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
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PairingProposalMetadata
import uniffi.truapi.ProductId

class TrUAPIConfirmationLauncherTest {
    private val signingContexts = SigningContextHolder()
    private val prompts = TrUAPIConfirmationContextHolder()
    private val router: ProductsRouter = mockk(relaxUnitFun = true) {
        coEvery { openSignTransaction() } returns true
        coEvery { openTrUAPIConfirmation() } returns true
    }
    private val product = ProductId.parse("dapp.paseo").getOrThrow()
    private val iconUrlLookup = mockk<ProductIconUrlLookup> {
        coEvery { iconUrlOf(product) } returns PRODUCT_ICON_URL
    }
    private val launcher =
        TrUAPIConfirmationLauncher(prompts, signingContexts, router, iconUrlLookup)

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

    /**
     * Navigation is ignored while the app is off screen. A sheet nobody can see would hold the core, and every
     * confirmation queued behind it, until the request is withdrawn.
     */
    @Test
    fun `a sheet that could not be shown answers no`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returns false

        assertEquals(false, launcher.awaitDecision(TrUAPIConfirmation.ProductSubtree(product)))
    }

    /** A signing review names no paired host, and the sheet's title is where the user learns who is asking. */
    @Test
    fun `a paired host's signing request is shown under that host's name and icon`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) {
            launcher.awaitDecision(signing(requester = null), pairedHost = DESKTOP)
        }

        val sheet = checkNotNull(signingContexts.get())
        assertEquals(
            Pair("Desktop", "https://desktop.example/icon.png"),
            Pair(sheet.requesterName, sheet.requesterIconUrl),
        )
        decision.cancelAndJoin()
    }

    @Test
    fun `a product's signing request shows the product's icon`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = product)) }

        assertEquals(PRODUCT_ICON_URL, signingContexts.get()?.requesterIconUrl)
        decision.cancelAndJoin()
    }

    @Test
    fun `a host signing request shows no icon`() = runTest {
        val decision = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing(requester = null)) }

        assertEquals("", signingContexts.get()?.requesterIconUrl)
        decision.cancelAndJoin()
    }

    private fun signing(requester: ProductId?) = TrUAPIConfirmation.Signing(
        requesterProductId = requester,
        request = SigningRequestBody.Raw(
            SigningRawPayload(ProductAccountId(product, DerivationIndex32.default()), RawPayloadContent.Bytes(byteArrayOf())),
        ),
        account = SigningAccount.IdentityAccount,
    )

    private companion object {
        const val PRODUCT_ICON_URL = "gateway-link-of-icon"
        val DESKTOP = PairingProposalMetadata(
            hostName = "Desktop",
            hostVersion = null,
            hostIcon = "https://desktop.example/icon.png",
            platformType = null,
            platformVersion = null,
        )
    }
}
