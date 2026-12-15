package io.paritytech.polkadotapp.feature_wallet_impl.presentation.pocket.compose.components.product.materials

import androidx.compose.runtime.mutableStateOf
import io.mockk.every
import io.mockk.mockk
import org.junit.Assert.assertEquals
import org.junit.Test

class PocketMaterialsTest {
    private val card = mockk<CardMaterials> {
        every { surfaceGeneration(any()) } returns 0
    }

    private fun copy() = PocketMaterials(card, mutableStateOf(null), mutableStateOf(null))

    // The list card and the opened card are two copies of one card. Each hides a node's children only
    // once its own surface drew, or the opened copy would show a blank node until its first frame.
    @Test
    fun `each copy of a card waits for its own surface`() {
        val list = copy()
        val opened = copy()

        list.shown(0, generation = 0)
        val afterListDrew = listOf(list.showsSurface(0, generation = 0), opened.showsSurface(0, generation = 0))
        opened.shown(0, generation = 0)
        list.hidden(0, generation = 0)

        assertEquals(listOf(true, false), afterListDrew)
        assertEquals(listOf(false, true), listOf(list.showsSurface(0, generation = 0), opened.showsSurface(0, generation = 0)))
    }

    @Test
    fun `callbacks from a replaced generation cannot hide the new surfaces first frame`() {
        val renderer = copy()
        every { card.surfaceGeneration(0) } returns 1
        renderer.shown(0, generation = 1)

        renderer.shown(0, generation = 0)
        renderer.hidden(0, generation = 0)

        assertEquals(listOf(false, true), listOf(renderer.showsSurface(0, generation = 0), renderer.showsSurface(0, generation = 1)))
    }
}
