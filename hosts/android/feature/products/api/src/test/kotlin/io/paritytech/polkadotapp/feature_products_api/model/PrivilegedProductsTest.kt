package io.paritytech.polkadotapp.feature_products_api.model

import io.mockk.every
import io.mockk.mockk
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.truapi.ExecutableKind
import uniffi.truapi.PinnedCard
import uniffi.truapi.PlacedChat
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.Stack

class PrivilegedProductsTest {
    private val humanity = ProductId.parse("peopl.paseo").getOrThrow()
    private val jollity = ProductId.parse("dim2.paseo").getOrThrow()
    private val stash = ProductId.parse("stash.paseo").getOrThrow()

    private val chat = PrivilegedProductUsage.Chat(PlacedChat("room", "Room"))
    private val card = PrivilegedProductUsage.Pocket(PinnedCard("card", "Card"))

    private val stack: Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(humanity, listOf(PrivilegedProductUsage.Pocket(PinnedCard("humanity", "Humanity")))),
            PrivilegedProductEntry(jollity, listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity")))),
            PrivilegedProductEntry(stash, listOf(PrivilegedProductUsage.Collectibles))
        )
    }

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
    fun `reads each surface from the stack's list`() {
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
                PrivilegedProducts.chats(stack),
                PrivilegedProducts.pinnedCards(stack),
                PrivilegedProducts.collectibles(stack),
                PrivilegedProducts.game(stack),
                PrivilegedProducts.refreshTargets(stack)
            )
        )
    }

    // The candidate account is derived under the game's id, so another placed chat listed first must
    // not take its place, and a publisher under the game's name is not the game.
    @Test
    fun `tells the game by its id, not by its place in the list`() {
        val publisherUnderGame = ProductId.parse("app.dim2.paseo").getOrThrow()
        val stack: Stack = mockk {
            every { privilegedProducts() } returns listOf(
                PrivilegedProductEntry(publisherUnderGame, listOf(chat)),
                PrivilegedProductEntry(jollity, listOf(PrivilegedProductUsage.Chat(PlacedChat("jollity", "Jollity"))))
            )
        }

        assertEquals(jollity, PrivilegedProducts.game(stack))
    }

    // A build whose stack cannot be opened places, pins and downloads nothing rather than guessing a network.
    @Test
    fun `names nothing without a stack`() {
        assertEquals(
            listOf(emptyList<Any>(), emptyList<Any>(), null, null, emptyList<Any>()),
            listOf(
                PrivilegedProducts.chats(null),
                PrivilegedProducts.pinnedCards(null),
                PrivilegedProducts.collectibles(null),
                PrivilegedProducts.game(null),
                PrivilegedProducts.refreshTargets(null)
            )
        )
    }
}
