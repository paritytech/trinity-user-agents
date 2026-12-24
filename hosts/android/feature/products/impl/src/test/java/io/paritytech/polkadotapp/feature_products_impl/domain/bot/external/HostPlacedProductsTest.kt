package io.paritytech.polkadotapp.feature_products_impl.domain.bot.external

import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_products_api.model.Product
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.PinnedCard
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class HostPlacedProductsTest {
    private val jollityId = ProductId.parse("dim2.paseo").getOrThrow()
    private val jollity = Product(jollityId, "Jollity", icon = null)

    private val stack: Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(
                ProductId.parse("peopl.paseo").getOrThrow(),
                listOf(PrivilegedProductUsage.Pocket(PinnedCard("humanity", "Humanity")))
            ),
            PrivilegedProductEntry(jollityId, listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity"))))
        )
    }

    // The Jollity leg of #562: a build has to carry the game's chat with no add, install or
    // discover step, while a product the stack pins in the Pocket stays out of chat.
    @Test
    fun `the host places the stack's chat products alone`() = runTest {
        assertEquals(listOf(listOf(jollity)), HostPlacedProducts(stack).observe().toList())
    }

    // Every other product's extension is combined with this list, so a build whose stack cannot be
    // opened must still list the chats a device already has.
    @Test
    fun `nothing is placed without a stack`() = runTest {
        assertEquals(listOf(emptyList<Product>()), HostPlacedProducts(null).observe().toList())
    }
}
