package io.paritytech.polkadotapp.feature_products_impl.presentation.funding

import io.paritytech.polkadotapp.chains.network.binding.intoBalance
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.FundingAmountLimits
import uniffi.truapi.FundingCandidate
import uniffi.truapi.FundingDirection
import uniffi.truapi.FundingOptions
import uniffi.truapi.FundingRail
import uniffi.truapi.FundingRoute
import uniffi.truapi.ProductId

class FundingUiMapperTest {
    private val providerA = ProductId.parse("a.dot").getOrThrow()
    private val providerB = ProductId.parse("b.dot").getOrThrow()

    private fun flow() = FundingFlowState.initial(
        direction = FundingDirection.IN,
        cashPrecision = 6,
        format = testCashFormat(),
        spendable = null,
        spendableUnread = false,
        options = FundingOptions(
            candidates = listOf(candidate(providerA), candidate(providerB)),
            countries = emptyList(),
            limits = FundingAmountLimits(min = null, max = null),
            networks = emptyList(),
            rails = listOf(FundingRail.CARD),
            asset = "EUR",
            tokens = emptyList(),
            detectedCountry = null,
        ),
        amount = null,
        country = FundingCountry("DE", "Germany", "EUR", "Euro"),
    ).withAmountText("50")

    private fun candidate(providerId: ProductId) = FundingCandidate(
        providerId = providerId,
        routes = listOf(
            FundingRoute(
                rail = FundingRail.CARD,
                directions = listOf(FundingDirection.IN),
                assets = listOf("EUR"),
                networks = null,
                countries = null,
            ),
        ),
        unsupported = emptyList(),
        limits = emptyList(),
        declaresRoutes = true,
        brand = null,
    )

    // A fee under a cent still costs something, so it rounds up. A balance rounding down is in FundingUnitsTest.
    @Test
    fun `a fee rounds up to the cent`() {
        assertEquals("$0.01 CASH", testCashFormat().cost(flow().cashAmount(9000.intoBalance())))
        assertEquals("$1,000.26 CASH", testCashFormat().cost(flow().cashAmount(1_000_250_001.intoBalance())))
    }
}
