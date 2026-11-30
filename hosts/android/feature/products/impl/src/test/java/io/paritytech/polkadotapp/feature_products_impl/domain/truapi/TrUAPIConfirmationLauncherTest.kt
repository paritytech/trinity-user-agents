package io.paritytech.polkadotapp.feature_products_impl.domain.truapi

import io.mockk.coEvery
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_api.model.ProductAccountId
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningAccount
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningContextHolder
import io.paritytech.polkadotapp.feature_products_api.model.signing.SigningRequestBody
import io.paritytech.polkadotapp.feature_products_impl.presentation.productBotManagement.ProductsRouter
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import uniffi.truapi.ProductId

class TrUAPIConfirmationLauncherTest {
    private val holder = TrUAPIConfirmationContextHolder()
    private val signingHolder = SigningContextHolder()
    private val router = mockk<ProductsRouter>()
    private val launcher = TrUAPIConfirmationLauncher(holder, signingHolder, router)
    private val product = ProductId.parse("product.dot").getOrThrow()

    @Test
    fun `a prompt that cannot open rejects at once and the next one still opens`() = runTest {
        coEvery { router.openTrUAPIConfirmation() } returnsMany listOf(false, true)

        assertFalse(launcher.awaitDecision(TrUAPIConfirmation.IdentityDisclosure(product)))
        val next = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(TrUAPIConfirmation.IdentityDisclosure(product)) }
        checkNotNull(holder.get()).approve()

        assertEquals(true, next.await())
    }

    @Test
    fun `a signing sheet that cannot open rejects at once and the next one still opens`() = runTest {
        coEvery { router.openSignTransaction() } returnsMany listOf(false, true)
        val account = ProductAccountId(product, DerivationIndex32.default())
        val request = SigningRequestBody.SignVrf(account = account, transcriptLabel = ByteArray(0), items = emptyList())
        val signing = TrUAPIConfirmation.Signing(product, request, SigningAccount.Product(account))

        assertFalse(launcher.awaitDecision(signing))
        val next = async(start = CoroutineStart.UNDISPATCHED) { launcher.awaitDecision(signing) }
        checkNotNull(signingHolder.get()).approve { error("the core signs, not the sheet") }

        assertEquals(true, next.await())
    }
}
