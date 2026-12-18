package io.paritytech.polkadotapp.feature_tokens_impl.presentation.mapper

import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.Chain
import io.paritytech.polkadotapp.chains.multiNetwork.chain.model.ChainAssetWithAmount
import io.paritytech.polkadotapp.chains.network.binding.Balance
import io.paritytech.polkadotapp.feature_tokens_api.presentation.model.TokenSymbolAppearance
import org.junit.Assert.assertEquals
import org.junit.Test
import java.math.BigInteger

private const val DIGITAL_DOLLAR = "the digital dollar"

class RealTokenAmountMapperTest {
    private val mapper = RealTokenAmountMapper()

    // Once the core has read the stack's payment asset from its chains, People's entry carries the symbol the issuing
    // chain gives the asset: dotUSD on previewnet and Polkadot, pUSD on paseo-next. The wallet shows each as the digital
    // dollar, under the brand the app configures.
    @Test
    fun `the payment asset under each stack's on-chain symbol shows as the digital dollar`() {
        val shown = listOf("dotUSD", "pUSD").map { shownAs(it) }

        assertEquals(listOf(DIGITAL_DOLLAR, DIGITAL_DOLLAR), shown)
    }

    @Test
    fun `another asset keeps its own symbol`() {
        assertEquals("DOT", shownAs("DOT"))
    }

    private fun shownAs(symbol: String) = when (val appearance = mapper.mapFrom(oneUnitOf(symbol)).appearance) {
        TokenSymbolAppearance.DigitalDollar -> DIGITAL_DOLLAR
        is TokenSymbolAppearance.Symbol -> appearance.symbol
    }

    private fun oneUnitOf(symbol: String) = ChainAssetWithAmount(
        chainAsset = Chain.Asset(
            id = 1,
            priceId = null,
            chainId = "preview-people",
            symbol = symbol,
            precision = 6,
            type = Chain.Asset.Type.Native,
            name = symbol,
            enabled = true,
        ),
        amount = Balance(BigInteger.ONE),
    )
}
