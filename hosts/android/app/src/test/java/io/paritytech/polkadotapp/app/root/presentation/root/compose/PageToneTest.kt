package io.paritytech.polkadotapp.app.root.presentation.root.compose

import androidx.compose.ui.graphics.Color
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Test

class PageToneTest {
    @Test
    fun `a dark page makes the bar dark and a light page makes it light`() {
        assertEquals(PageTone(Navy, dark = true), nextPageTone(current = null, sampled = Navy))
        assertEquals(PageTone(Cream, dark = false), nextPageTone(current = null, sampled = Cream))
    }

    @Test
    fun `a page near the middle keeps the bar's current style so it does not flip back and forth`() {
        assertEquals(PageTone(MidGrey, dark = true), nextPageTone(current = PageTone(Navy, dark = true), sampled = MidGrey))
        assertEquals(PageTone(MidGrey, dark = null), nextPageTone(current = null, sampled = MidGrey))
    }

    @Test
    fun `only a page past a threshold changes the bar's style`() {
        val light = PageTone(Cream, dark = false)

        assertEquals(PageTone(grey(0.4f), dark = false), nextPageTone(current = light, sampled = grey(0.4f)))
        assertEquals(PageTone(grey(0.39f), dark = true), nextPageTone(current = light, sampled = grey(0.39f)))
        assertEquals(PageTone(grey(0.6f), dark = true), nextPageTone(current = PageTone(Navy, dark = true), sampled = grey(0.6f)))
        assertEquals(PageTone(grey(0.61f), dark = false), nextPageTone(current = PageTone(Navy, dark = true), sampled = grey(0.61f)))
    }

    @Test
    fun `a colour within 0_05 of the current one is not a change`() {
        val current = PageTone(Navy, dark = true)

        assertSame(current, nextPageTone(current = current, sampled = Navy.copy(blue = Navy.blue + 0.04f)))
    }

    @Test
    fun `with no web page under the bar it goes back to the app theme`() {
        assertEquals(null, nextPageTone(current = PageTone(Navy, dark = true), sampled = null))
    }

    private companion object {
        val Navy = Color(red = 0.05f, green = 0.05f, blue = 0.2f)
        val Cream = Color(red = 0.98f, green = 0.96f, blue = 0.9f)
        val MidGrey = Color(red = 0.5f, green = 0.5f, blue = 0.5f)

        fun grey(level: Float) = Color(red = level, green = level, blue = level)
    }
}
