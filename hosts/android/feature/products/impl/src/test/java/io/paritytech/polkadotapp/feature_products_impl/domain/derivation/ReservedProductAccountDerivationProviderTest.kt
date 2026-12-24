package io.paritytech.polkadotapp.feature_products_impl.domain.derivation

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_account_api.domain.derivation.DerivationIndex32
import io.paritytech.polkadotapp.feature_products_impl.di.ProductDerivationModule
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class ReservedProductAccountDerivationProviderTest {
    private val stack: Stack = mockk {
        every { personhoodProductId() } returns ProductId.parse("peopl.paseo").getOrThrow()
    }

    /** RFC-0028: the wallet's main account is `//product//<personhood product>/index_bytes(0)`. */
    @Test
    fun `wallet account is the stack's personhood product account 0`() = runBlocking<Unit> {
        val provider = ProductDerivationModule.provideWalletAccountDerivation(stack)

        assertEquals(
            "//product//peopl.paseo/${DerivationIndex32.default().asPathSegment()}",
            provider.provideDerivationPath(),
        )
    }

    // A path under a guessed id would mint keys that belong to no network, and a stack that could not be
    // opened stays closed for the whole process, so waiting would never end.
    @Test
    fun `wallet account fails to derive without a stack`() = runBlocking<Unit> {
        val provider = ProductDerivationModule.provideWalletAccountDerivation(stack = null)

        val error = runCatching { provider.provideDerivationPath() }.exceptionOrNull()
        assertTrue("expected IllegalStateException but was $error", error is IllegalStateException)
    }
}
