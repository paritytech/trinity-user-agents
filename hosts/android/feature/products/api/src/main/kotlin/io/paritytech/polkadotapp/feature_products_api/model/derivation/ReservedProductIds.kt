package io.paritytech.polkadotapp.feature_products_api.model.derivation

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import io.paritytech.polkadotapp.feature_products_api.model.PrivilegedProducts
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

/**
 * RFC-0022 governance-reserved dotNS identities for built-in app features.
 *
 * Reserved names live in each network's own namespace (`dim2.dot` on Polkadot, `dim2.paseo`
 * on Paseo), matching the runtime's network-specific product providers (individuality#1300).
 * [game] and [personhood] are named by the stack the app runs, the rest are a function of the
 * network TLD. With no stack, the stack's ids are null.
 *
 * [personhood] account 0 is the wallet's main account (RFC-0028).
 */
object ReservedProductIds {
    fun game(stack: Stack?): ProductId? = PrivilegedProducts.game(stack)

    fun funding(tld: DotNsTld): ProductId = ProductId.fromName("fund", tld.value).getOrThrow()

    fun personhood(stack: Stack?): ProductId? = stack?.personhoodProductId()

    fun chat(tld: DotNsTld): ProductId = ProductId.fromName("chat", tld.value).getOrThrow()
}
