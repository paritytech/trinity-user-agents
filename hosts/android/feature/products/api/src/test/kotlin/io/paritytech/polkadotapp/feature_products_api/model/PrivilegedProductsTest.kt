package io.paritytech.polkadotapp.feature_products_api.model

import io.paritytech.polkadotapp.feature_dotns_api.domain.DotNsTld
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ExecutableKind
import uniffi.truapi.PinnedCard
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId

class PrivilegedProductsTest {
    private val tld = requireNotNull(DotNsTld.parse("paseo"))

    private val humanity = ProductId.parse("peopl.paseo").getOrThrow()
    private val jollity = ProductId.parse("dim2.paseo").getOrThrow()
    private val stash = ProductId.parse("stash.paseo").getOrThrow()

    private val chat = PrivilegedProductUsage.Chat(PlacedChat("room", "Room"))
    private val card = PrivilegedProductUsage.Pocket(PinnedCard("card", "Card"))

    // A kind left out is an archive downloaded only when the user first opens the surface; one added
    // for nothing is a download nobody reads.
    @Test
    fun `keeps the archives each usage runs from`() {
        val kindsByUsages = mapOf(
            emptyList<PrivilegedProductUsage>() to setOf(ExecutableKind.APP),
            listOf(PrivilegedProductUsage.Collectibles) to setOf(ExecutableKind.APP),
            listOf(chat) to setOf(ExecutableKind.APP, ExecutableKind.WORKER),
            listOf(card) to setOf(ExecutableKind.APP, ExecutableKind.WORKER, ExecutableKind.WIDGET),
            listOf(chat, card) to setOf(ExecutableKind.APP, ExecutableKind.WORKER, ExecutableKind.WIDGET)
        )

        assertEquals(kindsByUsages, kindsByUsages.mapValues { (usages) -> PrivilegedProducts.executableKinds(usages) })
    }

    // Each surface reads only the usage it draws, so Humanity's card never becomes a chat and the game
    // never fills the Collectibles slot.
    @Test
    fun `reads each surface from the core's list on the network`() {
        assertEquals(
            listOf(
                listOf(PrivilegedProducts.Chat(jollity, "jollity", "Jollity")),
                listOf(PrivilegedProducts.Card(humanity, "humanity", "Humanity")),
                stash,
                jollity,
                listOf(
                    PrivilegedProducts.RefreshTarget(humanity, setOf(ExecutableKind.APP, ExecutableKind.WORKER, ExecutableKind.WIDGET)),
                    PrivilegedProducts.RefreshTarget(jollity, setOf(ExecutableKind.APP, ExecutableKind.WORKER)),
                    PrivilegedProducts.RefreshTarget(stash, setOf(ExecutableKind.APP))
                )
            ),
            listOf(
                PrivilegedProducts.chats(tld),
                PrivilegedProducts.pinnedCards(tld),
                PrivilegedProducts.collectibles(tld),
                PrivilegedProducts.game(tld),
                PrivilegedProducts.refreshTargets(tld)
            )
        )
    }
}
