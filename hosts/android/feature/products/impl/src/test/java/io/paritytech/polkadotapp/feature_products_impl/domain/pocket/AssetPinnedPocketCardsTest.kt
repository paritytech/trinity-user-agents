package io.paritytech.polkadotapp.feature_products_impl.domain.pocket

import android.content.Context
import android.content.res.AssetManager
import io.mockk.every
import io.mockk.mockk
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCardId
import io.paritytech.polkadotapp.feature_products_api.domain.pocket.PocketCardKey
import io.paritytech.polkadotapp.test_shared.whenever
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.ArgumentMatchers.anyString
import org.mockito.Mockito.mock
import org.mockito.Mockito.never
import org.mockito.Mockito.verify
import uniffi.truapi.PinnedCard
import uniffi.truapi.PrivilegedProductEntry
import uniffi.truapi.PrivilegedProductUsage
import uniffi.truapi.ProductId
import uniffi.truapi.RendererNode
import uniffi.truapi.Stack
import java.io.File

class AssetPinnedPocketCardsTest {
    private val personhood = ProductId.parse("peopl.testnet").getOrThrow()
    private val context: Context = mock()
    private val assets: AssetManager = mock()
    private val stack: Stack = mockk {
        every { privilegedProducts() } returns listOf(
            PrivilegedProductEntry(personhood, listOf(PrivilegedProductUsage.Pocket(PinnedCard("humanity", "Humanity"))))
        )
    }

    // The real bundled file, not a stand-in: a face that stopped decoding against the renderer
    // vocabulary would otherwise be found by the user at their first launch, never by a test.
    private val bundledHumanityFace = File("src/main/assets/pocket/humanity.json")

    private val humanityKey = PocketCardKey(personhood, PocketCardId("humanity"))

    private fun pinnedCards(): AssetPinnedPocketCards {
        whenever(context.assets).thenReturn(assets)
        whenever(assets.open("pocket/humanity.json")).thenReturn(bundledHumanityFace.inputStream())

        return AssetPinnedPocketCards(context, stack)
    }

    @Test
    fun `the face bundled for Humanity decodes against the vocabulary the app ships`() {
        assertTrue("missing $bundledHumanityFace", bundledHumanityFace.exists())

        assertTrue(pinnedCards().pinned(humanityKey)?.face is RendererNode.Box)
    }

    private fun bundledImages(): AssetPinnedPocketCards {
        whenever(context.assets).thenReturn(assets)
        whenever(assets.list(anyString())).thenAnswer { File("src/main/assets", it.getArgument<String>(0)).list().orEmpty() }

        return AssetPinnedPocketCards(context, stack)
    }

    // A missing file is a hole in the card at first launch, which nothing else would notice.
    @Test
    fun `every image the bundled Humanity face draws ships with the app`() {
        val paths = Regex(""""tag"\s*:\s*"Archive"\s*,\s*"value"\s*:\s*"([^"]+)"""")
            .findAll(bundledHumanityFace.readText())
            .map { it.groupValues[1] }
            .toList()
        val cards = bundledImages()

        assertTrue(paths.isNotEmpty())
        paths.forEach { assertTrue("not shipped: $it", cards.bundlesImage(personhood, it)) }
    }

    @Test
    fun `the app's images stay on the card's own product and its own folder`() {
        val cards = bundledImages()

        assertFalse(cards.bundlesImage(ProductId.parse("someone.testnet").getOrThrow(), "pocket/blueprint-mark.png"))
        listOf("pocket/mark.png", "pocket/blueprint-wordmark-slices", "pocket/../pocket/blueprint-mark.png", "blueprint-mark.png").forEach {
            assertFalse(it, cards.bundlesImage(personhood, it))
        }
    }

    // Both apps ship the same placeholder, so updating one copy and not the other draws a different card on each.
    @Test
    fun `the iOS app ships the same placeholder face and images`() {
        val iosFaces = File("../../../../ios/polkadot-app/Modules/Products/Pocket/Faces")
        val androidAssets = File("src/main/assets")

        androidAssets.resolve("pocket").walk().filter(File::isFile).forEach { android ->
            // The iOS bundle is flat, so a folder is part of the file's name there.
            val ios = File(iosFaces, android.relativeTo(androidAssets).invariantSeparatorsPath.replace('/', '-'))
            assertTrue("$ios differs from $android", ios.isFile && ios.readBytes().contentEquals(android.readBytes()))
        }
    }

    // Listing the app's assets reads the APK, on whichever thread resolves the first image.
    @Test
    fun `another product's image does not list the app's assets`() {
        bundledImages().bundlesImage(ProductId.parse("someone.testnet").getOrThrow(), "pocket/blueprint-mark.png")

        verify(assets, never()).list(anyString())
    }

    // The stack names the card, so its bundled face is found offline.
    @Test
    fun `a card the stack pins is recognised offline`() {
        val cards = pinnedCards()

        assertEquals(humanityKey, cards.pinned(humanityKey)?.card?.key)
        assertNull(cards.pinned(PocketCardKey(ProductId.parse("game.testnet").getOrThrow(), PocketCardId("humanity"))))
        assertNull(cards.pinned(PocketCardKey(personhood, PocketCardId("loyalty"))))
    }
}
